//! The controls Settings draws, in libadwaita.
//!
//! This is the Settings window's backend. The desktop shell compiles the same
//! page sources against `shared/widgets.rs`, which answers the same calls with
//! plain GTK4, so that a process resident for a whole session need not map
//! libadwaita. A page therefore never names a widget class or calls a widget
//! method it has not been given here: the aliases below and the functions that
//! follow them are the whole interface between the two backends. Where the two
//! share a property name (`text`, `selected`, `active`) that name is read and
//! written as a property, which is the one thing both widget sets agree on.
// The contract below is shared with the plain GTK backend, and the pages each
// binary compiles differ: an item only the other side's pages call is still part
// of the contract.
#![allow(dead_code)]
#[path = "../../shared/confirm.rs"]
mod confirm_sheet;
#[path = "../../shared/icons.rs"]
mod icons;
use crate::app::{App, Surface};
pub use crate::append::Append;
use adw::prelude::*;
pub use confirm_sheet::confirm;
use gtk::glib;
pub use icons::{device_icon, highlight_icon};
use settings_core::*;
use std::{cell::Cell, rc::Rc, time::Duration};

/// A one-line text field. `AdwPasswordEntryRow` is a subclass of this, so a
/// secret field and a plain one stay one type to the pages.
pub type Field = adw::EntryRow;
/// A text field that must not echo.
pub type Secret = adw::EntryRow;
/// A pick-one list.
pub type Combo = adw::ComboRow;
/// A 0-100 value with a readout: a core widget, in a row of its own.
pub type Slider = gtk::Scale;
/// A titled box of rows.
pub type Group = adw::PreferencesGroup;
/// One label and its control. The rows libadwaita draws all inherit this, so a
/// page can hold on to one without knowing which kind it was given.
pub type Row = adw::PreferencesRow;

/// Rows go in a group with `add` here and `append` in a plain box, which is what
/// the GTK backend does. Pages call `append` on whatever `group()` returned, so
/// this makes the two agree at the call site; a box's own method still wins.
pub trait AppendRows {
    fn append(&self, row: &impl IsA<gtk::Widget>);
}

// Where each window's toasts go. The bindings do not expose libadwaita's
// `AdwToastable` interface, so a toast can only be handed to an
// `AdwToastOverlay`, and `full_window` puts one around the page area.
//
// The pair lives here rather than in `Object::set_data`, which stores no type
// information: reading it back is `unsafe` and a key collision is undefined
// behaviour, not a wrong answer. A registry also carries more than one window,
// which is what lets a confirmation be shown on the surface the action came from
// instead of always on the main window, behind whatever dialog covers it.
thread_local! {
    static TOASTS: std::cell::RefCell<Vec<(usize, glib::WeakRef<adw::ToastOverlay>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Records that `window` shows toasts in `overlay`, replacing any earlier
/// registration for that window and dropping any surface that has gone away.
pub fn register_toasts(window: &impl IsA<gtk::Window>, overlay: &adw::ToastOverlay) {
    let key = window.as_ref().as_ptr() as usize;
    TOASTS.with(|toasts| {
        let mut toasts = toasts.borrow_mut();
        toasts.retain(|(_, live)| live.upgrade().is_some());
        toasts.retain(|(other, _)| *other != key);
        toasts.push((key, overlay.downgrade()));
    });
}

/// The overlay that should carry a confirmation: `window`'s own when it has one,
/// otherwise the first registered one, which is the main window. A dialog the user
/// opened from a page has no overlay of its own, and the write it triggered is
/// confirmed on the window underneath it.
fn toast_overlay(window: Option<&gtk::Window>) -> Option<adw::ToastOverlay> {
    let wanted = window.map(|window| window.as_ptr() as usize);
    TOASTS.with(|toasts| {
        let toasts = toasts.borrow();
        toasts
            .iter()
            .find(|(key, _)| Some(*key) == wanted)
            .or_else(|| toasts.first())
            .and_then(|(_, overlay)| overlay.upgrade())
    })
}

impl Append for gtk::Box {
    fn append_row(&self, row: &impl IsA<gtk::Widget>) {
        if row.as_ref().is::<Row>() {
            // Adjacent rows form one native boxed list, including dialog forms.
            let group = self
                .last_child()
                .and_downcast::<Group>()
                .filter(|g| g.has_css_class("auto-group"))
                .unwrap_or_else(|| {
                    let group = group_box(NO_TEXT);
                    group.add_css_class("auto-group");
                    self.append(&group);
                    group
                });
            group.add(row.as_ref());
        } else {
            self.append(row);
        }
    }
}

impl Append for adw::PreferencesGroup {
    fn append_row(&self, row: &impl IsA<gtk::Widget>) {
        self.add(row.as_ref());
    }
}
impl Append for adw::ExpanderRow {
    fn append_row(&self, row: &impl IsA<gtk::Widget>) {
        ExpanderRowExt::add_row(self, row);
    }
}
impl AppendRows for adw::PreferencesGroup {
    fn append(&self, row: &impl IsA<gtk::Widget>) {
        self.append_row(row);
    }
}
impl AppendRows for adw::ExpanderRow {
    fn append(&self, row: &impl IsA<gtk::Widget>) {
        ExpanderRowExt::add_row(self, row);
    }
}

/// The full-window chrome: header, error strip and the page stack with one
/// empty page per entry in `App::PAGES`.
pub struct Shell {
    pub window: gtk::Window,
    pub stack: gtk::Stack,
    pub banner: Banner,
}

/// The strip that shows a service or action failure. `AdwBanner` reveals itself
/// while its title is set, so an empty message is a hidden strip.
#[derive(Clone)]
pub struct Banner {
    banner: glib::WeakRef<adw::Banner>,
    /// Bumped by every message shown, so a note's own hide timer cannot clear a
    /// message that replaced it.
    shown: Rc<std::cell::Cell<u64>>,
}

impl Banner {
    fn new(banner: &adw::Banner) -> Self {
        Self {
            banner: banner.downgrade(),
            shown: Rc::new(std::cell::Cell::new(0)),
        }
    }
    pub fn set_message(&self, message: &str) {
        self.shown.set(self.shown.get() + 1);
        if let Some(banner) = self.banner.upgrade() {
            banner.remove_css_class("notice");
            banner.set_title(message);
            banner.set_revealed(!message.is_empty());
        }
    }
    /// A confirmation rather than a failure: the same strip, a different colour, and
    /// it withdraws itself, because a note left hanging reads as a problem the user
    /// has not been told about.
    pub fn set_note(&self, message: &str) {
        self.set_message(message);
        if message.is_empty() {
            return;
        }
        if let Some(banner) = self.banner.upgrade() {
            banner.add_css_class("notice");
        }
        let shown = self.shown.clone();
        let banner = self.banner.clone();
        let epoch = self.shown.get();
        glib::timeout_add_seconds_local(6, move || {
            // A newer message owns the strip now; hiding it would hide an error.
            if shown.get() != epoch {
                return glib::ControlFlow::Break;
            }
            if let Some(banner) = banner.upgrade() {
                banner.set_revealed(false);
            }
            glib::ControlFlow::Break
        });
    }
    pub fn is_alive(&self) -> bool {
        self.banner.upgrade().is_some()
    }
}

pub fn column() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, 12)
}
#[cfg(not(uflinux_setup))]
pub fn tr(text: &str) -> glib::GString {
    if text.is_empty() {
        return glib::GString::default();
    }
    glib::dgettext(Some("uflinux-settings"), text)
}
#[cfg(uflinux_setup)]
pub use crate::app::tr;

/// A control with no text passes this instead of `""`. The extractor is told to read these
/// builders' text arguments as messages, and gettext reserves an empty msgid for the
/// catalogue's header and warns about one on every run; the builders already answer an empty
/// argument with an empty label, so an empty argument is not a message and a constant keeps it
/// out of the extraction.
pub const NO_TEXT: &str = "";
pub fn description(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(&tr(text)));
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_xalign(0.);
    label.add_css_class("dim-label");
    label
}
pub fn title(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(&tr(text)));
    label.set_xalign(0.);
    label.add_css_class("title-2");
    label
}
/// A heading between groups. A group's own title usually says this already, so
/// pages use it only to split a long page.
pub fn section<W: Append + ?Sized>(parent: &W, text: &str) {
    let label = gtk::Label::new(Some(&tr(text)));
    label.set_xalign(0.);
    label.add_css_class("heading");
    parent.append_row(&label);
}
/// A label and the control that belongs to it, for a control that is not a row
/// of its own: a slider, a button, a file chooser's path box.
pub fn row(text: &str, control: &impl IsA<gtk::Widget>) -> Row {
    // A screen reader reaches the control, not the row, so it has to carry the
    // label the way it does in the plain GTK interface.
    control
        .as_ref()
        .update_property(&[gtk::accessible::Property::Label(tr(text).as_ref())]);
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(tr(text))
        .build();
    control.as_ref().set_valign(gtk::Align::Center);
    row.add_suffix(control);
    row.set_activatable_widget(Some(control));
    // Making a control the row's activatable widget also labels it with the
    // row's title, and a labelled-by relation outranks a label in the name
    // computation. Those are the same words here, but a page that names a
    // control past its row title would be silently ignored: the displays page
    // names each position field after the output it belongs to, so two
    // monitors would leave a screen reader with four controls that answer to
    // "Horizontal position". The label this function just set is the one that
    // says which field and which output, so the relation the row added goes.
    control
        .as_ref()
        .reset_relation(gtk::AccessibleRelation::LabelledBy);
    row.upcast()
}
/// A titled box of rows, not yet placed. The name is the group's own title,
/// which libadwaita draws as the heading above the card; an empty name leaves
/// the card on its own.
pub fn group_box(name: &str) -> Group {
    let group = adw::PreferencesGroup::new();
    if !name.is_empty() {
        group.set_title(&glib::markup_escape_text(&tr(name)));
    }
    group
}
/// A titled box of rows, placed on the page.
pub fn entry<W: Append + ?Sized>(parent: &W, name: &str, value: &str) -> Field {
    entry_row(parent, name, value).0
}
/// A field and the row that holds it. A libadwaita field is its own row, so the
/// two are the same widget: hiding the field hides its title too.
pub fn entry_row<W: Append + ?Sized>(parent: &W, name: &str, value: &str) -> (Field, Row) {
    let field = Field::builder().title(tr(name)).text(value).build();
    parent.append_row(&field);
    let row = field.clone().upcast();
    (field, row)
}
pub fn secret<W: Append + ?Sized>(parent: &W, name: &str, value: &str) -> Secret {
    secret_row(parent, name, value).0
}
pub fn secret_row<W: Append + ?Sized>(parent: &W, name: &str, value: &str) -> (Secret, Row) {
    let field = adw::PasswordEntryRow::builder()
        .title(tr(name))
        .text(value)
        .build();
    parent.append_row(&field);
    let row = field.clone().upcast();
    (field.upcast(), row)
}
pub fn field_text(field: &Field) -> String {
    field.property::<glib::GString>("text").into()
}
pub fn set_field_text(field: &Field, text: &str) {
    field.set_property("text", text);
}
pub fn on_field_changed(field: &Field, changed: impl Fn() + 'static) {
    field.connect_notify_local(Some("text"), move |_, _| changed());
}
pub fn focus(field: &Field) {
    field.grab_focus();
}
/// A field that holds a number rather than a word, and needs little width.
pub fn field_number(field: &Field, width: i32) {
    field.set_property("width-chars", width);
    field.set_property("input-purpose", gtk::InputPurpose::Digits);
}
/// A pick-one list with its own label row. libadwaita draws the whole row: the
/// name on the left, the chosen item on the right, the list in a sheet.
pub fn combo_row<W: Append + ?Sized>(
    parent: &W,
    name: &str,
    items: &[&str],
    selected: u32,
) -> Combo {
    let labels = items.iter().map(|item| tr(item)).collect::<Vec<_>>();
    let strings = labels
        .iter()
        .map(|label| label.as_str())
        .collect::<Vec<_>>();
    let combo = adw::ComboRow::builder()
        .use_markup(false)
        .title(tr(name))
        .model(&gtk::StringList::new(&strings))
        .build();
    combo.set_selected(selected);
    parent.append_row(&combo);
    combo
}
/// AdwComboRow needs an expression for filtering a string model.
pub fn combo_enable_search(combo: &Combo, enabled: bool) {
    combo.set_expression(Some(gtk::PropertyExpression::new(
        gtk::StringObject::static_type(),
        gtk::Expression::NONE,
        "string",
    )));
    combo.set_search_match_mode(gtk::StringFilterMatchMode::Substring);
    combo.set_enable_search(enabled);
}
/// A pick-one list whose contents change while the page stays open: the page
/// holds the model and splices it, and the row shows what is in it now. No
/// factory is needed: the items are strings, as they are for `GtkDropDown`.
pub fn combo_model<W: Append + ?Sized>(parent: &W, name: &str, model: &gtk::StringList) -> Combo {
    let combo = adw::ComboRow::builder()
        .use_markup(false)
        .title(tr(name))
        .model(model)
        .build();
    parent.append_row(&combo);
    combo
}
/// A page or section with nothing in it yet: libadwaita draws the sentence as a
/// status page, at the head of the space the list would have filled.
pub fn empty(text: &str) -> gtk::Widget {
    let status = adw::StatusPage::builder().title(tr(text)).build();
    status.add_css_class("compact");
    status.set_valign(gtk::Align::Start);
    status.set_margin_top(18);
    status.set_margin_bottom(18);
    status.upcast()
}
/// Confirmation of a write, slid up from the bottom of the surface the user is
/// looking at. It says the write reached the service; what the service then did
/// is on the page, which refreshes from the same snapshot. The answer says whether
/// any surface took it: the desktop shell's plain GTK panels have no toast overlay,
/// and a caller there confirms the write some other way rather than not at all.
pub fn toast(window: Option<&gtk::Window>, message: &str) -> bool {
    let Some(overlay) = toast_overlay(window) else {
        return false;
    };
    overlay.add_toast(adw::Toast::builder().title(tr(message).as_str()).build());
    true
}
/// Apply the same effective session preference as the resident shell.
pub fn apply_color_scheme(scheme: &str) {
    let want = match scheme {
        settings_core::theme::LIGHT => adw::ColorScheme::ForceLight,
        _ => adw::ColorScheme::ForceDark,
    };
    let manager = adw::StyleManager::default();
    if manager.color_scheme() != want {
        manager.set_color_scheme(want);
    }
}
pub fn button(app: &Rc<App>, text: &str, action: impl Fn() -> Action + 'static) -> gtk::Button {
    let button = gtk::Button::with_label(&tr(text));
    let weak = Rc::downgrade(app);
    button.connect_clicked(move |button| {
        if let Some(app) = weak.upgrade() {
            app.execute(action(), Some(button.clone().upcast()));
        }
    });
    button
}
pub fn toggle<W: Append + ?Sized>(
    app: &Rc<App>,
    surface: Surface,
    parent: &W,
    name: &str,
    get: impl Fn(&Snapshot) -> bool + 'static,
    action: impl Fn(bool) -> Action + 'static,
) {
    toggle_with_icon(app, surface, parent, name, "", false, get, action);
}
/// A switch row that carries an icon of its own. The page names the icon and says
/// whether it lights up with the switch: neither can be read back from `name`,
/// which is a catalogue id and reads differently in every language. A `-muted-`
/// icon is reinforced in place because Papirus draws those at 35% opacity.
pub fn toggle_with_icon<W: Append + ?Sized>(
    app: &Rc<App>,
    surface: Surface,
    parent: &W,
    name: &str,
    symbol: &str,
    highlight: bool,
    get: impl Fn(&Snapshot) -> bool + 'static,
    action: impl Fn(bool) -> Action + 'static,
) {
    let switch = adw::SwitchRow::builder().title(tr(name)).build();
    if !symbol.is_empty() {
        let icon = device_icon(symbol, false);
        if symbol.contains("-muted-") {
            icon.add_css_class("mute-icon");
        }
        switch.add_prefix(&icon);
    }
    let guard = Rc::new(Cell::new(false));
    let weak = Rc::downgrade(app);
    let flag = guard.clone();
    let radio = highlight;
    switch.connect_active_notify(move |switch| {
        if radio {
            highlight_icon(switch, switch.is_active());
        }
        if !flag.get() {
            if let Some(app) = weak.upgrade() {
                app.execute(action(switch.is_active()), None);
            }
        }
    });
    let target = switch.downgrade();
    app.bind_for(surface, &switch, move |s| {
        if let Some(widget) = target.upgrade() {
            guard.set(true);
            widget.set_active(get(s));
            guard.set(false);
        }
    });
    parent.append_row(&switch);
}
pub fn slider<W: Append + ?Sized>(
    app: &Rc<App>,
    surface: Surface,
    parent: &W,
    name: &str,
    symbol: &str,
    get: impl Fn(&Snapshot) -> f64 + 'static,
    action: impl Fn(f64) -> Action + 'static,
) {
    let scale = slider_control(app, surface, name, get, action);
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(tr(name))
        .build();
    row.add_prefix(&device_icon(symbol, false));
    row.add_suffix(&scale);
    parent.append_row(&row);
}

/// A bare slider, for the pages that put it in a row of their own making.
pub fn slider_control(
    app: &Rc<App>,
    surface: Surface,
    name: &str,
    get: impl Fn(&Snapshot) -> f64 + 'static,
    action: impl Fn(f64) -> Action + 'static,
) -> Slider {
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0., 100., 1.);
    scale.set_valign(gtk::Align::Center);
    scale.set_hexpand(true);
    scale.add_css_class("settings-slider");
    scale.set_draw_value(true);
    scale.set_digits(0);
    scale.update_property(&[gtk::accessible::Property::Label(&tr(name))]);
    let guard = Rc::new(Cell::new(false));
    let serial = Rc::new(Cell::new(0u64));
    let weak = Rc::downgrade(app);
    let flag = guard.clone();
    let action = Rc::new(action);
    scale.connect_value_changed(move |scale| {
        if flag.get() {
            return;
        }
        let next = serial.get() + 1;
        serial.set(next);
        let serial = serial.clone();
        let weak = weak.clone();
        let value = scale.value();
        let action = action.clone();
        glib::timeout_add_local_once(Duration::from_millis(180), move || {
            if serial.get() == next {
                if let Some(app) = weak.upgrade() {
                    app.execute(action(value), None);
                }
            }
        });
    });
    let target = scale.downgrade();
    app.bind_for(surface, &scale, move |state| {
        if let Some(widget) = target.upgrade() {
            if !widget.has_focus() && !widget.state_flags().contains(gtk::StateFlags::ACTIVE) {
                guard.set(true);
                widget.set_value(get(state));
                guard.set(false);
            }
        }
    });
    scale
}
/// The list a `choose` row shows: the labels of `values`, translated the same way
/// in both backends. A page that has to hand a row a different list later — a
/// capability the service reports only after the page opened — builds it here, so
/// the two lists cannot be drawn differently from each other.
pub fn choice_model(values: &[(&str, &str)]) -> gtk::StringList {
    let labels = values
        .iter()
        .map(|(_, label)| tr(label))
        .collect::<Vec<_>>();
    gtk::StringList::new(
        &labels
            .iter()
            .map(|label| label.as_str())
            .collect::<Vec<_>>(),
    )
}

pub fn choose<W: Append + ?Sized>(
    parent: &W,
    label: &str,
    values: &[(&str, &str)],
    selected: &str,
) -> Combo {
    let combo = Combo::builder()
        .title(tr(label))
        .model(&choice_model(values))
        .build();
    combo.set_selected(
        values
            .iter()
            .position(|(id, _)| *id == selected)
            .unwrap_or(0) as u32,
    );
    parent.append_row(&combo);
    combo
}
pub fn clear(parent: &gtk::Box) {
    while let Some(child) = parent.first_child() {
        parent.remove(&child);
    }
}
/// A sheet that asks for something before the page continues: an `AdwDialog`,
/// which libadwaita presents inside the Settings window, complete with its own
/// header, title and close button, rather than as a second top-level.
#[derive(Clone)]
pub struct Dialog(adw::Dialog, Option<gtk::Window>);

/// A dialog that may already be gone. Cloneable, because a confirmation hands
/// one to its button and may be asked again after an answer that did nothing.
#[derive(Clone)]
pub struct WeakDialog(glib::WeakRef<adw::Dialog>, Option<gtk::Window>);

impl WeakDialog {
    pub fn upgrade(&self) -> Option<Dialog> {
        self.0
            .upgrade()
            .map(|dialog| Dialog(dialog, self.1.clone()))
    }
}

impl Dialog {
    pub fn present(&self) {
        self.0.present(self.1.as_ref());
    }
    pub fn close(&self) {
        self.0.close();
    }
    /// Take the sheet away. An `AdwDialog` belongs to its window and is shown
    /// again rather than destroyed, so this is the same as closing it.
    pub fn destroy(&self) {
        self.0.close();
    }
    pub fn downgrade(&self) -> WeakDialog {
        WeakDialog(self.0.downgrade(), self.1.clone())
    }
    pub fn set_height(&self, height: i32) {
        self.0.set_content_height(height);
    }
    /// The control Enter answers through. A sheet whose entire job is one
    /// decision has to have one, or the fastest answer to it is missing.
    pub fn set_default(&self, widget: &impl IsA<gtk::Widget>) {
        self.0.set_default_widget(Some(widget));
    }
    /// The sheet went away, however the user dismissed it.
    pub fn on_close(&self, closed: impl Fn() + 'static) {
        self.0.connect_closed(move |_| closed());
    }
}

/// A titled sheet and the box its contents go in.
pub fn dialog(app: &Rc<App>, name: &str) -> (Dialog, gtk::Box) {
    let content = column();
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.set_margin_top(6);
    content.set_margin_bottom(6);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&content)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&scroller));
    let dialog = adw::Dialog::builder()
        .title(name)
        .content_width(520)
        .content_height(420)
        .child(&view)
        .build();
    (Dialog(dialog, app.parent()), content)
}

/// A sheet that asks one question: narrower than `dialog`, and as tall as its
/// own text needs. `content_height` is a request, not a fit, so a sheet given a
/// height for English clips a sentence that wraps in Finnish; leaving it unset
/// lets the dialog use the natural height of its content. The body of `confirm`
/// goes in here.
pub fn sheet(app: &Rc<App>, name: &str) -> (Dialog, gtk::Box) {
    let content = column();
    content.set_margin_start(18);
    content.set_margin_end(18);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&content));
    let dialog = adw::Dialog::builder()
        .title(name)
        .content_width(440)
        .child(&view)
        .build();
    (Dialog(dialog, app.parent()), content)
}

/// The error strip and the widget that carries it. `AdwBanner` belongs in a
/// window's top bars, so the caller places it.
pub fn error_banner() -> (Banner, gtk::Widget) {
    let banner = adw::Banner::builder().build();
    (Banner::new(&banner), banner.upcast())
}

/// The in-flight indicator the window header packs: shown while the shell waits for the
/// daemon to answer a write, so that a control the shell has marked insensitive and Busy
/// says the same thing to a person looking at it as to an AT. Hidden until then. The
/// installer's copy of this file has a window of its own and no daemon to wait for.
#[cfg(not(uflinux_setup))]
pub fn busy_indicator(app: &Rc<App>) -> gtk::Spinner {
    let spinner = gtk::Spinner::new();
    spinner.set_valign(gtk::Align::Center);
    let waiting = tr("Applying…");
    spinner.set_tooltip_text(Some(&waiting));
    spinner.update_property(&[gtk::accessible::Property::Label(&waiting)]);
    app.add_busy_indicator(&spinner);
    spinner
}

/// The scrollable column a page is built in: the box the page appends to, and
/// the widget the stack page holds. A clamp keeps a group's lines to a readable
/// width on a wide window, which a plain box lets run to the horizon.
pub fn page_body() -> (gtk::Box, gtk::Widget) {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 16);
    content.set_widget_name("page-content");
    content.set_margin_start(crate::metrics::PAGE_MARGIN_HORIZONTAL);
    content.set_margin_end(crate::metrics::PAGE_MARGIN_HORIZONTAL);
    content.set_margin_top(crate::metrics::PAGE_MARGIN_TOP);
    content.set_margin_bottom(crate::metrics::PAGE_MARGIN_BOTTOM);
    let clamp = adw::Clamp::builder()
        .maximum_size(700)
        .tightening_threshold(540)
        .child(&content)
        .build();
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .hexpand(true)
        .child(&clamp)
        .build();
    (content, scroller.upcast())
}

/// The window frame, the error strip and the page stack. Every page starts empty
/// and is filled by `App::build_page` when it becomes visible.
#[cfg(not(uflinux_setup))]
pub fn full_window(app: &Rc<App>) -> Shell {
    let window = adw::ApplicationWindow::builder()
        .application(&app.application)
        .title(crate::widgets::tr("Settings"))
        .default_width(960)
        .default_height(680)
        .icon_name("preferences-system")
        .build();
    // No `uflinux-settings` class here: the stylesheet that class pulls in draws
    // the hand-built cards, rows and banners of the desktop shell's copy of these
    // pages, and libadwaita draws all of those itself. The class stays on the
    // quick panels, which are still hand-built in both interfaces.
    window.set_widget_name("settings-window");
    let view = adw::ToolbarView::new();
    let (banner, strip) = error_banner();
    let header = adw::HeaderBar::new();
    // The in-flight indicator lives in the header, where a widget appearing changes
    // nothing around it.
    header.pack_end(&busy_indicator(app));
    view.add_top_bar(&header);
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some(&tr("Search settings")));
    search.set_width_chars(18);
    search.set_margin_top(6);
    search.set_margin_bottom(10);
    search.set_margin_start(10);
    search.set_margin_end(10);
    search.update_property(&[gtk::accessible::Property::Label(&crate::widgets::tr(
        "Search settings",
    ))]);
    let stack = page_stack();
    let navigation = adw::Sidebar::new();
    navigation.set_vexpand(true);
    let section = adw::SidebarSection::new();
    for (id, name, _) in crate::app::PAGES {
        let icon = page_icon(id);
        let item = adw::SidebarItem::builder()
            .title(tr(name))
            .icon_name(icon)
            .build();
        if *id == "bluetooth" {
            app.bluetooth_item.set(Some(&item));
            item.set_visible(app.state.borrow().bluetooth.available);
        }
        section.append(item);
    }
    navigation.append(section);
    navigation.set_selected(0);
    let sidebar_list = gtk::ScrolledWindow::builder()
        .child(&navigation)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    let sidebar_body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sidebar_body.append(&search);
    let results = gtk::Stack::new();
    results.set_vhomogeneous(false);
    results.set_hhomogeneous(false);
    results.add_named(&sidebar_list, Some("pages"));
    sidebar_body.append(&results);
    let sidebar_header = adw::HeaderBar::new();
    sidebar_header.set_show_title(false);
    sidebar_header.set_visible(false);
    let sidebar = adw::ToolbarView::new();
    sidebar.add_css_class("settings-sidebar");
    sidebar.add_top_bar(&sidebar_header);
    sidebar.set_content(Some(&sidebar_body));
    let sidebar_page = adw::NavigationPage::new(&sidebar, &tr("Settings"));
    let toasts = adw::ToastOverlay::new();
    view.set_content(Some(&stack));
    // The page the navigation history opens on is the settings root, whatever the
    // stack behind it shows; `stack_connect` retitles it as the stack changes.
    let root = adw::NavigationPage::with_tag(&view, &tr("Settings"), "root");
    let history = adw::NavigationView::new();
    history.add(&root);
    let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
    frame.append(&strip);
    history.set_vexpand(true);
    frame.append(&history);
    toasts.set_child(Some(&frame));
    let content_page = adw::NavigationPage::new(&toasts, &tr("Settings"));
    let split = adw::NavigationSplitView::builder()
        .sidebar(&sidebar_page)
        .content(&content_page)
        .min_sidebar_width(220.0)
        .max_sidebar_width(280.0)
        .show_content(true)
        .build();
    window.set_content(Some(&split));
    window.set_size_request(320, 420);
    let breakpoint = adw::Breakpoint::new(
        adw::BreakpointCondition::parse("max-width: 720sp").expect("valid breakpoint"),
    );
    breakpoint.add_setter(&split, "collapsed", Some(&true.to_value()));
    breakpoint.add_setter(&sidebar_header, "visible", Some(&true.to_value()));
    breakpoint.add_setter(
        &navigation,
        "mode",
        Some(&adw::SidebarMode::Page.to_value()),
    );
    window.add_breakpoint(breakpoint);
    register_toasts(&window, &toasts);
    let weak = Rc::downgrade(app);
    let layout = split.downgrade();
    let pages = stack.downgrade();
    navigation.connect_selected_notify(move |navigation| {
        if let (Some(app), Some(split), Some(stack), Some((id, _, _))) = (
            weak.upgrade(),
            layout.upgrade(),
            pages.upgrade(),
            crate::app::PAGES.get(navigation.selected() as usize),
        ) && !split.is_collapsed()
            && stack.visible_child_name().as_deref() != Some(*id)
        {
            app.open_page(id);
        }
    });
    let weak = Rc::downgrade(app);
    let entry = search.downgrade();
    navigation.connect_activated(move |_, position| {
        if let (Some(app), Some((id, _, _))) =
            (weak.upgrade(), crate::app::PAGES.get(position as usize))
        {
            if let Some(entry) = entry.upgrade() {
                entry.set_text("");
            }
            app.open_page(id);
        }
    });
    crate::search::install(app, &window, &split, &search, &results);
    stack_connect(app, &stack, &navigation, &root);
    let weak = Rc::downgrade(app);
    window.connect_close_request(move |_| {
        if let Some(app) = weak.upgrade() {
            app.close_full();
        }
        glib::Propagation::Proceed
    });
    Shell {
        window: window.upcast(),
        stack,
        banner,
    }
}

/// One empty page per entry in `App::PAGES`, shared by both backends.
#[cfg(not(uflinux_setup))]
fn page_stack() -> gtk::Stack {
    let stack = gtk::Stack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);
    stack.set_transition_type(gtk::StackTransitionType::None);
    for (id, name, _) in crate::app::PAGES {
        let placeholder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        stack.add_titled(&placeholder, Some(id), name);
        stack.page(&placeholder).set_visible(true);
    }
    stack
}

/// Pages are built on entry and kept for the last `PAGE_CACHE` of them, so that
/// leaving a page and coming back keeps the scroll position, the expanded row and
/// the selection; see `App::build_page`. The
/// sidebar selection and the header title follow the stack, so `--page`, a
/// search and a quick panel's "Settings…" button all land highlighted.
#[cfg(not(uflinux_setup))]
fn stack_connect(
    app: &Rc<App>,
    stack: &gtk::Stack,
    navigation: &adw::Sidebar,
    content_page: &adw::NavigationPage,
) {
    let sidebar = navigation.downgrade();
    let content_page = content_page.downgrade();
    stack.connect_visible_child_name_notify(move |stack| {
        let Some(name) = stack.visible_child_name() else {
            return;
        };
        let Some(index) = crate::app::PAGES.iter().position(|(id, _, _)| *id == name) else {
            return;
        };
        if let Some(list) = sidebar.upgrade() {
            list.set_selected(index as u32);
        }
        if let Some(page) = content_page.upgrade() {
            page.set_title(&tr(crate::app::PAGES[index].1));
        }
    });
    let weak = Rc::downgrade(app);
    stack.connect_visible_child_name_notify(move |stack| {
        if let Some(app) = weak.upgrade() {
            if let Some(page) = stack.visible_child_name() {
                app.build_page(&page);
            }
        }
    });
}

/// Reveal the selected page even when a deep link points to the current stack child.
#[cfg(not(uflinux_setup))]
pub fn show_full_page(window: &gtk::Window) {
    if let Some(split) = window
        .downcast_ref::<adw::ApplicationWindow>()
        .and_then(|window| window.content())
        .and_downcast::<adw::NavigationSplitView>()
    {
        if let Some(sidebar) = split.sidebar()
            && let Some(entry) = find_widget::<gtk::SearchEntry>(sidebar.upcast_ref())
        {
            entry.set_text("");
        }
        if let Some(content) = split.content()
            && let Some(history) = find_widget::<adw::NavigationView>(content.upcast_ref())
        {
            history.pop_to_tag("root");
        }
        split.set_show_content(true);
    }
}

pub fn page_icon(id: &str) -> &'static str {
    match id {
        "network" => "network-wired-symbolic",
        "bluetooth" => "bluetooth-active-symbolic",
        "displays" => "video-display-symbolic",
        "audio" => "audio-speakers-symbolic",
        "power" => "battery-full-symbolic",
        "performance" => "power-profile-performance-symbolic",
        "default-apps" => "application-x-executable-symbolic",
        "datetime" => "preferences-system-time-symbolic",
        "language" => "preferences-desktop-locale-symbolic",
        "users" => "system-users-symbolic",
        "appearance" => "preferences-desktop-wallpaper-symbolic",
        "desktop" => "video-display-symbolic",
        "tiling" => "view-grid-symbolic",
        "screen-capture" => "camera-photo-symbolic",
        "remote-desktop" => "preferences-desktop-remote-desktop-symbolic",
        "printing" => "printer-symbolic",
        "nvidia" => "applications-graphics-symbolic",
        "about" => "help-about-symbolic",
        _ => "preferences-system-symbolic",
    }
}

pub fn find_widget<T: IsA<gtk::Widget>>(root: &gtk::Widget) -> Option<T> {
    if let Ok(widget) = root.clone().downcast::<T>() {
        return Some(widget);
    }
    let mut child = root.first_child();
    while let Some(w) = child {
        if let Some(found) = find_widget(&w) {
            return Some(found);
        }
        child = w.next_sibling();
    }
    None
}

pub fn group(parent: &gtk::Box, name: &str) -> Group {
    let group = group_box(name);
    parent.append(&group);
    group
}

pub fn icon(name: &str, size: i32) -> gtk::Image {
    let image = gtk::Image::from_icon_name(name);
    image.set_pixel_size(size);
    image
}

pub fn info(name: &str, subtitle: &str, symbol: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(tr(name))
        .subtitle(tr(subtitle))
        .build();
    if !symbol.is_empty() {
        row.add_prefix(&device_icon(symbol, false));
    }
    row
}

pub fn actions() -> adw::WrapBox {
    adw::WrapBox::builder()
        .child_spacing(8)
        .line_spacing(8)
        .build()
}

pub fn primary(button: &gtk::Button) {
    button.add_css_class("suggested-action");
    button.set_halign(gtk::Align::End);
}

#[cfg(not(uflinux_setup))]
pub fn subpage(
    app: &Rc<App>,
    group: &Group,
    title: &'static str,
    detail: &'static str,
    symbol: &str,
    build: impl Fn(&Rc<App>, &gtk::Box) + 'static,
) -> adw::ActionRow {
    let row = info(title, detail, symbol);
    row.set_activatable(true);
    row.add_css_class("subpage");
    row.add_suffix(&icon("go-next-symbolic", 16));
    let weak = Rc::downgrade(app);
    row.connect_activated(move |row| {
        let Some(app) = weak.upgrade() else { return };
        let Some(nav) = row
            .ancestor(adw::NavigationView::static_type())
            .and_downcast::<adw::NavigationView>()
        else {
            return;
        };
        let (body, scroll) = page_body();
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(&scroll));
        let page = adw::NavigationPage::new(&view, &tr(title));
        app.bind_subpage(&page, || build(&app, &body));
        nav.push(&page);
    });
    group.add(&row);
    row
}

pub fn summary(
    app: &Rc<App>,
    parent: &gtk::Box,
    title: &str,
    symbol: &str,
    active: fn(&Snapshot) -> bool,
) -> (gtk::Box, gtk::Label) {
    let area = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    area.set_widget_name(title);
    let image = device_icon(symbol, false);
    image.set_pixel_size(22);
    let target = image.downgrade();
    app.bind_for(Surface::Full, &image, move |s| {
        if let Some(icon) = target.upgrade() {
            highlight_icon(&icon, active(s));
        }
    });
    area.append(&image);
    let labels = gtk::Box::new(gtk::Orientation::Vertical, 2);
    labels.set_hexpand(true);
    let heading = gtk::Label::builder()
        .label(tr(title))
        .css_classes(["summary-title"])
        .xalign(0.)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    labels.append(&heading);
    let text = description(NO_TEXT);
    labels.append(&text);
    area.append(&labels);
    parent.append(&area);
    (area, text)
}

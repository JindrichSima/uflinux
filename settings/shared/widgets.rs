//! The controls every Settings interface draws, in plain GTK4.
//!
//! This is the desktop shell's backend: the process that stays resident for a
//! whole session links no libadwaita, so it keeps these hand-built rows. The
//! Settings window compiles the same page sources against `app/src/widgets.rs`,
//! which answers the same calls with libadwaita rows. A page therefore never
//! names a widget class or calls a widget method it has not been given here:
//! `Field`, `Combo`, `Group` and `Row` are aliases, and the functions below are
//! the whole interface between the two backends.
// The contract below is shared with the libadwaita backend, and the pages each
// binary compiles differ: an item only the other side's pages call is still part
// of the contract.
#![allow(dead_code)]
#[path = "confirm.rs"]
mod confirm_sheet;
#[path = "icons.rs"]
mod icons;
use crate::app::{App, Surface};
pub use crate::append::Append;
pub use confirm_sheet::confirm;
use gtk::prelude::*;
pub use icons::{device_icon, highlight_icon};
use settings_core::*;
use std::{cell::Cell, rc::Rc, time::Duration};

/// A one-line text field.
pub type Field = gtk::Entry;
/// A text field that must not echo.
pub type Secret = gtk::Entry;
/// A pick-one list.
pub type Combo = gtk::DropDown;
/// A 0-100 value with a readout.
pub type Slider = gtk::Scale;
/// A titled box of rows.
pub type Group = gtk::Box;
/// One label and its control.
pub type Row = gtk::Box;

impl Append for gtk::Box {
    fn append_row(&self, row: &impl IsA<gtk::Widget>) {
        self.append(row);
    }
}

/// The full-window chrome: header, error strip and the page stack with one
/// empty page per entry in `App::PAGES`.
pub struct Shell {
    pub window: gtk::Window,
    pub stack: gtk::Stack,
    pub banner: Banner,
}

/// The strip that shows a service or action failure.
#[derive(Clone)]
pub struct Banner {
    label: glib::WeakRef<gtk::Label>,
    /// Bumped by every message shown, so a note's own hide timer cannot clear a
    /// message that replaced it.
    shown: Rc<std::cell::Cell<u64>>,
}

impl Banner {
    fn new(label: &gtk::Label) -> Self {
        Self {
            label: label.downgrade(),
            shown: Rc::new(std::cell::Cell::new(0)),
        }
    }
    pub fn set_message(&self, message: &str) {
        self.shown.set(self.shown.get() + 1);
        if let Some(label) = self.label.upgrade() {
            label.remove_css_class("notice");
            label.set_text(message);
            label.set_visible(!message.is_empty());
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
        if let Some(label) = self.label.upgrade() {
            label.add_css_class("notice");
        }
        let shown = self.shown.clone();
        let label = self.label.clone();
        let epoch = self.shown.get();
        glib::timeout_add_seconds_local(6, move || {
            // A newer message owns the strip now; hiding it would hide an error.
            if shown.get() != epoch {
                return glib::ControlFlow::Break;
            }
            if let Some(label) = label.upgrade() {
                label.set_visible(false);
            }
            glib::ControlFlow::Break
        });
    }
    pub fn is_alive(&self) -> bool {
        self.label.upgrade().is_some()
    }
}

pub fn column() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, 8)
}
pub fn tr(text: &str) -> glib::GString {
    if text.is_empty() {
        return glib::GString::default();
    }
    glib::dgettext(Some("uflinux-settings"), text)
}
/// A control with no text passes this instead of `""`. The extractor is told to read these
/// builders' text arguments as messages, and gettext reserves an empty msgid for the
/// catalogue's header and warns about one on every run; the builders already answer an empty
/// argument with an empty label, so an empty argument is not a message and a constant keeps it
/// out of the extraction.
pub const NO_TEXT: &str = "";
pub fn description(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(&tr(text)));
    label.set_wrap(true);
    label.set_xalign(0.);
    label.add_css_class("description");
    label
}
pub fn title(text: &str) -> gtk::Label {
    let label = description(text);
    label.remove_css_class("description");
    label.add_css_class("page-title");
    label
}
pub fn section<W: Append + ?Sized>(parent: &W, text: &str) {
    let label = description(text);
    label.add_css_class("section-title");
    parent.append_row(&label);
}
/// A label and the control that belongs to it.
pub fn row(text: &str, control: &impl IsA<gtk::Widget>) -> Row {
    // One catalogue lookup serves the accessible name and the drawn label, so the
    // two can never disagree and the string is looked up once per row.
    let label_text = tr(text);
    let label_text = label_text.as_str();
    control
        .as_ref()
        .update_property(&[gtk::accessible::Property::Label(label_text)]);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("settings-row");
    let label = gtk::Label::new(Some(label_text));
    label.set_xalign(0.);
    label.set_wrap(true);
    label.set_hexpand(true);
    row.append(&label);
    row.append(control);
    row
}
/// A titled box of rows, not yet placed. Pages fill one and append it where it
/// belongs, because several of them rebuild the rows before they know the order;
/// an empty name leaves the box without a heading. A page that rebuilds the rows
/// of a group keeps a plain box inside it and clears that, which is what both
/// interfaces can do to a box.
pub fn group_box(name: &str) -> Group {
    let group = column();
    group.add_css_class("settings-group");
    if !name.is_empty() {
        section(&group, name);
    }
    group
}
/// A titled box of rows, placed on the page. The name is its heading.
pub fn entry<W: Append + ?Sized>(parent: &W, name: &str, value: &str) -> Field {
    entry_row(parent, name, value).0
}
/// A field and the row that holds it, for a page that shows or hides the pair.
pub fn entry_row<W: Append + ?Sized>(parent: &W, name: &str, value: &str) -> (Field, Row) {
    let field = gtk::Entry::builder()
        .text(value)
        .hexpand(true)
        .width_chars(18)
        .build();
    let row = row(name, &field);
    parent.append_row(&row);
    (field, row)
}
pub fn secret<W: Append + ?Sized>(parent: &W, name: &str, value: &str) -> Secret {
    secret_row(parent, name, value).0
}
pub fn secret_row<W: Append + ?Sized>(parent: &W, name: &str, value: &str) -> (Secret, Row) {
    let pair = entry_row(parent, name, value);
    pair.0.set_visibility(false);
    pair.0.set_input_purpose(gtk::InputPurpose::Password);
    pair
}
pub fn field_text(field: &Field) -> String {
    field.text().into()
}
pub fn set_field_text(field: &Field, text: &str) {
    field.set_text(text);
}
pub fn on_field_changed(field: &Field, changed: impl Fn() + 'static) {
    field.connect_changed(move |_| changed());
}
pub fn set_placeholder(field: &Field, text: &str) {
    field.set_placeholder_text(Some(text));
}
pub fn focus(field: &Field) {
    field.grab_focus();
}
/// A field that holds a number rather than a word, and needs little width.
pub fn field_number(field: &Field, width: i32) {
    field.set_width_chars(width);
    field.set_input_purpose(gtk::InputPurpose::Digits);
}
/// A pick-one list with its own label row, for a page that offers a fixed set of
/// names. The list is the row's control.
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
    let combo = gtk::DropDown::from_strings(&strings);
    combo.set_selected(selected);
    parent.append_row(&row(name, &combo));
    combo
}
/// Search inside a long list, when there is one.
pub fn combo_enable_search(combo: &Combo, enabled: bool) {
    combo.set_enable_search(enabled);
}
/// A pick-one list whose contents change while the page stays open: the page
/// holds the model and splices it, and the row shows what is in it now.
pub fn combo_model<W: Append + ?Sized>(parent: &W, name: &str, model: &gtk::StringList) -> Combo {
    let combo = gtk::DropDown::new(Some(model.clone()), gtk::Expression::NONE);
    parent.append_row(&row(name, &combo));
    combo
}
/// A page or section with nothing in it yet: the one sentence that says so, on
/// its own rather than as another line of the list that is missing.
pub fn empty(text: &str) -> gtk::Widget {
    let label = description(text);
    label.set_halign(gtk::Align::Center);
    label.set_margin_top(18);
    label.set_margin_bottom(18);
    label.upcast()
}
/// Confirmation of a write. The plain GTK popups have nothing to say it with and
/// show the result by reflecting the service's own state instead, which every
/// surface does anyway; only the libadwaita window can add a toast. `false` is the
/// answer that tells the caller to confirm some other way.
pub fn show_full_page(_window: &gtk::Window) {}

pub fn toast(_window: Option<&gtk::Window>, _message: &str) -> bool {
    false
}
/// The resident desktop applies the scheme to its GTK display before updating
/// these shared popup widgets.
pub fn apply_color_scheme(scheme: &str) {
    let _ = scheme;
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
/// The libadwaita backend prefixes this row with an icon. A plain row is just a
/// label and a switch, so the icon name and the highlight flag are accepted and
/// left to the interface that can draw them.
pub fn toggle_with_icon<W: Append + ?Sized>(
    app: &Rc<App>,
    surface: Surface,
    parent: &W,
    name: &str,
    _symbol: &str,
    _highlight: bool,
    get: impl Fn(&Snapshot) -> bool + 'static,
    action: impl Fn(bool) -> Action + 'static,
) {
    let switch = gtk::Switch::new();
    switch.set_valign(gtk::Align::Center);
    let guard = Rc::new(Cell::new(false));
    let weak = Rc::downgrade(app);
    let flag = guard.clone();
    switch.connect_state_set(move |_, value| {
        if !flag.get() {
            if let Some(app) = weak.upgrade() {
                app.execute(action(value), None);
            }
        }
        glib::Propagation::Proceed
    });
    let target = switch.downgrade();
    app.bind_for(surface, &switch, move |s| {
        if let Some(widget) = target.upgrade() {
            guard.set(true);
            widget.set_active(get(s));
            guard.set(false);
        }
    });
    parent.append_row(&row(name, &switch));
}
pub fn slider<W: Append + ?Sized>(
    app: &Rc<App>,
    surface: Surface,
    parent: &W,
    name: &str,
    _symbol: &str,
    get: impl Fn(&Snapshot) -> f64 + 'static,
    action: impl Fn(f64) -> Action + 'static,
) {
    parent.append_row(&row(name, &slider_control(app, surface, name, get, action)));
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
    // The option labels are catalogue ids like any other text on the page: the
    // libadwaita backend translates them, so this one has to as well.
    let model = choice_model(values);
    // No expression: a `GtkStringList` item shows its own `string`, which is what
    // `from_strings` would have arranged.
    let drop = gtk::DropDown::builder().model(&model).build();
    drop.set_selected(
        values
            .iter()
            .position(|(id, _)| *id == selected)
            .unwrap_or(0) as u32,
    );
    parent.append_row(&row(label, &drop));
    drop
}
pub fn clear(parent: &gtk::Box) {
    while let Some(child) = parent.first_child() {
        parent.remove(&child);
    }
}
/// A sheet that asks for something before the page continues. In this interface
/// it is a second window; the Settings window covers the same job with an
/// `AdwDialog` inside itself.
#[derive(Clone)]
pub struct Dialog(gtk::ApplicationWindow);

/// A dialog that may already be gone. Cloneable, because a confirmation hands
/// one to its button and may be asked again after an answer that did nothing.
#[derive(Clone)]
pub struct WeakDialog(glib::WeakRef<gtk::ApplicationWindow>);

impl WeakDialog {
    pub fn upgrade(&self) -> Option<Dialog> {
        self.0.upgrade().map(Dialog)
    }
}

impl Dialog {
    pub fn present(&self) {
        self.0.present();
    }
    pub fn close(&self) {
        self.0.close();
    }
    /// Take the sheet away, whether or not the user was answering it.
    pub fn destroy(&self) {
        self.0.close();
    }
    pub fn downgrade(&self) -> WeakDialog {
        WeakDialog(self.0.downgrade())
    }
    pub fn set_height(&self, height: i32) {
        self.0.set_default_height(height);
    }
    /// The control Enter answers through. A sheet whose entire job is one
    /// decision has to have one, or the fastest answer to it is missing.
    pub fn set_default(&self, widget: &impl IsA<gtk::Widget>) {
        self.0.set_default_widget(Some(widget));
    }
    /// The sheet went away, however the user dismissed it.
    pub fn on_close(&self, closed: impl Fn() + 'static) {
        self.0.connect_close_request(move |_| {
            closed();
            glib::Propagation::Proceed
        });
    }
}

/// A titled sheet and the box its contents go in.
pub fn dialog(app: &Rc<App>, name: &str) -> (Dialog, gtk::Box) {
    let window = gtk::ApplicationWindow::builder()
        .application(&app.application)
        .title(name)
        .default_width(560)
        .default_height(460)
        .modal(true)
        .build();
    window.add_css_class("uflinux-settings");
    if let Some(parent) = app.parent() {
        window.set_transient_for(Some(&parent));
    }
    let content = column();
    content.set_margin_start(20);
    content.set_margin_end(20);
    content.set_margin_top(20);
    content.set_margin_bottom(20);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&content)
        .build();
    window.set_child(Some(&scroller));
    (Dialog(window), content)
}

/// A sheet that asks one question: narrower than `dialog`, and as tall as its
/// own text needs, because a sentence that has to fit four languages cannot be
/// given a height chosen for English. The body of `confirm` goes in here.
pub fn sheet(app: &Rc<App>, name: &str) -> (Dialog, gtk::Box) {
    let window = gtk::ApplicationWindow::builder()
        .application(&app.application)
        .title(name)
        .default_width(440)
        .modal(true)
        .build();
    window.add_css_class("uflinux-settings");
    if let Some(parent) = app.parent() {
        window.set_transient_for(Some(&parent));
    }
    let content = column();
    content.set_margin_start(20);
    content.set_margin_end(20);
    content.set_margin_top(20);
    content.set_margin_bottom(20);
    window.set_child(Some(&content));
    (Dialog(window), content)
}

/// The error strip and the widget that carries it: each surface appends the
/// widget where it wants the strip to sit.
pub fn error_banner() -> (Banner, gtk::Widget) {
    let label = description(NO_TEXT);
    label.add_css_class("error");
    label.set_visible(false);
    (Banner::new(&label), label.upcast())
}

/// The scrollable column a page is built in: the box the page appends to, and
/// the widget the stack page holds.
pub fn page_body() -> (gtk::Box, gtk::Widget) {
    let content = column();
    content.set_margin_start(crate::metrics::PAGE_MARGIN_HORIZONTAL);
    content.set_margin_end(crate::metrics::PAGE_MARGIN_HORIZONTAL);
    content.set_margin_top(crate::metrics::PAGE_MARGIN_TOP);
    content.set_margin_bottom(crate::metrics::PAGE_MARGIN_BOTTOM);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .hexpand(true)
        .child(&content)
        .build();
    (content, scroller.upcast())
}

/// The in-flight indicator both backends pack at the top of the window: shown while the
/// shell waits for the daemon to answer a write, so that a control the shell has marked
/// insensitive and Busy says the same thing to a person looking at it as to an AT.
/// Hidden until then, and never measured, so it does not move the page under it.
pub fn busy_indicator(app: &Rc<App>) -> gtk::Spinner {
    let spinner = gtk::Spinner::new();
    spinner.set_halign(gtk::Align::End);
    spinner.set_valign(gtk::Align::Center);
    let waiting = tr("Applying…");
    spinner.set_tooltip_text(Some(&waiting));
    spinner.update_property(&[gtk::accessible::Property::Label(&waiting)]);
    app.add_busy_indicator(&spinner);
    spinner
}

/// The window frame, the error strip and the page stack. Every page starts empty
/// and is filled by `App::build_page` when it becomes visible; a page the user
/// leaves stays built until the cache of `PAGE_CACHE` of them fills up, so that
/// coming back keeps the scroll position and the selected row.
pub fn full_window(app: &Rc<App>) -> Shell {
    let window = gtk::ApplicationWindow::builder()
        .application(&app.application)
        .title(crate::widgets::tr("Settings"))
        .default_width(880)
        .default_height(640)
        .icon_name("preferences-system")
        .build();
    window.add_css_class("uflinux-settings");
    let root = column();
    root.set_spacing(0);
    let header = gtk::HeaderBar::new();
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some(&crate::widgets::tr("Search settings")));
    search.set_width_chars(18);
    search.set_hexpand(true);
    search.update_property(&[gtk::accessible::Property::Label(&crate::widgets::tr(
        "Search settings",
    ))]);
    header.pack_start(&search);
    header.pack_end(&busy_indicator(app));
    // The navigation sidebar is permanent, so the header's start slot holds the
    // search field. Pin the whole control set here instead of trusting the
    // environment: a theme or window manager with a "menu:close" default would
    // otherwise drop minimize and maximize.
    header.set_show_title_buttons(true);
    header.set_decoration_layout(Some(":minimize,maximize,close"));
    window.set_titlebar(Some(&header));
    let (banner, strip) = error_banner();
    root.append(&strip);
    let body = gtk::Paned::new(gtk::Orientation::Horizontal);
    body.set_vexpand(true);
    body.set_resize_start_child(false);
    body.set_shrink_start_child(false);
    let sidebar = column();
    sidebar.set_width_request(180);
    sidebar.add_css_class("sidebar");
    let stack = page_stack();
    let navigation = gtk::StackSidebar::new();
    navigation.set_stack(&stack);
    navigation.set_vexpand(true);
    sidebar.append(&navigation);
    body.set_start_child(Some(&sidebar));
    body.set_end_child(Some(&stack));
    body.set_position(200);
    root.append(&body);
    window.set_child(Some(&root));
    let weak = Rc::downgrade(app);
    stack.connect_visible_child_name_notify(move |stack| {
        if let Some(app) = weak.upgrade() {
            if let Some(page) = stack.visible_child_name() {
                app.build_page(&page);
            }
        }
    });
    let weak = Rc::downgrade(app);
    search.connect_search_changed(move |search| {
        if let Some(app) = weak.upgrade() {
            app.search_match(&search.text().to_lowercase());
        }
    });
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
fn page_stack() -> gtk::Stack {
    let stack = gtk::Stack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);
    stack.set_transition_type(gtk::StackTransitionType::None);
    for (id, name, _) in crate::app::PAGES {
        let placeholder = column();
        placeholder.set_visible(true);
        stack.add_titled(&placeholder, Some(id), name);
        stack.page(&placeholder).set_visible(true);
    }
    stack
}

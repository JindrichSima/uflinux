//! Native controls shared by Quick Settings, full Settings and setup.
use super::{Append, device_icon, highlight_icon};
use crate::app::{App, Surface};
use adw::prelude::*;
use gtk::glib;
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

/// Append a row to a native group or expander just as pages append to a box.
pub trait AppendRows {
    fn append(&self, row: &impl IsA<gtk::Widget>);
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
    // Give the control its own accessible name.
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
) -> adw::SwitchRow {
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
    switch
}
pub fn slider<W: Append + ?Sized>(
    app: &Rc<App>,
    surface: Surface,
    parent: &W,
    name: &str,
    symbol: &str,
    get: impl Fn(&Snapshot) -> f64 + 'static,
    action: impl Fn(f64) -> Action + 'static,
) -> adw::ActionRow {
    let scale = slider_control(app, surface, name, get, action);
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(tr(name))
        .build();
    row.add_prefix(&device_icon(symbol, false));
    row.add_suffix(&scale);
    parent.append_row(&row);
    row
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
    if matches!(surface, Surface::Full) {
        scale.add_css_class("settings-slider");
    }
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

/// The error strip and the widget that carries it. `AdwBanner` belongs in a
/// window's top bars, so the caller places it.
pub fn error_banner() -> (Banner, gtk::Widget) {
    let banner = adw::Banner::builder().build();
    (Banner::new(&banner), banner.upcast())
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

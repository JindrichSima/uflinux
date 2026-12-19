use gtk::prelude::*;

pub fn tr(text: &str) -> glib::GString {
    if text.is_empty() {
        return glib::GString::default();
    }
    glib::dgettext(Some("uflinux-settings"), text)
}
pub fn column() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, 8)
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
    label.set_xalign(0.0);
    label.add_css_class("description");
    label
}

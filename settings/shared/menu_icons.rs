//! Symbolic action rows shared by Settings and the desktop.
use gtk::prelude::*;

pub(super) fn content(name: &str, symbol: &str) -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let image = gtk::Image::from_icon_name(symbol);
    image.set_pixel_size(16);
    image.set_accessible_role(gtk::AccessibleRole::Presentation);
    line.append(&image);
    let label = gtk::Label::new(Some(name));
    label.set_xalign(0.);
    label.set_hexpand(true);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_max_width_chars(36);
    line.append(&label);
    line
}

pub fn button(name: &str, symbol: &str) -> gtk::Button {
    let button = gtk::Button::new();
    button.set_child(Some(&content(name, symbol)));
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    button.add_css_class("flat");
    button
}

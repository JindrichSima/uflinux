//! Device and status symbols shared by the GTK shell and libadwaita window.
use gtk::prelude::*;
use gtk::gio;

pub fn device_icon(symbol: &str, active: bool) -> gtk::Image {
    let image = gtk::Image::builder()
        .pixel_size(20)
        .valign(gtk::Align::Center)
        .css_classes(["device-icon"])
        .build();
    if !symbol.is_empty() {
        let fallback = match symbol {
            "scanner-symbolic" | "printer-network-symbolic" => "printer-symbolic",
            "applications-graphics-symbolic" => "video-display-symbolic",
            "preferences-desktop-remote-desktop-symbolic" => "computer-symbolic",
            _ => "dialog-information-symbolic",
        };
        image.set_from_gicon(&gio::ThemedIcon::from_names(&[symbol, fallback]));
    }
    highlight_icon(&image, active);
    image
}

/// The class can live on a symbol or its owning action row.
pub fn highlight_icon(widget: &impl IsA<gtk::Widget>, active: bool) {
    if active {
        widget.add_css_class("icon-active");
    } else {
        widget.remove_css_class("icon-active");
    }
}

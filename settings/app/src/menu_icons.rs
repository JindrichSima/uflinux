#[path = "../../shared/menu_icons.rs"]
mod common;
pub use common::button;
use gtk::prelude::*;
use settings_core::graphics::{Gpu, Kind, Preference, resolve};

pub const GPU: &str = "uflinux-menu-gpu-symbolic";

pub fn hardware(kind: Kind) -> &'static str {
    match kind {
        Kind::Integrated => "uflinux-menu-cpu-symbolic",
        Kind::Discrete | Kind::Unknown => GPU,
    }
}

pub fn choice(cards: &[Gpu], pref: &Preference) -> &'static str {
    match pref {
        Preference::Automatic => "uflinux-menu-system-run-symbolic",
        Preference::PowerSaving => "uflinux-power-saver-symbolic",
        Preference::HighPerformance => "uflinux-performance-symbolic",
        Preference::Device { .. } => resolve(cards, pref).map_or(GPU, |gpu| hardware(gpu.kind)),
    }
}

pub fn set_menu(button: &gtk::MenuButton, name: &str, symbol: &str) {
    button.set_child(Some(&common::content(name, symbol)));
    button.update_property(&[gtk::accessible::Property::Label(name)]);
}

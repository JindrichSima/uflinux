//! Transfer the live wizard’s regional choices to the desktop.
use super::*;
use settings_core::files;

pub fn save_preferences(w: &Wizard) -> Result<(), String> {
    let p = w.preferences();
    if !p.validate() {
        return Err(mark("Choose a valid region and keyboard layout").into());
    }
    files::save_json(&files::config_dir().join("localization.json"), &p, 0o600)
}

pub fn desktop_preferences(w: &mut Wizard) {
    let p: Preferences = files::read_json(&files::config_dir().join("localization.json"));
    if p.validate() {
        apply(w, &p);
    }
}

fn apply(w: &mut Wizard, p: &Preferences) {
    if !p.locale.is_empty() {
        w.select(Kind::Display, &p.locale);
    }
    if !p.region.is_empty() {
        w.select(Kind::Region, &p.region);
    }
    if !p.keyboard.is_empty() {
        w.select(Kind::Keyboard, &p.keyboard_id());
    }
}

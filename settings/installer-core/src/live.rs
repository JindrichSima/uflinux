//! The Cage launcher and the GTK installer share a private, per-login directory.
//! Only a keyboard change resumes a draft. A desktop launch starts a fresh wizard.
use super::*;
use settings_core::files;
use std::path::Path;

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

// Explicit allowlist. Do not serialize Wizard, Account, network authentication,
// the disk-change acknowledgement or the reached-step validation state.
#[derive(Serialize, Deserialize)]
struct Draft {
    preferences: Preferences,
    keyboard_chosen: bool,
    region_page: bool,
    timezone: String,
    disk: Option<(String, String)>,
    prepared: bool,
    filesystem: Filesystem,
    root: String,
    boot: String,
    name: String,
    user: String,
    hostname: String,
    suites: BTreeSet<String>,
}

pub fn checkpoint(w: &Wizard, dir: &Path) -> Result<(), String> {
    let draft = Draft {
        preferences: w.preferences(),
        keyboard_chosen: w.keyboard_chosen,
        region_page: w.step == 1,
        timezone: w.timezone.clone(),
        disk: w.disk.clone(),
        prepared: w.prepared,
        filesystem: w.filesystem,
        root: w.root.clone(),
        boot: w.boot.clone(),
        name: w.account.name.clone(),
        user: w.account.user.clone(),
        hostname: w.account.hostname.clone(),
        suites: w.suites.clone(),
    };
    files::save_json(&dir.join("resume"), &draft, 0o600)
}

pub fn resume(w: &mut Wizard, dir: &Path) {
    let path = dir.join("resume");
    let Ok(data) = std::fs::read(&path) else {
        return;
    };
    let _ = std::fs::remove_file(path);
    let Ok(d) = serde_json::from_slice::<Draft>(&data) else {
        return;
    };
    if !d.preferences.validate() {
        return;
    }
    apply(w, &d.preferences);
    w.keyboard_chosen = d.keyboard_chosen;
    w.step = usize::from(d.region_page);
    w.reached = w.step;
    w.timezone = d.timezone;
    w.disk = d.disk;
    w.prepared = d.prepared;
    w.filesystem = d.filesystem;
    w.root = d.root;
    w.boot = d.boot;
    w.account.name = d.name;
    w.account.user = d.user;
    w.account.hostname = d.hostname;
    w.suites = d.suites;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layout_resume_is_single_use_and_requires_fresh_confirmation() {
        let temp = tempfile::tempdir().unwrap();
        let mut w = Wizard::default();
        w.select(Kind::Display, "cs_CZ.UTF-8");
        w.select(Kind::Keyboard, "us:intl");
        w.account.user = "amy".into();
        w.account.password = "never-persist".into();
        w.repeat = w.account.password.clone();
        w.step = 1;
        w.acknowledgement = true;
        w.suites.insert("office".into());
        checkpoint(&w, temp.path()).unwrap();
        let path = temp.path().join("resume");
        assert!(
            !std::fs::read_to_string(&path)
                .unwrap()
                .contains("never-persist")
        );
        let mut fresh = Wizard::default();
        resume(&mut fresh, temp.path());
        assert_eq!(fresh.preferences(), w.preferences());
        assert_eq!(fresh.account.user, "amy");
        assert_eq!(fresh.suites, w.suites);
        assert!(fresh.account.password.is_empty() && fresh.repeat.is_empty());
        assert!(!fresh.acknowledgement && !path.exists());
        assert_eq!((fresh.step, fresh.reached), (1, 1));
    }
}

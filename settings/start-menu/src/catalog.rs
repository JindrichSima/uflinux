//! GIO owns desktop-entry parsing/visibility/Exec expansion. Workers return only
//! owned metadata, never GTK widgets or thread-bound GObjects.
use gio::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub path: Option<std::path::PathBuf>,
    pub name: String,
    pub icon: String,
    pub startup_wm_class: Option<String>,
    pub description: String,
    pub new_window: bool,
}
#[derive(Default)]
pub struct Catalog {
    pub entries: Vec<Entry>,
    pub favorites: Vec<Entry>,
}
fn entry(info: &gio::AppInfo) -> Option<Entry> {
    if !info.should_show() {
        return None;
    }
    let id = info.id()?.to_string();
    let name = info.display_name().to_string();
    let description = info.description().unwrap_or_default().to_string();
    Some(Entry {
        id,
        path: info
            .downcast_ref::<gio_unix::DesktopAppInfo>()
            .and_then(|app| app.filename()),
        new_window: info
            .downcast_ref::<gio_unix::DesktopAppInfo>()
            .is_some_and(|app| app.list_actions().iter().any(|a| a == "new-window")),
        name,
        description,
        icon: info
            .icon()
            .and_then(|i| i.to_string())
            .unwrap_or_else(|| "application-x-executable".into())
            .to_string(),
        startup_wm_class: info
            .downcast_ref::<gio_unix::DesktopAppInfo>()
            .and_then(|desktop| desktop.startup_wm_class())
            .map(|value| value.to_string()),
    })
}
pub const TERMINAL: &str = "org.gnome.Ptyxis.desktop";
pub fn load() -> Catalog {
    let mut entries = gio::AppInfo::all()
        .iter()
        .filter_map(entry)
        .collect::<Vec<_>>();
    entries.sort_by(|a, b| {
        glib::GString::from(&a.name)
            .as_gstr()
            .collate(&b.name)
            .then_with(|| a.id.cmp(&b.id))
    });
    entries.dedup_by(|a, b| a.id == b.id);
    let mut favorites = Vec::new();
    let files = gio::AppInfo::default_for_type("inode/directory", false)
        .or_else(|| gio_unix::DesktopAppInfo::new("org.uflinux.Files.desktop").map(|a| a.upcast()));
    let terminal = gio_unix::DesktopAppInfo::new(TERMINAL).map(|a| a.upcast());
    let settings =
        gio_unix::DesktopAppInfo::new("org.uflinux.Settings.desktop").map(|a| a.upcast());
    let browser = gio::AppInfo::default_for_type("x-scheme-handler/http", false);
    for info in [files, terminal, settings, browser].into_iter().flatten() {
        if let Some(item) = entry(&info) {
            if favorites.iter().any(|a: &Entry| a.id == item.id) {
                continue;
            }
            favorites.push(item);
        }
    }
    Catalog { entries, favorites }
}

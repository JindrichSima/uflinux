//! GIO owns desktop-entry parsing/visibility/Exec expansion. Workers return only
//! owned metadata, never GTK widgets or thread-bound GObjects.
use gio::prelude::*;
#[path = "metadata.rs"]
mod metadata;

use std::{path::Path, sync::Arc};
pub use uflinux_desktop::taskbar::Application as Entry;
#[derive(Default)]
pub struct Catalog {
    pub entries: Vec<Arc<Entry>>,
    pub favorites: Vec<Arc<Entry>>,
    by_path: Vec<usize>,
}

impl Catalog {
    fn new(entries: Vec<Arc<Entry>>, favorites: Vec<Arc<Entry>>) -> Self {
        // Build on the catalog worker. Keep one index per entry, without
        // duplicating paths or changing the display order of applications.
        let mut by_path: Vec<_> = (0..entries.len()).collect();
        by_path.sort_unstable_by_key(|&i| (&entries[i].path, i));
        Self {
            entries,
            favorites,
            by_path,
        }
    }

    pub fn find_path(&self, path: &Path) -> Option<&Arc<Entry>> {
        let first = self
            .by_path
            .partition_point(|&i| self.entries[i].path.as_deref() < Some(path));
        let entry = &self.entries[*self.by_path.get(first)?];
        (entry.path.as_deref() == Some(path)).then_some(entry)
    }
}
fn entry(info: &gio::AppInfo) -> Option<Entry> {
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
    let apps = gio::AppInfo::all()
        .into_iter()
        .filter(|app| app.should_show())
        .collect::<Vec<_>>();
    let snapshot = metadata::Snapshot::current(&apps);
    let entries = snapshot
        .as_ref()
        .and_then(metadata::Snapshot::load)
        .unwrap_or_else(|| {
            let mut entries = apps
                .iter()
                .filter_map(entry)
                .map(Arc::new)
                .collect::<Vec<_>>();
            entries.sort_by(|a, b| {
                glib::GString::from(&a.name)
                    .as_gstr()
                    .collate(&b.name)
                    .then_with(|| a.id.cmp(&b.id))
            });
            entries.dedup_by(|a, b| a.id == b.id);
            if let Some(snapshot) = snapshot {
                snapshot.save(&entries);
            }
            entries
        });
    let mut favorites = Vec::new();
    let files = gio::AppInfo::default_for_type("inode/directory", false)
        .or_else(|| gio_unix::DesktopAppInfo::new("org.uflinux.Files.desktop").map(|a| a.upcast()));
    let terminal = gio_unix::DesktopAppInfo::new(TERMINAL).map(|a| a.upcast());
    let settings =
        gio_unix::DesktopAppInfo::new("org.uflinux.Settings.desktop").map(|a| a.upcast());
    let browser = gio::AppInfo::default_for_type("x-scheme-handler/http", false);
    for info in [files, terminal, settings, browser].into_iter().flatten() {
        if info.should_show()
            && let Some(item) = entry(&info)
        {
            if favorites.iter().any(|a: &Arc<Entry>| a.id == item.id) {
                continue;
            }
            favorites.push(
                entries
                    .iter()
                    .find(|e| e.id == item.id)
                    .cloned()
                    .unwrap_or_else(|| Arc::new(item)),
            );
        }
    }
    Catalog::new(entries, favorites)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_lookup_preserves_display_order_and_first_match() {
        let entries = [Some("/z"), None, Some("/a"), Some("/z")]
            .into_iter()
            .map(|path| {
                Arc::new(Entry {
                    path: path.map(Into::into),
                    ..Entry::default()
                })
            })
            .collect();
        let catalog = Catalog::new(entries, Vec::new());
        for (path, i) in [("/z", 0), ("/a", 2)] {
            assert!(Arc::ptr_eq(
                catalog.find_path(Path::new(path)).unwrap(),
                &catalog.entries[i]
            ));
        }
        assert!(catalog.find_path(Path::new("/b")).is_none());
        assert!(catalog.find_path(Path::new("/zz")).is_none());
    }
}

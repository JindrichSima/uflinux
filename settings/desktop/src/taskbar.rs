//! Window grouping and taskbar activation without GUI or compositor ownership.
use std::{collections::HashMap, sync::Arc};

pub type WindowId = u64;

#[derive(Default, Clone, serde::Serialize, serde::Deserialize, Debug, PartialEq, Eq)]
pub struct Application {
    pub id: String,
    pub path: Option<std::path::PathBuf>,
    pub name: String,
    pub icon: String,
    pub startup_wm_class: Option<String>,
    pub description: String,
    pub new_window: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    pub identifier: Option<String>,
    pub current: bool,
    pub id: WindowId,
    pub app_id: String,
    pub title: String,
    pub focused: bool,
    pub minimized: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// Canonical desktop ID when known, otherwise the compositor's app ID.
    pub id: String,
    pub name: String,
    pub icon: String,
    pub pinned: bool,
    pub windows: Vec<Window>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Activation {
    Launch(String),
    Activate(WindowId),
    Minimize(WindowId),
}

/// An ordered list of favorites and first-seen running applications.
#[derive(Default)]
pub struct Taskbar {
    apps: Vec<Arc<Application>>,
    by_name: HashMap<String, usize>,
    pinned: Vec<String>,
    windows: HashMap<WindowId, Window>,
    order: Vec<WindowId>,
}

fn key(value: &str) -> String {
    value.trim().trim_end_matches(".desktop").to_lowercase()
}

impl Taskbar {
    pub fn new(pinned: Vec<String>) -> Self {
        let mut result = Self::default();
        result.set_pinned(pinned);
        result
    }

    /// Replace the favorites, keeping the given order and dropping duplicates.
    pub fn set_pinned(&mut self, pinned: Vec<String>) {
        self.pinned.clear();
        for id in pinned {
            self.pin(&id);
        }
    }

    pub fn pinned(&self) -> &[String] {
        &self.pinned
    }

    pub fn is_pinned(&self, id: &str) -> bool {
        let wanted = key(id);
        self.pinned.iter().any(|item| key(item) == wanted)
    }

    /// Position of a favorite in the pinned region, used to place a drop.
    pub fn pinned_index(&self, id: &str) -> Option<usize> {
        let wanted = key(id);
        self.pinned.iter().position(|item| key(item) == wanted)
    }

    pub fn pin(&mut self, id: &str) {
        if !self.is_pinned(id) {
            self.pinned.push(id.to_owned());
        }
    }

    pub fn unpin(&mut self, id: &str) {
        let wanted = key(id);
        self.pinned.retain(|item| key(item) != wanted);
    }

    /// Move a favorite so it lands at `target` within the pinned region.
    pub fn move_pinned(&mut self, id: &str, target: usize) {
        let Some(from) = self.pinned_index(id) else {
            return;
        };
        let item = self.pinned.remove(from);
        let to = target.min(self.pinned.len());
        self.pinned.insert(to, item);
    }

    /// Insert before a gap measured in the original button order.
    pub fn insert_pin(&mut self, id: &str, gap: usize) {
        let removing_before = self.pinned_index(id).is_some_and(|from| from < gap);
        self.pin(id);
        self.move_pinned(id, gap - usize::from(removing_before));
    }

    /// Replace the catalog after a desktop-file change, regrouping existing windows.
    pub fn set_applications(&mut self, apps: Vec<Arc<Application>>) {
        // Resolve desktop IDs before aliases, retaining catalog order on ties.
        self.by_name.clear();
        for (index, app) in apps.iter().enumerate() {
            self.by_name.entry(key(&app.id)).or_insert(index);
        }
        for (index, app) in apps.iter().enumerate() {
            if let Some(class) = &app.startup_wm_class {
                self.by_name.entry(key(class)).or_insert(index);
            }
        }
        self.apps = apps;
    }

    /// Insert or update one compositor window; its original ordering is retained.
    pub fn upsert_window(&mut self, window: Window) {
        if !self.windows.contains_key(&window.id) {
            self.order.push(window.id);
        }
        self.windows.insert(window.id, window);
    }

    pub fn remove_window(&mut self, id: WindowId) {
        if self.windows.remove(&id).is_some() {
            self.order.retain(|window| *window != id);
        }
    }

    fn app_for(&self, app_id: &str) -> Option<&Application> {
        let wanted = key(app_id);
        if wanted.is_empty() {
            return None;
        }
        self.by_name
            .get(&wanted)
            .map(|&index| self.apps[index].as_ref())
    }

    /// The tracker uses stable unique IDs. Notification bursts can yield
    /// the same snapshot twice before GTK has processed the second wake.
    pub fn matches_windows(&self, windows: &[Window]) -> bool {
        windows.len() == self.windows.len()
            && windows.iter().all(|w| self.windows.get(&w.id) == Some(w))
    }

    fn group(&self, app_id: &str, pinned: bool) -> Group {
        let app = self.app_for(app_id);
        let id = app
            .map(|item| item.id.clone())
            .unwrap_or_else(|| app_id.to_owned());
        Group {
            name: app
                .map(|item| item.name.clone())
                .unwrap_or_else(|| app_id.to_owned()),
            icon: app
                .map(|item| item.icon.clone())
                .filter(|icon| !icon.is_empty())
                .unwrap_or_else(|| "application-x-executable".into()),
            id,
            pinned,
            windows: Vec::new(),
        }
    }

    pub fn groups(&self) -> Vec<Group> {
        let mut groups: Vec<Group> = self.pinned.iter().map(|id| self.group(id, true)).collect();
        for id in &self.order {
            let Some(window) = self.windows.get(id) else {
                continue;
            };
            // An empty app ID is not a shared application: keep these windows separate.
            if window.app_id.trim().is_empty() {
                let mut group = self.group(&format!("window-{}", window.id), false);
                group.name = if window.title.is_empty() {
                    "Application".into()
                } else {
                    window.title.clone()
                };
                group.windows.push(window.clone());
                groups.push(group);
                continue;
            }
            let candidate = self.group(&window.app_id, false);
            if let Some(group) = groups
                .iter_mut()
                .find(|group| key(&group.id) == key(&candidate.id))
            {
                group.windows.push(window.clone());
            } else {
                let mut group = candidate;
                group.windows.push(window.clone());
                groups.push(group);
            }
        }
        groups
    }
}

impl Group {
    /// Match Ironbar's default: focus a non-focused window first, otherwise
    /// minimize the focused window; a closed favorite launches its desktop file.
    pub fn activate(&self) -> Option<Activation> {
        if let Some(window) = self.windows.iter().find(|window| !window.focused) {
            Some(Activation::Activate(window.id))
        } else if let Some(window) = self.windows.first() {
            Some(Activation::Minimize(window.id))
        } else if self.pinned {
            Some(Activation::Launch(self.id.clone()))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: WindowId, app_id: &str, focused: bool) -> Window {
        Window {
            identifier: None,
            current: true,
            id,
            app_id: app_id.into(),
            title: format!("Window {id}"),
            focused,
            minimized: false,
        }
    }
    fn apps() -> Vec<Arc<Application>> {
        vec![Arc::new(Application {
            id: "nemo.desktop".into(),
            name: "Files".into(),
            icon: "folder".into(),
            startup_wm_class: Some("NemoWindow".into()),
            ..Default::default()
        })]
    }

    #[test]
    fn catalog_refresh_and_snapshot_changes() {
        let mut model = Taskbar::default();
        let mut catalog = apps();
        let mut exact = catalog[0].clone();
        Arc::make_mut(&mut exact).id = "nemowindow.desktop".into();
        catalog.push(exact);
        model.set_applications(catalog);
        model.upsert_window(window(1, "NemoWindow", true));
        assert_eq!(model.groups()[0].id, "nemowindow.desktop");
        model.set_applications(apps());
        assert_eq!(model.groups()[0].id, "nemo.desktop");
        assert!(model.matches_windows(&[window(1, "NemoWindow", true)]));
        assert!(!model.matches_windows(&[window(1, "NemoWindow", false)]));
        assert!(!model.matches_windows(&[]));
    }

    #[test]
    fn pinned_windows_match_startup_class_and_keep_favorite_when_closed() {
        let mut taskbar = Taskbar::new(vec!["nemo".into(), "foot".into()]);
        taskbar.set_applications(apps());
        taskbar.upsert_window(window(1, "NemoWindow", true));
        let groups = taskbar.groups();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].id, "nemo.desktop");
        assert_eq!(groups[0].activate(), Some(Activation::Minimize(1)));
        taskbar.remove_window(1);
        assert_eq!(
            taskbar.groups()[0].activate(),
            Some(Activation::Launch("nemo.desktop".into()))
        );
    }

    #[test]
    fn groups_multiple_windows_and_focuses_an_unfocused_one() {
        let mut taskbar = Taskbar::new(vec![]);
        taskbar.set_applications(apps());
        taskbar.upsert_window(window(3, "nemo", true));
        taskbar.upsert_window(window(4, "NemoWindow", false));
        assert_eq!(taskbar.groups().len(), 1);
        assert_eq!(
            taskbar.groups()[0].activate(),
            Some(Activation::Activate(4))
        );
        taskbar.upsert_window(window(3, "other", false));
        assert_eq!(taskbar.groups().len(), 2);
        taskbar.remove_window(4);
        assert_eq!(taskbar.groups().len(), 1);
    }

    #[test]
    fn inserting_pins_adjusts_for_the_dragged_button() {
        let mut bar = Taskbar::default();
        for id in ["a", "b", "c"] {
            bar.insert_pin(id, 99);
        }
        bar.insert_pin("a", 2);
        assert_eq!(bar.pinned(), ["b", "a", "c"]);
        bar.insert_pin("C.desktop", 0);
        assert_eq!(bar.pinned(), ["c", "b", "a"]);
        bar.insert_pin("x", 1);
        assert_eq!(bar.pinned(), ["c", "x", "b", "a"]);
    }
    #[test]
    fn favorites_can_be_pinned_unpinned_and_reordered() {
        let mut taskbar = Taskbar::new(vec!["foot.desktop".into(), "nemo".into()]);
        assert_eq!(taskbar.pinned().join(","), "foot.desktop,nemo");
        taskbar.pin("foot");
        assert_eq!(taskbar.pinned().join(","), "foot.desktop,nemo");
        assert!(taskbar.is_pinned("Nemo.desktop"));
        taskbar.move_pinned("nemo.desktop", 0);
        assert_eq!(taskbar.pinned().join(","), "nemo,foot.desktop");
        taskbar.move_pinned("foot.desktop", 9);
        assert_eq!(taskbar.pinned().join(","), "nemo,foot.desktop");
        taskbar.unpin("nemo.desktop");
        assert_eq!(taskbar.pinned().join(","), "foot.desktop");
        taskbar.set_pinned(vec!["nemo".into(), "nemo.desktop".into(), "foot".into()]);
        assert_eq!(taskbar.pinned().join(","), "nemo,foot");
        taskbar.move_pinned("gimp", 0);
        assert_eq!(taskbar.pinned().join(","), "nemo,foot");
    }

    #[test]
    fn unknown_empty_ids_do_not_group_and_catalog_refresh_regroups() {
        let mut taskbar = Taskbar::new(vec!["nemo".into()]);
        taskbar.upsert_window(window(1, "NemoWindow", false));
        taskbar.upsert_window(window(2, "", false));
        taskbar.upsert_window(window(3, "", false));
        assert_eq!(taskbar.groups().len(), 4);
        taskbar.set_applications(apps());
        let groups = taskbar.groups();
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].windows[0].id, 1);
        assert_eq!(groups[1].name, "Window 2");
        assert_eq!(groups[2].name, "Window 3");
    }
}

use super::*;

fn path() -> std::path::PathBuf {
    files::config_dir().join("bluetooth-devices.json")
}
#[derive(Default)]
pub(super) struct Preferences {
    saved: RefCell<Option<HashMap<String, DevicePreferences>>>,
    attempted: RefCell<HashSet<String>>,
}
impl Preferences {
    fn with<T>(&self, f: impl FnOnce(&mut HashMap<String, DevicePreferences>) -> T) -> T {
        f(self
            .saved
            .borrow_mut()
            .get_or_insert_with(|| files::read_json(&path())))
    }
    pub fn forget(&self, d: &BluetoothDevice) -> Result<()> {
        self.with(|map| {
            if map.remove(&d.address).is_some() {
                files::save_json(&path(), map, 0o600)?;
            }
            Ok(())
        })
    }
    pub fn save(&self, d: &BluetoothDevice, p: &DevicePreferences) -> Result<()> {
        if !d.paired
            || p.sync_folder.as_ref().is_some_and(|s| {
                !Path::new(s).is_absolute() || s.len() > 4096 || s.chars().any(char::is_control)
            })
            || p.threshold.is_some_and(|n| n > 100)
            || p.volume.is_some_and(|n| n > 100)
            || p.quick.as_ref().is_some_and(|ids| {
                ids.len() > 32
                    || ids
                        .iter()
                        .any(|id| id.len() > 64 || id.chars().any(char::is_control))
            })
            || p.route_apps.len() > 64
            || p.app_presets.len() > 64
            || p.route_apps.iter().chain(p.app_presets.keys()).any(|app| {
                app.trim().is_empty() || app.len() > 256 || app.chars().any(char::is_control)
            })
            || p.app_presets
                .values()
                .any(|name| !p.presets.contains_key(name))
            || p.presets.len() > 12
            || (!p.on_connect.is_empty() && !p.presets.contains_key(&p.on_connect))
            || p.presets.iter().any(|(name, values)| {
                name.trim().is_empty()
                    || name.len() > 64
                    || name.chars().any(char::is_control)
                    || values.is_empty()
                    || values.len() > 32
                    || values.iter().any(|(k, v)| {
                        k.len() > 64
                            || v.len() > 256
                            || k.chars().chain(v.chars()).any(char::is_control)
                    })
            })
        {
            return Err(crate::mark("Invalid device preferences").into());
        }
        self.with(|map| {
            let mut next = map.clone();
            let mut p = p.clone();
            p.last_seen = map.get(&d.address).map_or(0, |p| p.last_seen);
            next.insert(d.address.clone(), p);
            files::save_json(&path(), &next, 0o600)?;
            *map = next;
            Ok(())
        })
    }

    pub fn fill(&self, client: &Rc<Client>, devices: &mut [BluetoothDevice]) {
        self.attempted
            .borrow_mut()
            .retain(|p| devices.iter().any(|d| &d.path == p));
        let mut changed = false;
        for d in devices.iter_mut().filter(|d| d.paired) {
            d.preferences = self.with(|map| {
                if d.connected
                    && !client
                        .view
                        .borrow()
                        .devices
                        .iter()
                        .any(|o| o.connected && o.path == d.path)
                {
                    map.entry(d.address.clone()).or_default().last_seen =
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_secs();
                    changed = true;
                }
                map.get(&d.address).cloned().unwrap_or_default()
            });
            // One attempt per adapter session. Never undo a manual disconnect.
            if self.attempted.borrow_mut().insert(d.path.clone())
                && !d.connected
                && d.preferences.auto_connect
            {
                let weak = Rc::downgrade(client);
                let device = d.path.clone();
                glib::MainContext::default().spawn_local(async move {
                    let Some(client) = weak.upgrade() else { return };
                    if !obex::locked()
                        && client
                            .view
                            .borrow()
                            .devices
                            .iter()
                            .any(|d| d.path == device && !d.connected && d.preferences.auto_connect)
                    {
                        let _ = client.call(&device, DEVICE, "Connect", None).await;
                    }
                });
            }
        }
        if changed {
            self.with(|map| {
                let _ = files::save_json(&path(), map, 0o600);
            });
        }
    }
}

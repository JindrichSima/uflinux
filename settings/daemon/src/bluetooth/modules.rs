//! The registry contains data only. A matching device may run one bounded
//! request at a time. Never load a third-party library into the compositor.
mod identify;
use super::*;
use gio::prelude::*;
use identify::Identity;
use serde::Deserialize;
use std::os::unix::fs::MetadataExt;
const REGISTRY: &str = "/usr/share/uflinux/bluetooth";
const LIBEXEC: &str = "/usr/libexec/uflinux-bluetooth";
const PROBE_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(8),
];
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    version: u8,
    helper: String,
    profile: String,
    names: Vec<String>,
    #[serde(default)]
    uuids: Vec<String>,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    live_check: bool,
}
fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}
fn trusted(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.uid() == 0 && m.mode() & 0o022 == 0)
}
fn load() -> Vec<Profile> {
    let mut profiles = Vec::new();
    for file in fs::read_dir(REGISTRY).into_iter().flatten().flatten() {
        let path = file.path();
        if path.extension().is_none_or(|s| s != "json")
            || !trusted(&path)
            || !file.metadata().is_ok_and(|m| m.len() <= 262144)
        {
            continue;
        }
        if let Ok(bytes) = fs::read(path)
            && let Ok(batch) = serde_json::from_slice::<Vec<Profile>>(&bytes)
        {
            profiles.extend(batch.into_iter().filter(|p| {
                p.version == 1
                    && identifier(&p.helper)
                    && identifier(&p.profile)
                    && trusted(&Path::new(LIBEXEC).join(&p.helper))
            }));
        }
    }
    profiles
}
#[derive(Default)]
struct Active {
    identity: Identity,
    queue: std::collections::VecDeque<(String, String)>,
    initial: bool,
    probe_retries: usize,
    probe_retry: Option<glib::SourceId>,
    source: String,
    error: String,
    alerts: WatchAlerts,
    token: u64,
    helper: String,
    profile: String,
    controls: Vec<BluetoothControl>,
    child: Option<gio::Subprocess>,
    polling: bool,
}
impl Active {
    // A user operation takes precedence over a speculative read. Invalidate
    // the old token before starting a replacement so a late reply is harmless.
    fn cancel_poll(&mut self) {
        if std::mem::take(&mut self.polling) {
            self.token = files::unique();
            if let Some(child) = self.child.take() {
                child.force_exit();
            }
        }
    }

    fn cancel_probe_retry(&mut self) {
        if let Some(retry) = self.probe_retry.take() {
            retry.remove();
        }
    }

    fn schedule_probe_retry(&mut self, client: &Rc<Client>, path: &str) {
        let Some(&delay) = PROBE_RETRY_DELAYS.get(self.probe_retries) else {
            return;
        };
        self.probe_retries += 1;
        let weak = Rc::downgrade(client);
        let path = path.to_owned();
        self.probe_retry = Some(glib::timeout_add_local_once(delay, move || {
            let Some(client) = weak.upgrade() else { return };
            let mut active = client.modules.active.borrow_mut();
            let Some(a) = active.get_mut(&path) else {
                return;
            };
            a.probe_retry.take();
            let device = client
                .view
                .borrow()
                .devices
                .iter()
                .find(|d| d.path == path && d.connected)
                .cloned();
            if let Some(d) = device
                && run(&client, a, &d, serde_json::json!({"op":"probe"})).is_ok()
            {
                drop(active);
                client.render();
            }
        }));
    }
}
impl Drop for Active {
    fn drop(&mut self) {
        self.cancel_probe_retry();
        if let Some(child) = self.child.take() {
            child.force_exit();
        }
    }
}
#[derive(Default)]
pub(super) struct Modules {
    profiles: RefCell<Option<Vec<Profile>>>,
    active: RefCell<HashMap<String, Active>>,
}
impl Modules {
    pub(super) fn reconcile(&self, client: &Rc<Client>, devices: &mut [BluetoothDevice]) {
        self.active
            .borrow_mut()
            .retain(|p, _| devices.iter().any(|d| d.connected && d.path == *p));
        if !devices.iter().any(|d| d.connected) {
            self.profiles.take();
            return;
        }
        let mut registry = self.profiles.borrow_mut();
        if registry.is_none() {
            *registry = Some(Vec::new());
            let weak = Rc::downgrade(client);
            glib::MainContext::default().spawn_local(async move {
                let profiles = gio::spawn_blocking(load).await.unwrap_or_default();
                if let Some(client) = weak.upgrade() {
                    if client.modules.profiles.borrow().is_none() {
                        return;
                    }
                    client.modules.profiles.replace(Some(profiles));
                    client.render();
                }
            });
            return;
        }
        let profiles = registry.as_ref().unwrap();
        for d in devices.iter_mut().filter(|d| d.connected) {
            let mut active = self.active.borrow_mut();
            let objects = client.objects.borrow();
            let Ok(key) = ObjectPath::try_from(d.path.as_str()) else {
                continue;
            };
            let Some(props) = objects.get(&key).and_then(|i| i.get(DEVICE)) else {
                continue;
            };
            let mut identity = Identity {
                name: d.name.clone(),
                uuids: props.get("UUIDs").and_then(|v| v.get()).unwrap_or_default(),
                modalias: bus::text(props, "Modalias"),
                resolved: props.get("ServicesResolved").and_then(|v| v.get()),
            };
            identity.uuids.sort_unstable();
            // The common case is a battery/RSSI update. Do not select or probe again.
            let mut selected = None;
            if active.get(&d.path).is_none_or(|a| a.identity != identity) {
                selected = identity.select(profiles);
                if let Some(a) = active.get_mut(&d.path)
                    && selected.is_some_and(|p| p.profile == a.profile && p.helper == a.helper)
                    && !a.controls.is_empty()
                    && (a.profile != "samsung"
                        || (a.identity.legacy_buds() == identity.legacy_buds()
                            && a.identity.model_id() == identity.model_id()))
                {
                    a.identity = std::mem::take(&mut identity);
                } else {
                    // Drop cancels any in-flight helper. The generation token
                    // also prevents a late result reaching a replacement.
                    active.remove(&d.path);
                }
            }
            if let Some(a) = active.get(&d.path) {
                d.module_error = !a.error.is_empty();
                d.module_error_reason.clone_from(&a.error);
                d.busy = a.child.is_some() && !a.polling;
                d.alerts = a.alerts.clone();
                d.controls = a.controls.clone();
                d.module = a.profile.clone();
                continue;
            }
            let Some(p) = selected else { continue };
            let Ok(address) = mac(&d.address) else {
                continue;
            };
            let adapter = d.path.rsplit_once('/').unwrap().0;
            let source = objects
                .iter()
                .find(|(k, _)| k.as_str() == adapter)
                .and_then(|(_, i)| i.get(ADAPTER))
                .map(|a| bus::text(a, "Address"))
                .unwrap_or_default();
            d.module = p.profile.clone();
            let a = active.entry(d.path.clone()).or_default();
            a.initial = true;
            a.identity = identity;
            a.profile = p.profile.clone();
            a.helper = p.helper.clone();
            a.token = files::unique();
            a.source = source;
            a.alerts = files::read_json(&preferences(d));
            d.busy = true;
            if let Err(error) = run(
                client,
                a,
                d,
                serde_json::json!({"op":"probe","address":address}),
            ) {
                d.module_error_reason = error.clone();
                a.error = error;
                d.busy = false;
                d.module_error = true;
            }
        }
    }
    pub(super) fn poll(&self, client: &Rc<Client>, device: &BluetoothDevice) {
        let mut active = self.active.borrow_mut();
        let Some(a) = active.get_mut(&device.path) else {
            return;
        };
        if a.child.is_some() || !a.queue.is_empty() || a.probe_retry.is_some() {
            return;
        }
        if run(client, a, device, serde_json::json!({"op":"probe"})).is_ok() {
            a.polling = true;
        }
    }

    pub(super) fn probe(&self, client: &Rc<Client>, device: &BluetoothDevice) -> Result<()> {
        let mut active = self.active.borrow_mut();
        let a = active
            .get_mut(&device.path)
            .ok_or(crate::mark("Device disconnected"))?;
        run(client, a, device, serde_json::json!({"op":"probe"}))
    }
    pub(super) fn forget(&self, d: &BluetoothDevice) {
        if mac(&d.address).is_ok() {
            let _ = fs::remove_file(preferences(d));
            let _ = fs::remove_file(history(d));
            let _ = fs::remove_file(sensor_history(d));
        }
    }
    pub(super) fn unlock(
        &self,
        client: &Rc<Client>,
        d: &BluetoothDevice,
        key: &str,
        remember: bool,
    ) -> Result<()> {
        if obex::locked() || !d.paired || !d.controls.iter().any(|c| c.id == "auth") {
            return Err(crate::mark("Watch unavailable").into());
        }
        if !key.is_empty() && (key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit())) {
            return Err(crate::mark("Use a 32-digit hexadecimal key").into());
        }
        let mut active = self.active.borrow_mut();
        let a = active
            .get_mut(&d.path)
            .filter(|a| a.profile == "huami" && a.helper == "devices")
            .ok_or(crate::mark("Watch unavailable"))?;
        run(
            client,
            a,
            d,
            serde_json::json!({"op":"unlock","value":key,"remember":remember}),
        )
    }
    pub(super) fn alerts(&self, d: &BluetoothDevice, prefs: &WatchAlerts) -> Result<()> {
        if !d.paired
            || !d.connected
            || !d.controls.iter().any(|c| c.id == "alerts")
            || prefs.apps.len() > 32
            || prefs.detail > 2
            || prefs
                .apps
                .iter()
                .any(|s| s.is_empty() || s.len() > 256 || s.chars().any(char::is_control))
        {
            return Err(crate::mark("Invalid watch preferences").into());
        }
        let mut active = self.active.borrow_mut();
        let a = active
            .get_mut(&d.path)
            .ok_or(crate::mark("Device disconnected"))?;
        files::save_json(&preferences(d), prefs, 0o600)?;
        a.alerts = prefs.clone();
        Ok(())
    }
    pub(super) fn preset(
        &self,
        client: &Rc<Client>,
        d: &BluetoothDevice,
        name: &str,
    ) -> Result<()> {
        if obex::locked() || !d.paired {
            return Err(crate::mark("Device unavailable").into());
        }
        let mut active = self.active.borrow_mut();
        let a = active
            .get_mut(&d.path)
            .ok_or(crate::mark("Device disconnected"))?;
        a.cancel_poll();
        if a.child.is_some() {
            return Err(crate::mark("Device is busy").into());
        }
        let values = d
            .preferences
            .presets
            .get(name)
            .ok_or(crate::mark("Unknown preset"))?;
        if values.iter().any(|(id, value)| {
            !a.controls
                .iter()
                .any(|c| c.id == *id && c.preset_value(value))
        }) {
            return Err(crate::mark("Preset contains unavailable settings").into());
        }
        a.queue = values
            .iter()
            .filter(|(id, v)| a.controls.iter().any(|c| c.id == **id && c.value != **v))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if let Some((id, value)) = a.queue.pop_front() {
            if let Err(e) = run(
                client,
                a,
                d,
                serde_json::json!({"op":"set","id":id,"value":value}),
            ) {
                a.queue.clear();
                return Err(e);
            }
        }
        Ok(())
    }
    pub(super) fn set(
        &self,
        client: &Rc<Client>,
        device: &BluetoothDevice,
        id: &str,
        value: &str,
    ) -> Result<()> {
        let mut active = self.active.borrow_mut();
        let a = active
            .get_mut(&device.path)
            .ok_or(crate::mark("Device disconnected"))?;
        if !a
            .controls
            .iter()
            .any(|c| c.id == id && c.choices.iter().any(|s| s == value))
        {
            return Err(crate::mark("Unsupported Bluetooth control").into());
        }
        run(
            client,
            a,
            device,
            serde_json::json!({"op":"set","id":id,"value":value}),
        )
    }
}
fn preferences(d: &BluetoothDevice) -> std::path::PathBuf {
    files::config_dir().join(format!("watch-{}.json", d.address.replace(':', "")))
}
impl Client {
    pub fn forward(self: &Rc<Self>, key: &str, app: &str, title: &str, body: &str) {
        let candidates = self
            .view
            .borrow()
            .devices
            .iter()
            .filter(|d| {
                d.connected
                    && d.paired
                    && d.controls.iter().any(|c| c.id == "alerts")
                    && d.alerts.apps.iter().any(|a| a == key)
            })
            .map(|d| (d.path.clone(), d.alerts.clone()))
            .collect::<Vec<_>>();
        if candidates.is_empty() || obex::locked() {
            return;
        }
        let clean = |s: &str| {
            s.chars()
                .take(120)
                .filter(|c| !c.is_control())
                .collect::<String>()
        };
        let (app, title, body) = (clean(app), clean(title), clean(body));
        let client = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let Ok(properties) = bus::call_with_timeout(
                &client.bus,
                "org.freedesktop.login1",
                "/org/freedesktop/login1/session/self",
                PROPS,
                "GetAll",
                Some(&("org.freedesktop.login1.Session",).to_variant()),
                1500,
            )
            .await
            else {
                return;
            };
            let props = properties.child_get::<Properties>(0);
            if !bus::boolean(&props, "Active")
                || bus::boolean(&props, "LockedHint")
                || bus::boolean(&props, "Remote")
                || obex::locked()
            {
                return;
            }
            for (path, prefs) in candidates {
                let Some(d) = client
                    .view
                    .borrow()
                    .devices
                    .iter()
                    .find(|d| d.path == path && d.paired && d.connected && d.alerts == prefs)
                    .cloned()
                else {
                    continue;
                };
                let value = match prefs.detail {
                    1 => format!("{app} · {title}"),
                    2 => format!("{title} · {body}"),
                    _ => app.clone(),
                };
                if let Some(a) = client.modules.active.borrow_mut().get_mut(&path) {
                    let _ = run(
                        &client,
                        a,
                        &d,
                        serde_json::json!({"op":"notify","value":value}),
                    );
                }
            }
        });
    }
}
pub(super) fn mac(s: &str) -> Result<&str> {
    if s.len() == 17
        && s.split(':').count() == 6
        && s.split(':')
            .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        Ok(s)
    } else {
        Err(crate::mark("Invalid Bluetooth address").into())
    }
}
fn decode(bytes: &[u8]) -> Result<Vec<BluetoothControl>> {
    let controls: Vec<BluetoothControl> =
        serde_json::from_slice(bytes).map_err(|_| crate::mark("Invalid Bluetooth module reply"))?;
    let mut ids = HashSet::new();
    if controls.len() > 32
        || controls.iter().any(|c| {
            !identifier(&c.id)
                || !ids.insert(c.id.clone())
                || c.label.trim().is_empty()
                || c.label.len() > 80
                || c.value.len() > 256
                || c.style.as_ref().is_some_and(|s| {
                    s.group.len() > 64
                        || s.unit.len() > 12
                        || s.kind.len() > 24
                        || s.group.chars().chain(s.unit.chars()).any(char::is_control)
                        || s.range.is_some_and(|[lo, hi, step]| {
                            lo >= hi
                                || step <= 0
                                || s.kind != "meter" && hi.saturating_sub(lo) / step > 10000
                        })
                })
                || c.choices.len() > 48
                || c.choices.iter().any(|v| v.trim().is_empty())
                || c.choices.iter().collect::<HashSet<_>>().len() != c.choices.len()
                || [&c.label, &c.value]
                    .into_iter()
                    .chain(&c.choices)
                    .any(|s| s.len() > 256 || s.chars().any(char::is_control))
        })
    {
        return Err(crate::mark("Invalid Bluetooth module controls").into());
    }
    Ok(controls)
}
fn launch(a: &mut Active) -> Result<gio::Subprocess> {
    let exe = Path::new(LIBEXEC).join(&a.helper);
    let child = gio::Subprocess::newv(
        &[exe.as_os_str()],
        gio::SubprocessFlags::STDIN_PIPE | gio::SubprocessFlags::STDOUT_PIPE,
    )
    .map_err(|_| crate::mark("Cannot start Bluetooth module"))?;
    a.child = Some(child.clone());
    Ok(child)
}
mod activity;
pub(super) use activity::{history, sensor_history};
fn run(
    client: &Rc<Client>,
    a: &mut Active,
    d: &BluetoothDevice,
    mut msg: serde_json::Value,
) -> Result<()> {
    a.cancel_poll();
    if a.child.is_some() {
        return Err(crate::mark("Device is busy").into());
    }
    if a.helper == "devices" {
        if a.profile == "samsung" {
            msg["model_id"] = a.identity.model_id().into();
            msg["legacy_buds"] = a.identity.legacy_buds().into();
        }
        if a.profile == "huami" {
            msg["name"] = a.identity.model().into();
        }
    }
    msg["source"] = a.source.clone().into();
    msg["v"] = 1.into();
    msg["profile"] = a.profile.clone().into();
    msg["address"] = d.address.clone().into();
    msg["device"] = d.path.clone().into();
    let child = launch(a)?;
    a.cancel_probe_retry();
    let path = d.path.clone();
    let token = a.token;
    let weak = Rc::downgrade(client);
    glib::MainContext::default().spawn_local(async move {
        let result =
            glib::future_with_timeout(Duration::from_secs(8), exchange(&child, msg.to_string()))
                .await;
        if !matches!(result, Ok(Ok(_))) {
            child.force_exit();
        }
        if let Some(client) = weak.upgrade() {
            let mut active = client.modules.active.borrow_mut();
            let Some(a) = active.get_mut(&path).filter(|a| a.token == token) else {
                return;
            };
            a.child = None;
            if std::mem::take(&mut a.polling)
                && !matches!(&result, Ok(Ok(controls)) if !controls.is_empty()
                    && !obex::locked()
                    && (a.initial || controls != &a.controls || !a.error.is_empty()))
            {
                // Keep the last confirmed state after a failed background read.
                return;
            }
            if msg["op"] == "notify" {
                drop(active);
                client.render();
                return;
            }
            a.error = match result {
                Err(_) => crate::mark("Device controls timed out").into(),
                Ok(Err(reason)) => reason,
                Ok(Ok(controls)) if controls.is_empty() => {
                    crate::mark("No device controls found").into()
                }
                Ok(Ok(controls)) => {
                    a.controls = controls;
                    String::new()
                }
            };
            if !a.error.is_empty() && msg["op"] != "probe" {
                client.notice(
                    "Bluetooth",
                    crate::mark("Device did not confirm the change."),
                );
            }
            if a.initial && !a.error.is_empty() && msg["op"] == "probe" {
                // BlueZ can report the device ready before its control channel responds.
                a.schedule_probe_retry(&client, &path);
            }
            let initial = a.error.is_empty() && std::mem::take(&mut a.initial);
            let d = client
                .view
                .borrow()
                .devices
                .iter()
                .find(|d| d.path == path)
                .cloned();
            if !a.error.is_empty() || obex::locked() {
                a.queue.clear();
            } else if let Some(d) = d {
                if initial && !d.preferences.on_connect.is_empty() {
                    drop(active);
                    if let Err(e) = client
                        .modules
                        .preset(&client, &d, &d.preferences.on_connect)
                    {
                        client.notice("Bluetooth", &e);
                    }
                    client.render();
                    return;
                }
                if let Some((id, value)) = a.queue.pop_front()
                    && (!a
                        .controls
                        .iter()
                        .any(|c| c.id == id && c.preset_value(&value))
                        || run(
                            &client,
                            a,
                            &d,
                            serde_json::json!({"op":"set","id":id,"value":value}),
                        )
                        .is_err())
                {
                    a.error = crate::mark("Preset partially applied").into();
                    a.queue.clear();
                }
            }
            drop(active);
            client.render();
        }
    });
    Ok(())
}
async fn exchange(child: &gio::Subprocess, input: String) -> Result<Vec<BluetoothControl>> {
    let stdin = child.stdin_pipe().unwrap();
    let (_, _, err) = stdin
        .write_all_future(input.into_bytes(), glib::Priority::DEFAULT)
        .await
        .map_err(|_| crate::mark("Module input failed"))?;
    if err.is_some() {
        return Err(crate::mark("Incomplete module input").into());
    }
    stdin
        .close_future(glib::Priority::DEFAULT)
        .await
        .map_err(|_| crate::mark("Module input failed"))?;
    let output = child.stdout_pipe().unwrap();
    let mut buf = Vec::new();
    loop {
        let bytes = output
            .read_bytes_future(4096, glib::Priority::DEFAULT)
            .await
            .map_err(|_| crate::mark("Module output failed"))?;
        if bytes.is_empty() {
            break;
        }
        buf.extend_from_slice(&bytes);
        if buf.len() > 32768 {
            return Err(crate::mark("Module reply too large").into());
        }
    }
    if child.wait_check_future().await.is_err() {
        return Err(serde_json::from_slice::<BluetoothControlError>(&buf)
            .map(|code| code.to_string())
            .unwrap_or_else(|_| "Device controls unavailable".into()));
    }
    decode(&buf)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registry() {
        let profiles: Vec<Profile> =
            serde_json::from_str(include_str!("../../../data/bluetooth/devices.json")).unwrap();
        for p in profiles {
            assert!(identifier(&p.profile) && identifier(&p.helper));
            assert!(!p.matches("", &[]));
        }
    }
    #[test]
    fn galaxy_buds_matching() {
        let profiles: Vec<Profile> =
            serde_json::from_str(include_str!("../../../data/bluetooth/devices.json")).unwrap();
        let p = profiles.iter().find(|p| p.profile == "samsung").unwrap();
        for id in ["0163", "0164", "0167", "0168", "0169"] {
            assert!(p.matches(
                "My earbuds",
                &[format!("d908aab5-7a90-4cbe-8641-86a553db{id}")]
            ));
        }
        assert!(!p.matches("SuperBuds4", &[]));
        assert!(!p.matches("Galaxy Buds40", &[]));
        for name in [
            "Zařízení Buds4 uživatele Test",
            "Galaxy Buds4",
            "Sam’s Buds4 Pro",
            "Galaxy Buds 4 (A123)",
            "Galaxy Buds2 Pro (A123)",
            "Galaxy Buds FE (8C22)",
            "Galaxy Buds3 Pro(0123)",
            "Samsung Galaxy Buds 2",
            "Galaxy Buds Pro",
        ] {
            assert!(p.matches(name, &[]), "{name}");
        }
        assert!(p.matches(
            "My earbuds",
            &["D908AAB5-7A90-4CBE-8641-86A553DB0146".into()]
        ));
        for name in [
            "Galaxy Buds+",
            "Galaxy Buds Live",
            "CMF Buds Pro 2",
            "Galaxy Buds2 Clone",
        ] {
            assert!(!p.matches(name, &p.uuids), "{name}");
        }
    }
    #[test]
    fn matching() {
        let p = Profile {
            version: 1,
            profile: "x".into(),
            helper: "x".into(),
            names: vec!["Polar H10".into()],
            uuids: vec!["test".into()],
            aliases: vec![],
            live_check: false,
        };
        assert!(p.matches("POLAR H10 1AB4EF90", &["test".into()]));
        assert!(!p.matches("Polar H10", &[]));
        assert!(!p.matches("Polar H10 Pro", &["test".into()]));
        assert!(!p.matches("Polar H10🥁", &["test".into()]));
    }
    #[test]
    fn validation() {
        assert!(!identifier("../test"));
        assert!(mac("11:22:33:44:55:66").is_ok());
        assert!(mac("00:00").is_err());
        assert!(decode(br#"[{"id":"abc","label":"Test","value":"1","exec":"bogus"}]"#).is_err());
    }
}

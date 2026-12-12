//! The registry contains data only. A matching device may run one bounded
//! request at a time. Never load a third-party library into the compositor.
use super::*;
use gio::prelude::*;
use serde::Deserialize;
use std::os::unix::fs::MetadataExt;
const REGISTRY: &str = "/usr/share/uflinux/bluetooth";
const LIBEXEC: &str = "/usr/libexec/uflinux-bluetooth";
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    version: u8,
    helper: String,
    profile: String,
    names: Vec<String>,
    #[serde(default)]
    uuids: Vec<String>,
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
    profiles.sort_by(|a, b| (&a.helper, &a.profile).cmp(&(&b.helper, &b.profile)));
    profiles
}
impl Profile {
    fn matches(&self, name: &str, uuids: &[String]) -> bool {
        self.names.iter().any(|n| {
            name.eq_ignore_ascii_case(n)
                || name
                    .get(..n.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(n))
                    && name.get(n.len()..).is_some_and(|s| {
                        s.starts_with([' ', '-'])
                            && matches!(s.len(), 5 | 7 | 9)
                            && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
                    })
        }) && (self.uuids.is_empty()
            || self
                .uuids
                .iter()
                .any(|u| uuids.iter().any(|s| s.eq_ignore_ascii_case(u))))
    }
}
#[derive(Default)]
struct Active {
    source: String,
    error: bool,
    alerts: WatchAlerts,
    token: u64,
    helper: String,
    profile: String,
    controls: Vec<BluetoothControl>,
    child: Option<gio::Subprocess>,
}
impl Drop for Active {
    fn drop(&mut self) {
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
            if let Some(a) = active.get(&d.path) {
                d.module_error = a.error;
                d.busy = a.child.is_some();
                d.alerts = a.alerts.clone();
                d.controls = a.controls.clone();
                d.module = a.profile.clone();
                continue;
            }
            let objects = client.objects.borrow();
            let Ok(key) = ObjectPath::try_from(d.path.as_str()) else {
                continue;
            };
            let Some(props) = objects.get(&key).and_then(|i| i.get(DEVICE)) else {
                continue;
            };
            if props.get("ServicesResolved").and_then(|v| v.get::<bool>()) == Some(false) {
                continue;
            }
            let uuids = props
                .get("UUIDs")
                .and_then(|v| v.get::<Vec<String>>())
                .unwrap_or_default();
            let Some(p) = profiles.iter().find(|p| p.matches(&d.name, &uuids)) else {
                continue;
            };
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
            a.profile = p.profile.clone();
            a.helper = p.helper.clone();
            a.token = files::unique();
            a.source = source;
            a.alerts = files::read_json(&preferences(d));
            d.busy = true;
            if run(
                client,
                a,
                d,
                serde_json::json!({"op":"probe","address":address}),
            )
            .is_err()
            {
                a.error = true;
                d.busy = false;
                d.module_error = true;
            }
        }
    }
    pub(super) fn probe(&self, client: &Rc<Client>, device: &BluetoothDevice) -> Result<()> {
        let mut active = self.active.borrow_mut();
        let a = active.get_mut(&device.path).ok_or("Device disconnected")?;
        run(client, a, device, serde_json::json!({"op":"probe"}))
    }
    pub(super) fn forget(&self, d: &BluetoothDevice) {
        if mac(&d.address).is_ok() {
            let _ = fs::remove_file(preferences(d));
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
            return Err("Watch unavailable".into());
        }
        if !key.is_empty() && (key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit())) {
            return Err("Use a 32-digit hexadecimal key".into());
        }
        let mut active = self.active.borrow_mut();
        let a = active
            .get_mut(&d.path)
            .filter(|a| a.profile == "huami" && a.helper == "devices")
            .ok_or("Watch unavailable")?;
        run(
            client,
            a,
            d,
            serde_json::json!({"op":"unlock","value":key,"remember":remember,"name":d.name}),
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
            return Err("Invalid watch preferences".into());
        }
        let mut active = self.active.borrow_mut();
        let a = active.get_mut(&d.path).ok_or("Device disconnected")?;
        files::save_json(&preferences(d), prefs, 0o600)?;
        a.alerts = prefs.clone();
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
        let a = active.get_mut(&device.path).ok_or("Device disconnected")?;
        if !a
            .controls
            .iter()
            .any(|c| c.id == id && c.choices.iter().any(|s| s == value))
        {
            return Err("Unsupported Bluetooth control".into());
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
fn mac(s: &str) -> Result<&str> {
    if s.len() == 17
        && s.split(':').count() == 6
        && s.split(':')
            .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        Ok(s)
    } else {
        Err("Invalid Bluetooth address".into())
    }
}
fn decode(bytes: &[u8]) -> Result<Vec<BluetoothControl>> {
    let controls: Vec<BluetoothControl> =
        serde_json::from_slice(bytes).map_err(|_| "Invalid Bluetooth module reply")?;
    let mut ids = HashSet::new();
    if controls.len() > 32
        || controls.iter().any(|c| {
            !identifier(&c.id)
                || !ids.insert(c.id.clone())
                || c.label.trim().is_empty()
                || c.label.len() > 80
                || c.value.len() > 256
                || c.choices.len() > 48
                || c.choices.iter().any(|v| v.trim().is_empty())
                || c.choices.iter().collect::<HashSet<_>>().len() != c.choices.len()
                || [&c.label, &c.value]
                    .into_iter()
                    .chain(&c.choices)
                    .any(|s| s.len() > 256 || s.chars().any(char::is_control))
        })
    {
        return Err("Invalid Bluetooth module controls".into());
    }
    Ok(controls)
}
fn run(
    client: &Rc<Client>,
    a: &mut Active,
    d: &BluetoothDevice,
    mut msg: serde_json::Value,
) -> Result<()> {
    if a.child.is_some() {
        return Err("Device is busy".into());
    }
    msg["source"] = a.source.clone().into();
    msg["v"] = 1.into();
    msg["profile"] = a.profile.clone().into();
    msg["address"] = d.address.clone().into();
    msg["device"] = d.path.clone().into();
    let exe = Path::new(LIBEXEC).join(&a.helper);
    let child = gio::Subprocess::newv(
        &[exe.as_os_str()],
        gio::SubprocessFlags::STDIN_PIPE | gio::SubprocessFlags::STDOUT_PIPE,
    )
    .map_err(|_| "Cannot start Bluetooth module")?;
    a.child = Some(child.clone());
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
            if msg["op"] == "notify" {
                drop(active);
                client.render();
                return;
            }
            a.error = !matches!(&result,Ok(Ok(c)) if !c.is_empty());
            if let Ok(Ok(controls)) = result {
                a.controls = controls
            } else if msg["op"] != "probe" {
                client.notice("Bluetooth", "Device did not confirm the change.");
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
        .map_err(|_| "Module input failed")?;
    if err.is_some() {
        return Err("Incomplete module input".into());
    }
    stdin
        .close_future(glib::Priority::DEFAULT)
        .await
        .map_err(|_| "Module input failed")?;
    let output = child.stdout_pipe().unwrap();
    let mut buf = Vec::new();
    loop {
        let bytes = output
            .read_bytes_future(4096, glib::Priority::DEFAULT)
            .await
            .map_err(|_| "Module output failed")?;
        if bytes.is_empty() {
            break;
        }
        buf.extend_from_slice(&bytes);
        if buf.len() > 32768 {
            return Err("Module reply too large".into());
        }
    }
    child
        .wait_check_future()
        .await
        .map_err(|_| "Module failed")?;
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
    fn matching() {
        let p = Profile {
            version: 1,
            profile: "x".into(),
            helper: "x".into(),
            names: vec!["Polar H10".into()],
            uuids: vec!["test".into()],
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

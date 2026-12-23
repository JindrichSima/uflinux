//! One signal-driven BlueZ cache for the entire desktop. Only an open quick
//! panel requests periodic reads, and only while a radio is powered.
mod agent;
mod modules;
mod obex;
mod preferences;
use glib::variant::{ObjectPath, ToVariant};
use settings_core::{
    bus::{self, Properties},
    *,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    rc::Rc,
    time::Duration,
};
const NAME: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
const PROPS: &str = "org.freedesktop.DBus.Properties";
const OM: &str = "org.freedesktop.DBus.ObjectManager";
type Interfaces = HashMap<String, Properties>;
type Objects = HashMap<ObjectPath, Interfaces>;

pub fn fixture() -> bool {
    std::env::var("UFLINUX_TEST_CONNMAN_FIXTURE").as_deref() == Ok("1")
        && std::env::var("UFLINUX_TEST_BUS").as_deref() == Ok("1")
}
fn hardware() -> (bool, bool) {
    if fixture() {
        return (true, false);
    }
    if std::env::var("UFLINUX_RDS_SESSION").as_deref() == Ok("1") {
        return (false, false);
    }
    let found = fs::read_dir("/sys/class/bluetooth")
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| {
            e.file_name()
                .to_string_lossy()
                .strip_prefix("hci")
                .is_some_and(|s| s.parse::<u32>().is_ok())
        });
    let radios = fs::read_dir("/sys/class/rfkill")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            fs::read_to_string(e.path().join("type")).is_ok_and(|s| s.trim() == "bluetooth")
        })
        .map(|e| fs::read_to_string(e.path().join("hard")).is_ok_and(|s| s.trim() == "1"))
        .collect::<Vec<_>>();
    (
        found || !radios.is_empty(),
        !radios.is_empty() && radios.iter().all(|v| *v),
    )
}
pub struct Client {
    bus: gio::DBusConnection,
    session: gio::DBusConnection,
    subscriptions: RefCell<Vec<gio::SignalSubscription>>,
    objects: RefCell<Objects>,
    owner: RefCell<String>,
    epoch: Cell<u64>,
    polling: Cell<bool>,
    revision: Cell<u64>,
    view: RefCell<Bluetooth>,
    scheduled: Cell<bool>,
    scans: RefCell<HashSet<String>>,
    scan_epoch: Cell<u64>,
    agent: agent::Agent,
    modules: modules::Modules,
    prefs: preferences::Preferences,
    obex: obex::Obex,
    emit: Rc<dyn Fn(Bluetooth)>,
}
impl Client {
    pub async fn new(
        system: &gio::DBusConnection,
        session: &gio::DBusConnection,
        emit: Rc<dyn Fn(Bluetooth)>,
    ) -> Result<Rc<Self>> {
        let this = Rc::new(Self {
            bus: system.clone(),
            session: session.clone(),
            emit,
            objects: Default::default(),
            subscriptions: Default::default(),
            owner: Default::default(),
            epoch: Default::default(),
            polling: Default::default(),
            revision: Default::default(),
            view: Default::default(),
            scheduled: Default::default(),
            scans: Default::default(),
            scan_epoch: Default::default(),
            agent: Default::default(),
            modules: Default::default(),
            prefs: Default::default(),
            obex: Default::default(),
        });
        let weak = Rc::downgrade(&this);
        let dbus = "org.freedesktop.DBus";
        this.subscriptions
            .borrow_mut()
            .push(system.subscribe_to_signal(
                Some(dbus),
                Some(dbus),
                Some("NameOwnerChanged"),
                None,
                Some(NAME),
                gio::DBusSignalFlags::NONE,
                move |_| {
                    if let Some(this) = weak.upgrade() {
                        this.reset();
                        this.refresh();
                    }
                },
            ));
        let _ = this.reload().await;
        Ok(this)
    }
    pub fn lock(self: &Rc<Self>) {
        self.end_receive();
        self.cancel_prompt();
        let pairing = self.view.borrow().pairing.clone();
        if let Some(path) = pairing {
            let this = self.clone();
            glib::MainContext::default().spawn_local(async move {
                let _ = this.call(&path, DEVICE, "CancelPairing", None).await;
            });
        }
        self.render();
    }
    fn reset(self: &Rc<Self>) {
        self.epoch.set(self.epoch.get() + 1);
        self.owner.borrow_mut().clear();
        self.subscriptions.borrow_mut().truncate(1);
        self.objects.borrow_mut().clear();
        self.scans.borrow_mut().clear();
        self.cancel_prompt();
        self.view.borrow_mut().pairing = None;
        self.render();
    }
    pub fn refresh(self: &Rc<Self>) {
        let this = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let _ = this.reload().await;
        });
    }
    pub async fn reload(self: &Rc<Self>) -> Result<()> {
        let (available, blocked) = hardware();
        let enabled = fixture() || Path::new("/etc/uflinux/bluetooth-enabled").exists();
        {
            let mut v = self.view.borrow_mut();
            v.available = available;
            v.blocked = blocked;
            v.enabled = enabled;
        }
        if !available
            || !enabled
            || blocked
            || std::env::var("UFLINUX_RDS_SESSION").as_deref() == Ok("1")
        {
            self.reset();
            return Ok(());
        }
        let epoch = self.epoch.get() + 1;
        self.epoch.set(epoch);
        let result = bus::call(
            &self.bus,
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "GetNameOwner",
            Some(&(NAME,).to_variant()),
        )
        .await;
        if self.epoch.get() != epoch {
            return Ok(());
        }
        let Some((owner,)) = result.ok().and_then(|v| v.get::<(String,)>()) else {
            self.reset();
            return Ok(());
        };
        if *self.owner.borrow() != owner {
            self.owner.replace(owner.clone());
            self.subscriptions.borrow_mut().truncate(1);
            for (interface, member) in [
                (PROPS, "PropertiesChanged"),
                (OM, "InterfacesAdded"),
                (OM, "InterfacesRemoved"),
            ] {
                let weak = Rc::downgrade(self);
                self.subscriptions
                    .borrow_mut()
                    .push(self.bus.subscribe_to_signal(
                        Some(&owner),
                        Some(interface),
                        Some(member),
                        None,
                        None,
                        gio::DBusSignalFlags::NONE,
                        move |signal| {
                            if let Some(this) = weak.upgrade() {
                                this.change(signal)
                            }
                        },
                    ));
            }
            self.register_agent(&owner);
        }
        self.read_objects(&owner, epoch, false).await
    }

    /// Reuse the current owner and subscriptions. Discovery, adapter setup
    /// and watch activity readings are independent of this read.
    pub async fn poll(self: &Rc<Self>, device: Option<&str>) -> Result<()> {
        if let Some(path) = device {
            validate::bluetooth_device(path)?;
        }
        let owner = self.owner.borrow().clone();
        if owner.is_empty()
            || !self.view.borrow().powered
            || obex::locked()
            || self.polling.replace(true)
        {
            return Ok(());
        }
        if let Some(path) = device
            && let Some(d) = self
                .view
                .borrow()
                .devices
                .iter()
                .find(|d| d.path == path && d.connected)
        {
            self.modules.poll(self, d);
        }
        let result = self.read_objects(&owner, self.epoch.get(), true).await;
        self.polling.set(false);
        result
    }

    async fn read_objects(self: &Rc<Self>, owner: &str, epoch: u64, poll: bool) -> Result<()> {
        let revision = self.revision.get();
        let result = bus::call(&self.bus, owner, "/", OM, "GetManagedObjects", None).await;
        // A signal or more recent reload already supplied fresher state.
        if self.epoch.get() != epoch || (poll && self.revision.get() != revision) {
            return Ok(());
        }
        let Some((mut objects,)) = result?.get::<(Objects,)>() else {
            return Err(crate::mark("Invalid BlueZ object list").into());
        };
        objects.retain(|_, i| {
            i.retain(|k, _| matches!(k.as_str(), DEVICE | ADAPTER | BATTERY));
            !i.is_empty()
        });
        if !poll || *self.objects.borrow() != objects {
            self.objects.replace(objects);
            self.revision.set(revision.wrapping_add(1));
            self.render();
        }
        Ok(())
    }
    fn change(self: &Rc<Self>, signal: gio::DBusSignalRef<'_>) {
        if signal.sender_name != *self.owner.borrow() {
            return;
        }
        let mut objects = self.objects.borrow_mut();
        let mut urgent = false;
        match signal.signal_name {
            "PropertiesChanged" => {
                // GATT traffic can contain sensor readings or audio. Filter
                // the interface before expanding any changed properties.
                let interface = signal.parameters.child_value(0);
                if !matches!(interface.str(), Some(ADAPTER | DEVICE | BATTERY)) {
                    return;
                }
                let Some((iface, values, invalid)) =
                    signal.parameters.get::<(String, Properties, Vec<String>)>()
                else {
                    return;
                };
                let Ok(path) = ObjectPath::try_from(signal.object_path) else {
                    return;
                };
                // Service discovery can restart while another profile keeps the
                // device connected. Observe the unresolved state before it clears.
                urgent = ["Connected", "Powered", "ServicesResolved"]
                    .iter()
                    .any(|&key| values.contains_key(key) || invalid.iter().any(|k| k == key));
                let props = objects.entry(path).or_default().entry(iface).or_default();
                props.extend(values);
                for k in invalid {
                    props.remove(&k);
                }
            }
            "InterfacesAdded" => {
                let Some((p, mut i)) = signal.parameters.get::<(ObjectPath, Interfaces)>() else {
                    return;
                };
                i.retain(|k, _| matches!(k.as_str(), ADAPTER | DEVICE | BATTERY));
                if i.is_empty() {
                    return;
                }
                objects.entry(p).or_default().extend(i);
            }
            "InterfacesRemoved" => {
                let Some((p, keys)) = signal.parameters.get::<(ObjectPath, Vec<String>)>() else {
                    return;
                };
                if let Some(i) = objects.get_mut(&p) {
                    for k in keys {
                        i.remove(&k);
                    }
                    if i.is_empty() {
                        objects.remove(&p);
                    }
                    urgent = true;
                } else {
                    return;
                }
            }
            _ => return,
        }
        drop(objects);
        self.revision.set(self.revision.get().wrapping_add(1));
        if urgent {
            self.render()
        } else if !self.scheduled.replace(true) {
            let weak = Rc::downgrade(self);
            glib::timeout_add_local_once(Duration::from_millis(120), move || {
                if let Some(this) = weak.upgrade() {
                    this.scheduled.set(false);
                    this.render()
                }
            });
        }
    }
    fn adapters(&self, powered: bool) -> Vec<String> {
        self.objects
            .borrow()
            .iter()
            .filter_map(|(p, i)| {
                i.get(ADAPTER)
                    .filter(|a| !powered || bus::boolean(a, "Powered"))
                    .map(|_| p.to_string())
            })
            .collect()
    }
    fn render(self: &Rc<Self>) {
        let adapters = self.adapters(true);
        let mut list = Vec::new();
        for (path, i) in self.objects.borrow().iter() {
            let Some(d) = i.get(DEVICE) else { continue };
            if !adapters
                .iter()
                .any(|a| path.rsplit_once('/').is_some_and(|(p, _)| p == a))
            {
                continue;
            }
            let connected = bus::boolean(d, "Connected");
            let paired = bus::boolean(d, "Paired");
            if !connected
                && !paired
                && self.scans.borrow().is_empty()
                && self.view.borrow().pairing.as_deref() != Some(path.as_str())
            {
                continue;
            }
            list.push(BluetoothDevice {
                path: path.to_string(),
                connected,
                paired,
                name: bus::text(d, "Name"),
                object_push: paired
                    && d.get("UUIDs")
                        .and_then(|v| v.get::<Vec<String>>())
                        .is_some_and(|ids| {
                            ids.iter().any(|id| {
                                id.eq_ignore_ascii_case("00001105-0000-1000-8000-00805f9b34fb")
                            })
                        }),
                alias: bus::text(d, "Alias"),
                icon: bus::text(d, "Icon"),
                address: bus::text(d, "Address"),
                trusted: bus::boolean(d, "Trusted"),
                rssi: if paired || connected {
                    None
                } else {
                    d.get("RSSI").and_then(|v| v.get())
                },
                battery: i
                    .get(BATTERY)
                    .and_then(|b| b.get("Percentage"))
                    .and_then(|v| v.get())
                    .filter(|v: &u8| *v <= 100),
                ..Default::default()
            });
        }
        self.prefs.fill(self, &mut list);
        list.sort_by_cached_key(|d| {
            (
                !d.connected,
                !d.paired,
                !d.preferences.favorite,
                d.display_name().is_none(),
                d.alias.to_lowercase(),
                d.path.clone(),
            )
        });
        list.truncate(128);
        self.modules.reconcile(self, &mut list);
        if adapters.is_empty() {
            self.scans.borrow_mut().clear();
            self.cancel_prompt();
            self.view.borrow_mut().pairing = None;
            self.stop_obex();
        }
        let mut v = self.view.borrow_mut();
        v.running = !self.owner.borrow().is_empty();
        v.powered = !adapters.is_empty();
        v.discovering = !self.scans.borrow().is_empty();
        for d in &list {
            let threshold = d.preferences.threshold.unwrap_or(15);
            if d.connected
                && threshold > 0
                && let Some(old) = v.devices.iter().find(|o| o.path == d.path && o.connected)
            {
                let previous = old.batteries();
                if let Some(part) = d.batteries().into_iter().find(|b| {
                    b.percent <= threshold
                        && previous
                            .iter()
                            .any(|p| p.id == b.id && p.percent > threshold)
                }) {
                    self.notice(
                        crate::mark("Low Bluetooth battery"),
                        &format!(
                            "{} · {} {}%",
                            d.display_name().unwrap_or(crate::mark("Bluetooth device")),
                            part.label,
                            part.percent
                        ),
                    );
                }
            }
        }
        v.devices = list;
        (self.emit)(v.clone());
    }
    async fn call(
        &self,
        path: &str,
        iface: &str,
        method: &str,
        params: Option<&glib::Variant>,
    ) -> Result<()> {
        let owner = self.owner.borrow().clone();
        if owner.is_empty() {
            return Err(crate::mark("Bluetooth is off").into());
        }
        bus::call(&self.bus, &owner, path, iface, method, params)
            .await
            .map(|_| ())
    }
    async fn set(&self, path: &str, iface: &str, key: &str, v: glib::Variant) -> Result<()> {
        self.call(path, PROPS, "Set", Some(&(iface, key, v).to_variant()))
            .await
    }
    async fn stop_scan(self: &Rc<Self>) {
        self.scan_epoch.set(self.scan_epoch.get() + 1);
        let scans = self.scans.take();
        self.render();
        for p in scans {
            let _ = self.call(&p, ADAPTER, "StopDiscovery", None).await;
        }
    }
    pub async fn execute(self: &Rc<Self>, action: &Action) -> Result<()> {
        match action {
            Action::BluetoothPower { enabled } => {
                for p in self.adapters(false) {
                    self.set(&p, ADAPTER, "Powered", enabled.to_variant())
                        .await?;
                }
            }
            Action::BluetoothScan {} => {
                if !self.view.borrow().powered {
                    return Err(crate::mark("Turn Bluetooth on before scanning").into());
                }
                let generation = self.scan_epoch.get() + 1;
                self.scan_epoch.set(generation);
                let mut failure = None;
                for p in self.adapters(true) {
                    if self.scans.borrow().contains(&p) {
                        continue;
                    }
                    match self.call(&p, ADAPTER, "StartDiscovery", None).await {
                        Ok(()) if self.scan_epoch.get() == generation => {
                            self.scans.borrow_mut().insert(p);
                        }
                        Ok(()) => {
                            let _ = self.call(&p, ADAPTER, "StopDiscovery", None).await;
                        }
                        Err(e) => failure = Some(e),
                    }
                }
                if self.scans.borrow().is_empty() {
                    return Err(failure.unwrap_or(crate::mark("Scan cancelled").into()));
                }
                self.render();
                let weak = Rc::downgrade(self);
                glib::timeout_add_local_once(Duration::from_secs(30), move || {
                    if let Some(this) = weak.upgrade()
                        && this.scan_epoch.get() == generation
                    {
                        glib::MainContext::default().spawn_local(async move {
                            this.stop_scan().await;
                        });
                    }
                });
            }
            Action::BluetoothStopScan {} => self.stop_scan().await,
            Action::BluetoothReply { id, answer } => self.reply(*id, answer.as_deref())?,
            Action::BluetoothCancelPair {} => {
                self.cancel_prompt();
                let path = self
                    .view
                    .borrow()
                    .pairing
                    .clone()
                    .ok_or(crate::mark("No pending pairing"))?;
                self.call(&path, DEVICE, "CancelPairing", None).await?;
            }
            Action::BluetoothReceive { .. }
            | Action::BluetoothTransfer { .. }
            | Action::BluetoothSend { .. } => return self.transfer(action).await,
            Action::BluetoothPair { device }
            | Action::BluetoothUnpair { device }
            | Action::BluetoothConnect { device }
            | Action::BluetoothDisconnect { device }
            | Action::BluetoothRename { device, .. }
            | Action::BluetoothRefresh { device }
            | Action::BluetoothUnlock { device, .. }
            | Action::BluetoothPreferences { device, .. }
            | Action::BluetoothPreset { device, .. }
            | Action::BluetoothAlerts { device, .. }
            | Action::BluetoothControl { device, .. }
            | Action::BluetoothTrust { device, .. } => {
                validate::bluetooth_device(device)?;
                let dev = self
                    .view
                    .borrow()
                    .devices
                    .iter()
                    .find(|d| d.path == *device)
                    .cloned()
                    .ok_or(crate::mark("Bluetooth device is no longer available"))?;
                match action {
                    Action::BluetoothPair { .. } => {
                        if self.view.borrow().pairing.is_some() {
                            return Err(crate::mark("Another pairing is in progress").into());
                        }
                        self.view.borrow_mut().pairing = Some(device.clone());
                        self.stop_scan().await;
                        let result = self.call(device, DEVICE, "Pair", None).await;
                        self.cancel_prompt();
                        self.view.borrow_mut().pairing = None;
                        self.render();
                        result?;
                    }
                    Action::BluetoothUnpair { .. } => {
                        let (parent, _) = device
                            .rsplit_once('/')
                            .ok_or(crate::mark("Invalid Bluetooth device"))?;
                        let p = ObjectPath::try_from(device.as_str())
                            .map_err(|_| crate::mark("Invalid device"))?;
                        self.call(parent, ADAPTER, "RemoveDevice", Some(&(p,).to_variant()))
                            .await?;
                        self.modules.forget(&dev);
                        self.prefs.forget(&dev)?;
                    }
                    Action::BluetoothConnect { .. } => {
                        self.call(device, DEVICE, "Connect", None).await?
                    }
                    Action::BluetoothDisconnect { .. } => {
                        self.call(device, DEVICE, "Disconnect", None).await?
                    }
                    Action::BluetoothTrust { enabled, .. } => {
                        self.set(device, DEVICE, "Trusted", enabled.to_variant())
                            .await?
                    }
                    Action::BluetoothRename { alias, .. } => {
                        if alias.len() > 128 || alias.chars().any(char::is_control) {
                            return Err(crate::mark("Invalid device name").into());
                        }
                        self.set(device, DEVICE, "Alias", alias.trim().to_variant())
                            .await?;
                    }
                    Action::BluetoothRefresh { .. } => self.modules.probe(self, &dev)?,
                    Action::BluetoothUnlock { key, remember, .. } => {
                        self.modules.unlock(self, &dev, key, *remember)?
                    }
                    Action::BluetoothPreferences { preferences, .. } => {
                        modules::mac(&dev.address)?;
                        self.prefs.save(&dev, preferences)?;
                        if dev.preferences.sensor_history && !preferences.sensor_history {
                            let _ = fs::remove_file(modules::sensor_history(&dev));
                        }
                        if dev.preferences.step_history && !preferences.step_history {
                            let _ = fs::remove_file(modules::history(&dev));
                        }
                    }
                    Action::BluetoothPreset { name, .. } => {
                        self.modules.preset(self, &dev, name)?
                    }
                    Action::BluetoothAlerts { alerts, .. } => self.modules.alerts(&dev, alerts)?,
                    Action::BluetoothControl { id, value, .. } => {
                        self.modules.set(self, &dev, id, value)?
                    }
                    _ => unreachable!(),
                }
                self.render();
            }
            _ => return Err(crate::mark("Unknown Bluetooth operation").into()),
        }
        Ok(())
    }
}

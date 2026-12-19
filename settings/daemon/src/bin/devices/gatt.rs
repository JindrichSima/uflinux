//! BlueZ owns the ATT connection. Never scan or reconnect from a helper.
use super::*;
use glib::variant::{ObjectPath, ToVariant};
use settings_core::bus::{self, Properties};
use std::collections::HashMap;
const CHAR: &str = "org.bluez.GattCharacteristic1";
type Objects = HashMap<ObjectPath, HashMap<String, Properties>>;
const SERVICE: &str = "org.bluez.GattService1";
type Characteristics = HashMap<String, (String, Vec<String>)>;

fn short(uuid: &str) -> &str {
    uuid.strip_suffix("-0000-1000-8000-00805f9b34fb")
        .and_then(|s| s.strip_prefix("0000"))
        .unwrap_or(uuid)
}

fn expected_service(id: &str) -> Option<&'static str> {
    Some(match id {
        "2a46" => "1811",
        "2a37" => "180d",
        "2a53" => "1814",
        "00030001-78fc-48fe-8e23-433b3a1942d0" => "00030000-78fc-48fe-8e23-433b3a1942d0",
        "2a06" => "1802",
        "2a2b" => "1805",
        "2a24" | "2a26" | "2a27" | "2a28" | "2a29" => "180a",
        "ff13" | "ff14" => "ff12",
        "0008" => "a001",
        "6217ff4d-91bb-91d0-7e2a-7cd3bda8a1f3" => "6217ff4b-fb31-1140-ad5a-a45545d7ecf3",
        "65786365-6c70-6f69-6e74-2e636f6d0001" | "65786365-6c70-6f69-6e74-2e636f6d0002" => {
            "65786365-6c70-6f69-6e74-2e636f6d0000"
        }
        _ => return None,
    })
}

// Resolve parent service objects once. Never let iteration order pick a
// writable endpoint if the device exposes two plausible characteristics.
fn characteristics(objects: &Objects, device: &str) -> Characteristics {
    let mut chars = HashMap::new();
    let mut ambiguous = std::collections::HashSet::new();
    let prefix = format!("{device}/");
    for (p, i) in objects {
        let Some(c) = i.get(CHAR) else { continue };
        let Some(parent) = c.get("Service").and_then(|v| v.get::<ObjectPath>()) else {
            continue;
        };
        if !parent.starts_with(&prefix) || p.rsplit_once('/').map(|v| v.0) != Some(parent.as_str())
        {
            continue;
        }
        let Some(service) = objects.get(&parent).and_then(|i| i.get(SERVICE)) else {
            continue;
        };
        if service
            .get("Device")
            .and_then(|v| v.get::<ObjectPath>())
            .is_none_or(|d| d.as_str() != device)
        {
            continue;
        }
        let uuid = bus::text(c, "UUID").to_ascii_lowercase();
        let id = short(&uuid);
        let service_uuid = bus::text(service, "UUID").to_ascii_lowercase();
        if id.is_empty()
            || service_uuid.is_empty()
            || expected_service(id).is_some_and(|s| s != short(&service_uuid))
        {
            continue;
        }
        let flags = c.get("Flags").and_then(|v| v.get()).unwrap_or_default();
        if chars
            .insert(id.to_owned(), (p.to_string(), flags))
            .is_some()
        {
            ambiguous.insert(id.to_owned());
        }
    }
    for id in ambiguous {
        chars.remove(&id);
    }
    chars
}

pub(super) struct Gatt {
    pub(super) bus: gio::DBusConnection,
    pub(super) chars: Characteristics,
}
impl Gatt {
    fn open(device: &str) -> Result<Self> {
        let bus = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE)?;
        let (objects,) = bus
            .call_sync(
                Some("org.bluez"),
                "/",
                "org.freedesktop.DBus.ObjectManager",
                "GetManagedObjects",
                None,
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                1500,
                gio::Cancellable::NONE,
            )?
            .get::<(Objects,)>()
            .ok_or(crate::mark("Malformed GATT tree"))?;
        let chars = characteristics(&objects, device);
        if chars.is_empty() {
            return Err(Failure::MissingService.into());
        }
        Ok(Self { bus, chars })
    }
    pub(super) fn has(&self, id: &str, flag: &str) -> bool {
        self.chars
            .get(id)
            .is_some_and(|(_, flags)| flags.iter().any(|f| f == flag))
    }
    pub(super) fn call(
        &self,
        id: &str,
        method: &str,
        args: Option<&glib::Variant>,
    ) -> Result<glib::Variant> {
        let (path, _) = self.chars.get(id).ok_or(Failure::MissingCharacteristic)?;
        if method == "StartNotify" && !self.has(id, "notify") && !self.has(id, "indicate") {
            return Err(Failure::MissingCharacteristic.into());
        }
        Ok(self.bus.call_sync(
            Some("org.bluez"),
            path,
            CHAR,
            method,
            args,
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            1200,
            gio::Cancellable::NONE,
        )?)
    }
    pub(super) fn read(&self, id: &str) -> Option<Vec<u8>> {
        if !self.has(id, "read") {
            return None;
        }
        Some(
            self.call(id, "ReadValue", Some(&(Properties::new(),).to_variant()))
                .ok()?
                .get::<(Vec<u8>,)>()?
                .0,
        )
    }
    pub(super) fn writable(&self, id: &str) -> bool {
        self.has(id, "write") || self.has(id, "write-without-response")
    }
    pub(super) fn write(&self, id: &str, data: &[u8]) -> Result<()> {
        if !self.writable(id) {
            return Err(Failure::MissingCharacteristic.into());
        }
        let mut options = Properties::new();
        options.insert(
            "type".into(),
            if self.has(id, "write") {
                "request"
            } else {
                "command"
            }
            .to_variant(),
        );
        self.call(id, "WriteValue", Some(&(data, options).to_variant()))?;
        Ok(())
    }
    fn query(
        &self,
        rx: &str,
        tx: &str,
        commands: &[&[u8]],
        parse: fn(&[u8]) -> Option<u8>,
    ) -> Result<u8> {
        let path = &self.chars.get(rx).ok_or(Failure::MissingCharacteristic)?.0;
        let target = &self.chars.get(tx).ok_or(Failure::MissingCharacteristic)?.0;
        if !self.writable(tx)
            || path.rsplit_once('/').map(|p| p.0) != target.rsplit_once('/').map(|p| p.0)
        {
            return Err(Failure::MissingCharacteristic.into());
        }
        let (sender, receiver) = async_channel::bounded(1);
        let _sub = self.bus.subscribe_to_signal(
            Some("org.bluez"),
            Some("org.freedesktop.DBus.Properties"),
            Some("PropertiesChanged"),
            Some(path),
            Some(CHAR),
            gio::DBusSignalFlags::NONE,
            move |s| {
                if let Some((_, props, _)) = s.parameters.get::<(String, Properties, Vec<String>)>()
                    && let Some(bytes) = props.get("Value").and_then(|v| v.get::<Vec<u8>>())
                    && let Some(v) = parse(&bytes)
                {
                    let _ = sender.try_send(v);
                }
            },
        );
        self.call(rx, "StartNotify", None)?;
        for cmd in commands {
            self.write(tx, cmd)?;
        }
        let v = glib::MainContext::default()
            .block_on(glib::future_with_timeout(
                std::time::Duration::from_secs(2),
                receiver.recv(),
            ))
            .map_err(|_| Failure::ResponseTimeout)?
            .map_err(|_| Failure::IncompatibleResponse)?;
        Ok(v)
    }
}
fn preset(packet: &[u8]) -> Option<u8> {
    let mut p = match packet {
        [81, 88, 87, 0x27 | 0x28, 2, rest @ ..] => rest,
        _ => return None,
    };
    while let [tag, len, rest @ ..] = p {
        let value = rest.get(..*len as usize)?;
        if *tag == 4 {
            return value.first().copied();
        }
        p = &rest[*len as usize..];
    }
    None
}
fn jbl(p: &[u8]) -> Option<u8> {
    match p {
        [0xaa, 0x12, 3..=255, _, 0x44, b, ..] if b & 127 <= 100 => Some(b & 127),
        _ => None,
    }
}
fn alert(text: &str) -> Vec<u8> {
    let mut data = vec![0, 1];
    for c in text.chars() {
        if data.len() + c.len_utf8() > 20 {
            break;
        }
        data.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes())
    }
    data
}
const PINE_STEPS: &str = "00030001-78fc-48fe-8e23-433b3a1942d0";
fn supports_activity(profile: &str) -> bool {
    matches!(
        profile,
        "pinetime"
            | "huami"
            | "band"
            | "casio"
            | "swr12"
            | "withings"
            | "garmin"
            | "polar"
            | "fossil"
    )
}
fn heart_rate(p: &[u8]) -> Option<u16> {
    let flags = *p.first()?;
    if flags & 0xe0 != 0 || flags & 6 == 4 {
        return None;
    }
    let wide = flags & 1 != 0;
    let base = 2 + usize::from(wide) + 2 * usize::from(flags & 8 != 0);
    let extra = p.len().checked_sub(base)?;
    if (flags & 16 == 0 && extra != 0) || (flags & 16 != 0 && (extra < 2 || extra % 2 != 0)) {
        return None;
    }
    let n = if wide {
        u16::from_le_bytes([p[1], p[2]])
    } else {
        p[1] as u16
    };
    (n != 0).then_some(n)
}
fn running(p: &[u8]) -> Option<(u32, u8)> {
    let flags = *p.first()?;
    if flags & 0xf8 != 0
        || p.len() != 4 + 2 * usize::from(flags & 1 != 0) + 4 * usize::from(flags & 2 != 0)
    {
        return None;
    }
    let speed = u16::from_le_bytes([p[1], p[2]]) as u32;
    Some(((speed * 100 + 128) / 256, p[3]))
}
impl Gatt {
    fn readable_sensor(&self, key: &str) -> bool {
        self.has(key, "read") || self.has(key, "notify") || self.has(key, "indicate")
    }
    // One fresh sample per request, scoped to this characteristic. Drop the
    // notification registration on success, malformed data or timeout.
    fn sample(&self, key: &str) -> Option<Vec<u8>> {
        if let Some(data) = self.read(key) {
            return Some(data);
        }
        let path = &self.chars.get(key)?.0;
        let (send, recv) = async_channel::bounded(1);
        let _subscription = self.bus.subscribe_to_signal(
            Some("org.bluez"),
            Some("org.freedesktop.DBus.Properties"),
            Some("PropertiesChanged"),
            Some(path),
            Some(CHAR),
            gio::DBusSignalFlags::NONE,
            move |s| {
                if let Some((_, properties, _)) =
                    s.parameters.get::<(String, Properties, Vec<String>)>()
                    && let Some(data) = properties.get("Value").and_then(|v| v.get::<Vec<u8>>())
                    && data.len() <= 512
                {
                    let _ = send.try_send(data);
                }
            },
        );
        self.call(key, "StartNotify", None).ok()?;
        let data = glib::MainContext::default().block_on(glib::future_with_timeout(
            std::time::Duration::from_secs(2),
            recv.recv(),
        ));
        let _ = self.call(key, "StopNotify", None);
        data.ok()?.ok()
    }
    fn activity(&self, profile: &str) -> Result<Vec<Control>> {
        if !supports_activity(profile) {
            return Err(crate::mark("Unsupported sensor").into());
        }
        let mut out = vec![];
        let steps = match profile {
            "pinetime" => self
                .read(PINE_STEPS)
                .and_then(|v| v.try_into().ok())
                .map(u32::from_le_bytes),
            "huami" => self
                .read(super::huami::STEPS)
                .filter(|v| v.len() == 13)
                .map(|v| u16::from_le_bytes([v[1], v[2]]) as u32),
            _ => None,
        };
        if let Some(n) = steps {
            out.push(info("steps", "Steps today", n));
        }
        if let Some(n) = self.sample("2a37").and_then(|p| heart_rate(&p)) {
            out.push(info("pulse", "Heart rate", n));
        }
        if let Some((speed, cadence)) = self.sample("2a53").and_then(|p| running(&p)) {
            out.push(info("speed", "Speed", speed));
            out.push(info("cadence", "Cadence", cadence));
        }
        if out.is_empty() {
            return Err(Failure::InvalidStatus.into());
        }
        Ok(out)
    }
}
pub(super) fn execute(r: &Request) -> Result<Vec<Control>> {
    let g = Gatt::open(&r.device)?;
    let mut controls = vec![];
    if r.op == "activity" {
        return g.activity(&r.profile);
    }
    if supports_activity(&r.profile) && (g.readable_sensor("2a37") || g.readable_sensor("2a53")) {
        controls.push(info("sensors", "Live sensors", "Available"));
    }
    if r.op == "notify" {
        g.write("2a46", &alert(&r.value))?;
        return Ok(controls);
    }
    const FOSSIL: &str = "3dda0002-957f-7d4a-34a6-74696673696d";
    if r.profile == "fossil"
        && g.writable(FOSSIL)
        && let Ok(status) = g.query(FOSSIL, FOSSIL, &[&[1, 22]], |p| match p {
            [3, 22, status] => Some(*status),
            _ => None,
        })
    {
        controls.push(info(
            "pairing",
            "Watch pairing",
            if status == 1 {
                crate::mark("Confirmed")
            } else {
                crate::mark("Incomplete")
            },
        ));
    }
    // Proprietary encrypted activity services can coexist with readable
    // device information. Report only the endpoints the watch actually exports.
    if r.profile == "garmin" {
        let channels = g
            .chars
            .keys()
            .filter(|s| s.starts_with("6a4e28") && s.ends_with("-667b-11e3-949a-0800200c9a66"))
            .count();
        if channels > 0 {
            controls.push(info(
                "gfdi",
                "Garmin data link",
                format!("Multi-link · {channels} endpoints"),
            ))
        } else if g.writable("6a4e4c80-667b-11e3-949a-0800200c9a66") {
            controls.push(info("gfdi", "Garmin data link", "GFDI v1"))
        } else if g.writable("df334c80-e6a7-d082-274d-78fc66f85e16") {
            controls.push(info("gfdi", "Garmin data link", "GFDI v0"))
        }
    }
    if r.profile == "band" {
        for (rx, tx, name) in [
            ("fe02", "fe01", "Huawei"),
            (
                "a563d757-b216-48bc-8a0f-e8dde1f916aa",
                "2a5fc8bd-3de4-43cb-9449-354bcdeccc70",
                "Honor",
            ),
            ("005e", "005f", "Xiaomi BLE v2"),
            ("0051", "0052", "Xiaomi BLE"),
            (
                "16186f01-0000-1000-8000-00807f9b34fb",
                "16186f02-0000-1000-8000-00807f9b34fb",
                "Xiaomi BLE",
            ),
        ] {
            if g.chars.contains_key(rx) && g.chars.contains_key(tx) {
                controls.push(info("transport", "Watch connection", name));
                break;
            }
        }
    }
    if r.profile == "huami" {
        super::huami::controls(&g, r, &mut controls)?
    }
    if r.profile == "bw" && g.writable("ada50ce9-67b8-4a97-9d8e-37e1d083156c") {
        let set = [
            7,
            11,
            0x92,
            2,
            3,
            1,
            0,
            if r.value == "ANC" { 3 } else { 1 },
        ];
        let mut cmds: Vec<&[u8]> = vec![];
        if r.op == "set" {
            cmds.push(&set)
        }
        cmds.push(&[4, 11, 0x12, 1, 3]);
        let mode = g.query(
            "cb909093-3559-4b0c-9a7f-3f1773122fdc",
            "ada50ce9-67b8-4a97-9d8e-37e1d083156c",
            &cmds,
            |p| match p {
                [12, 0x92, 1, 3, 0, 0, 1, 0, v @ (1 | 3)] => Some(*v),
                _ => None,
            },
        )?;
        controls.push(control(
            "noise",
            "Noise control",
            if mode == 3 { "ANC" } else { "Off" },
            &["Off", "ANC"],
        ));
    }
    const POLAR: &str = "6217ff4d-91bb-91d0-7e2a-7cd3bda8a1f3";
    if r.profile == "polar" && g.writable(POLAR) {
        let set = [8, u8::from(r.value == "On")];
        let mut cmds: Vec<&[u8]> = vec![];
        if r.op == "set" {
            cmds.push(&set)
        }
        cmds.push(&[9]);
        let enabled = g.query(POLAR, POLAR, &cmds, |p| match p {
            [240, 9, 1, v] => Some(*v),
            _ => None,
        })?;
        controls.push(control(
            "dual",
            "Dual connection",
            if enabled == 1 { "On" } else { "Off" },
            &["Off", "On"],
        ));
    }
    const SONY: &str = "00000208-37cb-11e3-8682-0002a5d5c51b";
    if r.profile == "swr12" && g.writable(SONY) {
        if r.op == "set" && r.id == "stamina" {
            g.write(SONY, &[17, u8::from(r.value == "On"), 0])?
        }
        controls.push(control("stamina", "Stamina mode", "", &["Off", "On"]));
    }
    const SCANWATCH: &str = "00000024-5749-5448-005d-000000000000";
    if r.profile == "withings"
        && g.writable(SCANWATCH)
        && let Ok(level) = g.query(SCANWATCH, SCANWATCH, &[&[1, 5, 4, 0, 0]], |p| match p {
            [1, kind, 4, _, _, 5, 4, 0, 6, v, ..] if kind & 63 == 5 && *v <= 100 => Some(*v),
            _ => None,
        })
    {
        controls.push(info("watch", "Watch battery", format!("{level}%")));
    }
    if r.profile == "charge" {
        let level = g.query(
            "65786365-6c70-6f69-6e74-2e636f6d0001",
            "65786365-6c70-6f69-6e74-2e636f6d0002",
            &[&[0xaa, 0x11, 0]],
            jbl,
        )?;
        controls.push(info("speaker", "Speaker battery", format!("{level}%")));
    }
    if r.profile == "fairbuds" {
        let choices = [
            crate::mark("Main"),
            crate::mark("Bass Boost"),
            crate::mark("Flat"),
        ];
        let values = [0, 2, 3];
        let mut cmds: Vec<&[u8]> = vec![];
        let write;
        if r.op == "set" {
            let i = choices
                .iter()
                .position(|v| *v == r.value)
                .ok_or(crate::mark("Unknown preset"))?;
            write = [81, 88, 87, 16, 1, 1, values[i]];
            cmds.push(&write);
        }
        cmds.push(&[81, 88, 87, 0x27, 1, 1, 4]);
        let v = g.query("ff13", "ff14", &cmds, preset)?;
        let value = values
            .iter()
            .position(|i| *i == v)
            .map(|i| choices[i])
            .unwrap_or(crate::mark("Custom"));
        controls.push(control("eq", "Equalizer", value, &choices));
    }
    if r.profile == "qcy"
        && let Some(p) = g.read("0008")
    {
        for ((key, label), b) in [
            ("left", crate::mark("Left")),
            ("right", crate::mark("Right")),
            ("case", crate::mark("Case")),
        ]
        .into_iter()
        .zip(p)
        {
            if (1..=100).contains(&(b & 127)) {
                controls.push(info(key, label, format!("{}%", b & 127)));
            }
        }
    }
    if r.profile == "pinetime" && g.has(PINE_STEPS, "read") {
        controls.push(info("activity", "Steps today", "Available"));
    }
    if matches!(
        r.profile.as_str(),
        "huami"
            | "pinetime"
            | "band"
            | "casio"
            | "garmin"
            | "swr12"
            | "pebble"
            | "fossil"
            | "withings"
    ) {
        if g.writable("2a46") {
            controls.push(info(
                "alerts",
                "Watch notifications",
                crate::mark("Supported"),
            ))
        }
        if g.writable("2a06") {
            if r.op == "set" && r.id == "find" {
                g.write(
                    "2a06",
                    &[if r.value == crate::mark("Ring") { 2 } else { 0 }],
                )?;
            }
            controls.push(control(
                "find",
                "Find device",
                "",
                &[crate::mark("Ring"), crate::mark("Stop")],
            ));
        }
    }
    if r.profile == "casio" && g.writable("2a2b") {
        if r.op == "set" && r.id == "clock" {
            let time = glib::DateTime::now_local()?;
            let [lo, hi] = (time.year() as u16).to_le_bytes();
            g.write(
                "2a2b",
                &[
                    lo,
                    hi,
                    time.month() as u8,
                    time.day_of_month() as u8,
                    time.hour() as u8,
                    time.minute() as u8,
                    time.second() as u8,
                    time.day_of_week() as u8,
                    0,
                    1,
                ],
            )?;
        }
        controls.push(control("clock", "Watch time", "", &[crate::mark("Sync")]));
    }
    for (uuid, id, label) in [
        ("2a26", "firmware", "Firmware"),
        ("2a28", "software", "Software"),
        ("2a27", "hardware", "Hardware"),
        ("2a24", "model", crate::mark("Model")),
        ("2a29", "manufacturer", crate::mark("Manufacturer")),
    ] {
        if let Some(bytes) = g.read(uuid)
            && let Ok(s) = String::from_utf8(bytes)
        {
            let s = s.trim_matches(char::is_control).trim();
            if !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control) {
                controls.push(info(id, label, s))
            }
        }
    }
    if controls.is_empty() {
        return Err(Failure::MissingCharacteristic.into());
    }
    Ok(controls)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn add_endpoint(objects: &mut Objects, device: &str, index: u8, uuid: &str) {
        let path = ObjectPath::try_from(format!("{device}/service{index}")).unwrap();
        let mut service = Properties::new();
        service.insert(
            "Device".into(),
            ObjectPath::try_from(device).unwrap().to_variant(),
        );
        service.insert(
            "UUID".into(),
            format!("0000{uuid}-0000-1000-8000-00805f9b34fb").to_variant(),
        );
        objects.insert(path.clone(), HashMap::from([(SERVICE.into(), service)]));
        let mut props = Properties::new();
        props.insert("Service".into(), path.to_variant());
        props.insert(
            "UUID".into(),
            "00002a06-0000-1000-8000-00805f9b34fb".to_variant(),
        );
        props.insert("Flags".into(), vec!["write"].to_variant());
        objects.insert(
            ObjectPath::try_from(format!("{}/char1", path.as_str())).unwrap(),
            HashMap::from([(CHAR.into(), props)]),
        );
    }
    #[test]
    fn isolate_services_and_ignore_duplicates() {
        let mut objects = Objects::new();
        add_endpoint(&mut objects, "/dev1", 1, "1803"); // Link Loss also has Alert Level.
        add_endpoint(&mut objects, "/dev2", 2, "1802");
        assert!(characteristics(&objects, "/dev1").is_empty());
        add_endpoint(&mut objects, "/dev1", 3, "1802");
        assert_eq!(
            characteristics(&objects, "/dev1")["2a06"].0,
            "/dev1/service3/char1"
        );
        add_endpoint(&mut objects, "/dev1", 4, "1802");
        assert!(characteristics(&objects, "/dev1").is_empty());
    }
    #[test]
    fn measurements() {
        assert_eq!(heart_rate(&[6, 72]), Some(72));
        assert_eq!(heart_rate(&[4, 72]), None);
        assert_eq!(heart_rate(&[1, 10, 1]), Some(266));
        assert_eq!(heart_rate(&[16, 80, 1]), None);
        assert_eq!(heart_rate(&[16, 80, 0, 4]), Some(80));
        assert_eq!(running(&[0, 128, 1, 86]), Some((150, 86)));
        assert_eq!(running(&[1, 128, 1, 86]), None);
    }
    #[test]
    fn replies() {
        assert_eq!(preset(&[81, 88, 87, 39, 2, 1, 2, 45, 46, 4, 1, 3]), Some(3));
        assert_eq!(preset(&[81, 88, 87, 39, 2, 4, 10, 3]), None);
        assert_eq!(jbl(&[170, 18, 3, 1, 68, 170]), Some(42));
        assert_eq!(alert("12345678901234567€").len(), 19);
    }
}

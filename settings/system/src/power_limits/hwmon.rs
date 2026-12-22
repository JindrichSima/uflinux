use super::*;

pub fn discover(sys: &Path) -> Vec<Device> {
    let mut devices = Vec::new();
    for monitor in entries(&sys.join("class/hwmon")) {
        let Ok(path) = monitor.canonicalize() else {
            continue;
        };
        if !path.starts_with(sys.join("devices")) {
            continue;
        }
        let Some(name) = fs::read_to_string(monitor.join("name")).ok() else {
            continue;
        };
        let name = name.trim();
        let physical = monitor
            .join("device")
            .canonicalize()
            .ok()
            .filter(|device| device.starts_with(sys.join("devices")));
        let path = physical.as_deref().unwrap_or(&path);
        let class = fs::read_to_string(path.join("class")).unwrap_or_default();
        let driver = path.join("driver").read_link().ok();
        if driver
            .as_deref()
            .and_then(Path::file_name)
            .is_some_and(|driver| driver == "nvidia")
        {
            continue;
        }
        let has_slow_ppt = name == "amdgpu"
            && fs::read_to_string(monitor.join("power2_label"))
                .is_ok_and(|label| label.trim() == "slowPPT");
        for cap in entries(&monitor) {
            let Some(channel) = cap
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix("power")?.strip_suffix("_cap"))
                .filter(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
            else {
                continue;
            };
            if (has_slow_ppt && channel == "1") || !writable(&cap) {
                continue;
            }
            let read = |suffix| number(&monitor.join(format!("power{channel}_cap_{suffix}")));
            let (Some(current), Some(minimum), Some(maximum)) =
                (number(&cap), read("min"), read("max"))
            else {
                continue;
            };
            let kind = if has_slow_ppt && channel == "2" {
                Kind::Cpu
            } else if name == "amdgpu" || class.trim().starts_with("0x03") {
                Kind::Gpu
            } else {
                Kind::Other
            };
            let label = if kind == Kind::Cpu {
                "APU".into()
            } else if let Some(slot) = path
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|_| kind == Kind::Gpu && class.trim().starts_with("0x03"))
            {
                format!("{name} · {slot}")
            } else {
                name.into()
            };
            let label = if channel == "1" || kind == Kind::Cpu {
                label
            } else {
                format!("{label} · {channel}")
            };
            let default =
                read("default").filter(|value| *value > 0 && (minimum..=maximum).contains(value));
            let Ok(cap) = cap.canonicalize() else {
                continue;
            };
            if !cap.starts_with(sys.join("devices")) {
                continue;
            }
            if let Some(device) = Device::new(
                device_id("hwmon", path, channel),
                kind,
                label,
                current,
                (minimum.max(WATT), maximum),
                default,
                Backend::Sysfs {
                    path: cap,
                    tolerance_uw: WATT - 1,
                },
            ) {
                devices.push(device);
            }
        }
    }
    devices
}

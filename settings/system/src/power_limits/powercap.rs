use super::*;
use std::collections::BTreeSet;

pub fn discover(sys: &Path, originals: &BTreeMap<String, u64>) -> Vec<Device> {
    let class = sys.join("class/powercap");
    let mut packages = BTreeSet::new();
    let mut devices = Vec::new();
    // The same CPU package can be published by several Intel RAPL transports.
    for transport in ["intel-rapl", "intel-rapl-mmio", "intel-rapl-tpmi"] {
        let control = class.join(transport);
        if number(&control.join("enabled")) == Some(0) {
            continue;
        }
        let prefix = format!("{transport}:");
        for zone in entries(&control).chain(entries(&class)) {
            let Some(_) = zone
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix(&prefix))
                .filter(|index| !index.is_empty() && index.bytes().all(|c| c.is_ascii_digit()))
            else {
                continue;
            };
            let Ok(zone) = zone.canonicalize() else {
                continue;
            };
            if !zone.starts_with(sys.join("devices")) || number(&zone.join("enabled")) == Some(0) {
                continue;
            }
            let Ok(name) = fs::read_to_string(zone.join("name")) else {
                continue;
            };
            let Some(package) = name.trim().strip_prefix("package-").filter(|package| {
                package.split_once("-die-").map_or_else(
                    || package.parse::<u32>().is_ok(),
                    |(socket, die)| socket.parse::<u32>().is_ok() && die.parse::<u32>().is_ok(),
                )
            }) else {
                continue;
            };
            if packages.contains(package) {
                continue;
            }
            for constraint in entries(&zone) {
                let Some(number_str) = constraint
                    .file_name()
                    .and_then(|name| name.to_str())
                    .and_then(|name| name.strip_prefix("constraint_")?.strip_suffix("_name"))
                    .filter(|number| number.parse::<u32>().is_ok())
                else {
                    continue;
                };
                if !fs::read_to_string(&constraint).is_ok_and(|name| name.trim() == "long_term") {
                    continue;
                }
                let attr = |suffix| zone.join(format!("constraint_{number_str}_{suffix}"));
                let path = attr("power_limit_uw");
                if !writable(&path) {
                    continue;
                }
                let Some(current) = number(&path).filter(|value| *value > 0) else {
                    continue;
                };
                let id = format!("powercap:{transport}:{package}");
                let original = originals.get(&id).copied().unwrap_or(current);
                let minimum = number(&attr("min_power_uw"))
                    .filter(|value| *value > 0)
                    .unwrap_or_else(|| WATT.max(original / 2));
                let maximum = number(&attr("max_power_uw"))
                    .filter(|value| *value > 0)
                    .unwrap_or(original);
                if let Some(device) = Device::new(
                    id,
                    Kind::Cpu,
                    package.into(),
                    current,
                    (minimum, maximum),
                    None,
                    Backend::Sysfs {
                        path,
                        tolerance_uw: WATT - 1,
                    },
                ) {
                    packages.insert(package.to_owned());
                    devices.push(device);
                    break;
                }
            }
        }
    }
    devices
}

use super::*;

const PROGRAM: &str = "/usr/bin/nvidia-smi";
const QUERY: &str = "--query-gpu=uuid,pci.bus_id,power.limit,power.min_limit,power.max_limit,power.default_limit,name";
const FORMAT: &str = "--format=csv,noheader,nounits";

pub fn discover(sys: &Path) -> Vec<Device> {
    if !Path::new(PROGRAM).is_file()
        || !entries(&sys.join("bus/pci/drivers/nvidia")).any(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .and_then(pci_slot)
                .is_some()
        })
    {
        return Vec::new();
    }
    let Ok(output) = command(Path::new(PROGRAM), &[QUERY, FORMAT], false) else {
        return Vec::new();
    };
    output.lines().filter_map(|line| parse(sys, line)).collect()
}

fn pci_slot(raw: &str) -> Option<String> {
    let (domain, location) = raw.trim().split_once(':')?;
    let domain = u16::from_str_radix(domain, 16).ok()?;
    let (bus, device_function) = location.split_once(':')?;
    let (device, function) = device_function.split_once('.')?;
    if bus.len() != 2 || device.len() != 2 || function.len() != 1 {
        return None;
    }
    let bus = u8::from_str_radix(bus, 16).ok()?;
    let device = u8::from_str_radix(device, 16).ok()?;
    let function = u8::from_str_radix(function, 16).ok()?;
    (device <= 31 && function <= 7)
        .then(|| format!("{domain:04x}:{bus:02x}:{device:02x}.{function}"))
}

fn parse(sys: &Path, line: &str) -> Option<Device> {
    let mut fields = line.splitn(7, ',').map(str::trim);
    let uuid = fields.next()?;
    let suffix = uuid.strip_prefix("GPU-")?;
    if suffix.len() != 36 || !suffix.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-') {
        return None;
    }
    let slot = pci_slot(fields.next()?)?;
    let driver = sys
        .join("bus/pci/devices")
        .join(&slot)
        .join("driver")
        .read_link()
        .ok()?;
    if driver.file_name()?.to_str()? != "nvidia" {
        return None;
    }
    let current = watts(fields.next()?)?;
    let minimum = watts(fields.next()?)?.max(WATT);
    let maximum = watts(fields.next()?)?;
    let default = watts(fields.next()?).filter(|value| (minimum..=maximum).contains(value))?;
    let name = fields.next()?.trim_matches('"');
    Device::new(
        format!("nvidia:{uuid}"),
        Kind::Gpu,
        format!("{name} · {slot}"),
        current,
        (minimum, maximum),
        Some(default),
        Backend::Nvidia(uuid.into()),
    )
}

pub fn set(uuid: &str, value: u64) -> Result<u64> {
    let formatted = format!("{}.{:06}", value / WATT, value % WATT);
    command(
        Path::new(PROGRAM),
        &["--id", uuid, "--power-limit", &formatted],
        false,
    )?;
    let output = command(Path::new(PROGRAM), &["--id", uuid, QUERY, FORMAT], false)?;
    output
        .lines()
        .filter_map(|line| parse(Path::new("/sys"), line))
        .find(|device| device.limit.id.strip_prefix("nvidia:") == Some(uuid))
        .map(|device| device.limit.current_uw)
        .ok_or_else(|| crate::mark("Could not read back the power limit").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn ignores_unsupported_limits_and_requires_nvidia_binding() {
        let root = super::super::tests::Fixture::new();
        let card = root.path.join("bus/pci/devices/0000:01:00.0");
        fs::create_dir_all(&card).unwrap();
        let line = "GPU-12345678-9abc-def0-1234-56789abcdef0, 00000000:01:00.0, 65.50, 25.00, 110.00, 90.00, NVIDIA Card";
        assert!(parse(&root.path, line).is_none());
        symlink("../../drivers/nvidia", card.join("driver")).unwrap();
        let device = parse(&root.path, line).unwrap();
        assert_eq!(device.limit.current_uw, 65_500_000);
        assert_eq!(device.limit.max_uw, 90_000_000);
        assert!(parse(&root.path, &line.replace("25.00", "[N/A]")).is_none());
    }
}

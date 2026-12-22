use super::*;

fn program(sys: &Path) -> Option<&'static Path> {
    if !cfg!(target_arch = "x86_64") {
        return None;
    }
    let driver = sys.join("kernel/ryzen_smu_drv");
    let version = fs::read_to_string(driver.join("drv_version")).ok()?;
    // This is the compatibility check in the Alpine version of RyzenAdj.
    if version.trim().strip_prefix("0.1.")?.parse::<u32>().ok()? < 7
        || !driver.join("pm_table").is_file()
    {
        return None;
    }
    [
        Path::new("/usr/sbin/ryzenadj"),
        Path::new("/usr/bin/ryzenadj"),
    ]
    .into_iter()
    .find(|binary| binary.is_file())
}

fn slow_limit(info: &str) -> Option<u64> {
    info.lines()
        .filter_map(|line| {
            let mut fields = line.trim().strip_prefix('|')?.split('|').map(str::trim);
            (fields.next()? == "PPT LIMIT SLOW")
                .then(|| watts(fields.next()?))
                .flatten()
        })
        .find(|value| *value > 0)
}

pub fn discover(sys: &Path, originals: &BTreeMap<String, u64>) -> Option<Device> {
    let program = program(sys)?;
    let info = command(program, &["--info"], true).ok()?;
    let current = slow_limit(&info)?;
    let id = String::from("ryzen-smu:0");
    let original = originals.get(&id).copied().unwrap_or(current);
    Device::new(
        id,
        Kind::Cpu,
        "0".into(),
        current,
        (WATT.max(original / 2), original),
        None,
        Backend::RyzenSmu,
    )
}

pub fn set(value: u64) -> Result<u64> {
    let program =
        program(Path::new("/sys")).ok_or(crate::mark("The Ryzen SMU driver is unavailable"))?;
    let milliwatts = u32::try_from(value / 1_000)
        .map_err(|_| crate::mark("The requested power limit is outside the adjustable range"))?;
    let argument = format!("--slow-limit={milliwatts}");
    let info = command(program, &[&argument, "--info"], true)?;
    slow_limit(&info).ok_or_else(|| crate::mark("Could not read back the power limit").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_the_slow_limit_in_watts() {
        let info = "| PPT LIMIT FAST | 38.000 | fast-limit |\n| PPT LIMIT SLOW | 20.125 | slow-limit |\n| PPT VALUE SLOW | 1.000 | |";
        assert_eq!(slow_limit(info), Some(20_125_000));
        assert_eq!(slow_limit("| PPT LIMIT SLOW | nan | slow-limit |"), None);
    }
}

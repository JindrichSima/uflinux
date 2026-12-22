use super::*;
use settings_core::{NvidiaDriverSelection, NvidiaGpu, nvidia};

const PACKAGE_NVDRIVER: &str = "uflinux-nvdriver";
const CHECK_TIMEOUT: u64 = 20;

fn can_switch() -> bool {
    cfg!(target_arch = "x86_64") && !Path::new("/run/uflinux-live").exists()
}

fn eligible(gpus: &[NvidiaGpu]) -> bool {
    nvidia::nvdriver_compatible(
        gpus,
        &nvidia::read_denylist(Path::new(nvidia::NVDRIVER_PCI_IDS)),
    )
}

fn driver_boot(driver: NvidiaDriver) -> Option<DriverBoot> {
    match driver {
        NvidiaDriver::Nouveau => None,
        NvidiaDriver::Nvidia => Some(NVIDIA),
        NvidiaDriver::Nvdriver => Some(NVDRIVER),
    }
}

fn installed(driver: NvidiaDriver, database: &str) -> Option<String> {
    let package = match driver {
        NvidiaDriver::Nvidia => PACKAGE,
        NvidiaDriver::Nvdriver => PACKAGE_NVDRIVER,
        NvidiaDriver::Nouveau => return None,
    };
    apk_version(database, package)
}

pub(super) fn nvdriver_installed() -> bool {
    fs::read_to_string(APK_DB)
        .is_ok_and(|database| installed(NvidiaDriver::Nvdriver, &database).is_some())
}

fn selected(text: &str) -> NvidiaDriver {
    match text
        .lines()
        .map(str::trim_end)
        .find(|line| [NVIDIA.begin, NVDRIVER.begin].contains(line))
    {
        Some(marker) if marker == NVDRIVER.begin => NvidiaDriver::Nvdriver,
        Some(_) => NvidiaDriver::Nvidia,
        None => NvidiaDriver::Nouveau,
    }
}

fn inspect_menu() -> Result<String> {
    let _lock = boot::lock()?;
    let boot = boot::locate(false)?;
    let root = boot.root();
    let directory = layout(root).ok_or(crate::mark("No GRUB configuration was found"))?;
    fs::read_to_string(boot_config(root, directory)).map_err(|error| error.to_string())
}

fn running(gpus: &[NvidiaGpu]) -> Option<NvidiaDriver> {
    let devices = Path::new("/sys/bus/pci/devices");
    let mut bound = gpus.iter().filter_map(|gpu| {
        let link = fs::read_link(devices.join(&gpu.pci_address).join("driver")).ok()?;
        match link.file_name()?.to_str()? {
            "nouveau" => Some(NvidiaDriver::Nouveau),
            "nvidia" => Some(NvidiaDriver::Nvidia),
            "nvidia_rs" => Some(NvidiaDriver::Nvdriver),
            _ => None,
        }
    });
    let first = bound.next()?;
    bound.all(|driver| driver == first).then_some(first)
}

fn package_args(driver: NvidiaDriver) -> (&'static str, &'static str) {
    match driver {
        NvidiaDriver::Nvidia => (PACKAGE, PACKAGE_NVDRIVER),
        NvidiaDriver::Nvdriver => (PACKAGE_NVDRIVER, PACKAGE),
        NvidiaDriver::Nouveau => unreachable!("Nouveau has no driver package"),
    }
}

fn resolve_package(driver: NvidiaDriver) -> bool {
    let (wanted, replaced) = package_args(driver);
    command(
        APK,
        &[
            "--no-cache",
            "--timeout",
            "5",
            "add",
            "--simulate",
            wanted,
            &format!("!{replaced}"),
        ],
        CHECK_TIMEOUT,
    )
    .is_ok()
}

pub(super) fn status(
    database: Option<&str>,
    osrelease: Option<&str>,
) -> Option<NvidiaDriverSelection> {
    if !can_switch() {
        return None;
    }
    let gpus = scan_pci(Path::new("/sys"));
    let database = database?;
    let nvdriver_version = installed(NvidiaDriver::Nvdriver, database);
    let nvidia_installed = installed(NvidiaDriver::Nvidia, database).is_some();
    if gpus.is_empty() && nvdriver_version.is_none() && !nvidia_installed {
        return None;
    }
    let compatible = eligible(&gpus);
    let selected = match inspect_menu() {
        Ok(text) => selected(&text),
        Err(_) if nvdriver_version.is_some() => NvidiaDriver::Nvdriver,
        Err(_) if nvidia_installed => NvidiaDriver::Nvidia,
        Err(_) => NvidiaDriver::Nouveau,
    };
    let current_kernel = match osrelease.and_then(kernel_flavour).as_deref() {
        Some("nvidia") => NvidiaDriver::Nvidia,
        Some("nvdriver") => NvidiaDriver::Nvdriver,
        _ => NvidiaDriver::Nouveau,
    };
    let rebuilt = driver_boot(selected).is_some_and(|driver| {
        driver_abi(&Path::new(STAGING).join(driver.kernel), driver)
            .is_ok_and(|abi| osrelease.is_some_and(|running| running.trim() != abi))
    });
    Some(NvidiaDriverSelection {
        selected,
        running: running(&gpus),
        reboot_required: current_kernel != selected || rebuilt,
        nvdriver_compatible: compatible,
        nvdriver_available: compatible
            .then(|| nvdriver_version.is_some() || resolve_package(NvidiaDriver::Nvdriver)),
        nvdriver_version: nvdriver_version.as_deref().map(strip_revision),
    })
}

fn stock_default() -> Result<()> {
    let _lock = boot::lock()?;
    let boot = boot::locate(true)?;
    let root = boot.root();
    let directory = layout(root).ok_or(crate::mark("No GRUB configuration was found"))?;
    let path = boot_config(root, directory);
    let original = fs::read_to_string(&path).map_err(|error| error.to_string())?;
    let base = strip_block(&original);
    if stock_entry(&base, Kind::Grub).is_none() {
        return Err(
            crate::mark("The boot entries do not look like a UFlinux configuration").into(),
        );
    }
    validate_grub(&base)?;
    if base != original {
        write(&path, &base)?;
    }
    Ok(())
}

fn activate(driver: NvidiaDriver, unlock_targets: Option<&str>) -> Result<()> {
    let Some(driver) = driver_boot(driver) else {
        return Ok(());
    };
    let _lock = boot::lock()?;
    prepare_initramfs(&Path::new(STAGING).join(driver.initramfs), driver)?;
    let boot = boot::locate(true)?;
    install_at(boot.root(), driver, unlock_targets)
}

fn prune_boot(previous: NvidiaDriver) -> Result<()> {
    let Some(driver) = driver_boot(previous) else {
        return Ok(());
    };
    let _lock = boot::lock()?;
    let boot = boot::locate(true)?;
    let root = boot.root();
    let directory = layout(root).ok_or(crate::mark("No GRUB configuration was found"))?;
    let destination = root.join(directory);
    // APK owns these files when /boot is itself the GRUB directory.
    if destination != Path::new(STAGING) {
        for name in [driver.kernel, driver.initramfs] {
            let path = destination.join(name);
            if let Err(error) = fs::remove_file(&path)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                return Err(error.to_string());
            }
        }
    }
    Ok(())
}

fn packages(driver: NvidiaDriver, pin: Option<&str>) -> Result<()> {
    if driver == NvidiaDriver::Nouveau {
        return command(
            APK,
            &["--no-network", "del", PACKAGE, PACKAGE_NVDRIVER],
            REMOVE_TIMEOUT,
        )
        .map(|_| ());
    }
    let (wanted, replaced) = package_args(driver);
    let spec = pin.map_or_else(
        || wanted.to_string(),
        |version| format!("{wanted}={version}"),
    );
    command(
        APK,
        &["--no-cache", "add", &spec, &format!("!{replaced}")],
        INSTALL_TIMEOUT,
    )?;
    // The conflict is part of the one solver transaction that replaces the old
    // world entry. Remove that temporary constraint once the swap is committed.
    command(APK, &["--no-network", "del", replaced], REMOVE_TIMEOUT)?;
    if pin.is_some() {
        command(APK, &["--no-network", "add", wanted], REMOVE_TIMEOUT)?;
    }
    Ok(())
}

pub(super) fn select(driver: NvidiaDriver) -> Result<()> {
    if !can_switch() {
        return Err(
            crate::mark("Graphics driver switching requires an installed x86_64 system").into(),
        );
    }
    let _guard = acquired()?;
    let gpus = scan_pci(Path::new("/sys"));
    match driver {
        NvidiaDriver::Nvidia if gpus.is_empty() || !nvidia::all_compatible(&gpus) => {
            return Err(
                crate::mark("NVIDIA does not support every detected NVIDIA graphics card").into(),
            );
        }
        NvidiaDriver::Nvdriver if !eligible(&gpus) => {
            return Err(crate::mark(
                "NVDRIVER has not been qualified for every detected NVIDIA graphics card",
            )
            .into());
        }
        _ => (),
    }
    let original = inspect_menu()?;
    let previous = selected(&original);
    let database = fs::read_to_string(APK_DB)
        .map_err(|_| crate::mark("The package database is unreadable"))?;
    let previous_version = installed(previous, &database);
    let unlock_targets = unlock::existing_targets(&original);
    if driver != NvidiaDriver::Nouveau && !resolve_package(driver) {
        return Err(crate::mark(
            "The selected graphics driver is temporarily unavailable from the package repository",
        )
        .into());
    }
    // The old package can disappear during the package transaction. Make the
    // stock entry the default before that point and publish the new entry last.
    stock_default()?;
    let switched = packages(driver, None).and_then(|_| activate(driver, unlock_targets));
    if let Err(error) = switched {
        let now = fs::read_to_string(APK_DB).unwrap_or_default();
        let unchanged = match previous {
            NvidiaDriver::Nouveau => {
                installed(NvidiaDriver::Nvidia, &now).is_none()
                    && installed(NvidiaDriver::Nvdriver, &now).is_none()
            }
            _ => previous_version.is_some() && installed(previous, &now) == previous_version,
        };
        let restored = (if unchanged {
            Ok(())
        } else {
            packages(previous, previous_version.as_deref())
        })
        .and_then(|_| activate(previous, unlock_targets));
        return match restored {
            Ok(()) => Err(error),
            Err(failure) => Err(format!(
                "{error}. The stock boot entry is selected. Restoring the previous driver failed: {failure}"
            )),
        };
    }
    if previous != driver {
        // The new selection is committed. A stale copy on the ESP is harmless
        // and can be reclaimed on a later switch if the partition is busy.
        if let Err(error) = prune_boot(previous) {
            eprintln!("uflinux-settings-system: Could not remove old graphics boot files: {error}");
        }
    }
    Ok(())
}

/// The package trigger can run during a Settings transaction. In that case the
/// transaction holds the switch lock and will publish its own boot files.
pub(super) fn synchronize() -> Result<()> {
    if unsafe { libc::geteuid() } != 0 || !can_switch() {
        return Ok(());
    }
    let Ok(_guard) = acquired() else {
        return Ok(());
    };
    if selected(&inspect_menu()?) != NvidiaDriver::Nvdriver {
        return Ok(());
    }
    stock_default()?;
    if nvdriver_installed() {
        activate(NvidiaDriver::Nvdriver, None)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_selection_reads_both_driver_blocks() {
        let stock = "set default=0\nmenuentry 'Stock' { }\n";
        for (driver, boot) in [
            (NvidiaDriver::Nvidia, NVIDIA),
            (NvidiaDriver::Nvdriver, NVDRIVER),
        ] {
            let text = format!(
                "{stock}{}\nmenuentry 'Driver' {{ }}\n{}\n",
                boot.begin, boot.end
            );
            assert_eq!(selected(&text), driver);
            assert_eq!(strip_block(&text), stock);
        }
        assert_eq!(selected(stock), NvidiaDriver::Nouveau);
    }
}

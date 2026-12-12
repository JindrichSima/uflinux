//! Inspect only this Bluetooth device. Never grab a keyboard or read key events.
use super::*;
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::fd::AsRawFd,
    path::Path,
    time::Duration,
};

fn text(path: &Path, key: &str) -> String {
    fs::read_to_string(path.join(key))
        .unwrap_or_default()
        .trim()
        .to_owned()
}
fn bit(mask: &str, index: usize) -> bool {
    // sysfs prints native words, dropping leading zeroes on the highest word.
    mask.split_ascii_whitespace()
        .rev()
        .nth(index / usize::BITS as usize)
        .and_then(|s| usize::from_str_radix(s, 16).ok())
        .is_some_and(|word| word & (1 << (index % usize::BITS as usize)) != 0)
}
fn rumble(file: &File) -> Result<()> {
    // Zero is valid for all fields of ff_effect and input_event. Closing
    // this file descriptor releases the uploaded effect, even on timeout.
    unsafe {
        let mut effect: libc::ff_effect = std::mem::zeroed();
        effect.type_ = 0x50;
        effect.id = -1;
        effect.replay.length = 300;
        effect.u.as_mut_ptr().cast::<u16>().write(0x6000);
        let fd = file.as_raw_fd();
        if libc::ioctl(fd, libc::_IOW::<libc::ff_effect>(69, 128), &mut effect) < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let mut play: libc::input_event = std::mem::zeroed();
        play.type_ = 21;
        play.code = effect.id as u16;
        play.value = 1;
        if libc::write(
            fd,
            (&play as *const libc::input_event).cast(),
            std::mem::size_of_val(&play),
        ) < 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    std::thread::sleep(Duration::from_millis(330));
    Ok(())
}
fn hidpp(f: &mut File, feature: u8, fun: u8, args: [u8; 3]) -> Result<[u8; 3]> {
    let mut report = [0u8; 20];
    report[..7].copy_from_slice(&[
        0x11,
        0xff,
        feature,
        fun << 4 | 0x0b,
        args[0],
        args[1],
        args[2],
    ]);
    f.write_all(&report)?;
    for _ in 0..12 {
        let mut p = libc::pollfd {
            fd: f.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        if unsafe { libc::poll(&mut p, 1, 400) } != 1 {
            break;
        }
        let mut reply = [0; 64];
        if f.read(&mut reply)? >= 7 && reply[..4] == report[..4] {
            return Ok([reply[4], reply[5], reply[6]]);
        }
    }
    Err("HID++ request timed out".into())
}
fn logitech(r: &Request) -> Result<Control> {
    for node in fs::read_dir("/sys/class/hidraw")?.flatten() {
        let uevent = text(&node.path(), "device/uevent");
        if !uevent
            .lines()
            .any(|l| l.starts_with("HID_ID=0005:0000046D:"))
            || !uevent
                .lines()
                .any(|l| l.eq_ignore_ascii_case(&format!("HID_UNIQ={}", r.address)))
        {
            continue;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(Path::new("/dev").join(node.file_name()))?;
        let idx = hidpp(&mut file, 0, 0, [0x22, 1, 0])?[0];
        if idx == 0 {
            continue;
        }
        let requested = if r.op == "set" && r.id == "dpi" {
            let dpi = r.value.parse::<u16>()?;
            let [hi, lo] = dpi.to_be_bytes();
            hidpp(&mut file, idx, 3, [0, hi, lo])?;
            Some(dpi)
        } else {
            None
        };
        let [_, hi, lo] = hidpp(&mut file, idx, 2, [0; 3])?;
        let dpi = u16::from_be_bytes([hi, lo]);
        if requested.is_some_and(|n| n != dpi) {
            return Err("DPI rejected".into());
        }
        return Ok(control(
            "dpi",
            "Pointer DPI",
            &dpi.to_string(),
            &[
                "400", "800", "1000", "1200", "1600", "2000", "2400", "3200", "4000",
            ],
        ));
    }
    Err("No accessible HID++ pointer".into())
}
pub(super) fn execute(r: &Request) -> Result<Vec<Control>> {
    // A Connected event may precede evdev registration. Retry only
    // an empty initial probe, never a set (including a vibration test).
    probe_with_retry(
        &r.op,
        || inspect(r),
        || std::thread::sleep(Duration::from_millis(350)),
    )
}
fn probe_with_retry(
    op: &str,
    mut inspect: impl FnMut() -> Result<Vec<Control>>,
    wait: impl FnOnce(),
) -> Result<Vec<Control>> {
    let controls = inspect()?;
    if op != "probe" || !controls.is_empty() {
        return Ok(controls);
    }
    wait();
    let controls = inspect()?;
    if controls.is_empty() {
        return Err(Failure::InputUnavailable.into());
    }
    Ok(controls)
}
fn inspect(r: &Request) -> Result<Vec<Control>> {
    let mut out = vec![];
    if r.profile == "logitech" {
        match logitech(r) {
            Ok(dpi) => out.push(dpi),
            Err(e) if r.op == "set" => return Err(e),
            _ => (),
        }
    }
    let mut capabilities = std::collections::BTreeSet::new();
    let mut rumble_found = false;
    let mut axes = vec![];
    for node in fs::read_dir("/sys/class/input")?.flatten() {
        if !node.file_name().to_string_lossy().starts_with("event") {
            continue;
        }
        let dev = node.path().join("device");
        if text(&dev, "id/bustype") != "0005"
            || !text(&dev, "uniq").eq_ignore_ascii_case(&r.address)
        {
            continue;
        }
        let rel = text(&dev, "capabilities/rel");
        let abs = text(&dev, "capabilities/abs");
        let key = text(&dev, "capabilities/key");
        for (mask, code, label) in [
            (&rel, 11, "High-resolution scrolling"),
            (&rel, 6, "Horizontal scrolling"),
            (&abs, 53, "Multi-touch"),
            (&abs, 58, "Pressure"),
            (&key, 115, "Volume keys"),
            (&key, 164, "Playback keys"),
            (&key, 275, "Side buttons"),
            (&key, 316, "Guide button"),
            (&key, 317, "Stick clicks"),
            (&abs, 16, "D-pad"),
            (&abs, 5, "Analog triggers"),
        ] {
            if bit(mask, code) {
                capabilities.insert(label);
            }
        }
        if matches!(r.profile.as_str(), "magic" | "zmk" | "logitech") {
            continue;
        }
        let path = Path::new("/dev/input").join(node.file_name());
        if !rumble_found
            && bit(&text(&dev, "capabilities/ff"), 80)
            && let Ok(f) = OpenOptions::new().read(true).write(true).open(&path)
        {
            rumble_found = true;
            if r.op == "set" && r.id == "vibrate" {
                rumble(&f)?
            }
            out.push(control("vibrate", "Vibration", "", &["Test"]));
        }
        if axes.is_empty()
            && let Ok(f) = File::open(&path)
        {
            for axis in 0..=5 {
                if !bit(&abs, axis as usize) {
                    continue;
                }
                let mut data = [0i32; 6];
                if unsafe {
                    libc::ioctl(
                        f.as_raw_fd(),
                        libc::_IOR::<[i32; 6]>(69, 0x40 + axis),
                        &mut data,
                    )
                } >= 0
                {
                    axes.push(format!(
                        "{} {}",
                        ["X", "Y", "Z", "RX", "RY", "RZ"][axis as usize],
                        data[0]
                    ));
                }
            }
        }
    }
    if !axes.is_empty() {
        out.push(info("axes", "Axis sample", axes.join(" · ")))
    }
    if !capabilities.is_empty() {
        out.push(info(
            "input",
            "Input features",
            capabilities.into_iter().collect::<Vec<_>>().join(", "),
        ))
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_retry_empty_probes() {
        let mut calls = 0;
        let result = probe_with_retry(
            "probe",
            || {
                calls += 1;
                Ok(if calls == 1 {
                    vec![]
                } else {
                    vec![info("input", "Input", "D-pad")]
                })
            },
            || {},
        )
        .unwrap();
        assert_eq!(calls, 2);
        assert_eq!(result[0].value, "D-pad");
        assert!(probe_with_retry("probe", || Ok(vec![]), || {}).is_err());
        assert!(probe_with_retry("set", || Ok(vec![]), || panic!("retried a write")).is_ok());
    }
    #[test]
    fn sysfs_words() {
        assert!(bit("4 0", usize::BITS as usize + 2));
        assert!(!bit("1", 11));
    }
}

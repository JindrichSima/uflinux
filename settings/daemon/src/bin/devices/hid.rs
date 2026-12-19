//! Inspect only this Bluetooth device. Never grab a keyboard or read key events.
mod dualsense;
mod joystick;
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
    Ok(hidpp_data(f, feature, fun, &args)?[..3].try_into()?)
}
fn hidpp_data(f: &mut File, feature: u8, fun: u8, args: &[u8]) -> Result<Vec<u8>> {
    let mut report = [0; 20];
    report[..4].copy_from_slice(&[0x11, 0xff, feature, fun << 4 | 0x0b]);
    report[4..4 + args.len()].copy_from_slice(args);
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
        let n = f.read(&mut reply)?;
        if n >= 7 && reply[..4] == report[..4] {
            return Ok(reply[4..n].to_vec());
        }
    }
    Err(crate::mark("HID++ request timed out").into())
}
fn logitech(r: &Request) -> Result<Vec<Control>> {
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
        let mut controls = vec![];
        if let Ok(idx @ 1..) = hidpp(&mut file, 0, 0, [0x22, 1, 0]).map(|v| v[0]) {
            match dpi(&mut file, idx, r) {
                Ok(c) => controls.push(c),
                Err(e) if r.id == "dpi" => return Err(e),
                _ => (),
            }
        }
        if let Some(item) = smartshift(&mut file, r)? {
            controls.push(item);
        }
        if let Ok([feature @ 1..=255, ..]) = hidpp(&mut file, 0, 0, [0x1b, 4, 0]) {
            match remap(&mut file, feature, r) {
                Ok(items) => controls.extend(items),
                Err(e) if r.id.starts_with("button_") => return Err(e),
                _ => (),
            }
        }
        if r.op == "set" && !controls.iter().any(|c| c.id == r.id && c.value == r.value) {
            return Err(Failure::Unconfirmed.into());
        }
        if !controls.is_empty() {
            return Ok(controls);
        }
    }
    Err(crate::mark("No accessible HID++ pointer").into())
}
fn smartshift(file: &mut File, r: &Request) -> Result<Option<Control>> {
    for (version, read) in [(0x11, 1), (0x10, 0)] {
        if let Ok([feature @ 1..=255, ..]) = hidpp(file, 0, 0, [0x21, version, 0])
            && let Ok([mut mode @ 1..=2, ..]) = hidpp(file, feature, read, [0; 3])
        {
            if r.op == "set" && r.id == "smartshift" {
                let wanted = match r.value.as_str() {
                    "On" => 2,
                    "Off" => 1,
                    _ => return Err(crate::mark("Invalid mode").into()),
                };
                hidpp(file, feature, read + 1, [wanted, 0, 0])?;
                mode = hidpp(file, feature, read, [0; 3])?[0];
                if mode != wanted {
                    return Err(Failure::Unconfirmed.into());
                }
            }
            return Ok(Some(control(
                "smartshift",
                "SmartShift",
                if mode == 2 { "On" } else { "Off" },
                &["Off", "On"],
            )));
        }
    }
    Ok(None)
}
fn dpi(file: &mut File, idx: u8, r: &Request) -> Result<Control> {
    let requested = if r.op == "set" && r.id == "dpi" {
        let dpi = r.value.parse::<u16>()?;
        let [hi, lo] = dpi.to_be_bytes();
        hidpp(file, idx, 3, [0, hi, lo])?;
        Some(dpi)
    } else {
        None
    };
    let [_, hi, lo] = hidpp(file, idx, 2, [0; 3])?;
    let dpi = u16::from_be_bytes([hi, lo]);
    if requested.is_some_and(|n| n != dpi) {
        return Err(crate::mark("DPI rejected").into());
    }
    let mut dpi = control(
        "dpi",
        "Pointer DPI",
        &dpi.to_string(),
        &[
            "400", "800", "1000", "1200", "1600", "2000", "2400", "3200", "4000",
        ],
    );
    dpi.style = Some(settings_core::ControlStyle {
        kind: "slider".into(),
        ..Default::default()
    });
    Ok(dpi)
}
// HID++ 0x1b04. Only remap secondary mouse buttons within the groups
// explicitly reported by this device. Leave every diversion bit untouched.
fn remap(file: &mut File, feature: u8, r: &Request) -> Result<Vec<Control>> {
    let count = hidpp(file, feature, 0, [0; 3])?[0];
    if count > 32 {
        return Ok(vec![]);
    }
    let mut keys = vec![];
    for i in 0..count {
        let d = hidpp_data(file, feature, 1, &[i])?;
        if d.len() < 8 || d[0] != 0 || d[4] & 1 == 0 {
            continue;
        }
        let (id, label) = match d[1] {
            82 => ("button_middle", crate::mark("Middle")),
            83 => ("button_back", "Back"),
            86 => ("button_forward", crate::mark("Forward")),
            _ => continue,
        };
        keys.push((d[1], id, label, d[4], d[6], d[7]));
    }
    let mut out = vec![];
    for &(key, id, label, flags, _, mask) in &keys {
        if flags & 16 == 0 {
            continue;
        }
        let choices = keys
            .iter()
            .filter(|&&(cid, _, _, _, group, _)| {
                cid == key || ((1..=8).contains(&group) && mask & (1 << (group - 1)) != 0)
            })
            .collect::<Vec<_>>();
        if choices.len() < 2 {
            continue;
        }
        let read = |f: &mut File| -> Result<u8> {
            let v = hidpp_data(f, feature, 2, &[0, key])?;
            if v.len() < 5 || v[..2] != [0, key] || v[3] != 0 || v[2] & 5 != 0 {
                return Err(crate::mark("Unavailable mapping").into());
            }
            Ok(if v[4] == 0 { key } else { v[4] })
        };
        let Ok(mut mapped) = read(file) else { continue };
        if r.op == "set" && r.id == id {
            let target = choices
                .iter()
                .find(|t| t.2 == r.value)
                .ok_or(crate::mark("Unsupported mapping"))?
                .0;
            hidpp_data(file, feature, 3, &[0, key, 0, 0, target])?;
            mapped = read(file)?;
            if mapped != target {
                return Err(Failure::Unconfirmed.into());
            }
        }
        let Some(current) = choices.iter().find(|t| t.0 == mapped) else {
            continue;
        };
        let mut c = control(
            id,
            label,
            current.2,
            &choices.iter().map(|t| t.2).collect::<Vec<_>>(),
        );
        c.quick = false;
        c.style = Some(settings_core::ControlStyle {
            group: crate::mark("Mouse buttons").into(),
            order: 3,
            ..Default::default()
        });
        out.push(c);
    }
    Ok(out)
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
            Ok(items) => out.extend(items),
            Err(e) if r.op == "set" => return Err(e),
            _ => (),
        }
    }
    if r.profile == "playstation" {
        match dualsense::controls(r) {
            Ok(items) => out.extend(items),
            Err(e) if matches!(r.id.as_str(), "lightbar" | "resistance") => return Err(e),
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
            (&rel, 11, crate::mark("High-resolution scrolling")),
            (&rel, 6, crate::mark("Horizontal scrolling")),
            (&abs, 53, crate::mark("Multi-touch")),
            (&abs, 58, crate::mark("Pressure")),
            (&key, 115, crate::mark("Volume keys")),
            (&key, 164, crate::mark("Playback keys")),
            (&key, 275, crate::mark("Side buttons")),
            (&key, 316, crate::mark("Guide button")),
            (&key, 317, crate::mark("Stick clicks")),
            (&abs, 16, crate::mark("D-pad")),
            (&abs, 5, crate::mark("Analog triggers")),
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
            out.push(control("vibrate", "Vibration", "", &[crate::mark("Test")]));
        }
        if axes.is_empty()
            && let Ok(f) = File::open(&path)
        {
            if bit(&key, 304)
                && bit(&key, 305)
                && !out
                    .iter()
                    .any(|c| matches!(c.id.as_str(), "center_sticks" | "face_buttons"))
            {
                match joystick::controls(r, &dev, &f) {
                    Ok(items) => out.extend(items),
                    Err(e) if matches!(r.id.as_str(), "center_sticks" | "face_buttons") => {
                        return Err(e);
                    }
                    _ => (),
                }
            }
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
                    let [value, min, max, ..] = data;
                    if min >= max || !(min..=max).contains(&value) {
                        continue;
                    }
                    let name = ["X", "Y", "Z", "RX", "RY", "RZ"][axis as usize];
                    let mut sample = info(&format!("axis_{name}"), name, value);
                    sample.style = Some(settings_core::ControlStyle {
                        kind: "meter".into(),
                        group: crate::mark("Axis sample").into(),
                        range: Some([min, max, 1]),
                        order: 10 + axis as i16,
                        ..Default::default()
                    });
                    axes.push(sample);
                }
            }
        }
    }
    out.extend(axes);
    if !capabilities.is_empty() {
        out.push(info(
            "input",
            "Input features",
            capabilities.into_iter().collect::<Vec<_>>().join(", "),
        ))
    }
    if r.op == "set"
        && !out
            .iter()
            .any(|c| c.id == r.id && c.choices.contains(&r.value))
    {
        return Err(Failure::Unconfirmed.into());
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn smartshift_enhanced_readback() {
        use std::{os::fd::OwnedFd, os::unix::net::UnixStream};
        let (client, mut peer) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            for (feature, command, arg, reply) in
                [(0, 0, 33, 5), (5, 1, 0, 1), (5, 2, 2, 0), (5, 1, 0, 2)]
            {
                let mut packet = [0; 20];
                peer.read_exact(&mut packet).unwrap();
                assert_eq!(packet[2..5], [feature, command << 4 | 11, arg]);
                if command == 2 {
                    assert_eq!(packet[5..7], [0, 0]);
                }
                packet[4] = reply;
                peer.write_all(&packet).unwrap();
            }
        });
        let result = smartshift(
            &mut File::from(OwnedFd::from(client)),
            &Request {
                op: "set".into(),
                id: "smartshift".into(),
                value: "On".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
        server.join().unwrap();
        assert_eq!(result.value, "On");
    }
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

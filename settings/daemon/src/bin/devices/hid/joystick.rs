//! Linux joydev maps belong to this input node. Never open keyboards, change
//! evdev calibration globally or emulate input through a virtual device.
use super::*;
#[derive(Default, Copy, Clone, PartialEq, Debug)]
#[repr(C)]
struct Correction {
    coef: [i32; 8],
    precision: i16,
    kind: u16,
}
fn calibrated(x: &[i32; 6], reset: bool) -> Option<Correction> {
    let [value, min, max, fuzz, flat, _] = *x;
    let span = max as i64 - min as i64;
    let mid = (min as i64 + max as i64) / 2;
    if !(32..=1_000_000).contains(&span) || (!reset && (value as i64 - mid).abs() > span / 8) {
        return None;
    }
    let center = if reset { mid } else { value as i64 };
    let dead = (flat.max(0) as i64).max(if reset { 0 } else { span / 40 });
    let (a, b) = (center - dead, center + dead);
    let (left, right) = (a - min as i64, max as i64 - b);
    if left <= 0 || right <= 0 {
        return None;
    }
    let mut c = Correction {
        kind: 1,
        precision: fuzz.clamp(0, 32767) as i16,
        ..Default::default()
    };
    c.coef[..4].copy_from_slice(&[
        a as i32,
        b as i32,
        ((32767i64 << 14) / left) as i32,
        ((32767i64 << 14) / right) as i32,
    ]);
    Some(c)
}
fn swap(map: &mut [u16], reverse: bool) -> Option<()> {
    let a = map.iter().position(|v| *v == 0x130)?;
    let b = map.iter().position(|v| *v == 0x131)?;
    if (a > b) != reverse {
        map.swap(a, b);
    }
    Some(())
}
pub(super) fn controls(r: &Request, dev: &Path, ev: &File) -> Result<Vec<Control>> {
    let Some(node) = fs::read_dir(dev)?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with("js"))
    else {
        return Ok(vec![]);
    };
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(Path::new("/dev/input").join(node.file_name()))?;
    let fd = file.as_raw_fd();
    let mut out = vec![];
    let mut buttons = 0u8;
    let mut map = [0u16; 512];
    // joydev copies the complete button map, even on a pad with few buttons.
    if unsafe { libc::ioctl(fd, libc::_IOR::<u8>(106, 0x12), &mut buttons) } == 0
        && unsafe { libc::ioctl(fd, libc::_IOR::<[u16; 512]>(106, 0x34), map.as_mut_ptr()) } >= 0
        && let Some(a) = map[..buttons as usize].iter().position(|v| *v == 0x130)
        && let Some(b) = map[..buttons as usize].iter().position(|v| *v == 0x131)
    {
        let mut reverse = a > b;
        if r.op == "set" && r.id == "face_buttons" {
            reverse = match r.value.as_str() {
                "Normal" => false,
                "Swap" => true,
                _ => return Err(crate::mark("Invalid button order").into()),
            };
            swap(&mut map[..buttons as usize], reverse).ok_or(crate::mark("No buttons"))?;
            let wanted = map;
            if unsafe { libc::ioctl(fd, libc::_IOW::<[u16; 512]>(106, 0x33), map.as_ptr()) } < 0
                || unsafe { libc::ioctl(fd, libc::_IOR::<[u16; 512]>(106, 0x34), map.as_mut_ptr()) }
                    < 0
                || map[..buttons as usize] != wanted[..buttons as usize]
            {
                return Err(Failure::Unconfirmed.into());
            }
        }
        out.push(control(
            "face_buttons",
            "South and east buttons",
            if reverse {
                crate::mark("Swap")
            } else {
                "Normal"
            },
            &["Normal", crate::mark("Swap")],
        ));
    }
    let mut count = 0u8;
    let mut axes = [0u8; 64];
    let mut corr = [Correction::default(); 64];
    if unsafe { libc::ioctl(fd, libc::_IOR::<u8>(106, 0x11), &mut count) } == 0
        && (2..=64).contains(&count)
        && unsafe { libc::ioctl(fd, libc::_IOR::<[u8; 64]>(106, 0x32), axes.as_mut_ptr()) } >= 0
        && axes[..count as usize].contains(&0)
        && axes[..count as usize].contains(&1)
        && unsafe { libc::ioctl(fd, libc::_IOR::<Correction>(106, 0x22), corr.as_mut_ptr()) } >= 0
    {
        if r.op == "set" && r.id == "center_sticks" {
            let reset = match r.value.as_str() {
                "Center" => false,
                "Reset" => true,
                _ => return Err(crate::mark("Invalid calibration").into()),
            };
            for (i, &axis) in axes[..count as usize].iter().enumerate() {
                if !matches!(axis, 0 | 1 | 3 | 4) {
                    continue;
                }
                let mut data = [0i32; 6];
                if unsafe {
                    libc::ioctl(
                        ev.as_raw_fd(),
                        libc::_IOR::<[i32; 6]>(69, 0x40 + u32::from(axis)),
                        &mut data,
                    )
                } < 0
                {
                    return Err(Failure::InputUnavailable.into());
                }
                corr[i] = calibrated(&data, reset)
                    .ok_or(crate::mark("Release the sticks before centering"))?;
            }
            let wanted = corr;
            if unsafe { libc::ioctl(fd, libc::_IOW::<Correction>(106, 0x21), corr.as_ptr()) } < 0
                || unsafe {
                    libc::ioctl(fd, libc::_IOR::<Correction>(106, 0x22), corr.as_mut_ptr())
                } < 0
                || corr[..count as usize] != wanted[..count as usize]
            {
                return Err(Failure::Unconfirmed.into());
            }
        }
        let mut c = control(
            "center_sticks",
            "Release sticks first",
            "",
            &["Center", "Reset"],
        );
        c.quick = false;
        out.push(c);
    }
    for c in &mut out {
        c.style = Some(settings_core::ControlStyle {
            group: crate::mark("Linux joystick applications").into(),
            order: 3,
            ..Default::default()
        });
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limited_calibration() {
        assert_eq!(std::mem::size_of::<Correction>(), 36);
        assert!(calibrated(&[200, 0, 255, 1, 1, 0], false).is_none());
        let c = calibrated(&[132, 0, 255, 1, 1, 0], false).unwrap();
        assert_eq!(&c.coef[..2], &[126, 138]);
        let mut m = [304, 305, 308];
        swap(&mut m, true).unwrap();
        swap(&mut m, true).unwrap();
        assert_eq!(m, [305, 304, 308]);
    }
}

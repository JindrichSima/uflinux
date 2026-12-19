//! Bluetooth output reports for DualSense and Edge. These commands have no
//! setting readback. Offer actions rather than inventing a current state.
use super::*;
const COLORS: [(&str, [u8; 3]); 6] = [
    ("Off", [0, 0, 0]),
    (crate::mark("Blue"), [0, 24, 128]),
    (crate::mark("Mint"), [0, 110, 60]),
    (crate::mark("Purple"), [78, 0, 112]),
    (crate::mark("Amber"), [120, 55, 0]),
    (crate::mark("Red"), [128, 0, 0]),
];
const FORCE: [&str; 3] = [
    crate::mark("Release"),
    crate::mark("Light"),
    crate::mark("Firm"),
];
fn frame(id: &str, value: &str) -> Result<[u8; 78]> {
    let mut packet = [0u8; 78];
    packet[0] = 0x31;
    packet[2] = 0x10;
    let data = &mut packet[3..50];
    match id {
        "lightbar" => {
            let rgb = COLORS
                .iter()
                .find(|(name, _)| *name == value)
                .ok_or(crate::mark("Unsupported color"))?
                .1;
            data[1] = 4;
            data[44..47].copy_from_slice(&rgb);
        }
        "resistance" => {
            let level = match value {
                "Release" => 0,
                "Light" => 2,
                "Firm" => 4,
                _ => return Err(crate::mark("Unsupported feedback").into()),
            };
            data[0] = 12;
            for index in [10, 21] {
                if level == 0 {
                    data[index] = 5;
                    continue;
                }
                data[index] = 0x21;
                let mut zones = 0u32;
                for i in 3..10 {
                    zones |= (level - 1) << (3 * i);
                }
                data[index + 1..index + 3].copy_from_slice(&0x03f8u16.to_le_bytes());
                data[index + 3..index + 7].copy_from_slice(&zones.to_le_bytes());
            }
        }
        _ => return Err(crate::mark("Unsupported output").into()),
    }
    let mut crc = !0u32;
    for b in std::iter::once(&0xa2).chain(&packet[..74]) {
        crc ^= *b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb88320
            } else {
                crc >> 1
            };
        }
    }
    packet[74..].copy_from_slice(&(!crc).to_le_bytes());
    Ok(packet)
}
pub(super) fn controls(r: &Request) -> Result<Vec<Control>> {
    for node in fs::read_dir("/sys/class/hidraw")?.flatten() {
        let meta = text(&node.path(), "device/uevent");
        if !meta.lines().any(|l| {
            matches!(
                l,
                "HID_ID=0005:0000054C:00000CE6" | "HID_ID=0005:0000054C:00000DF2"
            )
        }) || !meta
            .lines()
            .any(|l| l.eq_ignore_ascii_case(&format!("HID_UNIQ={}", r.address)))
        {
            continue;
        }
        let mut f = OpenOptions::new()
            .write(true)
            .open(Path::new("/dev").join(node.file_name()))?;
        if r.op == "set" && matches!(r.id.as_str(), "lightbar" | "resistance") {
            let report = frame(&r.id, &r.value)?;
            if f.write(&report)? != report.len() {
                return Err(Failure::Unconfirmed.into());
            }
        }
        let mut out = vec![
            control(
                "lightbar",
                "Set light bar",
                "",
                &COLORS.map(|(name, _)| name),
            ),
            control("resistance", "Set trigger resistance", "", &FORCE),
        ];
        for c in &mut out {
            c.quick = false;
            c.style = Some(settings_core::ControlStyle {
                kind: "action".into(),
                group: crate::mark("Controller").into(),
                order: 4,
                ..Default::default()
            });
        }
        return Ok(out);
    }
    Ok(vec![])
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_output_flags() {
        let led = frame("lightbar", "Blue").unwrap();
        assert_eq!(&led[3..5], &[0, 4]);
        assert_eq!(&led[47..50], &[0, 24, 128]);
        assert_eq!(&led[74..], &[47, 161, 173, 207]);
        let feedback = frame("resistance", "Light").unwrap();
        assert_eq!(feedback[3], 12);
        assert_eq!(feedback[13], 0x21);
        assert_eq!(feedback[24], 0x21);
        assert!(frame("resistance", "unknown").is_err());
    }
}

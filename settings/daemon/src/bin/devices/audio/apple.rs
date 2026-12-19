//! AACP sends separate L2CAP notifications. Keep the battery reports that
//! arrive alongside the listening mode and expose only advertised settings.
use super::*;
use std::os::fd::AsRawFd;
const SWITCHES: [(u8, &str, &str); 5] = [
    (10, "wear", crate::mark("Automatic ear detection")),
    (27, "one_bud", crate::mark("Noise control with one AirPod")),
    (37, "swipe", crate::mark("Swipe to change volume")),
    (38, "personal_volume", crate::mark("Personalized volume")),
    (40, "conversation", crate::mark("Conversation awareness")),
];
fn batteries(packet: &[u8]) -> Option<Vec<Control>> {
    let [4, 0, 4, 0, 4, 0, count, records @ ..] = packet else {
        return None;
    };
    if !(1..=4).contains(count) || records.len() != 5 * usize::from(*count) {
        return None;
    }
    let mut list = Vec::<Control>::new();
    for record in records.chunks_exact(5) {
        let [kind, 1, percent, status, 1] = *record else {
            return None;
        };
        let (id, label) = match kind {
            1 => ("earbud", "Battery"),
            2 => ("right", crate::mark("Right")),
            4 => ("left", crate::mark("Left")),
            8 => ("case", crate::mark("Case")),
            _ => return None,
        };
        if percent > 100 || !matches!(status, 1 | 2) {
            continue;
        }
        if list.iter().any(|c| c.id == id) {
            return None;
        }
        let mut part = level(label, id, percent);
        part.style = Some(settings_core::ControlStyle {
            kind: "battery".into(),
            charging: Some(status == 1),
            ..Default::default()
        });
        list.push(part);
    }
    list.sort_by_key(|c| match c.id.as_str() {
        "left" => 0,
        "right" => 1,
        _ => 2,
    });
    Some(list)
}
pub(super) fn controls(mut file: File, r: &Request) -> Result<Vec<Control>> {
    for packet in [
        "00000400010002000000000000000000",
        "040004004d00d700000000000000",
        "040004000f00ffffffff",
    ] {
        file.write_all(&hex(packet))?;
    }
    let mut modes = std::collections::BTreeMap::new();
    let mut parts = vec![];
    let mut buf = [0; 2048];
    let mut end = None;
    for _ in 0..32 {
        if let Some(deadline) = end {
            let mut fd = libc::pollfd {
                fd: file.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let now = std::time::Instant::now();
            if now >= deadline
                || unsafe { libc::poll(&mut fd, 1, (deadline - now).as_millis() as i32) } <= 0
            {
                break;
            }
        }
        let len = file.read(&mut buf)?;
        if len == 0 {
            break;
        }
        match &buf[..len] {
            [4, 0, 4, 0, 9, 0, key, value, 0, 0, 0] => {
                modes.insert(*key, *value);
                if *key == 13 && end.is_none() {
                    end = Some(std::time::Instant::now() + Duration::from_millis(100));
                }
            }
            packet => {
                if let Some(report) = batteries(packet) {
                    parts = report;
                }
            }
        }
    }
    let Some(&mode @ 1..=4) = modes.get(&13) else {
        return Err(Failure::IncompatibleResponse.into());
    };
    let adaptive = mode == 4
        || modes.get(&26).is_some_and(|mask| mask & 8 != 0)
        || modes.get(&46).is_some_and(|v| *v <= 100);
    let modes_list: &[&str] = if adaptive {
        &["Off", "ANC", "Ambient", crate::mark("Adaptive")]
    } else {
        &ANC
    };
    let mut controls = vec![control(
        "noise",
        "Noise control",
        ANC.get(mode as usize - 1)
            .copied()
            .unwrap_or(crate::mark("Adaptive")),
        modes_list,
    )];
    controls.extend(parts);
    for (key, id, label) in SWITCHES {
        if let Some(v @ (1 | 2)) = modes.get(&key) {
            let mut c = control(
                id,
                label,
                if *v == 1 { "On" } else { "Off" },
                &["Off", "On"],
            );
            c.quick = key == 40;
            controls.push(c);
        }
    }
    let gestures: [(u8, &str, &str, &[&str]); 4] = [
        (
            23,
            "press",
            crate::mark("Press speed"),
            &[
                crate::mark("Default"),
                crate::mark("Slower"),
                crate::mark("Slowest"),
            ],
        ),
        (
            24,
            "hold",
            crate::mark("Hold duration"),
            &[
                crate::mark("Default"),
                crate::mark("Shorter"),
                crate::mark("Shortest"),
            ],
        ),
        (
            35,
            "swipe_length",
            crate::mark("Swipe length"),
            &[
                crate::mark("Default"),
                crate::mark("Longer"),
                crate::mark("Longest"),
            ],
        ),
        (
            1,
            "microphone",
            "Microphone",
            &["Automatic", crate::mark("Right"), crate::mark("Left")],
        ),
    ];
    for (key, id, label, options) in gestures {
        if let Some(value) = modes.get(&key).and_then(|n| options.get(*n as usize)) {
            let mut item = control(id, label, value, options);
            item.quick = false;
            controls.push(item);
        }
    }
    if let Some(&v @ 0..=100) = modes.get(&46) {
        let mut item = info("adaptive", "Adaptive reduction", v);
        item.choices = (0..=100)
            .step_by(5)
            .chain([v])
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .map(|n| n.to_string())
            .collect();
        item.style = Some(settings_core::ControlStyle {
            kind: "slider".into(),
            unit: "%".into(),
            ..Default::default()
        });
        controls.push(item);
    }
    if r.op == "set" {
        let c = controls
            .iter_mut()
            .find(|c| c.id == r.id && c.choices.contains(&r.value))
            .ok_or(crate::mark("Unsupported setting"))?;
        let (key, value) = if r.id == "noise" {
            (13, idx(modes_list, &r.value)? + 1)
        } else if r.id == "adaptive" {
            (46, r.value.parse::<u8>()?)
        } else if let Some((key, _, _, options)) = gestures.iter().find(|(_, id, _, _)| *id == r.id)
        {
            (*key, idx(options, &r.value)?)
        } else {
            let key = SWITCHES
                .iter()
                .find(|(_, id, _)| *id == r.id)
                .ok_or(crate::mark("Unknown control"))?
                .0;
            (key, if r.value == "On" { 1 } else { 2 })
        };
        let request = [4, 0, 4, 0, 9, 0, key, value, 0, 0, 0];
        file.write_all(&request)?;
        recv(&mut file, &request, request.len()).map_err(|_| Failure::Unconfirmed)?;
        c.value.clone_from(&r.value);
    }
    Ok(controls)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adaptive_requires_advertisement_and_echo() {
        use std::{os::fd::OwnedFd, os::unix::net::UnixDatagram};
        let (client, peer) = UnixDatagram::pair().unwrap();
        let server = std::thread::spawn(move || {
            let mut buf = [0; 32];
            for _ in 0..3 {
                peer.recv(&mut buf).unwrap();
            }
            peer.send(&hex("0400040009001a0f000000")).unwrap();
            peer.send(&hex("0400040009000d02000000")).unwrap();
            let n = peer.recv(&mut buf).unwrap();
            assert_eq!(buf[..n], hex("0400040009000d04000000"));
            peer.send(&buf[..n]).unwrap();
        });
        let result = controls(
            File::from(OwnedFd::from(client)),
            &Request {
                op: "set".into(),
                id: "noise".into(),
                value: "Adaptive".into(),
                ..Default::default()
            },
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(result[0].value, "Adaptive");
    }
    #[test]
    fn component_order_and_status() {
        let mut p = hex("04000400040003020164020104016301010801110201");
        let parts = batteries(&p).unwrap();
        assert_eq!(parts[0].id, "left");
        assert_eq!(parts[0].value, "99%");
        assert_eq!(parts[0].style.as_ref().unwrap().charging, Some(true));
        assert_eq!(parts[1].value, "100%");
        assert_eq!(parts[2].value, "17%");
        p[10] = 4;
        assert_eq!(batteries(&p).unwrap().len(), 2);
        p.pop();
        assert!(batteries(&p).is_none());
    }
}

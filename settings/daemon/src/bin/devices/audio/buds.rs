//! Buds4 multi-field writes must preserve the other settings in the same frame.
use super::*;
const GESTURES: [(&str, &str, u8); 8] = [
    ("gestures", crate::mark("Touch controls"), 7),
    ("single", crate::mark("Single pinch"), 3),
    ("double", crate::mark("Double pinch"), 2),
    ("triple", crate::mark("Triple pinch"), 1),
    ("hold", crate::mark("Pinch and hold"), 0),
    ("answer", crate::mark("Double pinch during calls"), 4),
    ("call_hold", crate::mark("Hold during calls"), 5),
    ("swipe", crate::mark("Volume swipe"), 6),
];
fn touch(flags: u8) -> Vec<u8> {
    let mut payload = vec![144];
    payload.extend(GESTURES.map(|(_, _, bit)| (flags >> bit) & 1));
    payload.extend([1, 1]);
    payload
}
fn switch(id: &str, title: &str, on: bool, group: &str, order: i16) -> Control {
    let mut c = control(id, title, if on { "On" } else { "Off" }, &["Off", "On"]);
    c.quick = false;
    c.style = Some(settings_core::ControlStyle {
        kind: "switch".into(),
        group: group.into(),
        order,
        ..Default::default()
    });
    c
}
fn confirm(f: &mut File, cmd: &[u8], check: impl Fn(&[u8]) -> bool) -> Result<()> {
    f.write_all(&samsung_frame(cmd))?;
    samsung_read(f, |m| match m {
        [66, reply @ ..] => reply == cmd,
        [97, status @ ..] => check(status),
        _ => false,
    })
    .map_err(|_| Failure::Unconfirmed)?;
    Ok(())
}
pub(super) fn extend(f: &mut File, r: &Request, p: &[u8], out: &mut Vec<Control>) -> Result<bool> {
    if !matches!(r.model_id, Some(355..=356 | 359..=361)) || p.len() < 44 {
        return Ok(false);
    }
    let mut handled = false;
    let set = |id: &str| r.op == "set" && r.id == id;
    let mut flags = p[10];
    for (i, (id, title, bit)) in GESTURES.iter().enumerate() {
        if set(id) {
            let on = idx(&["Off", "On"], &r.value)?;
            flags = (flags & !(1 << bit)) | (on << bit);
            confirm(f, &touch(flags), |v| v.get(10) == Some(&flags))?;
            handled = true;
        }
        out.push(switch(
            id,
            title,
            flags & (1 << bit) != 0,
            crate::mark("Gestures"),
            40 + i as i16,
        ));
    }
    for (cmd, positions, labels) in [
        (
            124,
            [35, 42],
            [
                ("spatial", crate::mark("360 audio")),
                ("tracking", crate::mark("Head tracking")),
            ],
        ),
        (
            106,
            [57, 58],
            [
                ("boost", crate::mark("Voice boost")),
                ("normalize", crate::mark("Volume normalization")),
            ],
        ),
    ] {
        let [a, b] = positions;
        if p.len() <= b || p[a] > 1 || p[b] > 1 {
            continue;
        }
        let mut values = [p[a], p[b]];
        for (i, (id, title)) in labels.into_iter().enumerate() {
            if id == "tracking" && values[0] == 0 {
                continue;
            }
            if set(id) {
                values[i] = idx(&["Off", "On"], &r.value)?;
                confirm(f, &[cmd, values[0], values[1]], |v| {
                    v.get(a) == Some(&values[0]) && v.get(b) == Some(&values[1])
                })?;
                handled = true;
            }
            out.push(switch(id, title, values[i] != 0, "Sound", 5));
        }
    }
    if matches!(r.model_id, Some(359..=361)) && p[6] == 0x11 {
        out.push(control("fit", "Ear tip fit", "", &["Start"]));
        if set("fit") && r.value == "Start" {
            f.write_all(&samsung_frame(&[157, 1]))?;
            let result = samsung_read(f, |m| matches!(m, [158, 0..=2, 0..=2, ..]));
            f.write_all(&samsung_frame(&[157, 0]))?;
            let m = result.map_err(|_| Failure::Unconfirmed)?;
            for (id, label, n) in [
                ("fit_left", crate::mark("Left fit"), m[1]),
                ("fit_right", crate::mark("Right fit"), m[2]),
            ] {
                out.push(info(
                    id,
                    label,
                    [
                        crate::mark("Adjust tip"),
                        crate::mark("Good"),
                        crate::mark("Test failed"),
                    ][n as usize],
                ));
            }
            handled = true;
        }
    }
    // Never use the command that overrides the ear detection safeguard.
    // The device must report both buds out of the ear before ringing.
    if p[6] == 0x22 {
        let mut ring = control(
            "find",
            "Find earbuds",
            "",
            &[crate::mark("Ring briefly"), crate::mark("Stop")],
        );
        ring.quick = false;
        out.push(ring);
        if set("find") && r.value == crate::mark("Stop") {
            f.write_all(&samsung_frame(&[161]))?;
            samsung_read(f, |m| m.starts_with(&[66, 161])).map_err(|_| Failure::Unconfirmed)?;
            handled = true;
        }
        if set("find") && r.value == crate::mark("Ring briefly") {
            f.write_all(&samsung_frame(&[160]))?;
            let start = samsung_read(f, |m| m.starts_with(&[66, 160]));
            if start.is_ok() {
                std::thread::sleep(Duration::from_millis(1400));
            }
            f.write_all(&samsung_frame(&[161]))?;
            start.map_err(|_| Failure::Unconfirmed)?;
            samsung_read(f, |m| m.starts_with(&[66, 161])).map_err(|_| Failure::Unconfirmed)?;
            handled = true;
        }
    }
    Ok(handled)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_and_placement_gate_actions() {
        let mut p = [0; 60];
        let mut f = File::open("/dev/null").unwrap();
        for (model, wear, fit, find) in [
            (355, 0x11, false, false),
            (359, 0x11, true, false),
            (355, 0x22, false, true),
            (359, 0x21, false, false),
        ] {
            p[6] = wear;
            let mut rows = vec![];
            extend(
                &mut f,
                &Request {
                    model_id: Some(model),
                    ..Default::default()
                },
                &p,
                &mut rows,
            )
            .unwrap();
            assert_eq!(rows.iter().any(|c| c.id == "fit"), fit);
            assert_eq!(rows.iter().any(|c| c.id == "find"), find);
        }
    }
    #[test]
    fn preserves_other_sound_setting() {
        use std::{os::fd::OwnedFd, os::unix::net::UnixStream};
        let (client, mut peer) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            let mut packet = [0; 9];
            peer.read_exact(&mut packet).unwrap();
            assert_eq!(packet.as_slice(), samsung_frame(&[106, 1, 1]));
            peer.write_all(&samsung_frame(&[66, 106, 1, 1])).unwrap();
        });
        let mut status = [0; 60];
        status[58] = 1;
        let mut out = vec![];
        let r = Request {
            op: "set".into(),
            id: "boost".into(),
            value: "On".into(),
            model_id: Some(355),
            ..Default::default()
        };
        assert!(
            extend(
                &mut File::from(OwnedFd::from(client)),
                &r,
                &status,
                &mut out
            )
            .unwrap()
        );
        server.join().unwrap();
        assert!(out.iter().any(|c| c.id == "boost" && c.value == "On"));
    }
    #[test]
    fn gesture_bits_are_independent() {
        assert_eq!(touch(0b11011001), [144, 1, 1, 0, 0, 1, 1, 0, 1, 1, 1]);
    }
}

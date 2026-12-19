//! Bose BMAP. GET and SETGET both return a STATUS for the same function.
use super::*;
fn request(f: &mut File, block: u8, id: u8, op: u8, data: &[u8]) -> Result<Vec<u8>> {
    let mut frame = vec![block, id, op, data.len() as u8];
    frame.extend(data);
    f.write_all(&frame)?;
    for _ in 0..16 {
        let mut h = [0; 4];
        f.read_exact(&mut h)?;
        let mut bytes = vec![0; h[3] as usize];
        f.read_exact(&mut bytes)?;
        if h[..2] != [block, id] {
            continue;
        }
        match h[2] & 15 {
            3 if op != 5 => return Ok(bytes),
            6 if op == 5 => return Ok(bytes),
            4 => return Err(Failure::IncompatibleResponse.into()),
            _ => (),
        }
    }
    Err(Failure::ResponseTimeout.into())
}
pub(super) fn controls(mut f: File, r: &Request) -> Result<Vec<Control>> {
    request(&mut f, 0, 1, 1, &[])?;
    let mut out = vec![];
    let mut handled = r.op != "set";
    if r.profile == "bose" {
        let mut mode = request(&mut f, 31, 3, 1, &[])?
            .first()
            .copied()
            .ok_or(Failure::InvalidStatus)?;
        let choices = [crate::mark("Quiet"), crate::mark("Aware")];
        if !handled && r.id == "listening" {
            let n = idx(&choices, &r.value)?;
            request(&mut f, 31, 3, 5, &[n, 0])?;
            mode = request(&mut f, 31, 3, 1, &[])?
                .first()
                .copied()
                .ok_or(Failure::Unconfirmed)?;
            if mode != n {
                return Err(Failure::Unconfirmed.into());
            }
            handled = true;
        }
        out.push(control(
            "listening",
            "Listening mode",
            choices.get(mode as usize).ok_or(Failure::InvalidStatus)?,
            &choices,
        ));
    }
    // A marked label is drawn by the Settings window, and a function call inside an array literal
    // stops the compiler from promoting that literal to a constant, so the two choice lists that
    // hold one are statics rather than inline arrays.
    static STANDBY: [&str; 4] = [
        crate::mark("Never"),
        "5 min",
        "20 min",
        crate::mark("1 hour"),
    ];
    static SPATIAL: [&str; 3] = ["Off", crate::mark("Still"), "Motion"];
    let mut options: Vec<(u8, u8, &str, &str, &[&str], &[u8])> = vec![(
        1,
        3,
        "prompts",
        crate::mark("Voice prompts"),
        &["Off", "On"],
        &[0, 32],
    )];
    if r.profile == "soundlink" {
        options.insert(
            0,
            (
                1,
                4,
                "standby",
                crate::mark("Standby timer"),
                &STANDBY,
                &[0, 5, 20, 60],
            ),
        );
    } else {
        options.push((
            1,
            10,
            "multipoint",
            crate::mark("Multipoint"),
            &["Off", "On"],
            &[0, 1],
        ));
        options.push((
            5,
            15,
            "spatial",
            crate::mark("Immersive audio"),
            &SPATIAL,
            &[0, 1, 2],
        ));
    }
    for (block, key, id, title, labels, values) in options {
        let Ok(data) = request(&mut f, block, key, 1, &[]) else {
            continue;
        };
        let Some(&v) = data.first() else { continue };
        let mask = match id {
            "prompts" if v & 128 != 0 => 32,
            "multipoint" if v & 6 == 6 => 1,
            "prompts" | "multipoint" => continue,
            "standby" if data.get(2).is_some_and(|n| *n != 0) => continue,
            _ => 255,
        };
        let Some(mut index) = values.iter().position(|n| *n == v & mask) else {
            continue;
        };
        if !handled && r.id == id {
            index = idx(labels, &r.value)? as usize;
            let command = values[index] | if id == "prompts" { v & 31 } else { 0 };
            let reply = request(&mut f, block, key, 2, &[command])?;
            if !reply.first().is_some_and(|n| n & mask == values[index]) {
                return Err(Failure::Unconfirmed.into());
            }
            handled = true;
        }
        out.push(control(id, title, labels[index], labels));
    }
    if !handled {
        return Err(Failure::IncompatibleResponse.into());
    }
    if let Ok(data) = request(&mut f, 2, 2, 1, &[])
        && let Some(&v @ 0..=100) = data.first()
        && (data.len() < 4 || data[3] == 0)
    {
        out.push(level("Battery", "speaker", v));
    }
    if out.is_empty() {
        return Err(Failure::IncompatibleResponse.into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::fd::OwnedFd, os::unix::net::UnixStream};
    #[test]
    fn soundlink_preserves_prompt_language() {
        let (client, mut peer) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            for (query, reply) in [
                ("00010100", "0001030101"),
                ("01040100", "0104030114"),
                ("01030100", "0103030183"),
                ("0103020123", "01030301a3"),
                ("02020100", "0202030140"),
            ] {
                let mut packet = vec![0; query.len() / 2];
                peer.read_exact(&mut packet).unwrap();
                assert_eq!(packet, hex(query));
                peer.write_all(&hex(reply)).unwrap();
            }
        });
        let result = controls(
            File::from(OwnedFd::from(client)),
            &Request {
                op: "set".into(),
                profile: "soundlink".into(),
                id: "prompts".into(),
                value: "On".into(),
                ..Default::default()
            },
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(result[0].value, "20 min");
        assert_eq!(result[1].value, "On");
        assert_eq!(result[2].value, "64%");
    }
}

//! Nothing and CMF. Re-check each optional setting on the live link.
//! An acknowledged command alone does not mean the requested value stuck.
use super::*;
struct Link {
    file: File,
    seq: u8,
}
impl Link {
    fn ask(&mut self, cmd: u16, data: &[u8]) -> Result<Vec<u8>> {
        let [lo, hi] = cmd.to_le_bytes();
        let mut frame = vec![85, 96, 1, lo, hi, data.len() as u8, 0, self.seq];
        frame.extend(data);
        self.seq = self.seq.wrapping_add(1);
        self.file.write_all(&nothing(frame))?;
        for _ in 0..12 {
            let mut h = [0; 8];
            self.file.read_exact(&mut h)?;
            let n = u16::from_le_bytes([h[5], h[6]]) as usize;
            if h[0] != 85 || h[2] != 1 || n > 2048 || h[1] & 32 == 0 {
                return Err(Failure::InvalidStatus.into());
            }
            let mut reply = vec![0; n + 2];
            self.file.read_exact(&mut reply)?;
            let mut check = h.to_vec();
            check.extend(&reply[..n]);
            if nothing(check)[8 + n..] != reply[n..] {
                return Err(Failure::InvalidStatus.into());
            }
            if h[3..5] == (cmd & 0x7fff).to_le_bytes() {
                if h[1] & 31 != 0 {
                    return Err(Failure::IncompatibleResponse.into());
                }
                reply.truncate(n);
                return Ok(reply);
            }
        }
        Err(Failure::ResponseTimeout.into())
    }
    fn noise(&mut self) -> Result<u8> {
        let p = self.ask(0xc01e, &[3])?;
        p.chunks_exact(3)
            .find(|s| s[0] == 1)
            .map(|s| s[1])
            .ok_or_else(|| Failure::InvalidStatus.into())
    }
}
pub(super) fn controls(file: File, r: &Request) -> Result<Vec<Control>> {
    let mut link = Link { file, seq: 3 };
    let mut mode = link.noise()?;
    let product = link
        .ask(0xc01c, &[])
        .ok()
        .and_then(|p| p.try_into().ok())
        .map(u16::from_le_bytes);
    let known = matches!(product, Some(0xb155 | 0xb171 | 0xb172 | 0xb184 | 0xb187));
    let modes = if mode == 4 || known {
        &["Off", "ANC", "Ambient", crate::mark("Adaptive")][..]
    } else {
        &ANC
    };
    let mut handled = r.op != "set";
    if !handled && r.id == "noise" {
        let next = [5, 1, 7, 4][idx(modes, &r.value)? as usize];
        link.ask(0xf00f, &[1, next, 0])?;
        mode = link.noise()?;
        if mode != next {
            return Err(Failure::Unconfirmed.into());
        }
        handled = true;
    }
    let label = match mode {
        1..=3 => "ANC",
        4 => crate::mark("Adaptive"),
        5 => "Off",
        7 => "Ambient",
        _ => return Err(Failure::InvalidStatus.into()),
    };
    let mut out = vec![control("noise", "Noise control", label, modes)];
    for (id, label, read, write, off) in [
        ("gaming", crate::mark("Low latency"), 0xc041, 0xf040, 2),
        ("multipoint", "Dual connection", 0xc027, 0xf01a, 0),
        ("spatial", crate::mark("Spatial audio"), 0xc04f, 0xf052, 0),
    ] {
        if !known || (id == "spatial" && !matches!(product, Some(0xb172 | 0xb184 | 0xb187))) {
            continue;
        }
        let Ok(mut raw) = link.ask(read, &[]) else {
            continue;
        };
        if raw.is_empty()
            || (raw[0] != 1 && raw[0] != off)
            || (id == "spatial" && (raw.len() > 2 || raw.get(1).is_some_and(|v| *v > 1)))
        {
            continue;
        }
        if !handled && r.id == id {
            let next = [off, 1][idx(&["Off", "On"], &r.value)? as usize];
            raw[0] = next;
            if id != "spatial" {
                raw.truncate(1);
            }
            link.ask(write, &raw)?;
            if link.ask(read, &[])?.first() != Some(&next) {
                return Err(Failure::Unconfirmed.into());
            }
            handled = true;
        }
        out.push(control(
            id,
            label,
            if raw[0] == 1 { "On" } else { "Off" },
            &["Off", "On"],
        ));
    }
    if !handled {
        return Err(Failure::IncompatibleResponse.into());
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::fd::OwnedFd, os::unix::net::UnixStream};
    #[test]
    fn low_lag_requires_readback() {
        let (client, mut peer) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            for (i, (cmd, query, reply)) in [
                (0xc01eu16, vec![3], vec![1, 5, 0]),
                (0xc01c, vec![], vec![0x84, 0xb1]),
                (0xc041, vec![], vec![2]),
                (0xf040, vec![1], vec![]),
                (0xc041, vec![], vec![1]),
                (0xc027, vec![], vec![0]),
                (0xc04f, vec![], vec![0]),
            ]
            .into_iter()
            .enumerate()
            {
                let mut packet = vec![0; 10 + query.len()];
                peer.read_exact(&mut packet).unwrap();
                assert_eq!(&packet[3..5], &cmd.to_le_bytes());
                assert_eq!(&packet[8..8 + query.len()], &query);
                let mut answer = vec![
                    85,
                    32,
                    1,
                    cmd as u8,
                    (cmd >> 8) as u8 & 127,
                    reply.len() as u8,
                    0,
                    3 + i as u8,
                ];
                answer.extend(reply);
                peer.write_all(&nothing(answer)).unwrap();
            }
        });
        let result = controls(
            File::from(OwnedFd::from(client)),
            &Request {
                op: "set".into(),
                id: "gaming".into(),
                value: "On".into(),
                ..Default::default()
            },
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(result[1].value, "On");
        assert_eq!(result[0].choices.last().unwrap(), "Adaptive");
    }
}

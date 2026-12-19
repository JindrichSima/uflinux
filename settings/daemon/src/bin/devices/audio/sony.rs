//! Sony MDR v2. Both protocol generations carry NCASM on table 1.
//! See docs/bluetooth.md and PairFree's Sony protocol sections 2–5.
use super::*;
use std::io::BufReader;

const TABLE1: u8 = 0x0c;
const ACK: u8 = 1;
fn frame(kind: u8, sequence: u8, payload: &[u8]) -> Vec<u8> {
    let mut body = vec![kind, sequence];
    body.extend((payload.len() as u32).to_be_bytes());
    body.extend(payload);
    body.push(sum(&body));
    let mut wire = vec![0x3e];
    for b in body {
        if (0x3c..=0x3e).contains(&b) {
            wire.extend([0x3d, b & !0x10]);
        } else {
            wire.push(b);
        }
    }
    wire.push(0x3c);
    wire
}

fn read_frame(reader: &mut impl Read) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    let mut escaped = false;
    let mut started = false;
    for byte in reader.bytes().take(4096) {
        let byte = byte?;
        match byte {
            0x3e => {
                body.clear();
                started = true;
                escaped = false;
            }
            _ if !started => continue,
            0x3c => {
                if escaped
                    || body.len() < 7
                    || body[1] > 1
                    || body.pop() != Some(sum(&body))
                    || u32::from_be_bytes(body[2..6].try_into()?) as usize != body.len() - 6
                {
                    return Err(Failure::IncompatibleResponse.into());
                }
                return Ok(body);
            }
            0x2c..=0x2e if escaped => {
                body.push(byte | 0x10);
                escaped = false;
            }
            _ if escaped => break,
            0x3d => escaped = true,
            _ => body.push(byte),
        }
    }
    Err(Failure::IncompatibleResponse.into())
}
struct Link {
    stream: BufReader<File>,
    send: u8,
    last: Option<u8>,
}
impl Link {
    fn request(&mut self, data: &[u8], reply: Option<[u8; 2]>) -> Result<Vec<u8>> {
        self.stream
            .get_mut()
            .write_all(&frame(TABLE1, self.send, data))?;
        let mut ack = false;
        let mut result = None;
        for _ in 0..32 {
            let packet = read_frame(&mut self.stream)?;
            let seq = packet[1];
            let payload = &packet[6..];
            match packet[0] {
                ACK if payload.is_empty() && seq == self.send ^ 1 => ack = true,
                TABLE1 | 0x0e => {
                    self.stream.get_mut().write_all(&frame(ACK, seq ^ 1, &[]))?;
                    if self.last.replace(seq) != Some(seq)
                        && packet[0] == TABLE1
                        && reply.is_some_and(|id| payload.starts_with(&id))
                    {
                        result = Some(payload.to_vec());
                    }
                }
                _ => (),
            }
            if ack && (reply.is_none() || result.is_some()) {
                self.send ^= 1;
                return Ok(result.unwrap_or_default());
            }
        }
        Err(Failure::IncompatibleResponse.into())
    }
    fn status(&mut self, kind: u8) -> Result<(usize, Vec<u8>)> {
        let p = self.request(&[0x66, kind], Some([0x67, kind]))?;
        // WF-1000XM4 can include an extra NC value in type 17.
        if !matches!(
            (kind, p.len()),
            (0x15..=0x17, 8) | (0x17 | 0x18, 7) | (0x19, 9)
        ) || p[3] > 1
            || p[4] > 1
        {
            return Err(Failure::IncompatibleResponse.into());
        }
        Ok((if p[3] == 0 { 0 } else { 1 + p[4] as usize }, p))
    }
}
pub(super) fn controls(f: File, r: &Request) -> Result<Vec<Control>> {
    let mut link = Link {
        stream: BufReader::new(f),
        send: 0,
        last: None,
    };
    if link.request(&[0, 0], Some([1, 0]))?.len() != 8 {
        return Err(Failure::IncompatibleResponse.into());
    }
    let functions = link.request(&[6, 0], Some([7, 0]))?;
    if functions.len() < 3 || functions.len() != 3 + functions[2] as usize * 2 {
        return Err(Failure::IncompatibleResponse.into());
    }
    let kind = functions[3..]
        .chunks_exact(2)
        .find_map(|f| match f[0] {
            0x68 => Some(0x15),
            0x6a..=0x6d => Some(f[0] - 0x54),
            _ => None,
        })
        .ok_or(Failure::IncompatibleResponse)?;
    let (mut current, mut payload) = link.status(kind)?;
    if r.op == "set" {
        if r.id != "noise" {
            return Err(crate::mark("Unsupported command").into());
        }
        let mode = idx(&ANC, &r.value)?;
        payload[0] = 0x68;
        payload[2] = 1;
        payload[3] = u8::from(mode != 0);
        if mode != 0 {
            payload[4] = mode - 1;
        }
        if mode == 1 && payload.len() == 8 && payload[5] == 0 {
            payload[5] = 2;
        }
        link.request(&payload, None)?;
        current = link.status(kind)?.0;
        if current != mode as usize {
            return Err(Failure::Unconfirmed.into());
        }
    }
    Ok(vec![control("noise", "Noise control", ANC[current], &ANC)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::{fd::OwnedFd, unix::net::UnixStream};
    #[test]
    fn framing() {
        assert_eq!(frame(ACK, 1, &[]), hex("3e010100000000023c"));
        let mut raw = frame(TABLE1, 0, &[0x3c, 0x3d, 0x3e]);
        assert_eq!(
            &read_frame(&mut raw.as_slice()).unwrap()[6..],
            &[0x3c, 0x3d, 0x3e]
        );
        raw[1] ^= 1;
        assert!(read_frame(&mut raw.as_slice()).is_err());
    }
    #[test]
    fn set_and_verify() {
        let (client, mut peer) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            for (i, (request, response)) in [
                ("0000", "0100030000000000"),
                ("0600", "0700016b01"),
                ("6617", "671701000000010b"),
                ("681701010002010b", ""),
                ("6617", "671701010002010b"),
            ]
            .iter()
            .enumerate()
            {
                let seq = (i % 2) as u8;
                let data = read_frame(&mut peer).unwrap();
                assert_eq!(&data[..2], &[TABLE1, seq]);
                assert_eq!(&data[6..], hex(request));
                peer.write_all(&frame(ACK, seq ^ 1, &[])).unwrap();
                if response.is_empty() {
                    continue;
                }
                let remote = if i == 4 { 1 } else { seq };
                peer.write_all(&frame(TABLE1, remote, &hex(response)))
                    .unwrap();
                assert_eq!(&read_frame(&mut peer).unwrap()[..2], &[ACK, remote ^ 1]);
            }
        });
        let r = Request {
            op: "set".into(),
            id: "noise".into(),
            value: "ANC".into(),
            ..Default::default()
        };
        let result = controls(File::from(OwnedFd::from(client)), &r).unwrap();
        server.join().unwrap();
        assert_eq!(result[0].value, "ANC");
    }
}

//! Classic Bluetooth transports and model-specific codecs. Wire-format
//! sources and model limits are listed in docs/bluetooth.md.
use super::*;
use std::os::unix::process::CommandExt;
use std::{fs::File, io::Write, os::fd::FromRawFd, process::Command, time::Duration};
const ANC: [&str; 3] = ["Off", "ANC", "Ambient"];
fn address(s: &str) -> Result<[u8; 6]> {
    let data: Vec<_> = s
        .split(':')
        .rev()
        .map(|n| u8::from_str_radix(n, 16))
        .collect::<std::result::Result<_, _>>()?;
    data.try_into().map_err(|_| "Invalid address".into())
}
fn channel(records: &str, uuid: &str) -> Option<u8> {
    let uuid = uuid.to_ascii_lowercase();
    let mut matched = false;
    for line in records.lines() {
        let line = line.trim().to_ascii_lowercase();
        if line.starts_with("service rec") || line.starts_with("service name") {
            matched = false;
        }
        if line.contains(&uuid)
            || (uuid.starts_with("0000") && line.contains(&format!("(0x{})", &uuid[4..8])))
        {
            matched = true;
        }
        if matched && let Some(n) = line.strip_prefix("channel: ") {
            return n.parse().ok().filter(|n| (1..=30).contains(n));
        }
    }
    None
}
fn connect(r: &Request) -> Result<File> {
    let addr = address(&r.address)?;
    let l2 = r.profile == "apple";
    let mut remote = [0u8; 14];
    remote[..2].copy_from_slice(&(libc::AF_BLUETOOTH as u16).to_ne_bytes());
    let mut local = remote;
    if l2 {
        remote[2..4].copy_from_slice(&0x1001u16.to_le_bytes());
        remote[4..10].copy_from_slice(&addr);
    } else {
        let profiles: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../../../../data/bluetooth/devices.json"))?;
        let p = profiles
            .iter()
            .find(|p| p["profile"] == r.profile)
            .ok_or("Unknown model")?;
        let mut browse = Command::new("/usr/bin/sdptool");
        if !r.source.is_empty() {
            browse.args(["-i", &r.source]);
        }
        // Do not leave an SDP transaction behind if the parent is cancelled.
        let parent = std::process::id();
        unsafe {
            browse.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() as u32 != parent {
                    return Err(std::io::Error::from_raw_os_error(libc::ECANCELED));
                }
                Ok(())
            });
        }
        let records = browse
            .args(["browse", &r.address])
            .env("LC_ALL", "C")
            .output()?;
        let records = String::from_utf8_lossy(&records.stdout);
        let port = p["uuids"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|u| channel(&records, u.as_str()?))
            .ok_or("No control channel")?;
        remote[2..8].copy_from_slice(&addr);
        remote[8] = port;
    }
    let len = if l2 { 14 } else { 10 };
    let offset = if l2 { 4 } else { 2 };
    let fd = unsafe {
        libc::socket(
            libc::AF_BLUETOOTH,
            (if l2 {
                libc::SOCK_SEQPACKET
            } else {
                libc::SOCK_STREAM
            }) | libc::SOCK_CLOEXEC,
            if l2 { 0 } else { 3 },
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // sockaddr_rc and sockaddr_l2 both contain a native family and bdaddr_t.
    let f = unsafe { File::from_raw_fd(fd) };
    if !r.source.is_empty() {
        local[offset..offset + 6].copy_from_slice(&address(&r.source)?);
        if unsafe { libc::bind(fd, local.as_ptr().cast(), len) } != 0 {
            return Err("Adapter unavailable".into());
        }
    }
    let timeout = libc::timeval {
        tv_sec: 1,
        tv_usec: 200000,
    };
    let security = [2u8, 0];
    unsafe {
        if libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            (&timeout as *const libc::timeval).cast(),
            std::mem::size_of_val(&timeout) as _,
        ) != 0
            || libc::setsockopt(fd, 274, 4, security.as_ptr().cast(), 2) != 0
            || libc::connect(fd, remote.as_ptr().cast(), len) != 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    Ok(f)
}
fn hex(s: &str) -> Vec<u8> {
    s.as_bytes()
        .chunks_exact(2)
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
        .collect()
}
fn sum(p: &[u8]) -> u8 {
    p.iter().fold(0u8, |a, b| a.wrapping_add(*b))
}
fn samsung(mode: u8) -> Vec<u8> {
    let mut v = vec![0xfd, 4, 0, 120, mode];
    let mut crc = 0u16;
    for n in &v[3..] {
        crc ^= (*n as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            }
        }
    }
    v.extend(crc.to_le_bytes());
    v.push(0xdd);
    v
}
fn nothing(mut v: Vec<u8>) -> Vec<u8> {
    let mut crc = 0xffffu16;
    for n in &v {
        crc ^= *n as u16;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xa001
            } else {
                crc >> 1
            }
        }
    }
    v.extend(crc.to_le_bytes());
    v
}
fn sony(seq: u8, data: &[u8]) -> Vec<u8> {
    let mut p = vec![14, seq, 0, 0, 0, data.len() as u8];
    p.extend(data);
    p.push(sum(&p));
    let mut frame = vec![62];
    for b in p {
        if (60..=62).contains(&b) {
            frame.extend([61, b & !16])
        } else {
            frame.push(b)
        }
    }
    frame.push(60);
    frame
}
fn pixel(mode: u8) -> Vec<u8> {
    let mut frame = hex("002b0310121dea71de7e251d9a8c9e2a04220268");
    frame.push(mode);
    let mut crc = !0u32;
    for n in &frame {
        crc ^= *n as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb88320
            } else {
                crc >> 1
            }
        }
    }
    frame.extend((!crc).to_le_bytes());
    let mut out = vec![126];
    for b in frame {
        if matches!(b, 125 | 126) {
            out.extend([125, b ^ 32])
        } else {
            out.push(b)
        }
    }
    out.push(126);
    out
}
fn recv(f: &mut File, sign: &[u8], min: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    let mut buf = [0u8; 2048];
    while data.len() < 16384 {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(pos) = data.windows(sign.len()).position(|s| s == sign)
            && data.len() >= pos + min
        {
            return Ok(data.split_off(pos));
        }
    }
    Err("No recognized device response".into())
}
fn idx(options: &[&str], v: &str) -> Result<u8> {
    options
        .iter()
        .position(|s| *s == v)
        .map(|i| i as u8)
        .ok_or_else(|| "Unsupported value".into())
}
fn level(label: &str, id: &str, value: u8) -> Control {
    info(id, label, format!("{}%", value & 127))
}
pub(super) fn execute(r: &Request) -> Result<Vec<Control>> {
    protocol(r, connect(r)?)
}
fn protocol(r: &Request, mut f: File) -> Result<Vec<Control>> {
    let mut controls = Vec::new();
    let mut choices = &ANC[..];
    let mut label = "Noise control";
    let mut id = "noise";
    let mut current = None;
    let mut write = Vec::new();
    let mut ack = Vec::new();
    let set = r.op == "set";
    let profile = r.profile.as_str();
    let mode = if set && r.id == "noise" {
        idx(&ANC, &r.value)?
    } else {
        0
    };
    match profile {
        "pebble" => {
            // Endpoint 16, firmware version. Skip unrelated asynchronous messages.
            f.write_all(&[0, 1, 0, 16, 0])?;
            for _ in 0..16 {
                let mut header = [0; 4];
                f.read_exact(&mut header)?;
                let len = u16::from_be_bytes([header[0], header[1]]) as usize;
                if len > 4096 {
                    break;
                }
                let mut payload = vec![0; len];
                f.read_exact(&mut payload)?;
                if header[2..] == [0, 16] && len >= 37 {
                    let v = std::str::from_utf8(&payload[5..37])?
                        .split('\0')
                        .next()
                        .unwrap_or("");
                    if v.starts_with('v') {
                        return Ok(vec![info("firmware", "Firmware", v)]);
                    }
                }
            }
            return Err("Missing watch response".into());
        }
        "samsung" => {
            let p = recv(&mut f, &[0xfd], 17)?;
            let p = p
                .windows(4)
                .position(|w| w[0] == 253 && w[3] == 97)
                .and_then(|i| p.get(i + 4..))
                .filter(|p| p.len() >= 13)
                .ok_or("Missing status")?;
            controls.extend([level("Left", "left", p[2]), level("Right", "right", p[3])]);
            current = Some(p[12]);
            write = samsung(mode);
            ack = vec![66, 120, mode];
        }
        "nothing" => {
            f.write_all(&nothing(hex("5560011ec001000303")))?;
            let p = recv(&mut f, &[0x1e, 0x40], 7)?;
            current = match p[6] {
                5 => Some(0),
                1..=4 => Some(1),
                7 => Some(2),
                _ => None,
            };
            write = nothing(vec![
                85,
                96,
                1,
                15,
                240,
                3,
                0,
                4,
                1,
                [5, 1, 7][mode as usize],
                0,
            ]);
            ack = vec![15, 112];
        }
        "q30" | "motion" => {
            let motion = profile == "motion";
            f.write_all(&hex(if motion {
                "08ee00000001010900"
            } else {
                "08ee00000001010a0002"
            }))?;
            let p = recv(&mut f, &hex("09ff0000010101"), if motion { 36 } else { 48 })?;
            if motion {
                choices = &["Bass Up", "Bass Off", "Voice", "Heavy", "Classic"];
                id = "eq";
                label = "Equalizer";
                current = Some(p[35]);
                if set {
                    write = hex("08ee00000002810a00");
                    write.push(idx(choices, &r.value)?);
                    ack = hex("09ff0000010281")
                }
            } else {
                current = [2, 0, 1].iter().position(|n| *n == p[44]).map(|i| i as u8);
                write = hex("08ee00000006810e00");
                write.push([2, 0, 1][mode as usize]);
                write.extend(&p[45..48]);
                write.push(sum(&write));
                ack = hex("09ff0000010681");
            }
        }
        "apple" => {
            for packet in [
                "00000400010002000000000000000000",
                "040004004d00d700000000000000",
                "040004000f00ffffffff",
            ] {
                f.write_all(&hex(packet))?;
            }
            let p = recv(&mut f, &hex("0400040009000d"), 8)?;
            current = p[7].checked_sub(1);
            write = vec![4, 0, 4, 0, 9, 0, 13, mode + 1, 0, 0, 0];
            ack = write.clone();
        }
        "sony" => {
            f.write_all(&sony(0, &[0x66, 0x17]))?;
            let p = recv(&mut f, &[0x67, 0x17], 7)?;
            f.write_all(&hex("3e010100000000023c"))?;
            current = Some(if p[3] == 0 { 0 } else { 1 + p[4].min(1) });
            write = sony(
                1,
                &[
                    0x68,
                    0x17,
                    1,
                    (mode > 0) as u8,
                    (mode == 2) as u8,
                    p[5],
                    p[6],
                ],
            );
            ack = hex("3e010000000000013c");
        }
        "soundpeats" | "earfun" => {
            let cmd = if profile == "soundpeats" { 16 } else { 20 };
            f.write_all(&[255, 4, 0, 0, 0, 10, 3, cmd + 1])?;
            let p = recv(&mut f, &[0, 10, 131, cmd + 1, 0], 6)?;
            current = Some(p[5]);
            write = vec![255, 4, 0, 1, 0, 10, 3, cmd, mode];
            ack = vec![0, 10, 131, cmd, 0];
        }
        "1more" => {
            f.write_all(&hex("1101005f000000014e"))?;
            let p = recv(&mut f, &[0, 95, 0, 1], 8)?;
            current = Some(match p[7] {
                0 => 0,
                3 | 5 | 6 => 2,
                _ => 1,
            });
            write = hex("1101005e000100024d");
            write.push([0, 1, 3][mode as usize]);
            ack = hex("005e0001");
        }
        "bose" | "soundlink" => {
            f.write_all(&hex("00010100"))?;
            recv(&mut f, &[0, 1, 3], 4)?;
            if profile == "bose" {
                choices = &["Quiet", "Aware"];
                id = "listening";
                label = "Listening mode";
                f.write_all(&hex("1f030100"))?;
                current = Some(recv(&mut f, &[31, 3, 3], 5)?[4]);
                if set {
                    write = vec![31, 3, 5, 2, idx(choices, &r.value)?, 0];
                    ack = vec![31, 3, 6];
                }
            } else {
                choices = &["Never", "5 min", "20 min", "1 hour"];
                id = "standby";
                label = "Standby timer";
                f.write_all(&hex("01040100"))?;
                let n = recv(&mut f, &[1, 4, 3], 5)?[4];
                let times = [0, 5, 20, 60];
                current = times.iter().position(|t| *t == n).map(|i| i as u8);
                if set {
                    write = vec![1, 4, 2, 1, times[idx(choices, &r.value)? as usize]];
                    ack = vec![1, 4, 3];
                }
            }
        }
        "jabra" => {
            f.write_all(&hex("04092a4713be01"))?;
            let p = recv(&mut f, &[19, 190, 1], 4)?;
            let modes = [1, 4, 2];
            current = modes.iter().position(|n| *n == p[3]).map(|i| i as u8);
            write = vec![4, 9, 43, 136, 19, 190, 1, modes[mode as usize]];
            ack = vec![19, 190, 1];
        }
        "cambridge" => {
            f.write_all(&hex("ff010000000a0780"))?;
            let p = recv(&mut f, &hex("000a878000"), 21)?;
            controls.push(info(
                "firmware",
                "Firmware",
                format!("{}.{}.{}", p[15], p[16], p[17]),
            ));
            id = "ambient";
            label = "Sound through";
            choices = &["Off", "On"];
            if set {
                write = hex("ff010001000a0798");
                write.push(2 - idx(choices, &r.value)?);
                ack = hex("000a879800");
            }
        }
        "sennheiser" => {
            f.write_all(&hex("ff03000004951a05"))?;
            let p = recv(&mut f, &hex("04951b05"), 5)?;
            choices = &["Off", "ANC"];
            current = Some(p[4]);
            write = hex("ff03000104951a04");
            write.push(mode);
            ack = hex("04951b04");
        }
        "baseus" => {
            f.write_all(&[186, 51])?;
            current = Some(recv(&mut f, &[170, 51], 3)?[2]);
            write = vec![186, 52, mode, if mode == 1 { 104 } else { 255 }];
            ack = vec![170, 52];
        }
        "skull" => {
            choices = &["Off", "ANC"];
            f.write_all(b"AT.UIAUDIO=anc\r\n")?;
            let p = recv(&mut f, b":", 3)?;
            current = Some(u8::from(p.starts_with(b":on")));
            write = format!(
                "AT.UIAUDIO=anc,{}\r\n",
                if mode == 1 { "on" } else { "off" }
            )
            .into_bytes();
            ack = b"OK".to_vec();
        }
        "pixel" => {
            f.write_all(&hex("7e002b0310121dea71de7d5e2551aed0ae2a02200dd44561d07e"))?;
            let p = recv(&mut f, &hex("51aed0ae"), 8)?;
            current = p
                .windows(2)
                .find(|s| s[0] == 104)
                .and_then(|s| s[1].checked_sub(1));
            write = pixel(mode + 1);
            ack = hex("1d9a8c9e");
        }
        "hey" => {
            f.write_all(&hex("aa0700000601010000"))?;
            let p = recv(&mut f, &hex("068101"), 11)?;
            if p[5] != 0 {
                return Err("Battery read rejected".into());
            }
            for (i, pair) in p[7..]
                .chunks_exact(2)
                .take(p[6].min(3) as usize)
                .enumerate()
            {
                if pair[1] & 127 <= 100 {
                    controls.push(level(
                        &format!("Component {}", i + 1),
                        &format!("level{i}"),
                        pair[1],
                    ));
                }
            }
            return Ok(controls);
        }
        "huawei" => {
            f.write_all(&hex("5a00050001080100f53d"))?;
            let p = recv(&mut f, &[1, 8], 10)?;
            let pos = p
                .windows(2)
                .position(|w| w[0] == 2 && matches!(w[1], 2 | 3))
                .ok_or("Missing levels")?;
            for (i, b) in p[pos + 2..].iter().take(p[pos + 1] as usize).enumerate() {
                if *b <= 100 {
                    controls.push(level(
                        ["Left", "Right", "Case"][i],
                        ["left", "right", "case"][i],
                        *b,
                    ));
                }
            }
            return Ok(controls);
        }
        "jbl" | "dell" => {
            f.write_all(&hex("055a040001090500"))?;
            let filter = recv(&mut f, &hex("0109050000"), 6)?[5];
            return Ok(vec![info(
                "filter",
                "Active noise filter",
                match filter {
                    0 => "Off",
                    1..=4 => "ANC",
                    _ => "Ambient",
                },
            )]);
        }
        "moondrop" => {
            f.write_all(&hex("ff010000000a0300"))?;
            recv(&mut f, &hex("000a83000003"), 6)?;
            f.write_all(&hex("ff030001001d1a0101"))?;
            let p = recv(&mut f, &hex("001d1b0101"), 6)?;
            return Ok(vec![level("earbud", "Earbud battery", p[5])]);
        }
        _ => return Err("Unknown codec".into()),
    }
    if set {
        if r.id != id || write.is_empty() || ack.is_empty() {
            return Err("Unsupported command".into());
        }
        let n = idx(choices, &r.value)?;
        f.write_all(&write)?;
        std::thread::sleep(Duration::from_millis(40));
        recv(&mut f, &ack, ack.len())?;
        current = Some(n);
    }
    controls.insert(
        0,
        control(
            id,
            label,
            current
                .and_then(|i| choices.get(i as usize))
                .copied()
                .unwrap_or("Unknown"),
            choices,
        ),
    );
    Ok(controls)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn noise_control_round_trip() {
        use std::os::fd::OwnedFd;
        use std::os::unix::net::UnixStream;
        let (client, mut peer) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            let mut status = vec![0xfd, 18, 0, 97, 1, 1, 86, 92];
            status.resize(17, 0);
            peer.write_all(&status).unwrap();
            let mut command = [0; 8];
            peer.read_exact(&mut command).unwrap();
            assert_eq!(command.as_slice(), hex("fd04007801d191dd"));
            peer.write_all(&[66, 120, 1]).unwrap();
        });
        let r = Request {
            profile: "samsung".into(),
            op: "set".into(),
            id: "noise".into(),
            value: "ANC".into(),
            ..Default::default()
        };
        let result = protocol(&r, File::from(OwnedFd::from(client))).unwrap();
        server.join().unwrap();
        assert_eq!(result[0].value, "ANC");
        assert!(result[0].quick);
        assert_eq!(result[1].value, "86%");
    }
    #[test]
    fn vectors() {
        assert_eq!(samsung(1), hex("fd04007801d191dd"));
        assert_eq!(
            nothing(hex("5560011ec001000303")),
            hex("5560011ec0010003039de9")
        );
        assert_eq!(
            pixel(4),
            hex("7e002b0310121dea71de7d5e251d9a8c9e2a0422026804111dd67b7e")
        );
        assert_eq!(
            address("11:22:33:44:55:66").unwrap(),
            [102, 85, 68, 51, 34, 17]
        );
        assert_eq!(
            channel(
                "Service Name: Audio\nChannel: 4\nService Name: Serial\n Serial Port (0x1101)\nChannel: 7",
                "00001101-0000-1000-8000-00805f9b34fb"
            ),
            Some(7)
        );
    }
}

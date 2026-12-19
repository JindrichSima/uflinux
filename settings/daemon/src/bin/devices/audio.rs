//! Classic Bluetooth transports and model-specific codecs. Wire-format
//! sources and model limits are listed in docs/bluetooth.md.
mod apple;
mod bose;
mod buds;
mod nothing;
mod sony;
use super::*;
use std::os::unix::process::CommandExt;
use std::{fs::File, io::Write, os::fd::FromRawFd, process::Command, time::Duration};
const ANC: [&str; 3] = ["Off", "ANC", "Ambient"];
/// The Motion's equalizer presets. A marked label is a call, and a call inside an array literal
/// stops the compiler from promoting it, so the list the window draws is a const.
const MOTION_EQ: [&str; 5] = [
    crate::mark("Bass Up"),
    crate::mark("Bass Off"),
    crate::mark("Voice"),
    crate::mark("Heavy"),
    crate::mark("Classic"),
];
fn address(s: &str) -> Result<[u8; 6]> {
    let data: Vec<_> = s
        .split(':')
        .rev()
        .map(|n| u8::from_str_radix(n, 16))
        .collect::<std::result::Result<_, _>>()?;
    data.try_into()
        .map_err(|_| crate::mark("Invalid address").into())
}
// Parse the class and protocol sections of the same SDP record. A
// vendor UUID beginning with 0000 does not imply a Bluetooth short UUID.
fn channel(records: &str, uuid: &str) -> Option<u8> {
    let short = uuid
        .strip_prefix("0000")
        .and_then(|u| u.strip_suffix("-0000-1000-8000-00805f9b34fb"))
        .filter(|s| s.len() == 4)
        .map(|s| format!("(0x{s})"));
    let (mut classes, mut matched, mut protocols, mut rfcomm) = (false, false, false, false);
    for line in records.lines().map(str::trim) {
        match line {
            "Service Class ID List:" => {
                (classes, matched, protocols, rfcomm) = (true, false, false, false);
            }
            "Protocol Descriptor List:" => {
                protocols = classes && matched;
                classes = false;
                rfcomm = false;
            }
            _ if line.starts_with(crate::mark("Service "))
                || line.ends_with("List:")
                || line.is_empty() =>
            {
                (classes, matched, protocols, rfcomm) = (false, false, false, false);
            }
            _ if classes => {
                matched |= line
                    .strip_prefix("UUID 128: ")
                    .is_some_and(|id| id.eq_ignore_ascii_case(uuid))
                    || short
                        .as_ref()
                        .is_some_and(|id| line.split_whitespace().last() == Some(id.as_str()));
            }
            _ if protocols && line.starts_with('"') => {
                rfcomm = line.ends_with("(0x0003)");
            }
            _ if protocols && rfcomm => {
                if let Some(port) = line
                    .strip_prefix("Channel: ")
                    .and_then(|s| s.parse::<u8>().ok())
                    .filter(|n| (1..=30).contains(n))
                {
                    return Some(port);
                }
            }
            _ => (),
        }
    }
    None
}
fn browse_services(r: &Request, rfcomm: bool) -> std::result::Result<String, Failure> {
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
    browse.arg("browse");
    if rfcomm {
        // Search SDP records containing the RFCOMM protocol descriptor
        // even if the device left them out of the public browse group.
        browse.args(["--uuid", "0x0003"]);
    }
    let records = browse
        .arg(&r.address)
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Failure::MissingSdpTool
            } else {
                Failure::ServiceLookup
            }
        })?;
    let output = String::from_utf8_lossy(&records.stdout);
    // A nested public browse can fail after returning useful records.
    if (!records.status.success() || output.contains("Service Search failed:"))
        && !output.contains("Service RecHandle:")
    {
        return Err(Failure::ServiceLookup);
    }
    Ok(output.into_owned())
}
fn discover(
    uuids: &[&str],
    mut browse: impl FnMut(bool) -> std::result::Result<String, Failure>,
) -> std::result::Result<u8, Failure> {
    // Limit discovery to RFCOMM first. Full service searches can fail
    // with EINVAL even on a connected device. Fall back for devices that
    // only support public browsing.
    let mut searched = false;
    for rfcomm in [true, false] {
        let records = match browse(rfcomm) {
            Ok(records) => records,
            Err(Failure::ServiceLookup) => continue,
            Err(e) => return Err(e),
        };
        searched = true;
        if let Some(port) = uuids.iter().find_map(|uuid| channel(&records, uuid)) {
            return Ok(port);
        }
    }
    Err(if searched {
        Failure::MissingChannel
    } else {
        Failure::ServiceLookup
    })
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
            .ok_or(crate::mark("Unknown model"))?;
        let uuids: Vec<_> = p["uuids"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|u| u.as_str())
            .collect();
        // The original Galaxy Buds Pro use SPP. Newer models expose
        // unrelated SPP channels. Older callers omit the model hint.
        let services = match (r.profile.as_str(), r.legacy_buds) {
            ("samsung", Some(true)) => &uuids[1..],
            ("samsung", Some(false)) => &uuids[..1],
            _ => &uuids[..],
        };
        let port = discover(services, |rfcomm| browse_services(r, rfcomm))?;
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
        return Err(Failure::Socket.into());
    }
    // sockaddr_rc and sockaddr_l2 both contain a native family and bdaddr_t.
    let f = unsafe { File::from_raw_fd(fd) };
    if !r.source.is_empty() {
        local[offset..offset + 6].copy_from_slice(&address(&r.source)?);
        if unsafe { libc::bind(fd, local.as_ptr().cast(), len) } != 0 {
            return Err(Failure::Adapter.into());
        }
    }
    let timeout = libc::timeval {
        tv_sec: if r.profile == "samsung" && r.id == "fit" {
            4
        } else {
            1
        },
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
        {
            return Err(Failure::Socket.into());
        }
        if libc::connect(fd, remote.as_ptr().cast(), len) != 0 {
            let code = match std::io::Error::last_os_error().raw_os_error() {
                Some(libc::EBUSY | libc::EADDRINUSE | libc::EALREADY) => Failure::ChannelBusy,
                _ => Failure::ChannelConnect,
            };
            return Err(code.into());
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
fn samsung_crc(message: &[u8]) -> u16 {
    let mut crc = 0u16;
    for n in message {
        crc ^= (*n as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            }
        }
    }
    crc
}
fn samsung_frame(message: &[u8]) -> Vec<u8> {
    let mut frame = vec![0xfd];
    frame.extend(((message.len() + 2) as u16).to_le_bytes());
    frame.extend(message);
    frame.extend(samsung_crc(message).to_le_bytes());
    frame.push(0xdd);
    frame
}
fn samsung(mode: u8) -> Vec<u8> {
    samsung_frame(&[120, mode])
}

// RFCOMM is a stream. Battery updates and the first fragment of the
// extended status can share a read. Only accept complete, checked messages.
fn samsung_read(reader: &mut impl Read, accept: impl Fn(&[u8]) -> bool) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    let mut buf = [0; 1024];
    let mut pos = 0;
    while data.len() < 16384 {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        while pos + 3 <= data.len() {
            if data[pos] != 0xfd {
                pos += 1;
                continue;
            }
            let len = (u16::from_le_bytes([data[pos + 1], data[pos + 2]]) & 0x3ff) as usize;
            if len < 3 {
                pos += 1;
                continue;
            }
            let end = pos + 3 + len;
            if end >= data.len() {
                break;
            }
            let message = &data[pos + 3..end - 2];
            if data[end] != 0xdd
                || samsung_crc(message) != u16::from_le_bytes([data[end - 2], data[end - 1]])
            {
                pos += 1;
                continue;
            }
            if accept(message) {
                return Ok(message.to_vec());
            }
            pos = end + 1;
        }
    }
    Err(crate::mark("No matching Samsung message").into())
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
    Err(crate::mark("No recognized device response").into())
}
fn idx(options: &[&str], v: &str) -> Result<u8> {
    options
        .iter()
        .position(|s| *s == v)
        .map(|i| i as u8)
        .ok_or_else(|| "Unsupported value".into())
}
// Samsung message 97 has several incompatible layouts. Only use the later
// fields when the model UUID and the reported values agree with that layout.
fn samsung_parts(model: Option<u16>, p: &[u8]) -> Vec<Control> {
    let flags = if matches!(model, Some(355..=356 | 359..=361)) {
        p.get(43).copied()
    } else {
        None
    };
    let mut parts = vec![];
    for (id, label, n, mask, present) in [
        ("left", crate::mark("Left"), p[2], 16, p[6] >> 4 != 0),
        ("right", crate::mark("Right"), p[3], 4, p[6] & 15 != 0),
        ("case", crate::mark("Case"), p[7], 1, true),
    ] {
        let charging = flags.map(|b| b & mask != 0);
        if n > 100 || !present && charging != Some(true) {
            continue;
        }
        let mut part = level(label, id, n);
        part.style = Some(settings_core::ControlStyle {
            kind: "battery".into(),
            charging,
            ..Default::default()
        });
        parts.push(part);
    }
    parts
}

struct BudsSetting {
    control: Control,
    offset: usize,
    command: u8,
}
fn buds_settings(model: Option<u16>, p: &[u8]) -> Vec<BudsSetting> {
    if !matches!(model, Some(355..=356 | 359..=361)) {
        return vec![];
    }
    let mut list = vec![];
    let mut add =
        |id: &str, label: &str, offset: usize, command: u8, labels: &[&str], group: &str| {
            let Some(value) = p.get(offset).and_then(|n| labels.get(*n as usize)) else {
                return;
            };
            let mut c = control(id, label, value, labels);
            c.quick = id == "eq" || id == "ambient_level" || id == "conversation";
            c.style = Some(settings_core::ControlStyle {
                kind: if id == "ambient_level" {
                    "slider"
                } else if labels.len() == 2 {
                    "switch"
                } else {
                    "choice"
                }
                .into(),
                group: group.into(),
                order: list.len() as i16 + 1,
                ..Default::default()
            });
            list.push(BudsSetting {
                control: c,
                offset,
                command,
            });
        };
    let toggle = &["Off", "On"];
    add(
        "eq",
        "Equalizer",
        9,
        134,
        &[
            "Balanced",
            crate::mark("Bass boost"),
            crate::mark("Smooth"),
            "Dynamic",
            crate::mark("Clear"),
            crate::mark("Treble boost"),
            crate::mark("Custom"),
        ],
        "Sound",
    );
    add(
        "one_bud",
        crate::mark("Noise control with one earbud"),
        28,
        111,
        toggle,
        "Sound",
    );
    if matches!(model, Some(359..=361)) {
        add(
            "ambient_level",
            crate::mark("Ambient level"),
            23,
            132,
            &["0", "1", "2", "3", "4"],
            "Sound",
        );
        add(
            "conversation",
            crate::mark("Voice detect"),
            26,
            122,
            toggle,
            "Sound",
        );
        add(
            "conversation_delay",
            crate::mark("Resume after"),
            27,
            123,
            &["5 s", "10 s", "15 s"],
            "Sound",
        );
        add(
            "auto_pause",
            crate::mark("Pause when removed"),
            46,
            108,
            toggle,
            "Sound",
        );
        add(
            "siren",
            crate::mark("Siren detection"),
            52,
            222,
            toggle,
            "Sound",
        );
    }
    add(
        "sidetone",
        crate::mark("Ambient sound during calls"),
        33,
        139,
        toggle,
        crate::mark("Calls"),
    );
    add(
        "seamless",
        crate::mark("Seamless connection"),
        19,
        175,
        toggle,
        crate::mark("General"),
    );
    add(
        "reminder",
        crate::mark("Neck stretch reminder"),
        38,
        201,
        toggle,
        crate::mark("General"),
    );
    list
}

fn level(label: &str, id: &str, value: u8) -> Control {
    info(id, label, format!("{}%", value & 127))
}
pub(super) fn execute(r: &Request) -> Result<Vec<Control>> {
    let file = connect(r)?;
    protocol(r, file).map_err(|e| {
        if e.is::<Failure>() {
            return e;
        }
        if let Some(err) = e.downcast_ref::<std::io::Error>()
            && matches!(
                err.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            )
        {
            return Failure::ResponseTimeout.into();
        }
        Failure::IncompatibleResponse.into()
    })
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
    let mode = if set && r.id == "noise" && !matches!(profile, "apple" | "nothing") {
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
            return Err(crate::mark("Missing watch response").into());
        }
        "samsung" => {
            let status =
                samsung_read(&mut f, |msg| msg.len() >= 14 && msg[0] == 97).map_err(|e| match e
                    .downcast_ref::<std::io::Error>()
                    .map(|e| e.kind())
                {
                    Some(std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                        Failure::StatusTimeout
                    }
                    _ => Failure::InvalidStatus,
                })?;
            let p = &status[1..];
            controls = samsung_parts(r.model_id, p);
            let mut settings = buds_settings(r.model_id, p);
            let handled = buds::extend(&mut f, r, p, &mut controls)?;
            if set && r.id != "noise" && !handled {
                let Some(setting) = settings
                    .iter_mut()
                    .find(|setting| setting.control.id == r.id)
                else {
                    return Err(crate::mark("Unsupported command").into());
                };
                let n = setting
                    .control
                    .choices
                    .iter()
                    .position(|v| v == &r.value)
                    .ok_or(crate::mark("Unsupported value"))? as u8;
                let command = setting.command;
                f.write_all(&samsung_frame(&[command, n]))?;
                samsung_read(&mut f, |msg| {
                    msg == [66, command, n]
                        || (msg.first() == Some(&97) && msg.get(1 + setting.offset) == Some(&n))
                })
                .map_err(|_| Failure::Unconfirmed)?;
                setting.control.value = r.value.clone();
            }
            controls.extend(settings.into_iter().map(|s| s.control));
            current = (p[12] != 3).then_some(p[12]); // Adaptive on recent models
            write = samsung(mode);
            ack = vec![66, 120, mode];
        }
        "nothing" => return nothing::controls(f, r),
        "q30" | "motion" => {
            let motion = profile == "motion";
            f.write_all(&hex(if motion {
                "08ee00000001010900"
            } else {
                "08ee00000001010a0002"
            }))?;
            let p = recv(&mut f, &hex("09ff0000010101"), if motion { 36 } else { 48 })?;
            if motion {
                choices = &MOTION_EQ;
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
        "apple" => return apple::controls(f, r),
        "sony" => return sony::controls(f, r),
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
        "bose" | "soundlink" => return bose::controls(f, r),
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
            label = crate::mark("Sound through");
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
            let p = recv(&mut f, b":", 4)?;
            current = Some(match p.get(1..) {
                Some([b'o', b'n', b'\r' | b'\n', ..]) => 1,
                Some([b'o', b'f', b'f', ..]) => 0,
                _ => return Err(Failure::IncompatibleResponse.into()),
            });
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
                .and_then(|s| s[1].checked_sub(1))
                .filter(|n| *n != 3);
            write = pixel(mode + 1);
            ack = hex("1d9a8c9e");
        }
        "hey" => {
            f.write_all(&hex("aa0700000601010000"))?;
            let p = recv(&mut f, &hex("068101"), 11)?;
            if p[5] != 0 {
                return Err(crate::mark("Battery read rejected").into());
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
                .ok_or(crate::mark("Missing levels"))?;
            for (i, b) in p[pos + 2..].iter().take(p[pos + 1] as usize).enumerate() {
                if *b <= 100 {
                    controls.push(level(
                        [
                            crate::mark("Left"),
                            crate::mark("Right"),
                            crate::mark("Case"),
                        ][i],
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
                    0 => crate::mark("Off"),
                    1..=4 => crate::mark("ANC"),
                    _ => crate::mark("Ambient"),
                },
            )]);
        }
        "moondrop" => {
            f.write_all(&hex("ff010000000a0300"))?;
            recv(&mut f, &hex("000a83000003"), 6)?;
            f.write_all(&hex("ff030001001d1a0101"))?;
            let p = recv(&mut f, &hex("001d1b0101"), 6)?;
            return Ok(vec![level("earbud", crate::mark("Earbud battery"), p[5])]);
        }
        _ => return Err(crate::mark("Unknown codec").into()),
    }
    if current.is_some_and(|n| n as usize >= choices.len())
        || (current.is_none() && !matches!(profile, "apple" | "cambridge" | "samsung" | "pixel"))
    {
        return Err(Failure::IncompatibleResponse.into());
    }
    if set && !(profile == "samsung" && r.id != "noise") {
        if r.id != id || write.is_empty() || ack.is_empty() {
            return Err(crate::mark("Unsupported command").into());
        }
        let n = idx(choices, &r.value)?;
        f.write_all(&write)?;
        std::thread::sleep(Duration::from_millis(40));
        if profile == "samsung" {
            samsung_read(&mut f, |msg| {
                msg.starts_with(&ack)
                    || msg == [119, mode]
                    || (msg.first() == Some(&97) && msg.get(13) == Some(&mode))
            })
            .map_err(|_| Failure::Unconfirmed)?;
        } else {
            recv(&mut f, &ack, ack.len())?;
        }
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
    const BUDS_SERVICE: &str = "2e73a4ad-332d-41fc-90e2-16bef06523f2";
    #[test]
    fn targeted_discovery() {
        // The Buds4 expose a separate generic serial service as well.
        let records = format!(
            "Service RecHandle: 0x10001\nService Class ID List:\n  UUID 128: 00001101-0000-1000-8000-00805f9b34fb\nProtocol Descriptor List:\n  \"RFCOMM\" (0x0003)\n    Channel: 20\nService RecHandle: 0x10008\nService Class ID List:\n  UUID 128: {BUDS_SERVICE}\nProtocol Descriptor List:\n  \"RFCOMM\" (0x0003)\n    Channel: 27\n"
        );
        let port = discover(
            &[BUDS_SERVICE, "00001101-0000-1000-8000-00805f9b34fb"],
            |rfcomm| {
                assert!(rfcomm, "a full browse would fail on this device");
                Ok(records.clone())
            },
        )
        .unwrap();
        assert_eq!(port, 27);
        let port = discover(&[BUDS_SERVICE], |rfcomm| {
            if rfcomm {
                return Err(Failure::ServiceLookup);
            }
            Ok(records.clone())
        })
        .unwrap();
        assert_eq!(port, 27);
        assert!(
            discover(&[BUDS_SERVICE], |_| Ok(format!(
                "UUID 128: {BUDS_SERVICE}\nService RecHandle: 0x02\nChannel: 5"
            )))
            .is_err()
        );
    }
    #[test]
    fn match_only_service_classes_with_an_rfcomm_channel() {
        let record = |class: &str, protocol: &str, n: u8| {
            format!(
                "Service RecHandle: 0x06\nService Class ID List:\n  {class}\nProtocol Descriptor List:\n  \"{protocol}\" (0x{protocol})\n    Channel: {n}\n"
            )
        };
        let generic = record("Serial Port (0x1101)", "0003", 9);
        let vendor = record(&format!("UUID 128: {BUDS_SERVICE}"), "0003", 13);
        assert_eq!(
            channel(&generic, "00001101-d102-11e1-9b23-00025b00a5a5"),
            None
        );
        assert_eq!(
            channel(&generic, "00001101-0000-1000-8000-00805f9b34fb"),
            Some(9)
        );
        let bad = record(&format!("UUID 128: {BUDS_SERVICE}"), "0003", 31);
        let wrong = record(&format!("UUID 128: {BUDS_SERVICE}"), "0100", 6);
        assert_eq!(
            channel(&format!("{wrong}{bad}{generic}"), BUDS_SERVICE),
            None
        );
        assert_eq!(
            channel(
                &format!("Service Search failed: Invalid argument\n{bad}{vendor}"),
                BUDS_SERVICE
            ),
            Some(13)
        );
    }
    #[test]
    fn airpods_require_complete_listening_reply() {
        use std::os::fd::OwnedFd;
        use std::os::unix::net::UnixStream;
        for (packet, valid) in [
            ("0400040009000d02", false),
            ("0400040009000dff000000", false),
            ("0400040009000d02000000", true),
        ] {
            let (client, mut peer) = UnixStream::pair().unwrap();
            peer.write_all(&hex(packet)).unwrap();
            peer.shutdown(std::net::Shutdown::Write).unwrap();
            let req = Request {
                profile: "apple".into(),
                op: "probe".into(),
                ..Default::default()
            };
            let result = protocol(&req, File::from(OwnedFd::from(client)));
            assert_eq!(result.is_ok(), valid);
            if let Ok(controls) = result {
                assert_eq!(controls[0].value, "ANC");
            }
        }
    }
    #[test]
    fn discovery_errors() {
        assert!(matches!(
            discover(&[BUDS_SERVICE], |_| Err(Failure::ServiceLookup)),
            Err(Failure::ServiceLookup)
        ));
        assert!(matches!(
            discover(&[BUDS_SERVICE], |_| Ok(
                "Service Search failed: Invalid argument\nChannel: 2".into()
            )),
            Err(Failure::MissingChannel)
        ));
        let mut calls = 0;
        assert!(matches!(
            discover(&[BUDS_SERVICE], |_| {
                calls += 1;
                Err(Failure::MissingSdpTool)
            }),
            Err(Failure::MissingSdpTool)
        ));
        assert_eq!(calls, 1);
    }
    #[test]
    fn buds_widgets_require_model_and_valid_fields() {
        let mut p = [0u8; 60];
        p[2] = 65;
        p[3] = 72;
        p[6] = 0x10;
        p[7] = 255;
        p[43] = 16;
        let parts = samsung_parts(Some(355), &p);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].style.as_ref().unwrap().charging, Some(true));
        assert!(buds_settings(None, &p).is_empty());
        assert!(buds_settings(Some(355), &p[..9]).is_empty());
        assert!(
            !buds_settings(Some(355), &p)
                .iter()
                .any(|s| s.command == 122)
        );
        assert!(
            buds_settings(Some(359), &p)
                .iter()
                .any(|s| s.command == 122)
        );
        p[9] = 255;
        assert!(
            !buds_settings(Some(359), &p)
                .iter()
                .any(|s| s.command == 134)
        );
    }
    #[test]
    fn samsung_recorded_status() {
        // GalaxyBudsClient Buds2 extended status with a length flag set.
        let packet = hex(
            "fd2810610a0364640101113300033f2201003c013c0102000366000100100000000011020101000000bea3dd",
        );
        let msg = samsung_read(&mut packet.as_slice(), |m| m[0] == 97).unwrap();
        assert_eq!((msg[3], msg[4], msg[13]), (100, 100, 1));
    }
    #[test]
    fn samsung_fragmented_status() {
        let mut bad = samsung_frame(&[97; 64]);
        bad[7] ^= 1;
        let mut status = vec![97; 61];
        status[13] = 1;
        let packet = samsung_frame(&status);
        let mut first = bad;
        first.extend(samsung_frame(&[96; 20]));
        first.extend(&packet[..6]);
        let mut stream = first.as_slice().chain(&packet[6..]);
        assert_eq!(
            samsung_read(&mut stream, |msg| msg[0] == 97).unwrap(),
            status
        );
        assert!(samsung_read(&mut &packet[..16], |_| true).is_err());
    }
    #[test]
    fn buds4_equalizer_requires_matching_confirmation() {
        use std::{os::fd::OwnedFd, os::unix::net::UnixStream};
        for returned in [1, 3] {
            let (client, mut peer) = UnixStream::pair().unwrap();
            let server = std::thread::spawn(move || {
                let mut status = vec![0; 61];
                status[0] = 97;
                peer.write_all(&samsung_frame(&status)).unwrap();
                let mut command = [0; 8];
                peer.read_exact(&mut command).unwrap();
                assert_eq!(command.as_slice(), samsung_frame(&[134, 3]));
                peer.write_all(&samsung_frame(&[66, 134, returned]))
                    .unwrap();
            });
            let r = Request {
                profile: "samsung".into(),
                op: "set".into(),
                id: "eq".into(),
                value: "Dynamic".into(),
                model_id: Some(355),
                ..Default::default()
            };
            let result = protocol(&r, File::from(OwnedFd::from(client)));
            server.join().unwrap();
            if returned == 3 {
                assert!(
                    result
                        .unwrap()
                        .iter()
                        .any(|c| c.id == "eq" && c.value == "Dynamic")
                );
            } else {
                assert!(result.is_err());
            }
        }
    }
    #[test]
    fn noise_control_round_trip() {
        use std::os::fd::OwnedFd;
        use std::os::unix::net::UnixStream;
        let (client, mut peer) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            let mut status = vec![97, 1, 1, 86, 92];
            status.resize(17, 0);
            status[7] = 0x11; // Both earbuds are worn.
            status[8] = 255; // Case unavailable.
            peer.write_all(&samsung_frame(&status)).unwrap();
            let mut command = [0; 8];
            peer.read_exact(&mut command).unwrap();
            assert_eq!(command.as_slice(), hex("fd04007801d191dd"));
            peer.write_all(&samsung_frame(&[66, 120, 1])).unwrap();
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
                "Service Name: Audio\nChannel: 4\nService Name: Serial\nService Class ID List:\n Serial Port (0x1101)\nProtocol Descriptor List:\n  \"RFCOMM\" (0x0003)\nChannel: 7",
                "00001101-0000-1000-8000-00805f9b34fb"
            ),
            Some(7)
        );
    }
}

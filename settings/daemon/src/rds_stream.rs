//! Per-login PipeWire producer. Runs with the remote user's credentials and
//! private D-Bus connection. No privileged process loads user media plugins.
use glib::{Variant, variant::ToVariant};
use gstreamer::{self as gst, prelude::*};
use std::{
    collections::HashMap,
    error::Error,
    io::Read,
    os::{
        fd::AsRawFd,
        unix::{fs::MetadataExt, net::UnixListener},
    },
    path::PathBuf,
    time::Duration,
};
type Result<T> = std::result::Result<T, Box<dyn Error>>;
const REMOTE: &str = "org.gnome.Mutter.RemoteDesktop";
const CAST: &str = "org.gnome.Mutter.ScreenCast";

fn call(
    bus: &gio::DBusConnection,
    dest: &str,
    path: &str,
    interface: &str,
    method: &str,
    args: Option<Variant>,
) -> Result<Variant> {
    Ok(bus.call_sync(
        Some(dest),
        path,
        interface,
        method,
        args.as_ref(),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        3000,
        gio::Cancellable::NONE,
    )?)
}

fn object(reply: Variant) -> Result<String> {
    Ok(reply
        .child_value(0)
        .str()
        .ok_or("Missing session object")?
        .into())
}

pub fn run() -> Result<()> {
    if std::env::var("UFLINUX_RDS_SESSION").as_deref() != Ok("1")
        || std::env::var("UFLINUX_RDS_TRANSPORT").as_deref() != Ok("pipewire")
        || std::env::var("UFLINUX_COMPOSITOR").as_deref() != Ok("mutter")
    {
        return Err("Requires a private Mutter RDS session".into());
    }
    let dir =
        PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").ok_or("Missing runtime directory")?);
    let meta = dir.symlink_metadata()?;
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err("RDS runtime directory must be private".into());
    }
    let socket = dir.join("uflinux-rds-video");
    let listener = UnixListener::bind(&socket)?;
    let (mut io, _) = listener.accept()?;
    let mode = std::env::var("UFLINUX_RDS_MODE")?;
    let (dims, _) = mode.split_once('@').ok_or("Missing refresh rate")?;
    let (w, h) = dims.split_once('x').ok_or("Missing dimensions")?;
    let (mut w, mut h) = (w.parse::<u32>()?, h.parse::<u32>()?);
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
        return Err("Invalid mode".into());
    }
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    loop {
        // Each format gets a fresh socket, so old queued pixels and a partial
        // final frame can never be decoded with the new stride.
        let Some((width, height)) = stream_frames(&bus, &mut io, w, h)? else {
            break;
        };
        let (next, _) = listener.accept()?;
        io = next;
        call(
            &bus,
            "org.uflinux.Compositor1",
            "/org/uflinux/Compositor1",
            "org.uflinux.Compositor1",
            "ResizeVirtual",
            Some((width, height).to_variant()),
        )?;
        (w, h) = (width, height);
    }
    std::fs::remove_file(socket)?;
    Ok(())
}

fn stream_frames(
    bus: &gio::DBusConnection,
    io: &mut std::os::unix::net::UnixStream,
    w: u32,
    h: u32,
) -> Result<Option<(u32, u32)>> {
    use std::io::Write;
    let remote = object(call(
        bus,
        REMOTE,
        "/org/gnome/Mutter/RemoteDesktop",
        REMOTE,
        "CreateSession",
        None,
    )?)?;
    let iface = "org.gnome.Mutter.RemoteDesktop.Session";
    let sid = call(
        bus,
        REMOTE,
        &remote,
        "org.freedesktop.DBus.Properties",
        "Get",
        Some((iface, "SessionId").to_variant()),
    )?
    .child_value(0)
    .as_variant()
    .ok_or("Missing remote session ID")?;
    let props = HashMap::from([("remote-desktop-session-id", sid)]);
    let cast = object(call(
        bus,
        CAST,
        "/org/gnome/Mutter/ScreenCast",
        CAST,
        "CreateSession",
        Some((props,).to_variant()),
    )?)?;
    let stream = object(call(
        bus,
        CAST,
        &cast,
        "org.gnome.Mutter.ScreenCast.Session",
        "RecordMonitor",
        Some(
            (
                "Meta-0",
                HashMap::from([("cursor-mode", 1u32.to_variant())]),
            )
                .to_variant(),
        ),
    )?)?;
    let (send, recv) = async_channel::bounded(1);
    let _subscription = bus.subscribe_to_signal(
        Some(CAST),
        Some("org.gnome.Mutter.ScreenCast.Stream"),
        Some("PipeWireStreamAdded"),
        Some(&stream),
        None,
        gio::DBusSignalFlags::NONE,
        move |signal| {
            if let Some((id,)) = signal.parameters.get::<(u32,)>() {
                let _ = send.try_send(id);
            }
        },
    );
    call(bus, REMOTE, &remote, iface, "Start", None)?;
    let node = glib::MainContext::default()
        .block_on(async {
            use futures_util::{
                future::{Either, select},
                pin_mut,
            };
            let wait = recv.recv();
            let timeout = glib::timeout_future(Duration::from_secs(5));
            pin_mut!(wait, timeout);
            match select(wait, timeout).await {
                Either::Left((Ok(node), _)) => Some(node),
                _ => None,
            }
        })
        .ok_or("PipeWire stream startup timed out")?;
    // The existing RDS encoder consumes tightly packed, top-down RGBA. Hand the
    // stream fd directly to the sink so the controller never copies pixels.
    io.write_all(&[w.to_le_bytes(), h.to_le_bytes()].concat())?;
    gst::init()?;
    // fdsink borrows the socket for the lifetime of the pipeline. Keep its
    // read side available for input and mode changes on this same connection.
    let fd = io.as_raw_fd();
    let producer = gst::parse::launch(&format!(
        "pipewiresrc path={node} ! videoconvert ! video/x-raw,format=RGBA,width={w},height={h} ! fdsink fd={fd} sync=false"
    ))?;
    let messages = producer.bus().ok_or("Missing GStreamer bus")?;
    let result = (|| -> Result<Option<(u32, u32)>> {
        producer.set_state(gst::State::Playing)?;
        io.set_read_timeout(Some(Duration::from_secs(1)))?;
        let mut msg = [0; 9];
        loop {
            match io.read(&mut msg[..1]) {
                Ok(0) => break,
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    if messages
                        .pop_filtered(&[gst::MessageType::Error, gst::MessageType::Eos])
                        .is_some()
                    {
                        return Err("PipeWire producer stopped".into());
                    }
                    continue;
                }
                Err(e) => return Err(e.into()),
                _ => {}
            }
            io.read_exact(&mut msg[1..])?;
            let a = i32::from_le_bytes(msg[1..5].try_into()?);
            let b = i32::from_le_bytes(msg[5..9].try_into()?);
            let (method, args) = match msg[0] {
                1 => ("NotifyKeyboardKeycode", (a as u32, b != 0).to_variant()),
                2 => (
                    "NotifyPointerMotionAbsolute",
                    (&stream, f64::from(a), f64::from(b)).to_variant(),
                ),
                3 => (
                    "NotifyPointerMotionRelative",
                    (f64::from(a), f64::from(b)).to_variant(),
                ),
                4 => ("NotifyPointerButton", (a, b != 0).to_variant()),
                5 => ("NotifyPointerAxisDiscrete", (a as u32, b).to_variant()),
                6 if (1..=8192).contains(&a) && (1..=8192).contains(&b) && a * b <= 33_554_432 => {
                    return Ok(Some((a as u32, b as u32)));
                }
                _ => return Err("Unknown RDS event".into()),
            };
            call(bus, REMOTE, &remote, iface, method, Some(args))?;
        }
        Ok(None)
    })();
    let _ = producer.set_state(gst::State::Null);
    let _ = call(bus, REMOTE, &remote, iface, "Stop", None);
    result
}

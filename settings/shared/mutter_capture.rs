//! One frame per request. No persistent stream or background preview timer.
use super::{Crop, Toplevel};
use glib::{Variant, variant::ToVariant};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const CAST: &str = "org.gnome.Mutter.ScreenCast";
const SESSION: &str = "org.gnome.Mutter.ScreenCast.Session";
const SHELL: &str = "org.uflinux.Compositor1";
type Frame = (i32, i32, Vec<u8>);

fn call(
    bus: &gio::DBusConnection,
    path: &str,
    interface: &str,
    method: &str,
    args: Option<Variant>,
) -> Result<Variant, String> {
    bus.call_sync(
        Some(if interface == SHELL { SHELL } else { CAST }),
        path,
        interface,
        method,
        args.as_ref(),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        2000,
        gio::Cancellable::NONE,
    )
    .map_err(|e| e.to_string())
}

pub fn windows(bus: &gio::DBusConnection) -> Result<HashMap<u32, Toplevel>, String> {
    type Entry = (u64, String, String, bool, bool, bool, bool);
    let (list,) = call(bus, "/org/uflinux/Compositor1", SHELL, "ListWindows", None)?
        .get::<(Vec<Entry>,)>()
        .ok_or("Invalid window list")?;
    Ok(list
        .into_iter()
        .enumerate()
        .map(|(index, (id, app, title, ..))| {
            (
                index as u32,
                Toplevel {
                    app,
                    title,
                    identifier: id.to_string(),
                    done: true,
                    proxy: None,
                },
            )
        })
        .collect())
}

pub enum Source<'a> {
    Window(&'a str),
    Output(&'a str),
}

pub fn frame(
    bus: &gio::DBusConnection,
    source: Source<'_>,
    cursor: bool,
    limit: Option<(u32, u32)>,
    crop: Option<Crop>,
    cancel: &AtomicBool,
) -> Result<Frame, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Capture cancelled".into());
    }
    let empty = HashMap::<String, Variant>::new();
    let session = call(
        bus,
        "/org/gnome/Mutter/ScreenCast",
        CAST,
        "CreateSession",
        Some((empty,).to_variant()),
    )?
    .child_value(0);
    let path = session.str().ok_or("Missing session object")?;
    let context = glib::MainContext::new();
    let result = context.with_thread_default(|| {
        let mut props = HashMap::from([("cursor-mode", u32::from(cursor).to_variant())]);
        let (method, args) = match source {
            Source::Window(id) => {
                let id = id.parse::<u64>().map_err(|e| e.to_string())?;
                props.insert("window-id", id.to_variant());
                props.insert("uflinux-snapshot", true.to_variant());
                ("RecordWindow", (props,).to_variant())
            }
            Source::Output(name) => ("RecordMonitor", (name, props).to_variant()),
        };
        let stream = call(bus, path, SESSION, method, Some(args))?.child_value(0);
        let node = std::rc::Rc::new(std::cell::Cell::new(None));
        let target = node.clone();
        let _subscription = bus.subscribe_to_signal(
            Some(CAST),
            Some("org.gnome.Mutter.ScreenCast.Stream"),
            Some("PipeWireStreamAdded"),
            Some(stream.str().ok_or("Missing stream object")?),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| target.set(signal.parameters.child_value(0).get::<u32>()),
        );
        call(bus, path, SESSION, "Start", None)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        let id = context
            .block_on(async {
                while !cancel.load(Ordering::Relaxed) && Instant::now() < deadline {
                    if let Some(id) = node.get() {
                        return Some(id);
                    }
                    glib::timeout_future(Duration::from_millis(5)).await;
                }
                None
            })
            .ok_or("PipeWire frame unavailable")?;
        read_frame(id, limit, crop, cancel)
    });
    let _ = call(bus, path, SESSION, "Stop", None);
    result.map_err(|e| e.to_string())?
}

// Scale native window pixels first so only the thumbnail needs an RGBA conversion.
fn snapshot_transform(limit: Option<(u32, u32)>) -> String {
    match limit {
        Some((w, h)) => {
            let size = format!("width={w},height={h},pixel-aspect-ratio=1/1");
            format!(
                "video/x-raw,pixel-aspect-ratio=1/1 ! videoscale add-borders=true ! video/x-raw,{size} ! videoconvert ! video/x-raw,{size},format=RGBA"
            )
        }
        None => "videoconvert ! video/x-raw,format=RGBA".into(),
    }
}

fn read_frame(
    id: u32,
    limit: Option<(u32, u32)>,
    crop: Option<Crop>,
    cancel: &AtomicBool,
) -> Result<Frame, String> {
    use gstreamer::{self as gst, prelude::*};
    use gstreamer_video::{VideoFrameRef, VideoInfo, prelude::*};
    gst::init().map_err(|e| e.to_string())?;
    let transform = snapshot_transform(limit);
    let pipe = gst::parse::launch(&format!(
        "pipewiresrc path={id} num-buffers=1 ! {transform} ! appsink name=frame sync=false max-buffers=1 wait-on-eos=false"
    )).map_err(|e| e.to_string())?.downcast::<gst::Pipeline>().map_err(|_| "Missing capture pipeline")?;
    let sink = pipe
        .by_name("frame")
        .and_then(|e| e.downcast::<gstreamer_app::AppSink>().ok())
        .ok_or("Missing frame sink")?;
    let result = (|| {
        pipe.set_state(gst::State::Playing)
            .map_err(|e| e.to_string())?;
        let deadline = Instant::now() + Duration::from_secs(3);
        let sample = loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("Capture cancelled".into());
            }
            if let Some(sample) = sink.try_pull_sample(gst::ClockTime::from_mseconds(50)) {
                break sample;
            }
            if sink.is_eos() || Instant::now() > deadline {
                return Err("PipeWire frame unavailable".into());
            }
        };
        let info = VideoInfo::from_caps(sample.caps().ok_or("No frame format")?)
            .map_err(|e| e.to_string())?;
        let (w, h) = (info.width(), info.height());
        super::buffer_len(w, h, limit.is_some()).ok_or("Frame exceeds capture limit")?;
        let frame =
            VideoFrameRef::from_buffer_ref_readable(sample.buffer().ok_or("No frame")?, &info)
                .map_err(|e| e.to_string())?;
        let stride = usize::try_from(frame.plane_stride()[0]).map_err(|e| e.to_string())?;
        let bytes = frame.plane_data(0).map_err(|e| e.to_string())?;
        let (x, y, width, height) = if let Some(area) = crop {
            super::crop_bounds(area, w, h).ok_or("Invalid capture region")?
        } else {
            (0, 0, w, h)
        };
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for row in y..y + height {
            let start = row as usize * stride + (x * 4) as usize;
            pixels.extend_from_slice(
                bytes
                    .get(start..start + width as usize * 4)
                    .ok_or("Truncated PipeWire frame")?,
            );
        }
        Ok((width as i32, height as i32, pixels))
    })();
    let _ = pipe.set_state(gst::State::Null);
    result
}

#[test]
#[ignore = "Needs UFlinux compositor, Meta-0, a visible window, PipeWire and WirePlumber"]
fn capture_virtual_monitor_and_thumbnail() {
    let cancel = AtomicBool::new(false);
    let mut client = super::Client::connect(&cancel).unwrap();
    let window = client.windows().unwrap().next().unwrap().clone();
    let (w, h, pixels) = client
        .window_frame(&window, false, Some((320, 180)), &cancel)
        .unwrap();
    assert!(w > 0 && w <= 320 && h > 0 && h <= 180);
    assert_eq!(pixels.len(), (w * h * 4) as usize);
    assert!(pixels.chunks_exact(4).any(|p| p[0] > 25));
    let (w, h, pixels) = client.window_frame(&window, false, None, &cancel).unwrap();
    // gtk4-demo occupies only part of the virtual 1280 × 720 output.
    assert!(w > 0 && w < 1280 && h > 0 && h <= 720);
    assert_eq!(pixels.len(), (w * h * 4) as usize);
    let crop = Crop {
        origin: (41, 32),
        extent: (463, 220),
        output: (1280, 720),
    };
    let (w, h, pixels) = client
        .output_frame("Meta-0", true, Some(crop), &cancel)
        .unwrap();
    assert_eq!((w, h, pixels.len()), (463, 220, 463 * 220 * 4));
}

#[test]
fn scale_only_limited_snapshots_before_conversion() {
    assert_eq!(
        snapshot_transform(None),
        "videoconvert ! video/x-raw,format=RGBA"
    );
    let preview = snapshot_transform(Some((320, 180)));
    let (before, after) = preview.split_once(" ! videoconvert ! ").unwrap();
    assert!(before.contains("videoscale add-borders=true ! video/x-raw,width=320,height=180"));
    assert!(after.ends_with("format=RGBA"));
}

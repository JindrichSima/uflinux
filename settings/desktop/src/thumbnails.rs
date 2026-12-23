//! One finite batch of visible windows. Dropping the request cancels any remaining work.
/// Flags a label this file hands straight to a GTK setter, so the message
/// extractor still picks it up; the label is translated at `tr` time.
const fn mark(text: &str) -> &str {
    text
}
use crate::wayland_capture::Client;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use uflinux_desktop::taskbar::{Window, WindowId};
pub struct Image {
    pub id: WindowId,
    pub app_id: String,
    pub title: String,
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u8>,
}
impl Image {
    pub fn matches(&self, window: &Window) -> bool {
        self.id == window.id && self.app_id == window.app_id && self.title == window.title
    }
}

pub struct Request {
    cancel: Arc<AtomicBool>,
    worker: Option<std::thread::Thread>,
}
impl Drop for Request {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(worker) = &self.worker {
            worker.unpark();
        }
    }
}
pub fn start(windows: Vec<Window>, refresh_mhz: i32) -> (Request, async_channel::Receiver<Image>) {
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = async_channel::bounded(4);
    let flag = cancel.clone();
    let worker = std::thread::Builder::new()
        .name("window-previews".into())
        .spawn(move || {
            let _ = run(windows, flag, tx, frame_spacing(refresh_mhz));
        })
        .ok()
        .map(|handle| handle.thread().clone());
    (Request { cancel, worker }, rx)
}
// GDK gives millihertz, or zero when unknown. No timers run outside
// an active batch. park_timeout lets cancellation interrupt the wait.
fn frame_spacing(refresh_mhz: i32) -> Duration {
    let mhz = if refresh_mhz <= 0 {
        60_000
    } else {
        refresh_mhz.clamp(30_000, 360_000)
    };
    Duration::from_nanos(1_000_000_000_000 / mhz as u64)
}

fn run(
    windows: Vec<Window>,
    cancel: Arc<AtomicBool>,
    tx: async_channel::Sender<Image>,
    spacing: Duration,
) -> Result<(), String> {
    if windows.is_empty() {
        return Ok(());
    }
    // Serialize full-size buffers across monitors and successive hovers. Keep
    // the rolling budget across batches, even when a hover was cancelled.
    static CAPTURE: std::sync::Mutex<Budget> = std::sync::Mutex::new(Budget::new());
    let mut budget = loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        match CAPTURE.try_lock() {
            Ok(guard) => break guard,
            Err(std::sync::TryLockError::WouldBlock) => {
                std::thread::sleep(Duration::from_millis(5))
            }
            Err(_) => return Err(mark("Capture worker stopped").into()),
        }
    };
    let mut client = Client::connect(&cancel)?;
    for window in &windows {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if window.minimized
            || windows
                .iter()
                .filter(|w| match &window.identifier {
                    Some(id) => w.identifier.as_ref() == Some(id),
                    None => w.app_id == window.app_id && w.title == window.title,
                })
                .take(2)
                .count()
                != 1
        {
            continue;
        }
        while let Some(delay) = budget.delay(Instant::now(), spacing) {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            std::thread::park_timeout(delay);
        }
        client.refresh(&cancel)?;
        // Both before and after the frame, require a unique match across
        // the compositor's entire list, including any offscreen siblings.
        let resolve = |client: &Client| {
            let mut candidates = client.windows().ok()?.filter(|w| {
                window.identifier.as_ref().map_or_else(
                    || w.app == window.app_id && w.title == window.title,
                    |id| w.identifier == *id,
                )
            });
            let first = candidates.next()?;
            candidates.next().is_none().then(|| first.clone())
        };
        let Some(target) = resolve(&client) else {
            continue;
        };
        budget.record(Instant::now());
        let Ok((width, height, pixels)) =
            client.window_frame(&target, false, Some((320, 180)), &cancel)
        else {
            continue;
        };
        if !cancel.load(Ordering::Relaxed)
            && resolve(&client).is_some_and(|w| w.identifier == target.identifier)
        {
            let _ = tx.try_send(Image {
                id: window.id,
                app_id: window.app_id.clone(),
                title: window.title.clone(),
                width,
                height,
                pixels,
            });
        }
    }
    Ok(())
}

// Permit a group of four to finish together without spacing its first
// snapshots 250 ms apart. A fifth frame waits for the oldest slot.
struct Budget(std::collections::VecDeque<Instant>);
impl Budget {
    const fn new() -> Self {
        Self(std::collections::VecDeque::new())
    }

    fn delay(&mut self, now: Instant, spacing: Duration) -> Option<Duration> {
        while self
            .0
            .front()
            .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(1))
        {
            self.0.pop_front();
        }
        let last = *self.0.back()?;
        let next = if self.0.len() >= 4 {
            (last + spacing).max(self.0[0] + Duration::from_secs(1))
        } else {
            last + spacing
        };
        (next > now).then(|| next - now)
    }

    fn record(&mut self, now: Instant) {
        self.0.push_back(now);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::wayland_capture::{buffer_len, rgba_pixels};
    use wayland_client::protocol::wl_shm;

    #[test]
    fn capture_budget_survives_batch_changes() {
        let start = Instant::now();
        let mut budget = Budget::new();
        let spacing = frame_spacing(0);
        assert_eq!(spacing, frame_spacing(60_000));
        assert!(frame_spacing(144_000) < spacing);
        for offset in [0, 20, 40, 60] {
            let now = start + Duration::from_millis(offset);
            assert_eq!(budget.delay(now, spacing), None);
            budget.record(now);
            assert_eq!(budget.delay(now, spacing).unwrap().min(spacing), spacing);
        }
        assert_eq!(
            budget.delay(start + Duration::from_millis(100), spacing),
            Some(Duration::from_millis(900))
        );
        assert_eq!(budget.delay(start + Duration::from_secs(1), spacing), None);
        budget.record(start + Duration::from_secs(1));
        assert_eq!(
            budget.delay(start + Duration::from_secs(1), spacing),
            Some(Duration::from_millis(20))
        );
    }

    #[test]
    fn averages_premultiplied_color_before_converting_to_straight_alpha() {
        let bytes: Vec<_> = [0xffff0000u32, 0x00000000, 0xff0000ff, 0x00000000]
            .into_iter()
            .flat_map(u32::to_ne_bytes)
            .collect();
        let (_, _, image) =
            rgba_pixels(&bytes, 2, 2, wl_shm::Format::Argb8888, 0, Some((1, 1))).unwrap();
        assert_eq!(image, [128, 0, 128, 128]);
        let (_, _, image) =
            rgba_pixels(&bytes, 2, 2, wl_shm::Format::Xrgb8888, 0, Some((1, 1))).unwrap();
        assert_eq!(image, [64, 0, 64, 255]);
    }

    #[test]
    fn rejects_stale_metadata_and_reused_titles() {
        let image = Image {
            id: 1,
            title: "Test".into(),
            app_id: "editor".into(),
            width: 1,
            height: 1,
            pixels: vec![0; 4],
        };
        let mut window = Window {
            identifier: None,
            current: true,
            id: 1,
            title: image.title.clone(),
            app_id: image.app_id.clone(),
            focused: true,
            minimized: false,
        };
        assert!(image.matches(&window));
        window.id = 2;
        assert!(!image.matches(&window));
        window.id = 1;
        window.title = "Renamed".into();
        assert!(!image.matches(&window));
        window.title.clone_from(&image.title);
        window.app_id = "terminal".into();
        assert!(!image.matches(&window));
    }

    #[test]
    fn filtered_rotation_preserves_aspect_and_color_order() {
        let bytes: Vec<_> = (1..=6u32)
            .flat_map(|x| [x; 2])
            .flat_map(u32::to_ne_bytes)
            .collect();
        let (w, h, pixels) =
            rgba_pixels(&bytes, 6, 2, wl_shm::Format::Xbgr8888, 1, Some((1, 3))).unwrap();
        assert_eq!((w, h), (1, 3));
        assert_eq!(pixels, [5, 0, 0, 255, 4, 0, 0, 255, 3, 0, 0, 255]);
    }

    fn thumbnail(
        bytes: &[u8],
        width: u32,
        height: u32,
        format: wl_shm::Format,
        transform: u32,
    ) -> Option<(i32, i32, Vec<u8>)> {
        rgba_pixels(bytes, width, height, format, transform, Some((320, 180)))
    }
    #[test]
    fn rejects_unbounded_source_allocations() {
        assert_eq!(buffer_len(0, 12, true), None);
        assert_eq!(buffer_len(u32::MAX, u32::MAX, true), None);
        assert_eq!(buffer_len(4096, 4096, true), Some(64 * 1024 * 1024));
        assert_eq!(buffer_len(4097, 4096, true), None);
    }
    #[test]
    fn scales_and_transforms_pixel_content() {
        let pixels = [0xff112233u32, 0xff445566, 0xff778899, 0xffaabbcc];
        let bytes: Vec<_> = pixels.into_iter().flat_map(u32::to_ne_bytes).collect();
        let (_, _, normal) = thumbnail(&bytes, 2, 2, wl_shm::Format::Xrgb8888, 0).unwrap();
        assert_eq!(&normal[..4], &[0x11, 0x22, 0x33, 255]);
        let (_, _, bgr) = thumbnail(&bytes, 2, 2, wl_shm::Format::Xbgr8888, 0).unwrap();
        assert_eq!(&bgr[..4], &[0x33, 0x22, 0x11, 255]);
        let (_, _, rotated) = thumbnail(&bytes, 2, 2, wl_shm::Format::Argb8888, 2).unwrap();
        assert_eq!(&rotated[..4], &[0xaa, 0xbb, 0xcc, 255]);
        for transform in 0..8 {
            assert!(thumbnail(&bytes, 2, 2, wl_shm::Format::Xrgb8888, transform).is_some());
        }
        assert!(thumbnail(&bytes, 2, 2, wl_shm::Format::Xrgb8888, 8).is_none());
    }
    #[test]
    fn rectangular_transform_orientation() {
        let source = (1u32..=6).flat_map(u32::to_ne_bytes).collect::<Vec<_>>();
        let expected = [
            [1, 2, 3, 4, 5, 6],
            [3, 6, 2, 5, 1, 4],
            [6, 5, 4, 3, 2, 1],
            [4, 1, 5, 2, 6, 3],
            [3, 2, 1, 6, 5, 4],
            [1, 4, 2, 5, 3, 6],
            [4, 5, 6, 1, 2, 3],
            [6, 3, 5, 2, 4, 1],
        ];
        for (transform, expected) in expected.into_iter().enumerate() {
            let (w, h, out) =
                thumbnail(&source, 3, 2, wl_shm::Format::Xrgb8888, transform as u32).unwrap();
            assert_eq!((w, h), if transform % 2 == 0 { (3, 2) } else { (2, 3) });
            assert_eq!(
                out.chunks_exact(4)
                    .map(|pixel| pixel[2])
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }
    #[test]
    #[ignore = "requires a disposable UFlinux session and foot"]
    fn captures_real_window_and_cancels() {
        let mut child = std::process::Command::new("foot")
            .args([
                "--app-id=uflinux-preview-test",
                "--title=Preview fixture",
                "-o",
                "colors-dark.background=123456",
                "sh",
                "-c",
                "sleep 20",
            ])
            .spawn()
            .unwrap();
        let (client, _) = uflinux_desktop::toplevel::Client::start().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let window = loop {
            if let Some(w) = client
                .snapshot()
                .windows
                .into_iter()
                .find(|w| w.app_id == "uflinux-preview-test")
            {
                break w;
            }
            assert!(Instant::now() < deadline, "fixture not tracked");
            std::thread::sleep(Duration::from_millis(20));
        };
        let (request, rx) = start(vec![window.clone()], 60_000);
        let deadline = Instant::now() + Duration::from_secs(5);
        let image = loop {
            if let Ok(image) = rx.try_recv() {
                break image;
            }
            assert!(Instant::now() < deadline, "no captured thumbnail");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(image.width <= 320 && image.height <= 180);
        assert!(
            image
                .pixels
                .chunks_exact(4)
                .filter(|p| p[..3] == [0x12, 0x34, 0x56])
                .count()
                > image.pixels.len() / 8
        );
        let deadline = Instant::now() + Duration::from_secs(1);
        while !rx.is_closed() {
            assert!(
                Instant::now() < deadline,
                "worker stayed alive after its snapshot"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(rx.try_recv().is_err(), "captured a second frame");
        drop(request);
        let (request, rx) = start(vec![window.clone()], 60_000);
        drop(request);
        let deadline = Instant::now() + Duration::from_secs(1);
        while !rx.is_closed() {
            assert!(
                Instant::now() < deadline,
                "capture worker survived cancellation"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let (duplicates, rx) = start(
            vec![
                window.clone(),
                Window {
                    id: window.id + 100,
                    ..window
                },
            ],
            60_000,
        );
        std::thread::sleep(Duration::from_millis(1100));
        assert!(rx.try_recv().is_err(), "ambiguous window was captured");
        drop(duplicates);
        let _ = child.kill();
        let _ = child.wait();
    }
}

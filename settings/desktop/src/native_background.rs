//! Hand off pre-scaled XRGB pixels through a sealed descriptor. The shell
//! retains its GTK texture until the compositor confirms the upload.
use super::*;
use gio::prelude::UnixFDListExtManual;
use glib::variant::ToVariant;
use gtk::gdk::prelude::GdkCairoContextExt;
use std::{
    io::Write,
    os::fd::{AsRawFd, FromRawFd},
};

const BUS: &str = "org.uflinux.Compositor1";
const PATH: &str = "/org/uflinux/Compositor1";

fn upload(output: &str, key: &Key, color: &str, pixels: Option<Pixels>) -> Option<String> {
    use gtk::cairo;
    let (_, fit, width, height) = key;
    let (w, h) = (*width, *height);
    if !(1..=4096).contains(&w) || !(1..=4096).contains(&h) {
        return None;
    }
    let id = glib::uuid_string_random().replace('-', "");
    let cache = wallpaper_cache::Cache::new(key, color);
    let Some((bytes, alpha, iw, ih, stride)) = pixels else {
        let cache = cache?;
        return submit(output, id, w, h, |file| cache.copy_pixels(file));
    };
    let mut frame = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    {
        let cr = cairo::Context::new(&frame).ok()?;
        let (r, g, b) = parse_color(color);
        cr.set_source_rgb(r, g, b);
        cr.paint().ok()?;
        let pix = gdk_pixbuf::Pixbuf::from_bytes(
            &bytes,
            gdk_pixbuf::Colorspace::Rgb,
            alpha,
            8,
            iw,
            ih,
            stride,
        );
        let (sx, sy) = paint_scale(fit, (w, h), (iw, ih));
        cr.scale(sx, sy);
        let mut x = (w as f64 / sx - iw as f64) / 2.;
        let mut y = (h as f64 / sy - ih as f64) / 2.;
        if fit == "tile" {
            x = 0.;
            y = 0.;
        }
        if fit == "center" {
            x = x.ceil();
            y = y.ceil();
        }
        cr.set_source_pixbuf(&pix, x, y);
        if fit == "tile" {
            cr.source().set_extend(cairo::Extend::Repeat);
        }
        cr.paint().ok()?;
    }
    let data = frame.data().ok()?;
    if let Some(cache) = cache
        && let Some(token) = glib::compute_checksum_for_data(glib::ChecksumType::Sha256, &data)
    {
        let _ = cache.store(&token, &data);
    }
    submit(output, id, w, h, |file| file.write_all(&data).ok())
}

fn stage(fill: impl FnOnce(&mut std::fs::File) -> Option<()>) -> Option<std::fs::File> {
    // SAFETY: static name and flags. Take ownership of the new descriptor once.
    let fd = unsafe {
        libc::memfd_create(
            c"uf-wallpaper".as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
        )
    };
    if fd < 0 {
        return None;
    }
    let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
    fill(&mut file)?;
    let seals = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_WRITE | libc::F_SEAL_SEAL;
    // SAFETY: fcntl takes a valid descriptor and integer seal mask.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_ADD_SEALS, seals) } < 0 {
        return None;
    }
    Some(file)
}

fn submit(
    output: &str,
    id: String,
    w: i32,
    h: i32,
    fill: impl FnOnce(&mut std::fs::File) -> Option<()>,
) -> Option<String> {
    let file = stage(fill)?;
    let descriptors = gio::UnixFDList::new();
    let handle = glib::variant::Handle(descriptors.append(&file).ok()?);
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
    bus.call_with_unix_fd_list_sync(
        Some(BUS),
        PATH,
        BUS,
        "Wallpaper",
        Some(&(output, &id, w, h, handle).to_variant()),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        3000,
        Some(&descriptors),
        gio::Cancellable::NONE,
    )
    .ok()?;
    Some(id)
}

fn clear(output: &str, id: &str) {
    if let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
        let _ = bus.call_sync(
            Some(BUS),
            PATH,
            BUS,
            "ClearWallpaper",
            Some(&(output, id).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            3000,
            gio::Cancellable::NONE,
        );
    }
}

fn use_mutter(mode: Option<&str>) -> bool {
    matches!(mode, None | Some("auto" | "mutter"))
}

impl Surface {
    pub(super) fn clear_native(&self) {
        self.pending.take();
        if let Some((_, output, id)) = self.native.take() {
            gio::spawn_blocking(move || clear(&output, &id));
        }
    }

    pub(super) fn handoff(self: &Rc<Self>, key: Key, pixels: Option<Pixels>) -> bool {
        if cfg!(target_endian = "big")
            || std::env::var("UFLINUX_COMPOSITOR").as_deref() != Ok("mutter")
            || self.output.borrow().is_empty()
        {
            return false;
        }
        let mode = std::env::var("UFLINUX_WALLPAPER_RENDERER").ok();
        if !use_mutter(mode.as_deref()) {
            return false;
        }
        let retry = pixels.is_none().then(|| key.clone());
        let weak = Rc::downgrade(self);
        let output = self.output.borrow().clone();
        let color = self.color.borrow().clone();
        let lease = std::sync::Arc::new(());
        let ticket = std::sync::Arc::downgrade(&lease);
        self.pending.replace(Some(lease));
        glib::spawn_future_local(async move {
            let check = ticket.clone();
            let result = gio::spawn_blocking(move || {
                // Serialize staging to bound peak memory during multi-output changes.
                static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
                let _guard = LOCK.lock().ok()?;
                check.upgrade()?;
                let id = upload(&output, &key, &color, pixels)?;
                Some((key, output, id))
            })
            .await;
            let Ok(Some((key, output, id))) = result else {
                if let Some(key) = retry
                    && let Some(surface) = weak.upgrade()
                    && ticket.upgrade().is_some()
                    && surface.desired.borrow().as_ref() == Some(&key)
                {
                    surface.pending.take();
                    if surface.decode(key).is_some() {
                        surface.canvas.queue_draw();
                    }
                }
                return;
            };
            if let Some(surface) = weak.upgrade()
                && ticket.upgrade().is_some()
                && surface.desired.borrow().as_ref() == Some(&key)
                && *surface.output.borrow() == output
            {
                surface.native.replace(Some((key, output, id)));
                surface.image.take();
                surface.canvas.queue_draw();
                if let Some(owner) = surface.owner.upgrade()
                    && let Some(cb) = owner.on_change.borrow().as_ref()
                {
                    cb();
                }
            } else {
                gio::spawn_blocking(move || clear(&output, &id));
            }
        });
        true
    }
}

#[test]
fn mutter_is_the_default_and_gtk_remains_available() {
    assert!(use_mutter(None));
    assert!(use_mutter(Some("auto")));
    assert!(use_mutter(Some("mutter")));
    assert!(!use_mutter(Some("gtk")));
    assert!(!use_mutter(Some("unknown")));
}

#[test]
fn only_complete_sealed_wallpapers_can_be_submitted() {
    use std::os::unix::fs::FileExt;
    let file = stage(|file| file.write_all(b"abcd").ok()).unwrap();
    let mut bytes = [0; 4];
    file.read_exact_at(&mut bytes, 0).unwrap();
    assert_eq!(&bytes, b"abcd");
    assert!(file.write_at(b"x", 0).is_err());
    assert!(file.set_len(3).is_err());
    assert!(file.set_len(5).is_err());
    assert!(
        stage(|file| {
            file.write_all(b"partial").unwrap();
            None
        })
        .is_none()
    );
}

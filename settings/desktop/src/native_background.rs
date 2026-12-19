//! Optional Pila transport. The compositor never receives a user-supplied path.
//! Keep the GTK texture visible until an output has actually imported its frame.
use super::*;
use gtk::gdk::prelude::GdkCairoContextExt;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::{fs::OpenOptionsExt, net::UnixStream},
    time::Duration,
};

fn request(msg: Value) -> Option<Value> {
    let mut socket = UnixStream::connect(std::env::var_os("PILA_SOCKET")?).ok()?;
    let timeout = Some(Duration::from_millis(300));
    socket.set_read_timeout(timeout).ok()?;
    socket.set_write_timeout(timeout).ok()?;
    writeln!(socket, "{msg}").ok()?;
    let mut line = String::new();
    BufReader::new(socket.take(4096))
        .read_line(&mut line)
        .ok()?;
    let reply: Value = serde_json::from_str(&line).ok()?;
    (reply["ok"] == true).then_some(reply)
}

struct Staging(std::path::PathBuf);
impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn upload(output: &str, key: &Key, color: &str, pixels: Pixels) -> Option<String> {
    use gtk::cairo;
    let (_, fit, width, height) = key;
    let (w, h) = (*width, *height);
    if !(1..=4096).contains(&w) || !(1..=4096).contains(&h) {
        return None;
    }
    let (bytes, alpha, iw, ih, stride) = pixels;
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
    let id = glib::uuid_string_random().replace('-', "");
    let path = glib::user_runtime_dir().join(format!("uf-bg-{id}"));
    let mut f = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)
        .ok()?;
    let _stage = Staging(path);
    let mut digest = glib::Checksum::new(glib::ChecksumType::Sha256)?;
    {
        let data = frame.data().ok()?;
        digest.update(&data);
        f.write_all(&data).ok()?;
    }
    drop(f);
    drop(frame);
    let token = digest.string()?;
    let mut msg = json!({"request":"uf-wallpaper-v1","op":"load","output":output,"token":token,"size":[w,h],"id":id});
    for _ in 0..30 {
        let Some(reply) = request(msg.clone()) else {
            break;
        };
        if reply["ready"] == true {
            return Some(id);
        }
        if reply["pending"] != true {
            break;
        }
        msg["op"] = json!("status");
        std::thread::sleep(Duration::from_millis(40));
    }
    clear(output, &id);
    None
}

fn clear(output: &str, id: &str) {
    request(json!({"request":"uf-wallpaper-v1","op":"clear","output":output,"id":id}));
}

fn use_pila(mode: Option<&str>) -> bool {
    matches!(mode, None | Some("auto" | "pila"))
}

impl Surface {
    pub(super) fn clear_native(&self) {
        self.pending.take();
        if let Some((_, output, id)) = self.native.take() {
            gio::spawn_blocking(move || clear(&output, &id));
        }
    }

    pub(super) fn handoff(self: &Rc<Self>, key: Key, pixels: Pixels) {
        if cfg!(target_endian = "big")
            || std::env::var_os("PILA_SOCKET").is_none()
            || self.output.borrow().is_empty()
        {
            return;
        }
        let mode = std::env::var("UFLINUX_WALLPAPER_RENDERER").ok();
        if !use_pila(mode.as_deref()) {
            return;
        }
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
    }
}

#[test]
fn pila_is_the_default_and_gtk_remains_available() {
    assert!(use_pila(None));
    assert!(use_pila(Some("auto")));
    assert!(use_pila(Some("pila")));
    assert!(!use_pila(Some("gtk")));
    assert!(!use_pila(Some("unknown")));
}

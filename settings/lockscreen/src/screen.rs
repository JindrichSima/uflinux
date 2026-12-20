use super::*;
use gtk::gdk;
use settings_core::image::{ImageDimensions, probe_file};

fn clock(column: &Column) {
    let time = label("", "time");
    let date = label("", "date");
    column.append(&time);
    column.append(&date);
    let time = time.downgrade();
    let date = date.downgrade();
    let tick = move || {
        let (Some(time), Some(date)) = (time.upgrade(), date.upgrade()) else {
            return glib::ControlFlow::Break;
        };
        if let Ok(now) = glib::DateTime::now_local() {
            let local = |style, fallback: &str| {
                uflinux_locale::format::wall_time(
                    now.to_unix(),
                    now.utc_offset().as_microseconds(),
                    style,
                )
                .unwrap_or_else(|| now.format(fallback).unwrap_or_default().into())
            };
            time.set_text(&local(0, "%H:%M"));
            date.set_text(&local(2, "%A, %e %B"));
        }
        glib::ControlFlow::Continue
    };
    let _ = tick();
    glib::timeout_add_seconds_local(5, tick);
}

// Never delay lock acquisition on the user's wallpaper file or a settings service.
fn wallpaper(canvas: &gtk::DrawingArea, background: &Column, monitor: &gdk::Monitor) {
    let output = monitor.connector().unwrap_or_default().to_string();
    let canvas = canvas.downgrade();
    let background = background.downgrade();
    glib::spawn_future_local(async move {
        let loaded = gio::spawn_blocking(move || {
            let appearance: settings_core::Appearance =
                files::read_json(&files::config_dir().join("appearance.json"));
            let (wall, color) = appearance.background(&output);
            let image = match wall {
                None => None,
                // GTK already displays the default cover image at the right scale.
                Some(wall)
                    if wall.file == settings_core::DEFAULT_WALLPAPER && wall.fit == "fill" =>
                {
                    return None;
                }
                Some(wall) => {
                    let path = std::path::Path::new(&wall.file);
                    let metadata = path.metadata().ok()?;
                    if !metadata.is_file() || metadata.len() > 32 * 1024 * 1024 {
                        return None;
                    }
                    let ImageDimensions::Pixels { width, height } = probe_file(path).ok()? else {
                        return None;
                    };
                    if u64::from(width) * u64::from(height) > 16_777_216 {
                        return None;
                    }
                    let texture = gdk::Texture::from_filename(path).ok()?;
                    if texture.width() != width as i32 || texture.height() != height as i32 {
                        return None;
                    }
                    let stride = width as usize * 4;
                    let mut pixels = vec![0u8; stride * height as usize];
                    texture.download(&mut pixels, stride);
                    Some(((pixels, width, height), wall.fit.clone()))
                }
            };
            Some((image, color.to_string()))
        })
        .await;
        let (Ok(Some((image, color))), Some(canvas), Some(background)) =
            (loaded, canvas.upgrade(), background.upgrade())
        else {
            return;
        };
        let image = if let Some(((pixels, w, h), fit)) = image {
            let Ok(surface) = gtk::cairo::ImageSurface::create_for_data(
                pixels,
                gtk::cairo::Format::ARgb32,
                w as i32,
                h as i32,
                w as i32 * 4,
            ) else {
                return;
            };
            Some((surface, fit))
        } else {
            None
        };
        let color = gdk::RGBA::parse(color).unwrap_or(gdk::RGBA::BLACK);
        canvas.set_draw_func(move |_, ctx, w, h| {
            ctx.set_source_rgb(
                color.red() as f64,
                color.green() as f64,
                color.blue() as f64,
            );
            let _ = ctx.paint();
            if let Some((texture, fit)) = &image {
                let (iw, ih) = (texture.width() as f64, texture.height() as f64);
                let (w, h) = (w as f64, h as f64);
                let (sx, sy) = (w / iw, h / ih);
                let (x, y) = match fit.as_str() {
                    "stretch" => (sx, sy),
                    "fit" => (sx.min(sy), sx.min(sy)),
                    "center" | "tile" => (1., 1.),
                    _ => (sx.max(sy), sx.max(sy)),
                };
                if fit != "tile" {
                    ctx.translate((w - iw * x) / 2., (h - ih * y) / 2.);
                }
                ctx.scale(x, y);
                {
                    ctx.set_source_surface(texture, 0., 0.).ok();
                    if fit == "tile" {
                        ctx.source().set_extend(gtk::cairo::Extend::Repeat);
                    }
                    let _ = ctx.paint();
                }
            }
        });
        // Swap only the picture, with no second tint while the image loads.
        background.set_css_classes(&["setup-tint"]);
    });
}

// Decode the public image alongside GTK startup. Only immutable GDK textures
// cross threads. Desktop settings and home folders are never consulted here.
pub(super) fn sign_in_picture() -> Option<gdk::Texture> {
    if fs::metadata(greeter::BACKGROUND)
        .is_ok_and(|file| file.is_file() && file.len() <= greeter::MAX_BACKGROUND_BYTES as u64)
        && let Ok(data) = fs::read(greeter::BACKGROUND)
        && greeter::valid_picture(&data)
        && let Ok(texture) = gdk::Texture::from_bytes(&glib::Bytes::from_owned(data))
    {
        return Some(texture);
    }
    gdk::Texture::from_filename(settings_core::DEFAULT_WALLPAPER).ok()
}

impl Ui {
    pub fn sign_in(self: &Rc<Self>, background: gio::JoinHandle<Option<gdk::Texture>>) {
        let root = gtk::Overlay::new();
        let image = gtk::Picture::new();
        image.set_content_fit(gtk::ContentFit::Cover);
        root.set_child(Some(&image));
        let tint = Column::new(Vertical, 0);
        tint.add_css_class("setup-tint");
        root.add_overlay(&tint);
        let window = self.window(&root);
        // Prepare the renderer in parallel too. Only present once the picture
        // is ready so the splash hands off to a complete frame.
        window.fullscreen();
        gtk::prelude::WidgetExt::realize(&window);
        let ui = self.clone();
        glib::spawn_future_local(async move {
            if let Ok(Some(texture)) = background.await {
                image.set_paintable(Some(&texture));
            } else {
                tint.set_css_classes(&["setup-background"]);
            }
            window.present();
            // A realized window can receive ticks before it is mapped.
            if ui.mode == Mode::Local {
                let first = Cell::new(true);
                window.add_tick_callback(move |_, _| {
                    if first.take() {
                        return glib::ControlFlow::Continue;
                    }
                    let _ = fs::write("/run/uflinux-first-frame", b"greeter");
                    glib::ControlFlow::Break
                });
            }
            if ui.page.get() == Page::Login {
                ui.focus();
            }
        });
    }

    pub fn lock_session(self: &Rc<Self>) -> bool {
        if !gtk4_session_lock::is_supported() {
            return false;
        }
        let weak = Rc::downgrade(self);
        self.lock.connect_monitor(move |lock, monitor| {
            if let Some(ui) = weak.upgrade() {
                let root = gtk::Overlay::new();
                let background = Column::new(Vertical, 0);
                background.add_css_class("setup-background");
                let canvas = gtk::DrawingArea::new();
                root.set_child(Some(&canvas));
                root.add_overlay(&background);
                wallpaper(&canvas, &background, monitor);
                let window = ui.window(&root);
                lock.assign_window_to_monitor(&window, monitor);
            }
        });
        self.lock.connect_failed(|_| std::process::exit(1));
        self.lock.connect_locked(|_| {
            // The wrapper reads one line only after the compositor confirms all outputs.
            use std::io::Write;
            let _ = std::io::stdout().write_all(b"locked\n");
        });
        self.lock.lock()
    }

    fn attach(&self, column: &Column) {
        if let Some(old) = self.panel.parent().and_downcast::<Column>() {
            if old == *column {
                return;
            }
            old.remove(&self.panel);
        }
        column.append(&self.panel);
        self.focus();
    }

    fn window(self: &Rc<Self>, root: &gtk::Overlay) -> gtk::Window {
        let window = gtk::Window::builder()
            .decorated(false)
            .title("UFlinux")
            .build();
        let column = Column::new(Vertical, 0);
        column.set_valign(Align::Center);
        clock(&column);
        if self.panel.parent().is_none() {
            self.attach(&column);
        }
        let clamp = adw::Clamp::builder()
            .maximum_size(480)
            .tightening_threshold(400)
            .margin_start(14)
            .margin_end(14)
            .margin_top(12)
            .margin_bottom(12)
            .child(&column)
            .build();
        let scroll = gtk::ScrolledWindow::builder()
            .child(&clamp)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        root.add_overlay(&scroll);
        root.set_measure_overlay(&scroll, true);
        window.set_child(Some(root));
        if self.panel.root().is_some() && self.page.get() == Page::Login {
            self.focus();
        }
        let weak = Rc::downgrade(self);
        let target = column.downgrade();
        let events = gtk::EventControllerLegacy::new();
        events.set_propagation_phase(gtk::PropagationPhase::Capture);
        events.connect_event(move |_, event| {
            let (Some(ui), Some(column)) = (weak.upgrade(), target.upgrade()) else {
                return glib::Propagation::Proceed;
            };
            if matches!(
                event.event_type(),
                gdk::EventType::KeyPress | gdk::EventType::ButtonPress | gdk::EventType::TouchBegin
            ) {
                ui.last_input.set(Instant::now());
                if ui.mode == Mode::Lock {
                    ui.attach(&column);
                }
            }
            if event.event_type() == gdk::EventType::KeyPress
                && event
                    .downcast_ref::<gdk::KeyEvent>()
                    .is_some_and(|k| k.keyval() == gdk::Key::Escape)
            {
                if ui.mode == Mode::Preview && ui.page.get() == Page::Login {
                    ui.main.quit();
                } else {
                    ui.cancel();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(events);
        let weak = Rc::downgrade(self);
        let target = column.downgrade();
        window.connect_is_active_notify(move |win| {
            if win.is_active()
                && let (Some(ui), Some(column)) = (weak.upgrade(), target.upgrade())
                && ui.mode == Mode::Lock
            {
                ui.attach(&column);
            }
        });
        window.add_tick_callback(move |win, _| {
            if win.height() > 0 {
                if win.height() < 640 {
                    win.add_css_class("compact");
                }
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
        let weak = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            if let Some(ui) = weak.upgrade()
                && ui.mode == Mode::Preview
            {
                ui.main.quit();
            }
            glib::Propagation::Stop
        });
        window
    }
}

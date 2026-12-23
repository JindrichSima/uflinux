//! The authenticated user's Wolf display is a separate Wayland connection.
//! Only this fullscreen viewer inherits it. The desktop runs on private Mutter.
use gtk::{gdk, glib, prelude::*};
use std::{
    cell::RefCell,
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    rc::Rc,
    time::{Duration, Instant},
};

type Input = Rc<RefCell<UnixStream>>;

fn send(input: &Input, tag: u8, a: i32, b: i32) {
    let mut event = [0; 9];
    event[0] = tag;
    event[1..5].copy_from_slice(&a.to_le_bytes());
    event[5..].copy_from_slice(&b.to_le_bytes());
    if input.borrow_mut().write_all(&event).is_err() {
        let _ = input.borrow().shutdown(std::net::Shutdown::Both);
    }
}

fn controllers(window: &gtk::Window, input: Input, w: i32, h: i32) {
    let keys = gtk::EventControllerKey::new();
    let tx = input.clone();
    keys.connect_key_pressed(move |_, _, code, _| {
        if code >= 8 {
            send(&tx, 1, code as i32 - 8, 1);
        }
        glib::Propagation::Stop
    });
    let tx = input.clone();
    keys.connect_key_released(move |_, _, code, _| {
        if code >= 8 {
            send(&tx, 1, code as i32 - 8, 0);
        }
    });
    window.add_controller(keys);
    let motion = gtk::EventControllerMotion::new();
    let tx = input.clone();
    motion.connect_motion(move |control, x, y| {
        let Some(widget) = control.widget() else {
            return;
        };
        let sx = f64::from(w) / f64::from(widget.width().max(1));
        let sy = f64::from(h) / f64::from(widget.height().max(1));
        send(
            &tx,
            2,
            ((x * sx) as i32).clamp(0, w - 1),
            ((y * sy) as i32).clamp(0, h - 1),
        );
    });
    window.add_controller(motion);
    let click = gtk::GestureClick::new();
    click.set_button(0);
    let button = |b| match b {
        1 => 272,
        2 => 274,
        3 => 273,
        n => 271 + n as i32,
    };
    let tx = input.clone();
    click.connect_pressed(move |g, _, _, _| send(&tx, 4, button(g.current_button()), 1));
    let tx = input.clone();
    click.connect_released(move |g, _, _, _| send(&tx, 4, button(g.current_button()), 0));
    window.add_controller(click);
    let scroll = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::BOTH_AXES | gtk::EventControllerScrollFlags::DISCRETE,
    );
    scroll.connect_scroll(move |_, x, y| {
        if y != 0. {
            send(&input, 5, 0, y.signum() as i32);
        }
        if x != 0. {
            send(&input, 5, 1, x.signum() as i32);
        }
        glib::Propagation::Stop
    });
    window.add_controller(scroll);
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var("WAYLAND_SOCKET").as_deref() != Ok("3") {
        return Err("Missing private Wolf display".into());
    }
    gtk::init()?;
    let socket = glib::user_runtime_dir().join("uflinux-rds-video");
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut reader = loop {
        match UnixStream::connect(&socket) {
            Ok(io) => break io,
            Err(e)
                if Instant::now() < deadline
                    && matches!(
                        e.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                    ) =>
            {
                std::thread::sleep(Duration::from_millis(50))
            }
            Err(e) => return Err(e.into()),
        }
    };
    reader.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut header = [0u8; 8];
    reader.read_exact(&mut header)?;
    let w = i32::from_le_bytes(header[..4].try_into()?);
    let h = i32::from_le_bytes(header[4..].try_into()?);
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) || w * h > 33_554_432 {
        return Err("Invalid remote frame dimensions".into());
    }
    reader.set_read_timeout(None)?;
    reader.set_write_timeout(Some(Duration::from_millis(150)))?;
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Fill);
    let window = gtk::Window::builder()
        .decorated(false)
        .title("UFlinux")
        .fullscreened(true)
        .child(&picture)
        .build();
    window.set_cursor_from_name(Some("none"));
    controllers(&window, Rc::new(RefCell::new(reader.try_clone()?)), w, h);
    let main = glib::MainLoop::new(None, false);
    let exit = main.clone();
    window.connect_close_request(move |_| {
        exit.quit();
        glib::Propagation::Proceed
    });
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        loop {
            let mut frame = vec![0; (w * h * 4) as usize];
            if reader.read_exact(&mut frame).is_err() || tx.send_blocking(frame).is_err() {
                break;
            }
        }
    });
    let exit = main.clone();
    glib::spawn_future_local(async move {
        while let Ok(frame) = rx.recv().await {
            let texture = gdk::MemoryTexture::new(
                w,
                h,
                gdk::MemoryFormat::R8g8b8a8,
                &glib::Bytes::from_owned(frame),
                w as usize * 4,
            );
            picture.set_paintable(Some(&texture));
        }
        exit.quit();
    });
    window.present();
    main.run();
    Ok(())
}

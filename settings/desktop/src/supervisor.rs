use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};
use uflinux_supervisor::alive;

/// If D-Bus activation raced UFlinux Compositor autostart, allow the winning supervisor's
/// child to register the requested alias before this activation process exits.
fn wait_for_owner(name: &str, compositor: libc::pid_t) -> bool {
    use glib::variant::ToVariant;
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline && alive(compositor) {
        let reply = bus.call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            Some(&(name,).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            500,
            gio::Cancellable::NONE,
        );
        if reply.ok().and_then(|value| value.get::<(bool,)>()) == Some((true,)) {
            return true;
        }
        if name == uflinux_portal::BUS_NAME {
            let args = (
                "ensure-portal",
                Vec::<glib::Variant>::new(),
                std::collections::HashMap::<String, glib::Variant>::new(),
            )
                .to_variant();
            let _ = bus.call_sync(
                Some("org.uflinux.Desktop"),
                "/org/uflinux/Desktop",
                "org.gtk.Actions",
                "Activate",
                Some(&args),
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                500,
                gio::Cancellable::NONE,
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

pub fn run(activation: Option<&str>) -> i32 {
    let program = match std::env::current_exe() {
        Ok(program) => program,
        Err(error) => {
            eprintln!("uflinux-desktop: could not locate this program: {error}");
            return 1;
        }
    };
    // Replace this process so GTK, Mesa and LLVM are unmapped while waiting.
    // Standalone desktop builds may lack the helper. D-Bus activation also
    // needs the in-process callback when racing the normal session startup.
    if activation.is_none() && program.ends_with("uflinux-desktop") {
        let helper = program.with_file_name("uflinux-supervisor");
        let error = Command::new(helper).exec();
        if error.kind() != std::io::ErrorKind::NotFound {
            eprintln!("uflinux-desktop: falling back to built-in supervision: {error}");
        }
    }
    uflinux_supervisor::run(
        &program,
        activation == Some(uflinux_portal::BUS_NAME),
        |pid| activation.is_none_or(|name| wait_for_owner(name, pid)),
    )
}

use super::*;
use glib::variant::ToVariant;
use uflinux_settings_daemon::compositor;

pub(super) fn track(
    wake: UnixStream,
    commands: mpsc::Receiver<Command>,
    notify: async_channel::Sender<()>,
    shared: Arc<Mutex<Snapshot>>,
) -> Result<(), String> {
    let mut initial = true;
    compositor::watch(
        wake,
        "org.uflinux.Compositor1",
        "/org/uflinux/Compositor1",
        "WindowsChanged",
        |bus, changed| {
            if changed {
                type Entry = (u64, String, String, bool, bool, bool, bool);
                let (entries,) = match bus.call("ListWindows", None) {
                    Ok(reply) => reply
                        .get::<(Vec<Entry>,)>()
                        .ok_or("Invalid compositor window list")?,
                    // Unlock sends WindowsChanged to repopulate the panel.
                    Err(e) if e.contains("Session locked") => (Vec::new(),),
                    Err(e) => return Err(e),
                };
                let mut windows: Vec<_> = entries
                    .into_iter()
                    .map(
                        |(id, app_id, title, focused, minimized, current, _)| Window {
                            id,
                            identifier: Some(id.to_string()),
                            app_id,
                            title,
                            focused,
                            minimized,
                            current,
                        },
                    )
                    .collect();
                windows.sort_unstable_by_key(|w| w.id);
                let mut snapshot = shared.lock().map_err(|_| "Window tracker stopped")?;
                if initial || snapshot.windows != windows {
                    initial = false;
                    snapshot.windows = windows;
                    drop(snapshot);
                    let _ = notify.try_send(());
                }
            }
            while let Ok(command) = commands.try_recv() {
                let (id, action) = match command {
                    Command::Activate(id) => (id, "focus"),
                    Command::Minimize(id) => (id, "minimize"),
                    Command::Close(id) => (id, "close"),
                    Command::ShowDesktop => (0, "show-desktop"),
                    Command::Overview => (0, "overview"),
                    Command::Stop => return Ok(false),
                };
                if let Err(e) = bus.call("WindowAction", Some(&(id, action).to_variant())) {
                    eprintln!("Window action failed: {e}");
                }
            }
            Ok(true)
        },
    )
}

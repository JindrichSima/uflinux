//! Pila sends one settled snapshot, including the active desktop bit.
//! Use its opaque capture identifier for both IPC requests and previews.
use super::*;
use serde_json::json;
use std::io;

#[derive(serde::Deserialize)]
struct Item {
    id: String,
    app_id: String,
    title: String,
    focused: bool,
    minimized: bool,
    #[serde(default)]
    current_workspace: Option<bool>,
}
#[derive(serde::Deserialize)]
struct Event {
    windows: Option<Vec<Item>>,
}

#[derive(Default)]
struct Ids {
    next: u64,
    live: HashMap<String, u64>,
}
impl Ids {
    fn replace(&mut self, items: Vec<Item>) -> Vec<Window> {
        let mut next = HashMap::with_capacity(items.len());
        let mut windows = Vec::with_capacity(items.len());
        for item in items {
            let id = self.live.remove(&item.id).unwrap_or_else(|| {
                self.next += 1;
                self.next
            });
            next.insert(item.id.clone(), id);
            windows.push(Window {
                id,
                identifier: Some(item.id),
                current: item.current_workspace.unwrap_or(true),
                app_id: item.app_id,
                title: item.title,
                focused: item.focused,
                minimized: item.minimized,
            });
        }
        windows.sort_unstable_by_key(|w| w.id);
        self.live = next;
        windows
    }
    fn request(&self, command: Command) -> Option<serde_json::Value> {
        let (request, id) = match command {
            Command::Activate(id) => ("focus", id),
            Command::Close(id) => ("close", id),
            Command::Minimize(id) => ("minimize", id),
            Command::Overview => return Some(json!({"request":"action","action":"overview"})),
            Command::ShowDesktop => {
                return Some(json!({"request":"action","action":"show-desktop"}));
            }
            Command::Stop => return None,
        };
        let (key, _) = self.live.iter().find(|(_, value)| **value == id)?;
        Some(json!({"request":request,"id":key}))
    }
}
pub(super) fn track(
    mut socket: UnixStream,
    mut wake: UnixStream,
    commands: mpsc::Receiver<Command>,
    notify: async_channel::Sender<()>,
    shared: Arc<Mutex<Snapshot>>,
) -> io::Result<()> {
    socket.set_write_timeout(Some(std::time::Duration::from_secs(1)))?;
    writeln!(
        socket,
        "{}",
        json!({"request":"subscribe","events":["windows"]})
    )?;
    let mut ids = Ids::default();
    let mut pending = Vec::new();
    let mut buffer = [0; 16384];
    loop {
        let mut fds = [&socket, &wake].map(|stream| libc::pollfd {
            fd: stream.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        });
        // SAFETY: both descriptors stay open for the duration of poll.
        if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        if fds[0].revents != 0 {
            let len = socket.read(&mut buffer)?;
            if len == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "Pila disconnected",
                ));
            }
            pending.extend_from_slice(&buffer[..len]);
            let mut used = 0;
            let mut latest = None;
            for line in pending.split_inclusive(|&byte| byte == b'\n') {
                if !line.ends_with(b"\n") {
                    break;
                }
                used += line.len();
                if let Some(items) = serde_json::from_slice::<Event>(line)?.windows {
                    latest = Some(items)
                }
            }
            pending.drain(..used);
            if pending.len() > 8 * 1024 * 1024 {
                return Err(io::Error::other("Oversized Pila event"));
            }
            if let Some(items) = latest {
                let windows = ids.replace(items);
                if let Ok(mut view) = shared.lock()
                    && view.windows != windows
                {
                    view.windows = windows;
                    let _ = notify.try_send(());
                }
            }
        }
        if fds[1].revents != 0 {
            if wake.read(&mut buffer)? == 0 {
                return Ok(());
            }
            while let Ok(cmd) = commands.try_recv() {
                if matches!(cmd, Command::Stop) {
                    return Ok(());
                }
                if let Some(req) = ids.request(cmd) {
                    writeln!(socket, "{req}")?;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(id: &str, current: bool) -> Item {
        Item {
            id: id.into(),
            current_workspace: Some(current),
            app_id: "same".into(),
            title: "same".into(),
            focused: false,
            minimized: true,
        }
    }
    #[test]
    fn duplicate_titles_keep_identity_across_switches() {
        let mut ids = Ids::default();
        let a = ids.replace(vec![item("a", true), item("b", false)]);
        let b = ids.replace(vec![item("b", true), item("a", false)]);
        assert_eq!(a[1].id, b[1].id);
        assert!(b[1].current);
        assert_eq!(ids.request(Command::Activate(a[1].id)).unwrap()["id"], "b");
        ids.replace(vec![item("a", true)]);
        assert!(ids.request(Command::Close(a[1].id)).is_none());
    }
}

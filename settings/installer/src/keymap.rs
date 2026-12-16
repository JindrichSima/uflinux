//! Private setup Cage socket. Keep the primary client and its Wayland surface
//! alive while wlroots switches the physical keyboards to the selected map.
use super::*;
use gtk::gio;
use std::os::fd::{FromRawFd, OwnedFd};
use std::time::Duration;

pub(super) struct Keymap {
    socket: Option<gio::Socket>,
    active: (String, String),
    pending: bool,
}

impl Keymap {
    pub fn new(private_session: bool) -> Self {
        Self {
            socket: if private_session {
                inherited_socket()
            } else {
                None
            },
            active: (
                std::env::var("XKB_DEFAULT_LAYOUT").unwrap_or_else(|_| "us".into()),
                std::env::var("XKB_DEFAULT_VARIANT").unwrap_or_default(),
            ),
            pending: false,
        }
    }

    fn finish(&mut self, w: &mut Wizard, requested: (String, String), accepted: bool) -> bool {
        let newer = w.keyboard != requested.0 || w.keyboard_variant != requested.1;
        self.pending = false;
        if accepted {
            self.active = requested;
            w.account.password.clear();
            w.repeat.clear();
            w.edit(w.step);
        } else if !newer {
            (w.keyboard, w.keyboard_variant) = self.active.clone();
        }
        newer
    }
}

fn inherited_socket() -> Option<gio::Socket> {
    let fd = std::env::var("UFLINUX_SETUP_KEYMAP_FD")
        .ok()?
        .parse::<i32>()
        .ok()?;
    if fd < 3 {
        return None;
    }
    // SAFETY: fcntl checks the supplied number. Only take ownership of a
    // successful duplicate. The original signals process exit to Cage, and
    // neither endpoint should survive exec of a helper.
    let owned = unsafe {
        if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0 {
            return None;
        }
        let copy = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3);
        if copy < 0 {
            return None;
        }
        OwnedFd::from_raw_fd(copy)
    };
    let socket = gio::Socket::from_fd(owned).ok()?;
    if socket.family() != gio::SocketFamily::Unix
        || socket.socket_type() != gio::SocketType::Seqpacket
    {
        return None;
    }
    socket.set_blocking(false);
    Some(socket)
}

async fn apply(socket: &gio::Socket, request: &str) -> Option<bool> {
    let cancel = gio::Cancellable::NONE;
    if socket.send(request.as_bytes(), cancel).ok()? != request.len() {
        return None;
    }
    let ready = gio::prelude::SocketExtManual::create_source_future(
        socket,
        glib::IOCondition::IN,
        cancel,
        glib::Priority::DEFAULT,
    );
    glib::future_with_timeout(Duration::from_secs(3), ready)
        .await
        .ok()?;
    let mut reply = [0; 2];
    match (socket.receive(&mut reply, cancel).ok()?, reply[0]) {
        (1, b'1') => Some(true),
        (1, b'0') => Some(false),
        _ => None,
    }
}

// One outstanding request. A second selection made before the reply is
// coalesced into the latest choice, never applied out of order.
pub(super) fn sync(ui: &Ui) {
    // Paint the page even when the initial language suggests a non-US map.
    // A successful reply must not replace an entry the user is already typing in.
    render(ui);
    update(ui);
}

fn update(ui: &Ui) {
    let mut state = ui.borrow_mut();
    let w = &state.wizard;
    if state.live.is_none() && w.mode != Mode::FirstBoot {
        return;
    }
    if state.keymap.pending {
        return;
    }
    let requested = (w.keyboard.clone(), w.keyboard_variant.clone());
    if requested == state.keymap.active {
        return;
    }
    let valid = w.preferences().validate();
    let socket = state.keymap.socket.clone();
    state.keymap.pending = true;
    drop(state);
    let ui = ui.clone();
    glib::spawn_future_local(async move {
        let result = match socket {
            Some(socket) if valid => {
                apply(&socket, &format!("{}:{}", requested.0, requested.1)).await
            }
            _ => Some(false),
        };
        let mut state = ui.borrow_mut();
        let Installer { keymap, wizard, .. } = &mut *state;
        if result.is_none() {
            // A late reply cannot be attributed to a subsequent selection.
            keymap.socket = None;
        }
        let newer = keymap.finish(wizard, requested, result == Some(true));
        drop(state);
        if newer {
            update(&ui);
        } else if result != Some(true) {
            render(&ui);
            let state = ui.borrow();
            state.error.set_text(&translate(
                mark("Keyboard layout unavailable"),
                state.wizard.language,
            ));
            state.footer.set_visible(true);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_reply_preserves_the_latest_selection() {
        let mut w = Wizard::default();
        let mut map = Keymap {
            socket: None,
            active: ("us".into(), String::new()),
            pending: true,
        };
        w.select(Kind::Keyboard, "cz:qwerty");
        assert!(map.finish(&mut w, ("de".into(), String::new()), true));
        assert_eq!(map.active.0, "de");
        assert_eq!(w.preferences().keyboard_id(), "cz:qwerty");
        assert!(map.finish(&mut w, ("us".into(), String::new()), false));
        assert_eq!(w.preferences().keyboard_id(), "cz:qwerty");
        assert!(!map.finish(&mut w, ("cz".into(), "qwerty".into()), true));
        assert_eq!(map.active, ("cz".into(), "qwerty".into()));
    }

    #[test]
    fn layout_change_keeps_the_draft_but_requires_fresh_secrets_and_review() {
        let mut w = Wizard {
            step: 1,
            reached: 6,
            acknowledgement: true,
            disk: Some(("disk".into(), "fingerprint".into())),
            ..Wizard::default()
        };
        w.account.user = "amy".into();
        w.account.password = "secret".into();
        w.repeat = w.account.password.clone();
        let mut map = Keymap {
            socket: None,
            active: ("us".into(), String::new()),
            pending: true,
        };
        w.select(Kind::Keyboard, "cz:qwerty");
        map.finish(&mut w, ("cz".into(), "qwerty".into()), true);
        assert_eq!((w.step, w.reached), (1, 1));
        assert_eq!(w.account.user, "amy");
        assert!(w.disk.is_some());
        assert!(w.account.password.is_empty() && w.repeat.is_empty() && !w.acknowledgement);
        w.select(Kind::Keyboard, "de");
        map.finish(&mut w, ("de".into(), String::new()), false);
        assert_eq!(w.preferences().keyboard_id(), "cz:qwerty");
    }
}

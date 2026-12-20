use super::*;
use std::sync::mpsc;
use zeroize::Zeroizing;

unsafe extern "C" {
    fn uflinux_unlock(password: *const libc::c_char) -> libc::c_int;
}

enum Event {
    Prompt(String, mpsc::Sender<String>),
    Done(bool, Option<greeter::Client>),
}

impl Ui {
    pub fn setup_auth(self: &Rc<Self>) {
        let target = self.password.downgrade();
        self.username.connect_entry_activated(move |_| {
            if let Some(target) = target.upgrade() {
                target.grab_focus();
            }
        });
        let weak = Rc::downgrade(self);
        self.password.connect_entry_activated(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.submit();
            }
        });
        action(&self.submit, self, |ui| ui.submit());
        let weak = Rc::downgrade(self);
        glib::timeout_add_seconds_local(1, move || {
            let Some(ui) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if ui.last_input.get().elapsed() >= Duration::from_secs(60) {
                ui.cancel();
            }
            glib::ControlFlow::Continue
        });
    }

    pub fn cancel(self: &Rc<Self>) {
        if self.busy.get() && self.prompt.take().is_none() {
            return;
        }
        clear_secret(&self.password);
        self.username.set_text("");
        if self.busy.get() {
            return;
        }
        self.selected.set(self.initial);
        self.show(if self.initial.is_none() && !self.users.is_empty() {
            Page::Users
        } else {
            Page::Login
        });
    }

    fn pending(&self, busy: bool) {
        // Move focus before disabling a focused GtkText, including on a retry.
        if busy && let Some(root) = self.panel.root() {
            root.set_focus(gtk::Widget::NONE);
        }
        self.busy.set(busy);
        self.header.set_sensitive(!busy);
        self.username.set_sensitive(!busy);
        self.switch.set_sensitive(!busy);
        self.password.set_sensitive(!busy);
        self.submit.set_sensitive(!busy);
        self.submit.set_label(&if busy {
            tr("Checking…")
        } else if self.mode == Mode::Lock {
            tr("Unlock")
        } else {
            tr("Sign in")
        });
    }

    fn submit(self: &Rc<Self>) {
        if self.page.get() != Page::Login {
            return;
        }
        if let Some(reply) = self.prompt.take() {
            let _ = reply.send(self.password.text().to_string());
            clear_secret(&self.password);
            self.pending(true);
            return;
        }
        if self.busy.get() {
            return;
        }
        let user = self
            .selected
            .get()
            .and_then(|i| self.users.get(i))
            .map(|u| u.login.clone())
            .unwrap_or_else(|| self.username.text().trim().to_owned());
        if self.mode != Mode::Lock && user.is_empty() {
            self.username.grab_focus();
            return;
        }
        if self.password.text().is_empty() {
            self.password.grab_focus();
            return;
        }
        let password = Zeroizing::new(self.password.text().to_string());
        clear_secret(&self.password);
        self.message.set_visible(false);
        if self.mode == Mode::Preview {
            self.error(settings_core::mark("Preview only"));
            return;
        }
        self.pending(true);
        let mode = self.mode;
        let mut connection = self.client.take();
        let login = user.clone();
        let (send, recv) = async_channel::unbounded();
        std::thread::spawn(move || {
            let success = if mode == Mode::Lock {
                let mut bytes = Zeroizing::new(password.as_bytes().to_vec());
                bytes.push(0);
                // SAFETY: NUL terminated bytes are borrowed for this call only.
                unsafe { uflinux_unlock(bytes.as_ptr().cast()) == 1 }
            } else {
                if connection.is_none() {
                    connection = greeter::Client::connect().ok();
                }
                let result = connection.as_mut().map(|client| {
                    client.login(&login, &password, |text, _| {
                        let (tx, rx) = mpsc::channel();
                        send.send_blocking(Event::Prompt(text.to_owned(), tx))
                            .ok()?;
                        rx.recv_timeout(Duration::from_secs(90)).ok()
                    })
                });
                if matches!(&result, Some(Err(e)) if e.kind() != std::io::ErrorKind::PermissionDenied)
                {
                    connection = None;
                }
                matches!(result, Some(Ok(())))
            };
            let _ = send.send_blocking(Event::Done(success, connection));
        });
        let ui = self.clone();
        glib::spawn_future_local(async move {
            while let Ok(event) = recv.recv().await {
                match event {
                    Event::Prompt(text, tx) => {
                        ui.prompt.replace(Some(tx));
                        let title = if ui.private { tr("Continue") } else { text };
                        ui.password.set_title(&glib::markup_escape_text(&title));
                        ui.password.set_sensitive(true);
                        ui.submit.set_sensitive(true);
                        ui.submit.set_label(&tr("Continue"));
                        ui.password.grab_focus();
                    }
                    Event::Done(true, _) => {
                        if mode == Mode::Lock {
                            if ui.lock.is_locked() {
                                ui.lock.unlock();
                                if let Some(display) = gtk::gdk::Display::default() {
                                    display.sync();
                                }
                                ui.main.quit();
                            } else {
                                break;
                            }
                        } else {
                            if mode == Mode::Local && !ui.private {
                                let _ = files::atomic(
                                    std::path::Path::new(LAST),
                                    user.as_bytes(),
                                    0o600,
                                );
                            }
                            ui.main.quit();
                        }
                        return;
                    }
                    Event::Done(false, client) => {
                        ui.client.replace(client);
                        break;
                    }
                }
            }
            ui.prompt.take();
            ui.pending(false);
            ui.password.set_title(&tr("Password"));
            clear_secret(&ui.password);
            if mode == Mode::Lock {
                ui.error(settings_core::mark("Could not unlock. Try again."));
            } else {
                ui.error(settings_core::mark("Could not sign in. Try again."));
            }
            ui.focus();
        });
    }
}

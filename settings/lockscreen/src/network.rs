use super::*;
use settings_core::{
    Action, Network,
    connman::{Client, Role},
};

pub struct Panel {
    pub toggle: gtk::Button,
    client: RefCell<Option<Rc<Client>>>,
    list: gtk::ListBox,
    note: gtk::Label,
    scan: gtk::Button,
    selected: RefCell<Option<String>>,
    prompt: Cell<Option<u64>>,
    key: adw::PasswordEntryRow,
    join: gtk::Button,
    prompt_box: Column,
}

impl Panel {
    pub fn new() -> Self {
        Self {
            toggle: icon("network-offline-symbolic", "Network"),
            client: RefCell::default(),
            list: gtk::ListBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .css_classes(["boxed-list"])
                .build(),
            note: label("", "dim-label"),
            scan: button("Scan"),
            selected: RefCell::default(),
            prompt: Cell::default(),
            key: adw::PasswordEntryRow::builder()
                .title(tr("Wi-Fi password"))
                .build(),
            join: button("Connect"),
            prompt_box: Column::new(Vertical, 8),
        }
    }

    pub fn leave(&self) {
        self.selected.take();
        clear_secret(&self.key);
        self.note.set_text("");
        if let Some(id) = self.prompt.take() {
            self.run(Action::AuthCancel { id });
        }
    }

    fn run(&self, action: Action) {
        let Some(client) = self.client.borrow().clone() else {
            return;
        };
        let note = self.note.downgrade();
        glib::spawn_future_local(async move {
            if client.execute(&action).await.is_err()
                && let Some(note) = note.upgrade()
            {
                note.set_text(&tr("Connection failed. Try again."));
            }
        });
    }

    fn reply(&self) {
        if let Some(id) = self.prompt.take() {
            self.note.set_text("");
            let values = [("Passphrase".to_owned(), self.key.text().to_string())].into();
            clear_secret(&self.key);
            self.run(Action::AuthReply { id, values });
        }
    }
}

impl Ui {
    pub fn setup_network(self: &Rc<Self>) {
        if self.mode == Mode::Remote {
            return;
        }
        let net = &self.net;
        if self.mode != Mode::Lock {
            let body = Column::new(Vertical, 10);
            body.add_css_class("inner");
            let title = Column::new(gtk::Orientation::Horizontal, 8);
            title.append(&label(&tr("Network"), "title-2"));
            title.append(&spacer());
            title.append(&net.scan);
            body.append(&title);
            body.append(&net.list);
            let form = adw::PreferencesGroup::new();
            form.add(&net.key);
            net.prompt_box.append(&form);
            net.join.add_css_class("suggested-action");
            net.prompt_box.append(&net.join);
            net.prompt_box.set_visible(false);
            body.append(&net.note);
            body.append(&net.prompt_box);
            subpage(self, &body, "network");
            action(&net.scan, self, |ui| ui.net.run(Action::Scan {}));
            action(&net.join, self, |ui| ui.net.reply());
            let weak = Rc::downgrade(self);
            net.key.connect_entry_activated(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.net.reply()
                }
            });
            action(&net.toggle, self, |ui| {
                if ui.page.get() == Page::Network {
                    ui.show(Page::Login);
                    return;
                }
                ui.show(Page::Network);
                if ui.mode == Mode::Preview {
                    let mut view = Network {
                        available: true,
                        ..Default::default()
                    };
                    for (name, state) in [("Studio", "online"), ("Orchard", "idle")] {
                        view.services.push(settings_core::Service {
                            name: name.into(),
                            kind: "wifi".into(),
                            state: state.into(),
                            ..Default::default()
                        });
                    }
                    ui.update_network(view);
                } else {
                    let view = ui
                        .net
                        .client
                        .borrow()
                        .as_ref()
                        .map(|c| c.view.borrow().clone())
                        .unwrap_or_default();
                    ui.update_network(view);
                }
            });
        }
        if self.mode == Mode::Preview {
            net.toggle
                .set_icon_name("network-wireless-signal-excellent-symbolic");
            return;
        }
        let weak = Rc::downgrade(self);
        let role = if self.mode == Mode::Lock {
            Role::Status
        } else {
            Role::Greeter
        };
        glib::spawn_future_local(async move {
            let Ok(bus) = gio::bus_get_future(gio::BusType::System).await else {
                return;
            };
            let target = weak.clone();
            let client = Client::with_role(
                &bus,
                Rc::new(move |view| {
                    if let Some(ui) = target.upgrade() {
                        ui.update_network(view);
                    }
                }),
                role,
            )
            .await;
            if let Some(ui) = weak.upgrade() {
                ui.net.client.replace(client.ok());
            }
        });
    }

    fn update_network(self: &Rc<Self>, view: Network) {
        let net = &self.net;
        let online = |kind: &str| {
            view.services
                .iter()
                .any(|s| s.kind == kind && matches!(s.state.as_str(), "online" | "ready"))
        };
        let wired = online("ethernet");
        let (symbol, status) = if !view.available {
            ("network-offline-symbolic", "Network unavailable")
        } else if wired {
            ("network-wired-symbolic", "Wired")
        } else if online("wifi") {
            (
                "network-wireless-signal-excellent-symbolic",
                settings_core::mark("Wi-Fi"),
            )
        } else {
            ("network-offline-symbolic", "Disconnected")
        };
        net.toggle.set_icon_name(symbol);
        let text = format!("{} · {}", tr("Network"), tr(status));
        net.toggle.set_tooltip_text(Some(&text));
        net.toggle
            .update_property(&[gtk::accessible::Property::Label(&text)]);
        let request = view.authentication.as_ref();
        if let Some(auth) = request
            && (self.page.get() != Page::Network
                || net.selected.borrow().as_ref() != Some(&auth.service)
                || !auth.fields.iter().any(|f| f.name == "Passphrase")
                || auth
                    .fields
                    .iter()
                    .any(|f| f.required && f.name != "Passphrase"))
        {
            net.run(Action::AuthCancel { id: auth.id });
            return;
        }
        if self.page.get() != Page::Network {
            return;
        }
        net.scan.set_visible(request.is_none());
        net.scan.set_sensitive(
            view.technologies
                .iter()
                .any(|t| t.kind == "wifi" && t.powered),
        );
        net.list.set_visible(request.is_none());
        net.prompt_box.set_visible(request.is_some());
        if let Some(auth) = request {
            if net.prompt.replace(Some(auth.id)) != Some(auth.id) {
                clear_secret(&net.key);
                net.note.set_text(&auth.name);
                net.key.grab_focus();
            }
            return;
        }
        if net.prompt.take().is_some() {
            clear_secret(&net.key);
            net.note.set_text("");
        }
        while let Some(row) = net.list.first_child() {
            net.list.remove(&row);
        }
        if !view.available {
            net.note.set_text(&tr("Network unavailable"));
            return;
        }
        if net.note.text() == tr("Network unavailable") {
            net.note.set_text("");
        }
        let row = |name: &str, info: &str| {
            let row = adw::ActionRow::new();
            row.set_use_markup(false);
            row.set_title(name);
            row.set_subtitle(info);
            row.set_title_lines(1);
            row.set_activatable(false);
            net.list.append(&row);
            row
        };
        row(
            &tr("Wired"),
            &if wired {
                tr("Connected")
            } else {
                tr("Disconnected")
            },
        )
        .add_prefix(&gtk::Image::from_icon_name("network-wired-symbolic"));
        for service in view
            .services
            .iter()
            .filter(|s| s.kind == "wifi" && !s.name.is_empty())
        {
            let connected = matches!(service.state.as_str(), "online" | "ready");
            let security = if service.security.iter().any(|k| k != "none") {
                tr("Secured")
            } else {
                tr("Open")
            };
            let entry = row(
                &service.name,
                &if connected { tr("Connected") } else { security },
            );
            let b = if connected {
                button("Disconnect")
            } else {
                button("Connect")
            };
            b.set_valign(Align::Center);
            b.set_sensitive(self.mode != Mode::Preview);
            let service = service.path.clone();
            action(&b, self, move |ui| {
                ui.net.note.set_text("");
                let service = service.clone();
                if connected {
                    ui.net.run(Action::Disconnect { service });
                } else {
                    ui.net.selected.replace(Some(service.clone()));
                    ui.net.run(Action::Connect { service });
                }
            });
            entry.add_prefix(&gtk::Image::from_icon_name("network-wireless-symbolic"));
            entry.add_suffix(&b);
        }
    }
}

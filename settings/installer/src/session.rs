//! Shared controls for the live installer and the first-boot Cage session.
use super::*;
use std::collections::BTreeMap;

pub(super) fn power(state: &Installer) {
    let s = &state.setup;
    let tr = |key| translate(key, state.wizard.language);
    s.power.set_sensitive(!state.runs);
    s.power.set_tooltip_text(Some(&tr(mark("Power"))));
    let menu = power_actions(state, false);
    s.power
        .set_popover(Some(&gtk::Popover::builder().child(&menu).build()));
}

pub(super) fn power_actions(state: &Installer, complete: bool) -> gtk::Box {
    let language = state.wizard.language;
    let group = gtk::Box::new(gtk::Orientation::Vertical, 8);
    group.set_halign(if complete {
        gtk::Align::Center
    } else {
        gtk::Align::Fill
    });
    for (title, icon, verb) in [
        (
            if complete {
                install_msg("Restart now")
            } else {
                mark("Restart")
            },
            "system-reboot-symbolic",
            "reboot",
        ),
        (mark("Power Off"), "system-shutdown-symbolic", "poweroff"),
    ] {
        let text = translate(title, language);
        let window = state.window.downgrade();
        let button = gtk::Button::builder()
            .child(
                &adw::ButtonContent::builder()
                    .icon_name(icon)
                    .label(&text)
                    .build(),
            )
            .build();
        button.update_property(&[gtk::accessible::Property::Label(&text)]);
        button.add_css_class(if complete { "suggested-action" } else { "flat" });
        if complete {
            button.add_css_class("pill");
        }
        button.connect_clicked(move |button| {
            button.set_sensitive(false);
            let window = window.clone();
            let weak = button.downgrade();
            glib::MainContext::default().spawn_local(async move {
                let result = gtk::gio::Subprocess::newv(
                    &["loginctl".as_ref(), verb.as_ref()],
                    gtk::gio::SubprocessFlags::NONE,
                );
                let result = match result {
                    Ok(process) => process.wait_check_future().await,
                    Err(e) => Err(e),
                };
                if let Some(button) = weak.upgrade() {
                    button.set_sensitive(true);
                }
                if let (Err(e), Some(window)) = (result, window.upgrade()) {
                    let dialog = adw::AlertDialog::builder()
                        .heading(translate(title, language))
                        .body(e.message())
                        .body_use_markup(false)
                        .build();
                    dialog.add_response("ok", &translate(CONTINUE, language));
                    dialog.present(Some(&window));
                }
            });
        });
        group.append(&button);
    }
    group
}

pub(super) fn network(ui: &Ui, page: &gtk::Box) {
    let mut state = ui.borrow_mut();
    let language = state.wizard.language;
    let tr = |key| translate(key, language);
    if state.setup.client.is_none() {
        let sender = state.sender.clone();
        state.setup.client = Some(network_client(false, move |n| {
            let _ = sender.try_send(Update::Connections(n));
        }));
    }
    let tx = state.setup.client.clone().unwrap();
    let network = &state.setup.network;
    if let Some(auth) = &network.authentication {
        let fields = group(page);
        fields.set_title(&auth.name);
        let mut entries = vec![];
        for field in &auth.fields {
            if field.name == "WPS" && !field.required {
                continue;
            }
            let entry = gtk::Entry::builder()
                .visibility(!field.secret)
                .activates_default(false)
                .placeholder_text(if field.secret {
                    tr("Password")
                } else {
                    field.name.clone()
                })
                .build();
            let row = adw::ActionRow::builder()
                .title(if field.secret {
                    tr("Password")
                } else {
                    field.name.clone()
                })
                .build();
            entry.set_valign(gtk::Align::Center);
            row.add_suffix(&entry);
            fields.add(&row);
            entries.push((field.name.clone(), entry));
        }
        let id = auth.id;
        let cancel = tx.clone();
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        action(&buttons, &tr(mark("Cancel")), move || {
            let _ = cancel.try_send(NetAction::AuthCancel { id });
        });
        action(&buttons, &tr(mark("Connect")), move || {
            let values = entries
                .iter()
                .map(|(key, entry)| (key.clone(), entry.text().to_string()))
                .collect::<BTreeMap<_, _>>();
            let _ = tx.try_send(NetAction::AuthReply { id, values });
        })
        .add_css_class("suggested-action");
        page.append(&buttons);
        return;
    }
    let connections = group(page);
    let wired = network
        .services
        .iter()
        .any(|s| s.kind == "ethernet" && matches!(s.state.as_str(), "online" | "ready"));
    text_row(
        &connections,
        &tr(mark("Ethernet")),
        &tr(if wired {
            mark("Connected")
        } else {
            mark("Disconnected")
        }),
    );
    if let Some(wifi) = network.technologies.iter().find(|t| t.kind == "wifi") {
        let toggle = adw::SwitchRow::builder()
            .title(tr(mark("Wi-Fi")))
            .active(wifi.powered)
            .build();
        let power = tx.clone();
        toggle.connect_active_notify(move |s| {
            let _ = power.try_send(NetAction::Wifi {
                enabled: s.is_active(),
            });
        });
        connections.add(&toggle);
        if wifi.powered {
            for service in network.services.iter().filter(|s| s.kind == "wifi") {
                let active = matches!(service.state.as_str(), "ready" | "online");
                let row = adw::ActionRow::builder()
                    .title(&service.name)
                    .use_markup(false)
                    .subtitle(if active {
                        tr(mark("Connected"))
                    } else {
                        format!("{}%  ·  {}", service.strength, service.security.join(", "))
                    })
                    .activatable(!active)
                    .build();
                row.add_prefix(&gtk::Image::from_icon_name("network-wireless-symbolic"));
                row.add_suffix(&gtk::Image::from_icon_name(if active {
                    "object-select-symbolic"
                } else {
                    "go-next-symbolic"
                }));
                let connect = tx.clone();
                let path = service.path.clone();
                row.connect_activated(move |_| {
                    let _ = connect.try_send(NetAction::Connect {
                        service: path.clone(),
                    });
                });
                connections.add(&row);
            }
            action(page, &tr(mark("Scan for networks")), move || {
                let _ = tx.try_send(NetAction::Scan {});
            });
        }
    }
    drop(state);
    software::notice(ui, page);
}

// The network page is a graphical live-session detour. Keep disk step 3
// and all other IDs stable for the text installer and the backend.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ConnectionPage {
    BeforeStorage,
    Toolbar,
}

pub(super) fn connect(ui: &Ui, page: ConnectionPage) {
    {
        let mut state = ui.borrow_mut();
        if state.runs || state.live.is_none() {
            return;
        }
        if page == ConnectionPage::BeforeStorage {
            state.wizard.step = 3;
        }
        state.connection_page = Some(page);
    }
    software::probe(ui);
    render(ui);
}

pub(super) fn cancel_auth(state: &Installer) {
    if let Some(auth) = &state.setup.network.authentication
        && let Some(client) = &state.setup.client
    {
        let _ = client.try_send(NetAction::AuthCancel { id: auth.id });
    }
}

pub(super) fn return_from_network(ui: &Ui, back: bool) -> bool {
    let mut state = ui.borrow_mut();
    let Some(page) = state.connection_page.take() else {
        return false;
    };
    cancel_auth(&state);
    if page == ConnectionPage::BeforeStorage && back {
        state.wizard.previous();
    }
    drop(state);
    software::probe(ui);
    render(ui);
    true
}

pub(super) fn desktop(ui: &Ui) {
    let state = ui.borrow();
    if state.runs {
        return;
    }
    let window = state.window.clone();
    if let Some(dir) = &state.live {
        let result = live::save_preferences(&state.wizard)
            .and_then(|_| std::fs::write(dir.join("desktop"), b"ready").map_err(|e| e.to_string()));
        if let Err(e) = result {
            state.error.set_text(&e);
            state.footer.set_visible(true);
            return;
        }
        drop(state);
        window.destroy();
    } else {
        drop(state);
        window.close();
    }
}

pub(super) fn first_frame(window: &adw::ApplicationWindow, dir: Option<std::path::PathBuf>) {
    // By the second tick the first GTK frame has been submitted to Cage.
    let first = std::cell::Cell::new(true);
    window.add_tick_callback(move |_, _| {
        if first.take() {
            return glib::ControlFlow::Continue;
        }
        let owner = if dir.is_some() { "installer" } else { "setup" };
        let _ = std::fs::write("/run/uflinux-first-frame", owner);
        if let Some(dir) = &dir {
            let _ = std::fs::write(dir.join("painted"), b"ready");
        }
        glib::ControlFlow::Break
    });
}

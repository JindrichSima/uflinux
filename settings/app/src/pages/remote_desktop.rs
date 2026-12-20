use super::*;
use settings_core::bus;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

/// The Remote Desktop page mirrors the uflinux-rds broker. Every control sends the
/// `Action` that owns the field it edits and is redrawn from the published `Rdp`
/// block, so the daemon stays the single writer of the broker configuration. The
/// codec controls share one draft because `SetRdpCodecs` always writes the whole
/// policy at once.
pub fn page(app: &Rc<App>, parent: &gtk::Box) {
    let (_, headline) = summary(
        app,
        parent,
        "Desktop sharing",
        "preferences-desktop-remote-desktop-symbolic",
        |s| s.rdp.enabled,
    );
    let (status_group, body) = status(app, &headline);
    parent.append(&status_group);
    let settings = group(parent, NO_TEXT);
    let moon = subpage(
        app,
        &settings,
        "Moonlight",
        mark("Pair devices and manage streaming clients"),
        "input-gaming-symbolic",
        |app, parent| parent.append(&moonlight(app)),
    );
    let advanced = group(parent, "Connection settings");
    subpage(
        app,
        &advanced,
        "Connectivity",
        mark("Remote Desktop and web ports"),
        "network-wired-symbolic",
        |app, parent| parent.append(&connectivity(app)),
    );
    subpage(
        app,
        &advanced,
        "Certificate",
        mark("TLS certificate and private key"),
        "security-high-symbolic",
        |app, parent| parent.append(&certificate(app)),
    );
    subpage(
        app,
        &advanced,
        "Codecs",
        mark("Video compression and hardware acceleration"),
        "camera-video-symbolic",
        |app, parent| parent.append(&codec_section(app)),
    );
    let sessions = session_section(app);
    parent.append(&sessions);
    app.bind_for(Surface::Full, parent, move |state| {
        body.set_visible(state.rdp.installed);
        advanced.set_visible(state.rdp.installed);
        sessions.set_visible(state.rdp.installed || state.rdp.moonlight.installed);
        moon.set_subtitle(
            tr(if state.rdp.moonlight.listening {
                mark("Ready for pairing")
            } else if state.rdp.moonlight.installed {
                mark("Pair devices and manage streaming clients")
            } else {
                mark("Install uflinux-rds-moonlight to stream games")
            })
            .as_str(),
        );
    });
}

fn moonlight(app: &Rc<App>) -> Group {
    let group = group_box("Moonlight (GameStream)");
    let status = description(NO_TEXT);
    group.append(&status);
    let controls = column();
    group.append(&controls);
    toggle(
        app,
        Surface::Full,
        &controls,
        mark("Enable Moonlight"),
        |state| state.rdp.moonlight.enabled,
        |enabled| Action::RdpSystem {
            operation: RdpSystemAction::MoonlightEnable { enabled },
        },
    );

    let pairing = column();
    controls.append(&pairing);
    let pin = description(NO_TEXT);
    pin.set_selectable(true);
    let show_pin = gtk::Button::with_label(&crate::widgets::tr("Show PIN"));
    pairing.append(&show_pin);
    pairing.append(&pin);
    let refresh = gtk::Button::with_label(&crate::widgets::tr("Refresh pairing requests"));
    pairing.append(&refresh);
    let refresh_status = gtk::Button::with_label(&crate::widgets::tr("Refresh status"));
    controls.append(&refresh_status);
    let detail = description(NO_TEXT);
    controls.append(&detail);
    let pending = column();
    pairing.append(&pending);
    let clients = column();
    pairing.append(&clients);

    let weak = Rc::downgrade(app);
    let label = pin.downgrade();
    show_pin.connect_clicked(move |button| {
        let weak = weak.clone();
        let label = label.clone();
        button.set_sensitive(false);
        let button = button.downgrade();
        if let Some(label) = label.upgrade() {
            label.set_text("");
        }
        glib::MainContext::default().spawn_local(async move {
            let result = bus::execute(&Action::RdpSystem { operation: RdpSystemAction::MoonlightPin {} }).await;
            if let Some(button) = button.upgrade() {
                button.set_sensitive(true);
            }
            if let (Ok(reply), Some(label)) = (&result, label.upgrade()) {
                let Some(code) = reply["pin"]
                    .as_str()
                    .filter(|code| code.len() == 4 && code.bytes().all(|byte| byte.is_ascii_digit()))
                else {
                    if let Some(app) = weak.upgrade() {
                        app.error(&tr("Moonlight did not return a pairing PIN."));
                    }
                    return;
                };
                let message = tr("Use {code} within 60 seconds. In Moonlight Qt, run moonlight pair HOST --pin {code}.")
                    .replace("{code}", code);
                label.set_text(&message);
                let label = label.downgrade();
                glib::timeout_add_local_once(std::time::Duration::from_secs(60), move || {
                    if let Some(label) = label.upgrade().filter(|label| label.text() == message) {
                        label.set_text("");
                    }
                });
            }
            if let (Err(error), Some(app)) = (result, weak.upgrade()) {
                app.error(&error);
            }
        });
    });
    let weak = Rc::downgrade(app);
    refresh.connect_clicked(move |_| moonlight_action(&weak, RdpSystemAction::MoonlightRefresh {}));
    let weak = Rc::downgrade(app);
    refresh_status
        .connect_clicked(move |_| moonlight_action(&weak, RdpSystemAction::MoonlightRefresh {}));

    let weak = Rc::downgrade(app);
    let old_pairing = RefCell::new(None);
    app.bind_for(Surface::Full, &group, move |state| {
        let live = &state.rdp.moonlight;
        status.set_text(
            tr(if live.listening {
                mark("Ready for Moonlight connections")
            } else if live.starting {
                mark("Starting Wolf")
            } else if live.enabled || live.error.is_some() {
                mark("Wolf unavailable")
            } else if live.installed {
                mark("Moonlight is off")
            } else {
                mark("Install uflinux-rds-moonlight to use Moonlight.")
            })
            .as_str(),
        );
        controls.set_visible(live.installed);
        pairing.set_visible(live.listening);
        refresh_status.set_visible(!live.listening && !live.starting);
        detail.set_visible(!live.starting && live.error.is_some());
        detail.set_text(live.error.as_deref().unwrap_or_default());
        if !live.listening {
            pin.set_text("");
        }
        if old_pairing.borrow().as_ref() == Some(live) {
            return;
        }
        *old_pairing.borrow_mut() = Some(live.clone());
        while let Some(child) = pending.first_child() {
            pending.remove(&child);
        }
        while let Some(child) = clients.first_child() {
            clients.remove(&child);
        }
        for request in &live.pending {
            pending.append(&description(
                &tr("Pairing request from {client}").replace("{client}", &request.client_ip),
            ));
            let entry = gtk::Entry::builder()
                .placeholder_text(crate::widgets::tr("PIN shown in Moonlight"))
                .max_length(4)
                .build();
            let button = gtk::Button::with_label(&crate::widgets::tr("Enter client PIN"));
            let input = entry.downgrade();
            let request = request.pair_secret.clone();
            let weak = weak.clone();
            button.connect_clicked(move |_| {
                if let Some(input) = input.upgrade() {
                    moonlight_action(
                        &weak,
                        RdpSystemAction::MoonlightPair {
                            request: request.clone(),
                            pin: input.text().to_string(),
                        },
                    );
                }
            });
            pending.append(&entry);
            pending.append(&button);
        }
        for client in &live.clients {
            let client = client.client_id.clone();
            let button =
                gtk::Button::with_label(&tr("Revoke client {client}").replace("{client}", &client));
            let weak = weak.clone();
            button.connect_clicked(move |_| {
                moonlight_action(
                    &weak,
                    RdpSystemAction::MoonlightRevoke {
                        client: client.clone(),
                    },
                );
            });
            clients.append(&button);
        }
    });
    group
}

fn moonlight_action(app: &Weak<App>, operation: RdpSystemAction) {
    let app = app.clone();
    glib::MainContext::default().spawn_local(async move {
        if let Err(error) = bus::execute(&Action::RdpSystem { operation }).await {
            if let Some(app) = app.upgrade() {
                app.error(&error);
            }
        }
    });
}

/// Headline, the "not installed" explanation and the last broker error. The second
/// column holds the service switch and is hidden together with the other sections.
fn status(app: &Rc<App>, headline: &gtk::Label) -> (Group, gtk::Box) {
    let group = group_box(NO_TEXT);
    let problem = note("");
    problem.set_visible(false);
    group.append(&problem);
    let target = headline.downgrade();
    let trouble = problem.downgrade();
    app.bind_for(Surface::Full, &group, move |state| {
        let rdp = &state.rdp;
        if let Some(label) = target.upgrade() {
            label.set_text(&if !rdp.installed {
                tr("The Remote Desktop service is not installed on this system.").into()
            } else if rdp.enabled {
                tr("Remote Desktop is on, accepting connections on port {port}.")
                    .replace("{port}", &rdp.rdp_port.to_string())
            } else {
                tr("Remote Desktop is off.").into()
            });
        }
        if let Some(label) = trouble.upgrade() {
            label.set_text(&rdp.error.clone().unwrap_or_default());
            label.set_visible(rdp.error.is_some());
        }
    });

    let body = column();
    body.set_visible(false);
    group.append(&body);

    toggle(
        app,
        Surface::Full,
        &body,
        "Share this desktop",
        |s| s.rdp.enabled,
        |on| Action::RdpSystem {
            operation: if on {
                RdpSystemAction::Enable {}
            } else {
                RdpSystemAction::Disable {}
            },
        },
    );
    body.append(&description(
        "Authorized users can connect over the network. Sharing starts immediately and at each boot.",
    ));
    (group, body)
}

/// RDP port, browser client, its port, and HTTPS.
fn connectivity(app: &Rc<App>) -> Group {
    let group = group_box(NO_TEXT);
    group.append(&description(
        "Both ports are reachable from every network this machine is joined to, so a non-standard port only hides the service.",
    ));
    let warning = note("");
    warning.set_visible(false);
    group.append(&warning);

    let (rdp_port, _) = port_field(
        &group,
        mark("RDP port"),
        &app.state.borrow().rdp.rdp_port.to_string(),
    );
    let (web_port, web_row) = port_field(
        &group,
        mark("Browser client port"),
        &app.state.borrow().rdp.web_port.to_string(),
    );

    // Inline validation mirrors the daemon, so a mistake is visible before the
    // write is refused.
    for field in [&rdp_port, &web_port] {
        let weak = Rc::downgrade(app);
        let live = warning.downgrade();
        let ports = (rdp_port.downgrade(), web_port.downgrade());
        on_field_changed(field, move || {
            if let (Some(a), Some(b)) = (ports.0.upgrade(), ports.1.upgrade()) {
                check_ports(&weak, &live, &a, &b);
            }
        });
    }
    let apply = gtk::Button::with_label(&tr("Apply"));
    apply.update_property(&[gtk::accessible::Property::Label(&crate::widgets::tr(
        "Apply port settings",
    ))]);
    let target = apply.downgrade();
    let ports = (rdp_port.downgrade(), web_port.downgrade());
    let owner = Rc::downgrade(app);
    let update = Rc::new(move || {
        if let (Some(a), Some(b), Some(button), Some(app)) = (
            ports.0.upgrade(),
            ports.1.upgrade(),
            target.upgrade(),
            owner.upgrade(),
        ) {
            let state = app.state.borrow();
            let saved = &state.rdp;
            let pair = parse_port(&field_text(&a)).zip(parse_port(&field_text(&b)));
            button.set_sensitive(pair.is_some_and(|(rdp, web)| {
                (rdp, web) != (saved.rdp_port, saved.web_port)
                    && port_pair_problem(rdp, web, saved.web_enabled, saved.https).is_none()
            }));
        }
    });
    for field in [&rdp_port, &web_port] {
        let changed = update.clone();
        on_field_changed(field, move || changed());
    }
    primary(&apply);
    let weak = Rc::downgrade(app);
    let trouble = warning.downgrade();
    let rdp_entry = rdp_port.clone();
    let web_entry = web_port.clone();
    apply.connect_clicked(move |button| {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let (Some(rdp), Some(web)) = (
            parse_port(&field_text(&rdp_entry)),
            parse_port(&field_text(&web_entry)),
        ) else {
            show_warning(&trouble, "A port between 1 and 65535 is required");
            return;
        };
        let problem = {
            let state = app.state.borrow();
            port_pair_problem(rdp, web, state.rdp.web_enabled, state.rdp.https)
        };
        match problem {
            Some(text) => show_warning(&trouble, &text),
            None => {
                hide_warning(&trouble);
                app.execute(
                    Action::SetRdpPorts {
                        rdp_port: rdp,
                        web_port: web,
                    },
                    Some(button.clone().upcast()),
                );
            }
        }
    });
    group.append(&apply);

    // `SetRdpWeb` carries the port as well, so the toggle sends whatever is in the
    // field rather than resetting it to the published value.
    let published = Rc::downgrade(app);
    let web_entry = web_port.clone();
    toggle(
        app,
        Surface::Full,
        &group,
        mark("Browser client"),
        |s| s.rdp.web_enabled,
        move |enabled| {
            let current = published
                .upgrade()
                .map(|app| app.state.borrow().rdp.web_port);
            Action::SetRdpWeb {
                enabled,
                port: parse_port(&field_text(&web_entry))
                    .or(current)
                    .unwrap_or(DEFAULT_RDP_WEB_PORT),
            }
        },
    );
    group.append(&description(
        "The browser client is reached over HTTPS and never uses H.264, so it always falls back to QOI or RemoteFX.",
    ));
    toggle(
        app,
        Surface::Full,
        &group,
        mark("HTTPS for the browser client"),
        |s| s.rdp.https,
        |enabled| Action::SetRdpHttps { enabled },
    );
    group.append(&description(
        "Turning HTTPS off serves the browser client over plain HTTP, which sends the password unencrypted.",
    ));

    // A background publication must not erase edits after focus moves to Apply.
    let last = Cell::new(None);
    let rdp_target = rdp_port.downgrade();
    let web_target = web_port.downgrade();
    let row_target = web_row.downgrade();
    app.bind_for(Surface::Full, &group, move |state| {
        let ports = (state.rdp.rdp_port, state.rdp.web_port);
        if last.replace(Some(ports)) != Some(ports) {
            if let Some(entry) = rdp_target.upgrade()
                && !entry.has_focus()
            {
                set_field_text(&entry, &state.rdp.rdp_port.to_string());
            }
            if let Some(entry) = web_target.upgrade()
                && !entry.has_focus()
            {
                set_field_text(&entry, &state.rdp.web_port.to_string());
            }
        }
        update();
        if let Some(row) = row_target.upgrade() {
            row.set_sensitive(state.rdp.web_enabled);
        }
    });
    group
}

/// Certificate source, the two custom paths, and the privileged apply step.
fn certificate(app: &Rc<App>) -> Group {
    let group = group_box(NO_TEXT);
    group.append(&description(
        "The certificate is what browser clients see when they connect. A self-signed certificate shows a warning the first time each browser is used.",
    ));
    let modes = [
        ("self-signed", CertificateMode::SelfSigned.label()),
        ("custom", CertificateMode::Custom.label()),
    ];
    let drop = choose(
        &group,
        "Certificate",
        &modes,
        mode_id(&app.state.borrow().rdp.certificate_mode),
    );

    let (certificate, cert_row) = path_field(
        app,
        &group,
        mark("Certificate file"),
        mark("Choose certificate"),
        app.state
            .borrow()
            .rdp
            .custom_certificate_path
            .as_deref()
            .unwrap_or(""),
    );
    let (key, key_row) = path_field(
        app,
        &group,
        mark("Private key file"),
        mark("Choose private key"),
        app.state
            .borrow()
            .rdp
            .custom_key_path
            .as_deref()
            .unwrap_or(""),
    );
    group.append(&description(
        "The service reads the key as its own user, so keep both files outside your home directory.",
    ));

    // The paths are useless until the mode is Custom, so the rows follow the
    // dropdown rather than the published state; otherwise a custom pair could never
    // be typed in before it is applied.
    let reveal: Rc<dyn Fn(bool)> = {
        let cert_row = cert_row.clone();
        let key_row = key_row.clone();
        Rc::new(move |custom| {
            cert_row.set_visible(custom);
            key_row.set_visible(custom);
        })
    };
    reveal(app.state.borrow().rdp.certificate_mode == CertificateMode::Custom);
    let syncing = Rc::new(Cell::new(false));
    let busy = Rc::new(Cell::new(false));
    // A choice that has not been written yet, so a publish does not undo it.
    let chosen = Rc::new(Cell::new(None));
    let shown = reveal.clone();
    let guard = syncing.clone();
    let picked = chosen.clone();
    drop.connect_selected_notify(move |drop| {
        if !guard.get() {
            picked.set(Some(drop.selected()));
            shown(drop.selected() == 1);
        }
    });

    let apply = gtk::Button::with_label(&tr("Apply certificate"));
    primary(&apply);
    apply.add_css_class("suggested-action");
    let weak = Rc::downgrade(app);
    let mode = drop.clone();
    let cert = certificate.clone();
    let private = key.clone();
    let in_flight = busy.clone();
    apply.connect_clicked(move |button| {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let custom = mode.selected() == 1;
        let certificate = field_text(&cert).trim().to_string();
        let key_path = field_text(&private).trim().to_string();
        if custom && (certificate.is_empty() || key_path.is_empty()) {
            app.error(mark(
                "A certificate file and a private key file are both required",
            ));
            return;
        }
        app.error("");
        in_flight.set(true);
        button.set_sensitive(false);
        let weak = Rc::downgrade(&app);
        let button = button.clone();
        let done = in_flight.clone();
        // The helper installs whatever the daemon has already published, so the
        // write has to finish before the privileged step is asked for.
        glib::MainContext::default().spawn_local(async move {
            let write = bus::execute(&Action::SetRdpCertificate {
                mode: if custom {
                    CertificateMode::Custom
                } else {
                    CertificateMode::SelfSigned
                },
                certificate_path: custom.then_some(certificate),
                key_path: custom.then_some(key_path),
            })
            .await;
            let applied = if write.is_ok() {
                bus::execute(&Action::RdpSystem {
                    operation: RdpSystemAction::ApplyCertificate {},
                })
                .await
            } else {
                write
            };
            if let Err(error) = applied
                && let Some(app) = weak.upgrade()
            {
                app.error(&error);
            }
            done.set(false);
            button.set_sensitive(true);
        });
    });
    group.append(&apply);

    let target = drop.downgrade();
    let cert_target = certificate.downgrade();
    let key_target = key.downgrade();
    let apply_target = apply.downgrade();
    let flag = syncing.clone();
    let pending = busy.clone();
    let shown = reveal.clone();
    let written = chosen.clone();
    app.bind_for(Surface::Full, &group, move |state| {
        let want = match state.rdp.certificate_mode {
            CertificateMode::SelfSigned => 0,
            CertificateMode::Custom => 1,
        };
        // Follow the daemon, except for a mode the user picked but has not applied.
        let shown_index = match written.get() {
            Some(pick) if pick != want => pick,
            _ => {
                written.set(None);
                want
            }
        };
        if let Some(drop) = target.upgrade()
            && drop.selected() != shown_index
        {
            flag.set(true);
            drop.set_selected(shown_index);
            flag.set(false);
        }
        shown(shown_index == 1);
        // The material is only read while the secure listener is up.
        let usable = state.rdp.https;
        if let Some(entry) = cert_target.upgrade() {
            if !entry.has_focus() {
                set_field_text(
                    &entry,
                    state.rdp.custom_certificate_path.as_deref().unwrap_or(""),
                );
            }
            cert_row.set_sensitive(usable);
        }
        if let Some(entry) = key_target.upgrade() {
            if !entry.has_focus() {
                set_field_text(&entry, state.rdp.custom_key_path.as_deref().unwrap_or(""));
            }
            key_row.set_sensitive(usable);
        }
        if let Some(button) = apply_target.upgrade()
            && !pending.get()
        {
            button.set_sensitive(usable);
        }
    });
    group
}

/// Encoder policy for the host and what the probe found.
fn codec_section(app: &Rc<App>) -> Group {
    let group = group_box(NO_TEXT);
    group.append(&description(
        "H.264 gives the smoothest picture but only native clients use it. A browser client never negotiates H.264 and always falls back to QOI or RemoteFX.",
    ));

    // One draft, because the daemon writes the whole policy per action.
    let draft = Rc::new(RefCell::new(app.state.borrow().rdp.codecs.clone()));
    let sender = Rc::downgrade(app);
    let send_draft = draft.clone();
    let send: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(app) = sender.upgrade() {
            let codecs = send_draft.borrow().clone();
            app.execute(
                Action::SetRdpCodecs {
                    allow_h264: codecs.allow_h264,
                    allow_remotefx: codecs.allow_remotefx,
                    hardware_acceleration: codecs.hardware_acceleration,
                },
                None,
            );
        }
    });

    codec_switch(
        app,
        &group,
        &draft,
        &send,
        mark("Allow H.264"),
        |codecs| codecs.allow_h264,
        |codecs, value| codecs.allow_h264 = value,
    );
    codec_switch(
        app,
        &group,
        &draft,
        &send,
        mark("Allow RemoteFX"),
        |codecs| codecs.allow_remotefx,
        |codecs, value| codecs.allow_remotefx = value,
    );

    let levels = [
        ("auto", HardwareAccel::Auto.label()),
        ("force", HardwareAccel::Always.label()),
        ("off", HardwareAccel::Off.label()),
    ];
    let drop = choose(
        &group,
        "Hardware acceleration",
        &levels,
        accel_id(app.state.borrow().rdp.codecs.hardware_acceleration),
    );
    let syncing = Rc::new(Cell::new(false));
    let guard = syncing.clone();
    let accel_draft = draft.clone();
    let send_accel = send.clone();
    drop.connect_selected_notify(move |drop| {
        if guard.get() {
            return;
        }
        if let Some((id, _)) = levels.get(drop.selected() as usize) {
            accel_draft.borrow_mut().hardware_acceleration = accel_from_id(id);
            send_accel();
        }
    });
    let target = drop.downgrade();
    let flag = syncing.clone();
    app.bind_for(Surface::Full, &group, move |state| {
        if let Some(drop) = target.upgrade() {
            let want = levels
                .iter()
                .position(|(id, _)| *id == accel_id(state.rdp.codecs.hardware_acceleration))
                .unwrap_or(0) as u32;
            if drop.selected() != want {
                flag.set(true);
                drop.set_selected(want);
                flag.set(false);
            }
        }
    });

    let device = description(NO_TEXT);
    group.append(&device);
    let target = device.downgrade();
    app.bind_for(Surface::Full, &device, move |state| {
        if let Some(label) = target.upgrade() {
            label.set_text(&match state.rdp.codecs.detected_device.as_deref() {
                Some(device) => {
                    tr(mark("Hardware encoder detected: {device}.")).replace("{device}", device)
                }
                None => tr(
                    "No hardware encoder found. H.264 uses the software encoder, which costs CPU.",
                )
                .into(),
            });
        }
    });

    // The draft follows the daemon on every publish, so a refused write is undone
    // here instead of looking applied.
    let follow = draft.clone();
    app.bind_for(Surface::Full, &group, move |state| {
        *follow.borrow_mut() = state.rdp.codecs.clone();
    });
    group
}

/// Session limit and the live roster.
fn session_section(app: &Rc<App>) -> Group {
    let group = group_box("Sessions");
    group.set_description(Some(&crate::widgets::tr(
        "Each session runs a separate desktop and uses additional memory.",
    )));
    let limit = gtk::SpinButton::with_range(1., f64::from(MAX_RDP_SESSIONS), 1.);
    limit.set_increments(1., 1.);
    limit.set_value(f64::from(app.state.borrow().rdp.max_sessions));
    limit.set_valign(gtk::Align::Center);
    limit.set_width_chars(4);
    group.append(&row("Maximum sessions", &limit));
    let syncing = Rc::new(Cell::new(false));
    let guard = syncing.clone();
    let weak = Rc::downgrade(app);
    limit.connect_value_changed(move |spin| {
        if guard.get() {
            return;
        }
        if let Some(app) = weak.upgrade() {
            let value = spin.value_as_int().max(1);
            if i32::from(app.state.borrow().rdp.max_sessions) != value {
                app.execute(
                    Action::SetRdpMaxSessions {
                        max_sessions: value as u16,
                    },
                    None,
                );
            }
        }
    });
    let target = limit.downgrade();
    let flag = syncing.clone();
    app.bind_for(Surface::Full, &limit, move |state| {
        if let Some(spin) = target.upgrade() {
            let want = f64::from(state.rdp.max_sessions);
            if spin.value() != want {
                flag.set(true);
                spin.set_value(want);
                flag.set(false);
            }
        }
    });

    section(&group, "Connected now");
    let roster = column();
    group.append(&roster);
    let last = Rc::new(RefCell::new(None));
    let list = roster.downgrade();
    let weak = Rc::downgrade(app);
    app.bind_for(Surface::Full, &roster, move |state| {
        let signature = state
            .rdp
            .sessions
            .iter()
            .map(|session| {
                format!(
                    "{}\u{1}{}\u{1}{}\u{1}{}\u{1}{}\u{1}{}",
                    session.id,
                    session.username,
                    session.web,
                    session.codec.label(),
                    session.codec_detail.clone().unwrap_or_default(),
                    session.connected_since_secs
                )
            })
            .collect::<Vec<_>>()
            .join("\u{2}");
        let signature = (signature, state.rdp.moonlight.sessions.clone());
        if last.borrow().as_ref() == Some(&signature) {
            return;
        }
        last.replace(Some(signature));
        let Some(list) = list.upgrade() else {
            return;
        };
        clear(&list);
        if state.rdp.sessions.is_empty() && state.rdp.moonlight.sessions.is_empty() {
            list.append(&empty("Nobody is connected right now."));
            return;
        }
        let Some(app) = weak.upgrade() else {
            return;
        };
        for session in &state.rdp.sessions {
            list.append_row(&session_row(&app, session));
        }
        for session in &state.rdp.moonlight.sessions {
            let client_state = match session.state.as_str() {
                "connected" => tr("Connected"),
                "disconnected" => tr("Waiting for reconnect"),
                _ => tr("Waiting for login"),
            };
            let name = session.username.as_deref().unwrap_or("Moonlight");
            let button = gtk::Button::with_label(&crate::widgets::tr("End session"));
            let weak = Rc::downgrade(&app);
            let session_id = session.id.clone();
            button.connect_clicked(move |_| {
                moonlight_action(
                    &weak,
                    RdpSystemAction::MoonlightDisconnect {
                        session: session_id.clone(),
                    },
                )
            });
            list.append_row(&row(
                &format!("{name} · Moonlight · {client_state}"),
                &button,
            ));
        }
    });
    group
}

/// One live connection: who, how, which encoder, for how long, and the disconnect
/// button.
fn session_row(app: &Rc<App>, session: &RdpSession) -> adw::ActionRow {
    let transport = if session.web {
        mark("Browser client")
    } else {
        mark("Native client")
    };
    let mut line = tr(mark("{transport} · {codec} · connected {since}"))
        .replace("{transport}", transport)
        .replace("{codec}", session.codec.label())
        .replace("{since}", &duration_text(session.connected_since_secs));
    if let Some(detail) = session.codec_detail.as_deref() {
        line = format!("{line} · {detail}");
    }
    let row = info(&session.username, &line, "computer-symbolic");
    row.add_css_class("device-row");
    highlight_icon(&row, true);

    let drop = gtk::Button::with_label(&tr("Disconnect"));
    drop.set_valign(gtk::Align::Center);
    let id = session.id.clone();
    let weak = Rc::downgrade(app);
    drop.connect_clicked(move |button| {
        if let Some(app) = weak.upgrade() {
            app.execute(
                Action::RdpDisconnect {
                    session_id: id.clone(),
                },
                Some(button.clone().upcast()),
            );
        }
    });
    row.add_suffix(&drop);
    row
}

// ------------------------------------------------------------------ helpers

/// A labelled switch over the shared codec draft, like the Screen Capture page's
/// whole-section resubmit.
fn codec_switch<W: Append + ?Sized>(
    app: &Rc<App>,
    parent: &W,
    draft: &Rc<RefCell<RdpCodecs>>,
    send: &Rc<dyn Fn()>,
    name: &str,
    get: fn(&RdpCodecs) -> bool,
    set: fn(&mut RdpCodecs, bool),
) {
    let control = gtk::Switch::new();
    control.set_valign(gtk::Align::Center);
    control.update_property(&[gtk::accessible::Property::Label(name)]);
    control.set_active(get(&draft.borrow()));
    parent.append_row(&row(name, &control));
    let guard = Rc::new(Cell::new(false));
    let send = send.clone();
    let draft = draft.clone();
    let flag = guard.clone();
    control.connect_state_set(move |_, value| {
        if !flag.get() {
            set(&mut draft.borrow_mut(), value);
            send();
        }
        glib::Propagation::Proceed
    });
    let target = control.downgrade();
    app.bind_for(Surface::Full, &control, move |state| {
        if let Some(control) = target.upgrade() {
            guard.set(true);
            control.set_active(get(&state.rdp.codecs));
            guard.set(false);
        }
    });
}

/// A labelled port entry that only accepts digits. Returns the entry and its row.
fn port_field<W: Append + ?Sized>(parent: &W, name: &str, value: &str) -> (Field, Row) {
    let (field, row) = entry_row(parent, name, value);
    field_number(&field, 8);
    (field, row)
}

/// A labelled path entry with a file chooser beside it. Returns the entry and
/// its row so the caller can hide the pair together.
fn path_field<W: Append + ?Sized>(
    app: &Rc<App>,
    parent: &W,
    name: &str,
    chooser: &str,
    value: &str,
) -> (Field, Row) {
    let (field, row) = entry_row(parent, name, value);
    let browse = gtk::Button::with_label(&tr("Browse…"));
    browse.set_valign(gtk::Align::Center);
    let weak = Rc::downgrade(app);
    let title = chooser.to_string();
    let target = field.downgrade();
    browse.connect_clicked(move |_| {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let title = title.clone();
        let Some(field) = target.upgrade() else {
            return;
        };
        glib::MainContext::default().spawn_local(async move {
            let dialog = gtk::FileDialog::builder().title(&title).build();
            if let Ok(file) = dialog.open_future(app.parent().as_ref()).await
                && let Some(path) = file.path().map(|path| path.to_string_lossy().to_string())
            {
                set_field_text(&field, &path);
            }
        });
    });
    // The chooser belongs inside the row rather than beside it: one line, and
    // the button travels with the text it fills.
    field.add_suffix(&browse);
    (field, row)
}

/// A warning line that lives inside the group it belongs to.
fn note(text: &str) -> gtk::Label {
    let label = description(text);
    label.remove_css_class("description");
    label.add_css_class("error");
    label
}

fn show_warning(target: &glib::WeakRef<gtk::Label>, text: &str) {
    if let Some(label) = target.upgrade() {
        label.set_text(text);
        label.set_visible(true);
    }
}

fn hide_warning(target: &glib::WeakRef<gtk::Label>) {
    if let Some(label) = target.upgrade() {
        label.set_visible(false);
    }
}

/// Live validation for the two port fields, mirroring the daemon's own checks.
fn check_ports(
    app: &Weak<App>,
    warning: &glib::WeakRef<gtk::Label>,
    rdp_port: &Field,
    web_port: &Field,
) {
    let (Some(rdp), Some(web)) = (
        parse_port(&field_text(&rdp_port)),
        parse_port(&field_text(&web_port)),
    ) else {
        show_warning(warning, "A port between 1 and 65535 is required");
        return;
    };
    let Some(app) = app.upgrade() else {
        return;
    };
    let state = app.state.borrow();
    match port_pair_problem(rdp, web, state.rdp.web_enabled, state.rdp.https) {
        Some(problem) => show_warning(warning, &problem),
        None => hide_warning(warning),
    }
}

/// The daemon only refuses a clash while the secure browser listener is on,
/// because then both listeners compete for one port.
fn port_pair_problem(
    rdp_port: u16,
    web_port: u16,
    web_enabled: bool,
    https: bool,
) -> Option<String> {
    if web_enabled && https && rdp_port == web_port {
        Some("The RDP and web ports must differ while HTTPS is on".into())
    } else {
        None
    }
}

fn parse_port(text: &str) -> Option<u16> {
    let value: u32 = text.trim().parse().ok()?;
    if value == 0 || value > 65_535 {
        None
    } else {
        Some(value as u16)
    }
}

fn mode_id(mode: &CertificateMode) -> &'static str {
    match mode {
        CertificateMode::SelfSigned => "self-signed",
        CertificateMode::Custom => "custom",
    }
}

fn accel_id(accel: HardwareAccel) -> &'static str {
    match accel {
        HardwareAccel::Auto => "auto",
        HardwareAccel::Always => "force",
        HardwareAccel::Off => "off",
    }
}

fn accel_from_id(id: &str) -> HardwareAccel {
    match id {
        "force" => HardwareAccel::Always,
        "off" => HardwareAccel::Off,
        _ => HardwareAccel::Auto,
    }
}

/// "1 h 4 min", "4 min" or "30 s".
fn duration_text(secs: u64) -> String {
    if secs < 60 {
        format!("{secs} s")
    } else if secs < 3600 {
        format!("{} min", secs / 60)
    } else {
        format!("{} h {} min", secs / 3600, (secs % 3600) / 60)
    }
}

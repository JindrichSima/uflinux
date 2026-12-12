use super::*;
use std::cell::RefCell;
use std::collections::HashMap;

fn name(d: &BluetoothDevice) -> &str {
    if !d.alias.is_empty() {
        &d.alias
    } else if !d.name.is_empty() {
        &d.name
    } else {
        &d.address
    }
}
pub fn build(app: &Rc<App>, parent: &gtk::Box, surface: Surface) {
    let quick = matches!(surface, Surface::Quick);
    #[cfg(uflinux_adwaita)]
    let status = if !quick {
        summary(parent, "bluetooth-active-symbolic", "Bluetooth")
    } else {
        let l = description("");
        parent.append(&l);
        l
    };
    #[cfg(not(uflinux_adwaita))]
    let status = {
        let l = description("");
        parent.append(&l);
        l
    };
    let power = group_box("");
    toggle(
        app,
        surface,
        &power,
        "Bluetooth",
        |s| s.bluetooth.enabled,
        |enabled| Action::BluetoothPower { enabled },
    );
    parent.append(&power);
    let controls = column();
    parent.append(&controls);
    let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let add = gtk::Button::with_label("Add Device…");
    add.add_css_class("suggested-action");
    let weak = Rc::downgrade(app);
    add.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            if app.state.borrow().bluetooth.discovering {
                app.execute(Action::BluetoothStopScan {}, None)
            } else {
                app.execute(Action::BluetoothScan {}, None)
            }
        }
    });
    let receive = gtk::Button::new();
    let weak = Rc::downgrade(app);
    receive.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            let enabled = !app.state.borrow().bluetooth.receiving;
            app.execute(Action::BluetoothReceive { enabled }, None);
        }
    });
    toolbar.append(&add);
    toolbar.append(&receive);
    controls.append(&toolbar);
    let prompts = column();
    controls.append(&prompts);
    let transfers = column();
    controls.append(&transfers);
    let rows = column();
    controls.append(&rows);
    let weak = Rc::downgrade(app);
    let cache = RefCell::new(HashMap::<String, (BluetoothDevice, gtk::Box)>::new());
    let last_audio = RefCell::new(Vec::new());
    let last = RefCell::new(Bluetooth::default());
    let target = parent.downgrade();
    app.bind_for(surface, parent, move |s| {
        let (Some(app), Some(_)) = (weak.upgrade(), target.upgrade()) else {
            return;
        };
        let b = &s.bluetooth;
        power.set_visible(b.available);
        controls.set_visible(b.powered);
        let count = b.devices.iter().filter(|d| d.connected).count();
        let text = if !b.available {
            "No Bluetooth adapter found".into()
        } else if b.blocked {
            "Use the hardware switch to unblock Bluetooth".into()
        } else if !b.enabled {
            "Turn on Bluetooth to connect your devices".into()
        } else if !b.running {
            "Waiting for Bluetooth service…".into()
        } else if !b.powered {
            "Radio off · check airplane mode".into()
        } else if b.discovering {
            "Looking for nearby devices…".into()
        } else if count == 0 {
            "No devices connected".into()
        } else if count == 1 {
            "1 device connected".into()
        } else {
            format!("{count} devices connected")
        };
        status.set_text(&text);
        add.set_label(if b.discovering {
            "Stop Scan"
        } else {
            "Add Device…"
        });
        add.set_sensitive(b.pairing.is_none());
        receive.set_label(if b.receiving {
            "Stop Receiving"
        } else {
            "Receive Files"
        });
        let mut old = last.borrow_mut();
        let audio = s
            .audio
            .outputs
            .iter()
            .filter(|o| o.name.starts_with("bluez"))
            .map(|o| (o.name.clone(), o.name == s.audio.default_output))
            .collect::<Vec<_>>();
        let audio_changed = audio != *last_audio.borrow();
        if *old == *b && !audio_changed {
            return;
        }
        if audio_changed {
            last_audio.replace(audio.clone());
        }
        prompts.set_visible(b.pairing.is_some());
        transfers.set_visible(b.receiving || !b.transfers.is_empty());
        rows.set_visible(!b.devices.is_empty());
        if old.prompt != b.prompt || old.pairing != b.pairing {
            clear(&prompts);
            if let Some(path) = &b.pairing {
                let target = b
                    .devices
                    .iter()
                    .find(|d| &d.path == path)
                    .map(name)
                    .unwrap_or("device");
                prompts.append(&title(&format!("Pairing with {target}")));
                if let Some(p) = &b.prompt {
                    prompts.append(&description(&p.message));
                    let id = p.id;
                    let field = gtk::Entry::new();
                    if p.input {
                        field.set_visibility(false);
                        field.set_max_length(16);
                        prompts.append(&field);
                    }
                    if !p.display {
                        prompts.append(&button(&app, "Confirm", move || Action::BluetoothReply {
                            id,
                            answer: Some(field.text().to_string()),
                        }));
                    }
                }
                prompts.append(&button(&app, "Cancel", || Action::BluetoothCancelPair {}));
            }
        }
        if old.transfers != b.transfers || old.receiving != b.receiving {
            clear(&transfers);
            if b.receiving {
                transfers.append(&description(
                    "Accepting requests from paired devices for 10 minutes.",
                ));
            }
            for t in &b.transfers {
                transfers.append(&description(&format!("{} · {}", t.name, t.status)));
                if let Some(n) = t.percent {
                    transfers.append(
                        &gtk::ProgressBar::builder()
                            .fraction(n as f64 / 100.)
                            .build(),
                    );
                }
                if t.status == "Incoming" {
                    let id = t.id.clone();
                    transfers.append(&button(&app, "Save to Downloads", move || {
                        Action::BluetoothTransfer {
                            id: id.clone(),
                            accept: true,
                        }
                    }));
                }
                let id = t.id.clone();
                transfers.append(&button(&app, "Cancel", move || Action::BluetoothTransfer {
                    id: id.clone(),
                    accept: false,
                }));
            }
        }
        if audio_changed
            || old.devices != b.devices
            || old.powered != b.powered
            || old.discovering != b.discovering
        {
            let mut cache = cache.borrow_mut();
            cache.retain(|p, (_, w)| {
                let keep = b.devices.iter().any(|d| &d.path == p);
                if !keep {
                    rows.remove(w);
                }
                keep
            });
            let mut prev = None;
            for d in &b.devices {
                let mut key = d.clone();
                key.rssi = None;
                if audio_changed || cache.get(&d.path).is_none_or(|(old, _)| old != &key) {
                    if let Some((_, w)) = cache.remove(&d.path) {
                        rows.remove(&w);
                    }
                    let card = device(&app, d, quick, &audio);
                    rows.append(&card);
                    cache.insert(d.path.clone(), (key, card));
                }
                let card = &cache[&d.path].1;
                rows.reorder_child_after(card, prev.as_ref());
                prev = Some(card.clone());
            }
        }
        if *old != *b {
            *old = b.clone();
        }
    });
}
fn device(app: &Rc<App>, d: &BluetoothDevice, quick: bool, audio: &[(String, bool)]) -> gtk::Box {
    let card = column();
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let icon = if d.icon.is_empty() {
        "bluetooth-active-symbolic".into()
    } else {
        format!("{}-symbolic", d.icon)
    };
    let image = gtk::Image::from_icon_name(&icon);
    if !gtk::IconTheme::for_display(&image.display()).has_icon(&icon) {
        image.set_icon_name(Some("bluetooth-active-symbolic"));
    }
    image.set_pixel_size(22);
    header.append(&image);
    let text = column();
    text.set_spacing(2);
    text.set_hexpand(true);
    let label = gtk::Label::builder()
        .label(name(d))
        .xalign(0.)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    label.add_css_class("heading");
    text.append(&label);
    let mut state = if d.connected {
        "Connected"
    } else if d.paired {
        "Saved"
    } else {
        "Nearby"
    }
    .to_owned();
    if let Some(n) = d.battery {
        state.push_str(&format!(" · {n}% battery"))
    }
    if !quick && d.module_error && !d.busy {
        state.push_str(" · ");
        state.push_str(if d.module_error_reason.is_empty() {
            "Device controls unavailable"
        } else {
            &d.module_error_reason
        });
    }
    text.append(&description(&state));
    header.append(&text);
    let dev = d.path.clone();
    let (connected, paired) = (d.connected, d.paired);
    let action = button(
        app,
        if connected {
            "Disconnect"
        } else if paired {
            "Connect"
        } else {
            "Pair"
        },
        move || {
            let device = dev.clone();
            if connected {
                Action::BluetoothDisconnect { device }
            } else if paired {
                Action::BluetoothConnect { device }
            } else {
                Action::BluetoothPair { device }
            }
        },
    );
    action.set_valign(gtk::Align::Center);
    header.append(&action);
    if !quick && !d.module.is_empty() {
        if d.busy {
            let spinner = gtk::Spinner::new();
            spinner.start();
            header.append(&spinner);
        } else {
            let path = d.path.clone();
            let refresh = gtk::Button::from_icon_name("view-refresh-symbolic");
            refresh.set_tooltip_text(Some("Refresh device controls"));
            refresh.add_css_class("flat");
            let weak = Rc::downgrade(app);
            refresh.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.execute(
                        Action::BluetoothRefresh {
                            device: path.clone(),
                        },
                        None,
                    );
                }
            });
            header.append(&refresh);
        }
    }
    if !quick && paired {
        let more = gtk::Button::from_icon_name("emblem-system-symbolic");
        more.set_tooltip_text(Some("Device settings"));
        more.add_css_class("flat");
        let weak = Rc::downgrade(app);
        let d = d.clone();
        more.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                details(&app, &d)
            }
        });
        header.append(&more);
    }
    let group = group_box("");
    header.set_margin_top(8);
    header.set_margin_bottom(8);
    header.set_margin_start(10);
    header.set_margin_end(10);
    #[cfg(uflinux_adwaita)]
    {
        let r = adw::PreferencesRow::new();
        r.set_child(Some(&header));
        group.add(&r);
    }
    #[cfg(not(uflinux_adwaita))]
    group.append(&header);
    if d.connected && !d.address.is_empty() {
        let mac = d.address.replace(':', "_").to_ascii_lowercase();
        if let Some((output, active)) = audio
            .iter()
            .find(|(name, _)| name.to_ascii_lowercase().contains(&mac))
        {
            if *active {
                let b = gtk::Button::with_label("Sound Settings…");
                let weak = Rc::downgrade(app);
                b.connect_clicked(move |_| {
                    if let Some(app) = weak.upgrade() {
                        app.open_page("audio")
                    }
                });
                group.append_row(&row("Audio output", &b));
            } else {
                let device = output.clone();
                group.append_row(&row(
                    "Audio output",
                    &button(app, "Use for Sound", move || Action::SetDefault {
                        input: false,
                        device: device.clone(),
                    }),
                ));
            }
        }
    }
    for c in d.controls.iter().filter(|c| !quick || c.quick) {
        let dev = d.path.clone();
        let id = c.id.clone();
        if c.id == "auth" && d.module == "huami" {
            if d.paired {
                let weak = Rc::downgrade(app);
                let b = gtk::Button::with_label("Unlock…");
                b.connect_clicked(move |_| {
                    let Some(app) = weak.upgrade() else { return };
                    let (dialog, body) = dialog(&app, "Unlock Watch");
                    body.append(&description("Enter the existing 32-digit watch key, or leave blank to use a key saved in Secret Service."));
                    let field = gtk::PasswordEntry::new();
                    body.append(&field);
                    let save = gtk::CheckButton::with_label("Save in Secret Service");
                    body.append(&save);
                    let target = dialog.downgrade();
                    let device = dev.clone();
                    body.append(&button(&app, "Unlock", move || {
                        let key = field.text().to_string();
                        field.set_text("");
                        if let Some(w) = target.upgrade() { w.close(); }
                        Action::BluetoothUnlock { device: device.clone(), key, remember: save.is_active() }
                    }));
                    dialog.present();
                });
                group.append_row(&row("Watch key", &b));
            }
            continue;
        }
        if c.id == "alerts" {
            if d.paired {
                let weak = Rc::downgrade(app);
                let d = d.clone();
                let b = gtk::Button::with_label(if d.alerts.apps.is_empty() {
                    "Set Up…"
                } else {
                    "Manage…"
                });
                b.connect_clicked(move |_| {
                    if let Some(app) = weak.upgrade() {
                        alerts(&app, &d)
                    }
                });
                group.append_row(&row("Watch notifications", &b));
            }
            continue;
        }
        if c.choices.is_empty() {
            group.append_row(&row(&c.label, &description(&c.value)));
        } else if let [value] = c.choices.as_slice() {
            let value = value.clone();
            let action = button(app, &c.choices[0], move || Action::BluetoothControl {
                device: dev.clone(),
                id: id.clone(),
                value: value.clone(),
            });
            action.set_sensitive(!d.busy);
            group.append_row(&row(&c.label, &action));
        } else if c.choices.len() <= 3
            && c.choices.iter().map(|c| c.chars().count()).sum::<usize>() <= 24
        {
            let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            buttons.add_css_class("linked");
            buttons.set_sensitive(!d.busy);
            let mut first = None;
            for choice in &c.choices {
                let b = gtk::ToggleButton::with_label(choice);
                b.set_group(first.as_ref());
                first.get_or_insert_with(|| b.clone());
                b.set_active(*choice == c.value);
                let weak = Rc::downgrade(app);
                let (device, id, value) = (dev.clone(), id.clone(), choice.clone());
                b.connect_clicked(move |b| {
                    if b.is_active()
                        && let Some(app) = weak.upgrade()
                    {
                        app.execute(
                            Action::BluetoothControl {
                                device: device.clone(),
                                id: id.clone(),
                                value: value.clone(),
                            },
                            None,
                        )
                    }
                });
                buttons.append(&b);
            }
            group.append_row(&row(&c.label, &buttons));
        } else {
            let choices = c.choices.clone();
            let drop = gtk::DropDown::from_strings(
                &choices.iter().map(String::as_str).collect::<Vec<_>>(),
            );
            drop.set_sensitive(!d.busy);
            drop.set_selected(
                choices
                    .iter()
                    .position(|v| v == &c.value)
                    .map(|i| i as u32)
                    .unwrap_or(gtk::INVALID_LIST_POSITION),
            );
            let weak = Rc::downgrade(app);
            drop.connect_selected_notify(move |w| {
                if let Some(value) = choices.get(w.selected() as usize)
                    && let Some(app) = weak.upgrade()
                {
                    app.execute(
                        Action::BluetoothControl {
                            device: dev.clone(),
                            id: id.clone(),
                            value: value.clone(),
                        },
                        None,
                    )
                }
            });
            group.append_row(&row(&c.label, &drop));
        }
    }
    card.append(&group);
    card
}
fn alerts(app: &Rc<App>, d: &BluetoothDevice) {
    let (dialog, body) = dialog(app, "Watch Notifications");
    body.append(&description("Enter the desktop IDs of apps to forward, separated by commas. Leave blank to turn forwarding off. Notifications are paused while locked or in Do Not Disturb."));
    let group = group_box("");
    let apps = entry(&group, "Apps", &d.alerts.apps.join(", "));
    let detail = gtk::DropDown::from_strings(&["App name", "App and title", "Title and preview"]);
    detail.set_selected(d.alerts.detail);
    group.append_row(&row("Show", &detail));
    body.append(&group);
    let path = d.path.clone();
    let target = dialog.downgrade();
    body.append(&button(app, "Save", move || {
        let apps = field_text(&apps)
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if let Some(d) = target.upgrade() {
            d.close();
        }
        Action::BluetoothAlerts {
            device: path.clone(),
            alerts: WatchAlerts {
                apps,
                detail: detail.selected(),
            },
        }
    }));
    dialog.present();
}
fn details(app: &Rc<App>, d: &BluetoothDevice) {
    let (dialog, body) = dialog(app, name(d));
    body.append(&description(&d.address));
    if !d.module.is_empty() {
        body.append(&description(&format!("Device module · {}", d.module)));
    }
    let group = group_box("");
    let field = entry(&group, "Name", name(d));
    body.append(&group);
    let target = dialog.downgrade();
    let path = d.path.clone();
    body.append(&button(app, "Rename", move || {
        if let Some(d) = target.upgrade() {
            d.close();
        }
        Action::BluetoothRename {
            device: path.clone(),
            alias: field_text(&field),
        }
    }));
    let path = d.path.clone();
    let trusted = d.trusted;
    let target = dialog.downgrade();
    body.append(&button(
        app,
        if trusted {
            "Remove Trust"
        } else {
            "Trust Device"
        },
        move || {
            if let Some(d) = target.upgrade() {
                d.close();
            }
            Action::BluetoothTrust {
                device: path.clone(),
                enabled: !trusted,
            }
        },
    ));
    let path = d.path.clone();
    let target = dialog.downgrade();
    let forget = button(app, "Forget Device", move || {
        if let Some(d) = target.upgrade() {
            d.close();
        }
        Action::BluetoothUnpair {
            device: path.clone(),
        }
    });
    forget.add_css_class("destructive-action");
    body.append(&forget);
    dialog.present();
}
pub fn send(app: &Rc<App>, files: Vec<String>) {
    let (dialog, body) = dialog(app, "Send via Bluetooth");
    body.append(&description(&format!(
        "Choose a paired device for {} file(s)",
        files.len()
    )));
    let list = column();
    body.append(&list);
    let target = list.downgrade();
    let close = Rc::new(dialog.downgrade());
    let weak = Rc::downgrade(app);
    app.bind_for(Surface::Full, &list, move |s| {
        let (Some(list), Some(app)) = (target.upgrade(), weak.upgrade()) else {
            return;
        };
        clear(&list);
        for d in s.bluetooth.devices.iter().filter(|d| d.paired) {
            let path = d.path.clone();
            let files = files.clone();
            let close = close.clone();
            list.append(&button(&app, name(d), move || {
                if let Some(d) = close.upgrade() {
                    d.close();
                }
                Action::BluetoothSend {
                    device: path.clone(),
                    files: files.clone(),
                }
            }));
        }
        if list.first_child().is_none() {
            list.append(&description("Turn Bluetooth on and pair a device first."));
        }
    });
    dialog.present();
}

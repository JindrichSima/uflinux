use super::*;

pub(super) fn populate(app: &Rc<App>, body: &gtk::Box, d: &BluetoothDevice, quick: bool) {
    if d.connected && !d.preferences.presets.is_empty() {
        let group = group_box("Presets");
        for name in d.preferences.presets.keys() {
            let (device, preset) = (d.path.clone(), name.clone());
            group.append_row(&row(
                name,
                &button(app, "Apply", move || Action::BluetoothPreset {
                    device: device.clone(),
                    name: preset.clone(),
                }),
            ));
        }
        body.append(&group);
    }
    if quick {
        return;
    }
    if !d.connected
        && d.preferences.last_seen > 0
        && let Ok(time) = glib::DateTime::from_unix_local(d.preferences.last_seen as i64)
        && let Ok(text) = time.format("%x %R")
    {
        body.append(&description(
            &tr("Last connected · {time}").replace("{time}", &text),
        ));
    }
    let mut info = d.address.clone();
    if let Some(rssi) = d.rssi {
        info.push_str(&format!(" · {rssi} dBm"));
    }
    if !d.module.is_empty() {
        info.push_str(&format!(" · {}", d.module));
    }
    let diagnostics = description(&info);
    diagnostics.set_selectable(true);
    body.append(&diagnostics);
    if !d.paired {
        return;
    }
    if d.object_push {
        let send = gtk::Button::with_label(&crate::widgets::tr("Send Files…"));
        let weak = Rc::downgrade(app);
        let path = d.path.clone();
        send.connect_clicked(move |_| {
            let (weak, device) = (weak.clone(), path.clone());
            glib::MainContext::default().spawn_local(async move {
                let Some(app) = weak.upgrade() else { return };
                let chooser = gtk::FileDialog::builder()
                    .title(crate::widgets::tr("Send via Bluetooth"))
                    .accept_label("Send")
                    .build();
                let Ok(list) = chooser.open_multiple_future(app.parent().as_ref()).await else {
                    return;
                };
                let files = (0..list.n_items())
                    .filter_map(|i| {
                        list.item(i)?
                            .downcast::<gio::File>()
                            .ok()?
                            .path()?
                            .to_str()
                            .map(String::from)
                    })
                    .collect::<Vec<_>>();
                if files.len() != list.n_items() as usize || files.len() > 64 {
                    app.error(flyout::mark("Select up to 64 local files"));
                    return;
                }
                app.execute(Action::BluetoothSend { device, files }, None);
            });
        });
        body.append(&send);
    }
    for (label, open) in [
        (
            mark("Preferences…"),
            preferences as fn(&Rc<App>, &BluetoothDevice),
        ),
        (mark("Manage Device…"), manage),
    ] {
        let b = gtk::Button::with_label(label);
        let path = d.path.clone();
        let weak = Rc::downgrade(app);
        b.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade()
                && let Some(d) = app
                    .state
                    .borrow()
                    .bluetooth
                    .devices
                    .iter()
                    .find(|d| d.path == path)
            {
                open(&app, d);
            }
        });
        body.append(&b);
    }
}

fn preferences(app: &Rc<App>, d: &BluetoothDevice) {
    let (dialog, body) = dialog(app, "Device Preferences");
    dialog.set_height(590);
    let p = &d.preferences;
    let group = group_box(NO_TEXT);
    let switch = |title: &str, value: bool| {
        let s = gtk::Switch::builder().active(value).build();
        group.append_row(&row(title, &s));
        s
    };
    let favorite = switch(flyout::mark("Favorite"), p.favorite);
    let connect = switch(
        flyout::mark("Connect when Bluetooth starts"),
        p.auto_connect,
    );
    let keep_steps = if p.step_history || d.controls.iter().any(|c| c.id == "activity") {
        Some(switch(
            flyout::mark("Keep 30 days of steps locally"),
            p.step_history,
        ))
    } else {
        None
    };
    let keep_sensors = if p.sensor_history || d.controls.iter().any(|c| c.id == "sensors") {
        Some(switch(
            flyout::mark("Keep the last 96 sensor samples"),
            p.sensor_history,
        ))
    } else {
        None
    };
    let destination = Rc::new(RefCell::new(p.sync_folder.clone()));
    let sync = gtk::CheckButton::builder()
        .active(p.sync_folder.is_some())
        .build();
    if keep_steps.is_some() || keep_sensors.is_some() || p.sync_folder.is_some() {
        let edit = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let choose = gtk::Button::with_label(&tr(if p.sync_folder.is_some() {
            flyout::mark("Change folder…")
        } else {
            flyout::mark("Choose folder…")
        }));
        choose.set_tooltip_text(p.sync_folder.as_deref());
        edit.append(&choose);
        edit.append(&sync);
        sync.set_sensitive(p.sync_folder.is_some());
        let target = destination.clone();
        let check = sync.clone();
        let weak = Rc::downgrade(app);
        choose.connect_clicked(move |b| {
            let (button, weak, check, target) =
                (b.downgrade(), weak.clone(), check.clone(), target.clone());
            glib::MainContext::default().spawn_local(async move {
                let Some(app) = weak.upgrade() else { return };
                let chooser = gtk::FileDialog::builder()
                    .title(crate::widgets::tr("Sync latest readings to a folder"))
                    .build();
                if let Ok(folder) = chooser.select_folder_future(app.parent().as_ref()).await
                    && let Some(path) = folder
                        .path()
                        .and_then(|p| p.into_os_string().into_string().ok())
                    && let Some(b) = button.upgrade()
                {
                    b.set_label(&crate::widgets::tr("Change folder…"));
                    b.set_tooltip_text(Some(&path));
                    target.replace(Some(path));
                    check.set_sensitive(true);
                    check.set_active(true);
                }
            });
        });
        group.append_row(&row("Sync readings", &edit));
        body.append(&description("Opening activity reads the watch once. Folder sync replaces a JSON file with the latest readings. Anyone with access to that folder may see them. Turning sync off leaves exported files in place."));
    }
    let level = gtk::SpinButton::with_range(0., 100., 1.);
    level.set_value(p.threshold.unwrap_or(15) as f64);
    group.append_row(&row("Low battery alert (%)", &level));
    body.append(&group);
    body.append(&description("Set the alert to zero to turn it off."));
    let rules = group_box("Connection rules");
    let profiles = [
        None,
        Some(PowerProfile::Balanced),
        Some(PowerProfile::PowerSaver),
        Some(PowerProfile::Performance),
    ];
    let power =
        gtk::DropDown::from_strings(&["Unchanged", "Balanced", "Power saver", "Performance"]);
    power.set_selected(
        profiles
            .iter()
            .position(|v| *v == p.power)
            .unwrap_or_default() as u32,
    );
    rules.append_row(&row("Power profile", &power));
    let route = gtk::Switch::builder().active(p.output).build();
    let pause = gtk::Switch::builder().active(p.pause).build();
    let volume = gtk::SpinButton::with_range(0., 100., 1.);
    volume.set_value(p.volume.unwrap_or(35) as f64);
    let set = gtk::CheckButton::builder()
        .active(p.volume.is_some())
        .build();
    set.bind_property("active", &volume, "sensitive")
        .sync_create()
        .build();
    let audio = app
        .state
        .borrow()
        .audio
        .outputs
        .iter()
        .any(|a| d.matches_audio(&a.name))
        || d.icon.starts_with("audio")
        || !p.route_apps.is_empty()
        || p.output
        || p.pause
        || p.volume.is_some();
    if audio {
        rules.append_row(&row("Use as audio output", &route));
        let edit = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        edit.append(&volume);
        edit.append(&set);
        rules.append_row(&row("Set volume (%)", &edit));
        rules.append_row(&row("Pause media on disconnect", &pause));
    }
    body.append(&rules);
    let quick = column();
    quick.set_spacing(3);
    let mut eligible = d
        .controls
        .iter()
        .filter(|c| (c.quick || !c.choices.is_empty()) && c.battery_part().is_none())
        .collect::<Vec<_>>();
    eligible.sort_by_key(|c| {
        p.quick
            .as_ref()
            .and_then(|v| v.iter().position(|id| id == &c.id))
            .unwrap_or(100)
    });
    if !eligible.is_empty() {
        section(&body, "Taskbar controls");
        let multiple = eligible.len() > 1;
        for c in eligible {
            let active = p.quick.as_ref().map_or(c.quick, |v| v.contains(&c.id));
            let check = gtk::CheckButton::builder()
                .active(active)
                // The control's name comes from the devices service, which only ships English.
                .label(tr(&c.label).as_str())
                .hexpand(true)
                .build();
            let edit = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            edit.set_widget_name(&c.id);
            edit.append(&check);
            if multiple {
                for (up, icon, title) in [
                    (true, "go-up-symbolic", mark("Move up")),
                    (false, "go-down-symbolic", mark("Move down")),
                ] {
                    let move_button = gtk::Button::from_icon_name(icon);
                    move_button.add_css_class("flat");
                    move_button.set_tooltip_text(Some(title));
                    let list = quick.downgrade();
                    let line = edit.downgrade();
                    move_button.connect_clicked(move |_| {
                        let (Some(list), Some(line)) = (list.upgrade(), line.upgrade()) else {
                            return;
                        };
                        if up {
                            if let Some(before) = line.prev_sibling() {
                                list.reorder_child_after(&line, before.prev_sibling().as_ref());
                            }
                        } else if let Some(after) = line.next_sibling() {
                            list.reorder_child_after(&line, Some(&after));
                        }
                    });
                    edit.append(&move_button);
                }
            }
            quick.append(&edit);
        }
        body.append(&quick);
    }
    let values = d
        .controls
        .iter()
        .filter(|c| c.preset_value(&c.value))
        .map(|c| (c.id.clone(), c.value.clone()))
        .collect::<std::collections::BTreeMap<_, _>>();
    let preset = gtk::Entry::builder()
        .placeholder_text(crate::widgets::tr("New preset name"))
        .max_length(48)
        .build();
    let mut remove = vec![];
    let names = p.presets.keys().cloned().collect::<Vec<_>>();
    let items = std::iter::once("None")
        .chain(names.iter().map(String::as_str))
        .collect::<Vec<_>>();
    let auto = gtk::DropDown::from_strings(&items);
    if !values.is_empty() || !names.is_empty() {
        let group = group_box("Presets");
        if !values.is_empty() {
            group.append_row(&row("Save current controls", &preset));
        }
        if !names.is_empty() {
            auto.set_selected(
                names
                    .iter()
                    .position(|n| n == &p.on_connect)
                    .map_or(0, |i| i as u32 + 1),
            );
            group.append_row(&row("Apply on connection", &auto));
            for name in &names {
                let delete = gtk::CheckButton::with_label(&crate::widgets::tr("Remove"));
                group.append_row(&row(name, &delete));
                remove.push((name.clone(), delete));
            }
        }
        body.append(&group);
    }
    let path = d.path.clone();
    let target = dialog.downgrade();
    let apps = application_rules(app, &body, p, audio, &names);
    let previous = p.clone();
    let save = button(app, "Save", move || {
        let mut p = previous.clone();
        p.favorite = favorite.is_active();
        p.step_history = keep_steps.as_ref().is_some_and(|s| s.is_active());
        p.sensor_history = keep_sensors.as_ref().is_some_and(|s| s.is_active());
        p.sync_folder = if sync.is_active() {
            destination.borrow().clone()
        } else {
            None
        };
        p.output = route.is_active();
        p.pause = pause.is_active();
        p.volume = set.is_active().then(|| volume.value_as_int() as u8);
        p.power = profiles[power.selected() as usize];
        p.auto_connect = connect.is_active();
        p.threshold = Some(level.value_as_int() as u8);
        if quick.first_child().is_some() {
            let mut selected = vec![];
            let mut child = quick.first_child();
            while let Some(line) = child {
                if line
                    .first_child()
                    .and_downcast::<gtk::CheckButton>()
                    .is_some_and(|c| c.is_active())
                {
                    selected.push(line.widget_name().to_string());
                }
                child = line.next_sibling();
            }
            p.quick = Some(selected);
        }
        let name = preset.text();
        if !name.trim().is_empty() {
            p.presets.insert(name.trim().to_owned(), values.clone());
        }
        for (name, delete) in &remove {
            if delete.is_active() {
                p.presets.remove(name);
            }
        }
        p.route_apps.clear();
        p.app_presets.clear();
        for (id, route, preset) in &apps {
            if route.is_active() {
                p.route_apps.push(id.clone());
            }
            if let Some(name) = preset
                .selected()
                .checked_sub(1)
                .and_then(|i| names.get(i as usize))
                .filter(|n| p.presets.contains_key(*n))
            {
                p.app_presets.insert(id.clone(), name.clone());
            }
        }
        p.on_connect = auto
            .selected()
            .checked_sub(1)
            .and_then(|i| names.get(i as usize))
            .filter(|n| p.presets.contains_key(*n))
            .cloned()
            .unwrap_or_default();
        if let Some(d) = target.upgrade() {
            d.close();
        }
        Action::BluetoothPreferences {
            device: path.clone(),
            preferences: p,
        }
    });
    save.add_css_class("suggested-action");
    body.append(&save);
    dialog.present();
}

// Only playback clients are eligible. Recording streams must never be
// redirected by an application rule.
fn application_rules(
    app: &Rc<App>,
    body: &gtk::Box,
    p: &DevicePreferences,
    audio: bool,
    names: &[String],
) -> Vec<(String, gtk::CheckButton, gtk::DropDown)> {
    if !audio && names.is_empty() {
        return vec![];
    }
    let mut apps = std::collections::BTreeMap::new();
    for key in p.route_apps.iter().chain(p.app_presets.keys()) {
        apps.insert(key.clone(), key.clone());
    }
    for stream in &app.state.borrow().audio.streams {
        if !stream.input
            && !stream.application.is_empty()
            && stream.application.len() <= 256
            && !stream.application.chars().any(char::is_control)
        {
            apps.insert(stream.application.clone(), stream.name.clone());
        }
    }
    let group = group_box("Playback applications");
    let mut rules = vec![];
    for (id, label) in apps {
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let route = gtk::CheckButton::builder()
            .label(crate::widgets::tr("Route here"))
            .active(p.route_apps.contains(&id))
            .build();
        if audio {
            controls.append(&route);
        }
        let items = std::iter::once(mark("No preset"))
            .chain(names.iter().map(String::as_str))
            .collect::<Vec<_>>();
        let choice = gtk::DropDown::from_strings(&items);
        choice.set_selected(
            names
                .iter()
                .position(|n| Some(n) == p.app_presets.get(&id))
                .map_or(0, |i| i as u32 + 1),
        );
        if !names.is_empty() {
            controls.append(&choice);
        }
        controls.set_tooltip_text(Some(&id));
        group.append_row(&row(&label, &controls));
        rules.push((id, route, choice));
    }
    if !rules.is_empty() {
        body.append(&group);
    }
    body.append(&description("Play audio in an app to list it here. A linked preset applies when playback opens. The connection preset returns when the last matching stream closes."));
    rules
}

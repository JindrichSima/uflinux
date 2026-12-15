use super::*;
use std::cell::Cell;
#[cfg(uflinux_adwaita)]
fn overview(app: &Rc<App>, parent: &gtk::Box) {
    let source = group(parent, "");
    source.set_widget_name("Battery");
    let last = std::cell::RefCell::new(None);
    let target = source.downgrade();
    let rows = std::cell::RefCell::new(Vec::new());
    app.bind_for(Surface::Full, &source, move |s| {
        let Some(source) = target.upgrade() else {
            return;
        };
        let power = &s.power;
        let mut batteries = power.batteries.clone();
        for d in s.bluetooth.devices.iter().filter(|d| d.connected) {
            let Some(name) = d.display_name() else {
                continue;
            };
            for part in d.batteries() {
                let name = if part.id == "device" {
                    name.into()
                } else {
                    format!("{name} · {}", part.label)
                };
                if batteries.iter().any(|b| b.name == name) {
                    continue;
                }
                batteries.push(Battery {
                    name,
                    percent: Some(part.percent),
                    status: if part.charging == Some(true) {
                        "Charging"
                    } else {
                        "Bluetooth"
                    }
                    .into(),
                    energy_full: None,
                });
            }
        }
        let key = (power.on_battery, batteries.clone());
        if last.borrow().as_ref() == Some(&key) {
            return;
        }
        last.replace(Some(key));
        let mut rows = rows.borrow_mut();
        for row in rows.drain(..) {
            source.remove(&row);
        }
        if power.batteries.is_empty() {
            let row = info(
                if power.on_battery {
                    "On battery"
                } else {
                    "External power"
                },
                "",
                "ac-adapter-symbolic",
            );
            source.add(&row);
            rows.push(row);
        }
        for battery in &batteries {
            let row = info(&battery.name, &battery.status, "battery-symbolic");
            if let Some(percent) = battery.percent {
                let meter = gtk::LevelBar::builder()
                    .min_value(0.)
                    .max_value(100.)
                    .value(percent.into())
                    .width_request(110)
                    .valign(gtk::Align::Center)
                    .build();
                meter.add_offset_value("low", 20.);
                meter.add_offset_value("high", 90.);
                meter.update_property(&[gtk::accessible::Property::Label(&battery.name)]);
                row.add_suffix(&meter);
                row.add_suffix(&gtk::Label::new(Some(&format!("{percent}%"))));
            }
            source.add(&row);
            rows.push(row);
        }
    });
    let profiles = group(parent, "Power mode");
    let guard = Rc::new(Cell::new(false));
    let mut first = None;
    for (profile, subtitle, symbol) in [
        (
            PowerProfile::PowerSaver,
            "Reduce energy use and extend battery life.",
            "power-profile-power-saver-symbolic",
        ),
        (
            PowerProfile::Balanced,
            "Balance energy use and responsiveness.",
            "power-profile-balanced-symbolic",
        ),
        (
            PowerProfile::Performance,
            "Favor speed at the cost of higher power use.",
            "power-profile-performance-symbolic",
        ),
    ] {
        let row = info(profile.label(), subtitle, symbol);
        let option = gtk::CheckButton::new();
        if let Some(first) = &first {
            option.set_group(Some(first));
        } else {
            first = Some(option.clone());
        }
        row.add_suffix(&option);
        row.set_activatable_widget(Some(&option));
        profiles.add(&row);
        let weak = Rc::downgrade(app);
        let syncing = guard.clone();
        option.connect_toggled(move |check| {
            if !syncing.get()
                && check.is_active()
                && let Some(app) = weak.upgrade()
            {
                app.execute(Action::SetPowerProfile { profile }, None);
            }
        });
        let syncing = guard.clone();
        let target = option.downgrade();
        app.bind_for(Surface::Full, &option, move |s| {
            if let Some(check) = target.upgrade() {
                syncing.set(true);
                check.set_active(s.power.profile == Some(profile));
                syncing.set(false);
            }
        });
    }
    let target = profiles.downgrade();
    app.bind_for(Surface::Full, &profiles, move |s| {
        if let Some(group) = target.upgrade() {
            group.set_sensitive(s.power.available);
            group.set_description(if s.power.available {
                None
            } else {
                Some("Power profiles are unavailable.")
            });
        }
    });
}

pub fn page(app: &Rc<App>, parent: &gtk::Box) {
    #[cfg(uflinux_adwaita)]
    overview(app, parent);
    #[cfg(not(uflinux_adwaita))]
    profile(app, parent, Surface::Full);
    let controls = group_box("Power button");
    parent.append(&controls);
    let can_suspend = app.state.borrow().power.can_suspend;
    let choices: &[(&str, &str)] = if can_suspend {
        &[
            ("poweroff", "Shut down"),
            ("suspend", "Suspend"),
            ("nothing", "Do nothing"),
        ]
    } else {
        &[("poweroff", "Shut down"), ("nothing", "Do nothing")]
    };
    let key = |action| match action {
        PowerButtonAction::Poweroff => "poweroff",
        PowerButtonAction::Suspend => "suspend",
        PowerButtonAction::Nothing => "nothing",
    };
    let ac = choose(
        &controls,
        "When plugged in",
        choices,
        key(app.state.borrow().power.policy.on_ac),
    );
    let battery = choose(
        &controls,
        "When on battery",
        choices,
        key(app.state.borrow().power.policy.on_battery),
    );
    if !can_suspend {
        let state = app.state.borrow();
        for (row, value) in [
            (&ac, state.power.policy.on_ac),
            (&battery, state.power.policy.on_battery),
        ] {
            if value == PowerButtonAction::Suspend {
                row.set_selected(gtk::INVALID_LIST_POSITION);
            }
        }
    }
    let target = ac.downgrade();
    let second = battery.downgrade();
    let button = gtk::Button::with_label(&crate::widgets::tr("Apply power button settings"));
    let weak = Rc::downgrade(app);
    button.connect_clicked(move |button| {
        if let (Some(app), Some(ac), Some(battery)) =
            (weak.upgrade(), target.upgrade(), second.upgrade())
        {
            let action = |n: u32| match choices.get(n as usize)?.0 {
                "poweroff" => Some(PowerButtonAction::Poweroff),
                "suspend" => Some(PowerButtonAction::Suspend),
                _ => Some(PowerButtonAction::Nothing),
            };
            let (Some(on_ac), Some(on_battery)) =
                (action(ac.selected()), action(battery.selected()))
            else {
                return;
            };
            app.execute(
                Action::System {
                    operation: SystemAction::SetPowerButtons { on_ac, on_battery },
                },
                Some(button.clone().upcast()),
            );
        }
    });
    #[cfg(not(uflinux_adwaita))]
    parent.append(&button);
    let note = description("");
    parent.append(&note);
    let target = note.downgrade();
    app.bind_for(Surface::Full, &note, move |s| {
        if let Some(note) = target.upgrade() {
            let message = match (s.power.can_suspend, s.power.button_handler_running) {
                (false, false) => "Suspend is unavailable on this hardware. Power-button handling is also unavailable.",
                (false, true) => "Suspend is unavailable on this hardware. Choose Shut down or Do nothing for each power source.",
                (true, false) => "Power-button handling is not running or this device has no supported input event.",
                (true, true) => "System sleep and shutdown inhibitors are respected. Changes require administrator authorization.",
            };
            note.set_text(&tr(message));
        }
    });

    #[cfg(uflinux_adwaita)]
    {
        button.set_label(&tr("Apply"));
        button.update_property(&[gtk::accessible::Property::Label(
            &crate::widgets::tr("Apply power button settings"),
        )]);
        controls.set_header_suffix(Some(&button));
        let target = button.downgrade();
        let state = Rc::downgrade(app);
        let a = ac.downgrade();
        let b = battery.downgrade();
        let update = move || {
            if let (Some(app), Some(ac), Some(battery), Some(button)) =
                (state.upgrade(), a.upgrade(), b.upgrade(), target.upgrade())
            {
                let policy = app.state.borrow().power.policy.clone();
                let selected = choices
                    .get(ac.selected() as usize)
                    .zip(choices.get(battery.selected() as usize));
                button.set_sensitive(selected.is_some_and(|(a, b)| {
                    a.0 != key(policy.on_ac) || b.0 != key(policy.on_battery)
                }));
            }
        };
        let update_ac = update.clone();
        let update_battery = update.clone();
        ac.connect_selected_notify(move |_| update_ac());
        battery.connect_selected_notify(move |_| update_battery());
        app.bind_for(Surface::Full, &button, move |_| update());
        let more = group(parent, "");
        subpage(
            app,
            &more,
            "Inactivity",
            "Dim, lock, turn off displays or suspend",
            "preferences-system-time-symbolic",
            inactivity,
        );
    }
    #[cfg(not(uflinux_adwaita))]
    inactivity(app, parent);
}

fn inactivity(app: &Rc<App>, parent: &gtk::Box) {
    parent.append(&description("Minutes until each action. Set zero to disable. The live session skips automatic locking and suspend."));
    let policy = app.state.borrow().idle.clone();
    let mut fields = Vec::new();
    for (name, times) in [("Plugged in", policy.ac), ("Battery", policy.battery)] {
        let controls = group_box(name);
        parent.append(&controls);
        for (label, minutes) in [
            "Dim backlight",
            "Lock screen",
            "Turn off displays",
            "Suspend",
        ]
        .into_iter()
        .zip(times)
        {
            #[cfg(uflinux_adwaita)]
            let input = adw::SpinRow::with_range(0., 1440., 1.);
            #[cfg(not(uflinux_adwaita))]
            let input = gtk::SpinButton::with_range(0., 1440., 1.);
            input.set_value(f64::from(minutes));
            #[cfg(uflinux_adwaita)]
            {
                input.set_title(&tr(label));
                input.set_subtitle(&tr("Minutes"));
                controls.add(&input);
            }
            #[cfg(not(uflinux_adwaita))]
            controls.append(&row(label, &input));
            if label == "Suspend" && !app.state.borrow().power.can_suspend {
                input.set_sensitive(false);
                input.set_tooltip_text(Some(&crate::widgets::tr("Suspend is unavailable on this system.")));
            }
            fields.push(input);
        }
    }
    let apply = gtk::Button::with_label(&crate::widgets::tr("Apply inactivity settings"));
    #[cfg(uflinux_adwaita)]
    {
        apply.set_label(&tr("Apply"));
        apply.update_property(&[gtk::accessible::Property::Label(
            &crate::widgets::tr("Apply inactivity settings"),
        )]);
        let rows = fields.iter().map(|r| r.downgrade()).collect::<Vec<_>>();
        let target = apply.downgrade();
        let weak = Rc::downgrade(app);
        let update = Rc::new(move || {
            if let (Some(app), Some(button)) = (weak.upgrade(), target.upgrade()) {
                let state = app.state.borrow();
                button.set_sensitive(
                    rows.iter()
                        .zip(state.idle.ac.into_iter().chain(state.idle.battery))
                        .any(|(row, n)| {
                            row.upgrade().is_some_and(|r| r.value().round() as u16 != n)
                        }),
                );
            }
        });
        for field in &fields {
            let update = update.clone();
            field.connect_value_notify(move |_| update());
        }
        app.bind_for(Surface::Full, &apply, move |_| update());
    }
    let weak = Rc::downgrade(app);
    apply.connect_clicked(move |button| {
        if let Some(app) = weak.upgrade() {
            let times =
                |offset: usize| std::array::from_fn(|i| fields[offset + i].value().round() as u16);
            let policy = settings_core::power::IdlePolicy {
                ac: times(0),
                battery: times(4),
            };
            app.execute(Action::SetIdle { policy }, Some(button.clone().upcast()));
        }
    });
    parent.append(&apply);
    #[cfg(uflinux_adwaita)]
    primary(&apply);
}

pub fn profile(app: &Rc<App>, parent: &gtk::Box, surface: Surface) {
    section(parent, "Power mode");
    let status = description("");
    parent.append(&status);
    let target = status.downgrade();
    app.bind_for(surface, &status, move |state| {
        if let Some(status) = target.upgrade() {
            status.set_text(if state.power.available {
                ""
            } else {
                "Power profiles are unavailable."
            });
        }
    });
    let profiles = [
        PowerProfile::PowerSaver,
        PowerProfile::Balanced,
        PowerProfile::Performance,
    ];
    let labels = profiles.iter().map(|p| tr(p.label())).collect::<Vec<_>>();
    let drop = combo_row(
        parent,
        "Power mode",
        &labels.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
        0,
    );
    let guard = Rc::new(Cell::new(false));
    let flag = guard.clone();
    let weak = Rc::downgrade(app);
    drop.connect_selected_notify(move |drop| {
        if !flag.get() {
            if let (Some(app), Some(profile)) =
                (weak.upgrade(), profiles.get(drop.selected() as usize))
            {
                app.execute(
                    Action::SetPowerProfile { profile: *profile },
                    Some(drop.clone().upcast()),
                );
            }
        }
    });
    let target = drop.downgrade();
    app.bind_for(surface, &drop, move |s| {
        if let Some(drop) = target.upgrade() {
            guard.set(true);
            drop.set_sensitive(s.power.available);
            drop.set_selected(
                s.power
                    .profile
                    .and_then(|p| profiles.iter().position(|v| *v == p))
                    .map(|n| n as u32)
                    .unwrap_or(gtk::INVALID_LIST_POSITION),
            );
            guard.set(false);
        }
    });
}

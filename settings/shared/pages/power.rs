use super::*;
use std::cell::{Cell, RefCell};
#[cfg(uflinux_adwaita)]
fn overview(app: &Rc<App>, parent: &gtk::Box) {
    let source = group(parent, NO_TEXT);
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
        for (index, battery) in batteries.iter().enumerate() {
            let row = info(&battery.name, &battery.status, "battery-symbolic");
            row.add_css_class("device-row");
            let connected_accessory = index >= power.batteries.len();
            highlight_icon(&row, connected_accessory || battery.status == "Charging");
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
                let value = gtk::Label::builder()
                    .label(format!("{percent}%"))
                    .width_chars(5)
                    .xalign(1.)
                    .css_classes(["numeric"])
                    .build();
                if percent <= 10 {
                    value.add_css_class("error");
                } else if percent < 20 {
                    value.add_css_class("warning");
                }
                row.add_suffix(&value);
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
            flyout::mark("Reduce energy use and extend battery life."),
            "power-profile-power-saver-symbolic",
        ),
        (
            PowerProfile::Balanced,
            flyout::mark("Balance energy use and responsiveness."),
            "power-profile-balanced-symbolic",
        ),
        (
            PowerProfile::Performance,
            flyout::mark("Favor speed at the cost of higher power use."),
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
        let target = row.downgrade();
        option.connect_toggled(move |check| {
            if let Some(row) = target.upgrade() {
                highlight_icon(&row, check.is_active());
            }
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
            let unavailable = (!s.power.available).then(|| tr("Power profiles are unavailable."));
            group.set_description(unavailable.as_deref());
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
    // Marked, not translated here: both backends translate an option's label when
    // they build the list. A `const` array is how this page can name the strings
    // for the catalogue, since they are never an argument of a keyword.
    const SUSPEND_CHOICES: [(&str, &str); 3] = [
        ("poweroff", super::flyout::mark("Shut down")),
        ("suspend", super::flyout::mark("Suspend")),
        ("nothing", super::flyout::mark("Do nothing")),
    ];
    const NO_SUSPEND_CHOICES: [(&str, &str); 2] = [
        ("poweroff", super::flyout::mark("Shut down")),
        ("nothing", super::flyout::mark("Do nothing")),
    ];
    let key = |action| match action {
        PowerButtonAction::Poweroff => "poweroff",
        PowerButtonAction::Suspend => "suspend",
        PowerButtonAction::Nothing => "nothing",
    };
    let policy = app.state.borrow().power.policy.clone();
    // Both lists are built now and the binding below hands the rows whichever one
    // the hardware can honour. Whether a machine can suspend is something the
    // service can still be learning when the page opens, and a list chosen once
    // here would keep a machine that gains suspend from offering it until the page
    // was reopened. `current` is the list the rows show, so the button reads the
    // answer back against the list the user was actually offered.
    let lists = [
        (choice_model(&SUSPEND_CHOICES), SUSPEND_CHOICES.as_slice()),
        (
            choice_model(&NO_SUSPEND_CHOICES),
            NO_SUSPEND_CHOICES.as_slice(),
        ),
    ];
    let choices: &'static [(&'static str, &'static str)] = if app.state.borrow().power.can_suspend {
        lists[0].1
    } else {
        lists[1].1
    };
    let current: Rc<RefCell<&'static [(&'static str, &'static str)]>> =
        Rc::new(RefCell::new(choices));
    let ac = choose(&controls, "When plugged in", choices, key(policy.on_ac));
    let battery = choose(
        &controls,
        "When on battery",
        choices,
        key(policy.on_battery),
    );
    {
        let ac = ac.downgrade();
        let battery = battery.downgrade();
        let current = current.clone();
        app.bind_for(Surface::Full, &controls, move |s| {
            let (Some(ac), Some(battery)) = (ac.upgrade(), battery.upgrade()) else {
                return;
            };
            let (model, offered) = if s.power.can_suspend {
                (&lists[0].0, lists[0].1)
            } else {
                (&lists[1].0, lists[1].1)
            };
            if std::ptr::eq(*current.borrow(), offered) {
                return;
            }
            *current.borrow_mut() = offered;
            for (row, saved) in [
                (&ac, s.power.policy.on_ac),
                (&battery, s.power.policy.on_battery),
            ] {
                row.set_model(Some(model));
                // The saved answer is kept when the shorter list still offers it.
                // When it does not, the row is left with no answer at all rather
                // than the row that happens to be first: writing a choice the user
                // never made would be a change behind their back.
                row.set_selected(
                    offered
                        .iter()
                        .position(|(id, _)| *id == key(saved))
                        .map_or(gtk::INVALID_LIST_POSITION, |row| row as u32),
                );
            }
        });
    }
    let target = ac.downgrade();
    let second = battery.downgrade();
    // The same list, for the button's own check of whether the form has changed.
    #[cfg(uflinux_adwaita)]
    let offered = current.clone();
    let button = gtk::Button::with_label(&crate::widgets::tr("Apply power button settings"));
    let weak = Rc::downgrade(app);
    button.connect_clicked(move |button| {
        if let (Some(app), Some(ac), Some(battery)) =
            (weak.upgrade(), target.upgrade(), second.upgrade())
        {
            let action = |n: u32| match current.borrow().get(n as usize)?.0 {
                "poweroff" => Some(PowerButtonAction::Poweroff),
                "suspend" => Some(PowerButtonAction::Suspend),
                _ => Some(PowerButtonAction::Nothing),
            };
            let (Some(on_ac), Some(on_battery)) =
                (action(ac.selected()), action(battery.selected()))
            else {
                // One of the two rows has no answer because the action saved for it
                // is one this machine cannot do. Saying so is the whole point: a
                // click that does nothing reads as a control that has stopped.
                app.error(mark(
                    "Choose what the power button does for each power source.",
                ));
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
    let note = description(NO_TEXT);
    parent.append(&note);
    let target = note.downgrade();
    app.bind_for(Surface::Full, &note, move |s| {
        if let Some(note) = target.upgrade() {
            let message = match (s.power.can_suspend, s.power.button_handler_running) {
                (false, false) => tr("Suspend is unavailable on this hardware. Power-button handling is also unavailable."),
                (false, true) => tr("Suspend is unavailable on this hardware. Choose Shut down or Do nothing for each power source."),
                (true, false) => tr("Power-button handling is not running or this device has no supported input event."),
                (true, true) => tr("System sleep and shutdown inhibitors are respected. Changes require administrator authorization."),
            };
            note.set_text(&message);
        }
    });

    #[cfg(uflinux_adwaita)]
    {
        button.set_label(&tr("Apply"));
        button.update_property(&[gtk::accessible::Property::Label(&crate::widgets::tr(
            "Apply power button settings",
        ))]);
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
                // Read against the list the rows are showing now, which is not
                // necessarily the one they were built with.
                let list = *offered.borrow();
                let selected = list
                    .get(ac.selected() as usize)
                    .zip(list.get(battery.selected() as usize));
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
        let more = group(parent, NO_TEXT);
        subpage(
            app,
            &more,
            "Inactivity",
            flyout::mark("Dim, turn off displays or suspend"),
            "preferences-system-time-symbolic",
            inactivity,
        );
    }
    #[cfg(not(uflinux_adwaita))]
    inactivity(app, parent);
}

fn inactivity(app: &Rc<App>, parent: &gtk::Box) {
    parent.append(&description(
        "Minutes until each action. Set zero to disable. The live session skips automatic suspend.",
    ));
    let policy = app.state.borrow().idle.clone();
    let mut fields = Vec::new();
    for (name, battery) in [("Plugged in", false), ("Battery", true)] {
        let controls = group_box(name);
        parent.append(&controls);
        for (label, minutes) in [
            flyout::mark("Dim backlight"),
            flyout::mark("Turn off displays"),
            flyout::mark("Suspend"),
        ]
        .into_iter()
        .zip(policy.timers(battery))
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
                input.set_tooltip_text(Some(&crate::widgets::tr(
                    "Suspend is unavailable on this system.",
                )));
            }
            fields.push(input);
        }
    }
    let apply = gtk::Button::with_label(&crate::widgets::tr("Apply inactivity settings"));
    #[cfg(uflinux_adwaita)]
    {
        apply.set_label(&tr("Apply"));
        apply.update_property(&[gtk::accessible::Property::Label(&crate::widgets::tr(
            "Apply inactivity settings",
        ))]);
        let rows = fields.iter().map(|r| r.downgrade()).collect::<Vec<_>>();
        let target = apply.downgrade();
        let weak = Rc::downgrade(app);
        let update = Rc::new(move || {
            if let (Some(app), Some(button)) = (weak.upgrade(), target.upgrade()) {
                let state = app.state.borrow();
                button.set_sensitive(
                    rows.iter()
                        .zip(
                            state
                                .idle
                                .timers(false)
                                .into_iter()
                                .chain(state.idle.timers(true)),
                        )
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
            let times = |offset: usize| {
                let minutes = |i: usize| fields[offset + i].value().round() as u16;
                [minutes(0), 0, minutes(1), minutes(2)]
            };
            let policy = settings_core::power::IdlePolicy {
                ac: times(0),
                battery: times(3),
            };
            app.execute(Action::SetIdle { policy }, Some(button.clone().upcast()));
        }
    });
    parent.append(&apply);
    #[cfg(uflinux_adwaita)]
    primary(&apply);
}

pub fn quick(app: &Rc<App>, parent: &gtk::Box) {
    let slot = flyout::header(app, parent, "power");
    let status = gtk::Label::builder()
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    status.add_css_class("description");
    slot.append(&status);
    let batteries = flyout::group();
    parent.append(&batteries);
    let target = batteries.downgrade();
    let last = std::cell::RefCell::new(None);
    app.bind_for(Surface::Quick, &batteries, move |s| {
        let Some(group) = target.upgrade() else {
            return;
        };
        let power = &s.power;
        status.set_text(&if power.on_battery {
            tr("On battery")
        } else {
            tr("External power")
        });
        if last.borrow().as_ref() == Some(&power.batteries) {
            return;
        }
        last.replace(Some(power.batteries.clone()));
        group.set_visible(!power.batteries.is_empty());
        clear(&group);
        for battery in &power.batteries {
            let row = flyout::line();
            row.add_css_class("quick-row");
            let name = flyout::label(&battery.name);
            name.add_css_class("heading");
            row.append(&name);
            let state = flyout::label(&match battery.status.as_str() {
                "Charging" => tr("Charging"),
                "Discharging" => tr("Discharging"),
                "Full" => tr("Full"),
                "Not charging" => tr("Not charging"),
                other => tr(other),
            });
            state.add_css_class("description");
            row.append(&state);
            if let Some(percent) = battery.percent {
                let meter = gtk::ProgressBar::builder()
                    .fraction(f64::from(percent) / 100.)
                    .width_request(80)
                    .valign(gtk::Align::Center)
                    .build();
                meter.update_property(&[gtk::accessible::Property::Label(&battery.name)]);
                if percent <= 15 {
                    meter.add_css_class("bt-low");
                }
                row.append(&meter);
                row.append(&gtk::Label::new(Some(&format!("{percent}%"))));
            } else {
                row.append(&gtk::Label::new(Some(&tr("Unknown charge"))));
            }
            group.append(&row);
        }
    });
    displays::brightness(app, parent, Surface::Quick);
    profile(app, parent, Surface::Quick);
}

struct ProfileSelection {
    action: gio::SimpleAction,
    label: gtk::Label,
    selected: Cell<Option<PowerProfile>>,
    reported: Cell<Option<PowerProfile>>,
    writing: Cell<bool>,
    settle: Cell<Option<glib::SourceId>>,
}

impl ProfileSelection {
    fn show(&self, mode: Option<PowerProfile>) {
        if self.selected.replace(mode) != mode {
            self.action
                .set_state(&mode.map_or("", PowerProfile::name).to_variant());
            self.label
                .set_label(&tr(mode.map_or("", PowerProfile::label)));
        }
    }

    fn choose(self: &Rc<Self>, app: &Rc<App>, profile: PowerProfile) {
        let previous = self.selected.get();
        if previous == Some(profile) {
            return;
        }
        self.show(Some(profile));
        if !self.writing.replace(true) {
            if let Some(timer) = self.settle.take() {
                timer.remove();
            }
            self.save(app, profile, previous);
        }
    }

    fn save(self: &Rc<Self>, app: &Rc<App>, profile: PowerProfile, previous: Option<PowerProfile>) {
        let selection = self.clone();
        app.execute_with_completion(Action::SetPowerProfile { profile }, None, move |app, ok| {
            let confirmed = if ok { Some(profile) } else { previous };
            // Serialize writes. Later clicks already changed the UI, so only
            // the most recent choice needs to follow this request.
            if let Some(next) = selection.selected.get()
                && next != profile
                && Some(next) != confirmed
            {
                selection.save(app, next, confirmed);
                return;
            }
            selection.writing.set(false);
            selection.show(confirmed);
            let before = selection.reported.get();
            if before != confirmed {
                // Reports are batched separately from replies. Allow intermediate
                // reports to settle, but never undo a successful write just
                // because the service hasn't sent a new profile yet.
                let target = Rc::downgrade(&selection);
                selection.settle.set(Some(glib::timeout_add_local_once(
                    std::time::Duration::from_millis(250),
                    move || {
                        if let Some(selection) = target.upgrade() {
                            selection.settle.take();
                            let latest = selection.reported.get();
                            if latest != before {
                                selection.show(latest);
                            }
                        }
                    },
                )));
            }
        });
    }

    fn sync(&self, mode: Option<PowerProfile>) {
        if self.reported.replace(mode) == mode || self.writing.get() {
            return;
        }
        if let Some(timer) = self.settle.take() {
            if mode != self.selected.get() {
                self.settle.set(Some(timer));
                return;
            }
            timer.remove();
        }
        self.show(mode);
    }
}

fn profile(app: &Rc<App>, parent: &gtk::Box, surface: Surface) {
    let modes = [
        (
            PowerProfile::PowerSaver,
            tr("Power saver"),
            "power-profile-power-saver-symbolic",
        ),
        (
            PowerProfile::Balanced,
            tr("Balanced"),
            "power-profile-balanced-symbolic",
        ),
        (
            PowerProfile::Performance,
            tr("Performance"),
            "power-profile-performance-symbolic",
        ),
    ];
    let group = flyout::group();
    group.add_css_class("power-modes");
    parent.append(&group);
    let heading = flyout::line();
    let title = flyout::label(&tr("Power mode"));
    title.add_css_class("heading");
    heading.append(&title);
    let current = flyout::label("");
    current.set_xalign(1.);
    current.add_css_class("description");
    heading.append(&current);
    group.append(&heading);
    let steps = gtk::Box::builder()
        .homogeneous(true)
        .accessible_role(gtk::AccessibleRole::RadioGroup)
        .build();
    steps.update_relation(&[gtk::accessible::Relation::LabelledBy(&[title.upcast_ref()])]);
    group.append(&steps);

    let action =
        gio::SimpleAction::new_stateful("profile", Some(glib::VariantTy::STRING), &"".to_variant());
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&action);
    steps.insert_action_group("power", Some(&actions));
    let weak = Rc::downgrade(app);
    let selection = Rc::new(ProfileSelection {
        action,
        label: current,
        selected: Cell::new(None),
        reported: Cell::new(None),
        writing: Cell::new(false),
        settle: Cell::new(None),
    });
    let target = Rc::downgrade(&selection);
    selection.action.connect_activate(move |_, value| {
        if let (Some(app), Some(selection), Some(profile)) = (
            weak.upgrade(),
            target.upgrade(),
            value
                .and_then(|v| v.str())
                .and_then(|name| PowerProfile::parse(name).ok()),
        ) {
            selection.choose(&app, profile);
        }
    });

    let rail = || {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        line.set_hexpand(true);
        line.set_valign(gtk::Align::Center);
        line.add_css_class("power-rail");
        line
    };
    for (mode, name, icon) in modes {
        let step = gtk::ToggleButton::builder()
            .accessible_role(gtk::AccessibleRole::Radio)
            .build();
        step.add_css_class("flat");
        step.add_css_class("power-step");
        if let Some(first) = steps.first_child() {
            step.set_group(first.downcast_ref::<gtk::ToggleButton>());
        }
        flyout::named(&step, &name);
        step.set_action_target_value(Some(&mode.name().to_variant()));
        step.set_action_name(Some("power.profile"));
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        if mode != PowerProfile::PowerSaver {
            row.append(&rail());
        }
        let symbol = gtk::Image::from_icon_name(icon);
        symbol.set_pixel_size(18);
        symbol.set_valign(gtk::Align::Center);
        row.append(&symbol);
        if mode != PowerProfile::Performance {
            row.append(&rail());
        }
        step.set_child(Some(&row));
        steps.append(&step);
    }

    let target = group.downgrade();
    app.bind_for(surface, &group, move |s| {
        let Some(group) = target.upgrade() else {
            return;
        };
        group.set_visible(s.power.available);
        selection.sync(s.power.profile);
    });
}

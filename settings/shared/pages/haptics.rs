//! Shared device detail for Bluetooth, the quick panel and Settings.
//! Building a page never starts the worker or sends an output.
use crate::{
    app::{App, Surface},
    widgets::{clear, description},
};
use adw::prelude::*;
use settings_core::{Action, haptics::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

const fn hmark(text: &'static str) -> &'static str {
    text
}
fn htr(text: &str) -> glib::GString {
    let localized = glib::dgettext(Some("uflinux-haptics"), text);
    if localized == text {
        crate::widgets::tr(text)
    } else {
        localized
    }
}
fn hint(text: &str) -> gtk::Label {
    let label = description(crate::widgets::NO_TEXT);
    label.set_text(&htr(text));
    label
}

fn send(app: &Rc<App>, request: Command) {
    app.execute(Action::Haptics { request }, None)
}
fn action(app: &Rc<App>, text: &str, request: impl Fn() -> Command + 'static) -> gtk::Button {
    let b = gtk::Button::with_label(&htr(text));
    b.set_valign(gtk::Align::Center);
    let weak = Rc::downgrade(app);
    b.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            send(&app, request())
        }
    });
    b
}
fn stop(app: &Rc<App>, id: Option<String>) -> gtk::Button {
    let b = action(
        app,
        if id.is_some() {
            hmark("Stop")
        } else {
            hmark("Stop all")
        },
        move || Command::Stop { target: id.clone() },
    );
    b.add_css_class("destructive-action");
    b
}
fn line() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, 8)
}
fn column() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, 8)
}
fn caption(text: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.);
    l.set_hexpand(true);
    l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    l.set_max_width_chars(32);
    l
}
fn section(parent: &gtk::Box, text: &str) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    group.set_title(&glib::markup_escape_text(text));
    parent.append(&group);
    group
}
fn setting(label: &str, widget: &impl IsA<gtk::Widget>) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(label)
        .use_markup(false)
        .build();
    widget.set_valign(gtk::Align::Center);
    row.add_suffix(widget);
    row
}
fn choice(values: &[String], index: usize) -> gtk::DropDown {
    let menu = gtk::DropDown::from_strings(&values.iter().map(String::as_str).collect::<Vec<_>>());
    menu.set_selected(index as u32);
    menu.set_valign(gtk::Align::Center);
    menu
}
fn spin(min: f64, max: f64, value: f64) -> gtk::SpinButton {
    let s = gtk::SpinButton::with_range(min, max, 1.);
    s.set_value(value);
    s.set_width_chars(3);
    s.set_valign(gtk::Align::Center);
    s
}
fn mapped(
    app: &Rc<App>,
    parent: &gtk::Box,
    surface: Surface,
    build: impl Fn(&Rc<App>, &gtk::Box, &State) + 'static,
) {
    let body = column();
    parent.append(&body);
    let target = body.downgrade();
    let weak = Rc::downgrade(app);
    let previous = RefCell::new(None::<State>);
    app.bind_for(surface, &body, move |s| {
        let state = &s.haptics;
        if previous.borrow().as_ref() == Some(state) {
            return;
        }
        previous.replace(Some(state.clone()));
        if let (Some(app), Some(body)) = (weak.upgrade(), target.upgrade()) {
            clear(&body);
            build(&app, &body, state);
            body.set_visible(body.first_child().is_some());
        }
    });
}
fn open(app: &Rc<App>) -> gtk::Button {
    let b = gtk::Button::with_label(&htr("Buttplug"));
    let weak = Rc::downgrade(app);
    b.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.open_page("haptics")
        }
    });
    b
}

// Keep the first connection reachable even on a machine without a Bluetooth
// adapter. Serial discovery lists ports only. It never writes probe bytes.
pub fn discovery(app: &Rc<App>, parent: &gtk::Box, wired: bool) {
    let exp = gtk::Expander::new(Some(&htr("Connect a haptic device")));
    let content = column();
    exp.set_child(Some(&content));
    parent.append(&exp);
    let buttons = line();
    for (transport, title) in if wired {
        vec![("usb", "Lovense USB"), ("serial", hmark("Serial port"))]
    } else {
        vec![("ble", "Bluetooth LE")]
    } {
        buttons.append(&action(app, title, move || Command::Scan {
            transport: transport.into(),
        }));
    }
    content.append(&buttons);
    mapped(app, &content, Surface::Full, move |app, body, s| {
        if s.visible() {
            body.append(&open(app))
        }
        if s.scanning {
            body.append(&hint("Searching…"))
        }
        if let Some(err) = &s.error {
            body.append(&hint(err))
        }
        for c in &s.candidates {
            let item = line();
            item.append(&caption(&c.name));
            let select = c
                .serial
                .then(|| choice(&SERIAL.iter().map(|s| s.to_string()).collect::<Vec<_>>(), 0));
            if let Some(menu) = &select {
                item.append(menu)
            }
            let id = c.id.clone();
            let connect = action(app, "Connect", move || Command::Connect {
                id: id.clone(),
                protocol: select
                    .as_ref()
                    .and_then(|menu| SERIAL.get(menu.selected() as usize).map(|p| p.to_string())),
            });
            connect.set_sensitive(!s.pending.contains(&c.id));
            item.append(&connect);
            body.append(&item);
        }
    });
}

pub fn detail(app: &Rc<App>, parent: &gtk::Box, path: &str, surface: Surface) {
    let path = path.to_string();
    mapped(app, parent, surface, move |app, body, s| {
        if let Some(d) = s.devices.iter().find(|d| d.path == path) {
            let top = line();
            top.append(&open(app));
            top.append(&stop(app, Some(d.id.clone())));
            if s.devices.len() > 1 {
                top.append(&stop(app, None))
            }
            body.append(&top);
            if let Some(b) = d.battery {
                body.append(&caption(&format!("{}  {b}%", htr("Battery"))))
            }
            for f in &d.outputs {
                output(app, body, d, f, true);
            }
            readings(app, body, d);
            if let Some(group) = &d.profile.group {
                signal(app, body, group);
            }
        } else if let Some(d) = app
            .state
            .borrow()
            .bluetooth
            .devices
            .iter()
            .find(|d| d.path == path && d.name.starts_with("LVS-"))
        {
            let name = d.name.clone();
            let device = path.clone();
            body.append(&action(app, "Connect with Buttplug", move || {
                Command::Bluetooth {
                    path: device.clone(),
                    name: name.clone(),
                }
            }));
            if let Some(err) = &s.error {
                body.append(&hint(err))
            }
        }
    });
}

fn signal(app: &Rc<App>, body: &gtk::Box, name: &str) {
    let row = line();
    row.append(&caption(name));
    row.append(&stop(app, Some(group_id(name))));
    body.append(&row);
    let name = name.to_owned();
    scale(app, body, false, move |value| Command::Signal {
        group: name.clone(),
        value: value as u8,
    });
}
fn scale(app: &Rc<App>, parent: &gtk::Box, signed: bool, op: impl Fn(i16) -> Command + 'static) {
    let s = gtk::Scale::with_range(
        gtk::Orientation::Horizontal,
        if signed { -100. } else { 0. },
        100.,
        1.,
    );
    s.set_value(0.);
    s.set_hexpand(true);
    s.set_digits(0);
    s.set_draw_value(true);
    s.set_value_pos(gtk::PositionType::Right);
    let weak = Rc::downgrade(app);
    s.connect_value_changed(move |slider| {
        if let Some(app) = weak.upgrade() {
            send(&app, op(slider.value().round() as i16))
        }
    });
    parent.append(&s);
}

fn feature_name(f: &Feature) -> String {
    let name = match f.kind.as_str() {
        "Vibrate" => htr("Vibration"),
        "Rotate" => htr("Rotation"),
        "Oscillate" => htr("Oscillation"),
        "Constrict" => htr("Contraction"),
        "HwPositionWithDuration" => htr("Timed position"),
        "Position" => htr("Position"),
        "Pressure" => htr("Pressure"),
        "Button" => htr("Button"),
        "Temperature" => htr("Temperature"),
        "Spray" => htr("Spray"),
        "Contact" => htr("Contact"),
        "TouchMode" => htr("Touch controls"),
        "Led" => "LED".into(),
        _ => f.kind.as_str().into(),
    };
    // Upstream descriptions are English prose, even in translated sessions.
    // Use a localized control name and stable channel number in both panels.
    format!("{name} · {}", f.index + 1)
}
fn output(app: &Rc<App>, parent: &gtk::Box, d: &Device, f: &Feature, quick: bool) {
    let heading = line();
    heading.append(&caption(&feature_name(f)));
    let duration = f
        .duration
        .map(|(min, max)| spin(min as f64, max.min(60000) as f64, 1000.));
    if let Some(ms) = &duration {
        heading.append(ms);
        heading.append(&gtk::Label::new(Some("ms")))
    }
    parent.append(&heading);
    let id = d.id.clone();
    let generation = d.generation;
    let feature = f.key();
    let reverse = f.max <= 0;
    scale(app, parent, f.min < 0 && f.max > 0, move |value| {
        Command::Set {
            id: id.clone(),
            generation,
            feature: feature.clone(),
            value: if reverse { -value } else { value },
            duration_ms: duration.as_ref().map_or(0, |s| s.value_as_int() as u32),
        }
    });
    if !quick {
        mapping(app, parent, d, f, false);
    }
}

fn mapping(app: &Rc<App>, body: &gtk::Box, d: &Device, f: &Feature, input: bool) {
    let key = f.key();
    let m = if input {
        d.profile.inputs.get(&key).cloned().unwrap_or_default()
    } else {
        d.output_map(f)
    };
    let exp = gtk::Expander::new(Some(&htr(if input {
        hmark("Calibration")
    } else {
        hmark("Output mapping")
    })));
    let box_ = column();
    exp.set_child(Some(&box_));
    body.append(&exp);
    let linked = gtk::CheckButton::with_label(&htr("Follow group and gamepad"));
    linked.set_active(m.linked);
    if !input {
        box_.append(&linked)
    }
    let low = spin(0., 99., m.low.into());
    let high = spin(1., 100., m.high.into());
    let gain = spin(0., 200., m.gain.into());
    for (name, widget) in [
        (hmark("Minimum (%)"), &low),
        (hmark("Maximum (%)"), &high),
        (hmark("Gain (%)"), &gain),
    ] {
        if input && widget == &gain {
            continue;
        }
        let r = line();
        r.append(&caption(&htr(name)));
        r.append(widget);
        box_.append(&r);
    }
    let invert = gtk::CheckButton::with_label(&htr("Invert"));
    invert.set_active(m.invert);
    let end = line();
    end.append(&invert);
    let id = d.id.clone();
    let profile = d.profile.clone();
    end.append(&action(app, "Apply", move || {
        let map = Mapping {
            low: low.value_as_int() as u8,
            high: high.value_as_int() as u8,
            gain: gain.value_as_int() as u16,
            invert: invert.is_active(),
            linked: linked.is_active(),
        };
        let mut profile = profile.clone();
        if input {
            profile.inputs.insert(key.clone(), map);
        } else {
            profile.outputs.insert(key.clone(), map);
        }
        Command::Profile {
            id: id.clone(),
            profile,
        }
    }));
    box_.append(&end);
}

fn readings(app: &Rc<App>, parent: &gtk::Box, d: &Device) {
    let mut labels = Vec::new();
    for f in d.inputs.iter().filter(|f| f.sensor()) {
        let r = line();
        r.append(&caption(&feature_name(f)));
        let v = gtk::Label::new(Some("—"));
        r.append(&v);
        parent.append(&r);
        labels.push((f.key(), v.downgrade()));
    }
    if labels.is_empty() {
        return;
    }
    let id = d.id.clone();
    let busy = Rc::new(Cell::new(false));
    let weak = Rc::downgrade(app);
    let root = parent.downgrade();
    glib::timeout_add_local(Duration::from_millis(150), move || {
        let (Some(root), Some(app)) = (root.upgrade(), weak.upgrade()) else {
            return glib::ControlFlow::Break;
        };
        if labels.iter().all(|(_, v)| v.upgrade().is_none()) {
            return glib::ControlFlow::Break;
        }
        if !root.is_mapped() || busy.replace(true) {
            return glib::ControlFlow::Continue;
        }
        let busy = busy.clone();
        let labels = labels.clone();
        let id = id.clone();
        app.execute_with_reply(
            Action::Haptics {
                request: Command::Inputs {},
            },
            None,
            move |_, result| {
                busy.set(false);
                if let Ok(values) = result {
                    for (key, label) in labels {
                        if let Some(l) = label.upgrade() {
                            l.set_text(
                                &values[&id][&key]
                                    .as_i64()
                                    .map_or_else(|| "—".into(), |v| v.to_string()),
                            );
                        }
                    }
                }
            },
        );
        glib::ControlFlow::Continue
    });
}
fn toggle(active: bool, app: &Rc<App>, change: impl Fn(bool) -> Command + 'static) -> gtk::Switch {
    let sw = gtk::Switch::builder()
        .active(active)
        .valign(gtk::Align::Center)
        .build();
    let weak = Rc::downgrade(app);
    sw.connect_active_notify(move |s| {
        if let Some(app) = weak.upgrade() {
            send(&app, change(s.is_active()))
        }
    });
    sw
}

fn server(app: &Rc<App>, body: &gtk::Box, state: &State) {
    let group = section(body, &htr("Local server"));
    let on = toggle(state.server, app, |enabled| Command::Server { enabled });
    on.set_widget_name("haptics-server");
    let row = setting("Buttplug WebSocket", &on);
    row.set_subtitle(&format!("ws://127.0.0.1:{PORT}"));
    group.add(&row);
    if let Some(client) = &state.client {
        let token = state.token;
        let deny = action(
            app,
            if state.approved {
                hmark("Disconnect")
            } else {
                hmark("Deny")
            },
            move || Command::Approve {
                token,
                allow: false,
            },
        );
        let row = setting(client, &deny);
        row.set_subtitle(&htr(if state.approved {
            hmark("Connected")
        } else {
            hmark("Allow this application to control devices?")
        }));
        if !state.approved {
            let yes = action(app, "Allow", move || Command::Approve {
                token,
                allow: true,
            });
            yes.add_css_class("suggested-action");
            row.add_suffix(&yes);
        }
        group.add(&row);
    }
}
fn groups(app: &Rc<App>, body: &gtk::Box, s: &State) {
    let group = section(body, &htr("Groups"));
    let name = gtk::Entry::builder()
        .placeholder_text(htr("Group name"))
        .max_length(48)
        .hexpand(true)
        .build();
    let input = name.clone();
    let add = action(app, "Add", move || Command::Group {
        name: input.text().trim().into(),
        config: Some(Group::default()),
    });
    add.set_sensitive(false);
    let known = s.groups.keys().cloned().collect::<Vec<_>>();
    let weak = add.downgrade();
    name.connect_changed(move |entry| {
        if let Some(b) = weak.upgrade() {
            let text = entry.text();
            let k = text.trim();
            b.set_sensitive(!k.is_empty() && k.len() <= 64 && !known.iter().any(|name| name == k));
        }
    });
    let r = line();
    r.append(&name);
    r.append(&add);
    group.add(&r);
    for (name, g) in &s.groups {
        let row = adw::ExpanderRow::builder()
            .title(name)
            .use_markup(false)
            .build();
        let devices = s
            .devices
            .iter()
            .filter(|d| d.profile.group.as_ref() == Some(name))
            .map(|d| d.name.as_str())
            .collect::<Vec<_>>();
        row.set_subtitle(&devices.join(", "));
        let inner = column();
        if !devices.is_empty() {
            signal(app, &inner, name);
        }
        let mode =
            gtk::CheckButton::with_label(&htr("Target position instead of repeated movement"));
        mode.set_active(g.position);
        inner.append(&mode);
        let speed = spin(400., 60000., g.period_ms.into());
        let r = line();
        r.append(&caption(&htr("Period (ms)")));
        r.append(&speed);
        inner.append(&r);
        let export = gtk::CheckButton::with_label(&htr("Virtual controller"));
        export.set_active(g.controller);
        inner.append(&export);
        let r = line();
        let group_name = name.clone();
        r.append(&action(app, "Apply", move || Command::Group {
            name: group_name.clone(),
            config: Some(Group {
                period_ms: speed.value_as_int() as u32,
                position: mode.is_active(),
                controller: export.is_active(),
            }),
        }));
        let name = name.clone();
        r.append(&action(app, "Remove", move || Command::Group {
            name: name.clone(),
            config: None,
        }));
        inner.append(&r);
        row.add_row(&inner);
        group.add(&row);
    }
}
fn choose_group(
    s: &State,
    current: &Option<String>,
    fallback: &str,
) -> (gtk::DropDown, Vec<String>) {
    let names = s.groups.keys().cloned().collect::<Vec<_>>();
    let selected = names
        .iter()
        .position(|n| Some(n) == current.as_ref())
        .map_or(0, |i| i + 1);
    let mut list = vec![htr(fallback).to_string()];
    list.extend(names.iter().cloned());
    (choice(&list, selected), names)
}
fn selected_group(dropdown: &gtk::DropDown, names: &[String]) -> Option<String> {
    (dropdown.selected() as usize)
        .checked_sub(1)
        .and_then(|i| names.get(i))
        .cloned()
}
fn device(app: &Rc<App>, body: &gtk::Box, d: &Device, s: &State) {
    let outer = section(body, &d.name);
    let bar = line();
    if d.inputs.iter().any(|f| f.kind == "Battery") {
        let charge = d.battery.map_or_else(|| "—".into(), |v| format!("{v}%"));
        bar.append(&caption(&format!("{}  {charge}", htr("Battery"))));
        let id = d.id.clone();
        bar.append(&action(app, "Refresh", move || Command::Battery {
            id: id.clone(),
        }));
    }
    let id = d.id.clone();
    bar.append(&action(app, "Disconnect", move || Command::Disconnect {
        id: id.clone(),
    }));
    bar.append(&stop(app, Some(d.id.clone())));
    outer.add(&bar);
    let (pick, names) = choose_group(s, &d.profile.group, "None");
    let weak = Rc::downgrade(app);
    let id = d.id.clone();
    let p = d.profile.clone();
    pick.connect_selected_notify(move |menu| {
        if let Some(app) = weak.upgrade() {
            let mut profile = p.clone();
            profile.group = selected_group(menu, &names);
            send(
                &app,
                Command::Profile {
                    id: id.clone(),
                    profile,
                },
            );
        }
    });
    outer.add(&setting(&htr("Group"), &pick));
    if d.profile.group.is_none() {
        let id = d.id.clone();
        let p = d.profile.clone();
        let sw = toggle(p.controller, app, move |controller| Command::Profile {
            id: id.clone(),
            profile: Profile {
                controller,
                ..p.clone()
            },
        });
        outer.add(&setting(&htr("Virtual controller"), &sw));
    }
    if s.controllers.contains(&d.endpoint()) {
        outer.add(&hint("Controller connected"))
    }
    for f in &d.outputs {
        let inner = column();
        output(app, &inner, d, f, false);
        outer.add(&inner);
    }
    if d.inputs.iter().any(Feature::sensor) {
        let inputs = column();
        inputs.append(&hint("Inputs"));
        readings(app, &inputs, d);
        for f in d.inputs.iter().filter(|f| f.sensor() && !f.button()) {
            inputs.append(&caption(&feature_name(f)));
            mapping(app, &inputs, d, f, true);
        }
        outer.add(&inputs);
    }
}

const AXES: &[(u16, &str)] = &[
    (0, hmark("Left X")),
    (1, hmark("Left Y")),
    (3, hmark("Right X")),
    (4, hmark("Right Y")),
    (2, "LT"),
    (5, "RT"),
    (9, hmark("Brake")),
    (10, hmark("Gas")),
    (16, hmark("D-pad X")),
    (17, hmark("D-pad Y")),
];
const BUTTONS: &[(u16, &str)] = &[
    (304, "A / ↓"),
    (305, "B / →"),
    (307, "X / ↑"),
    (308, "Y / ←"),
    (310, "LB"),
    (311, "RB"),
    (312, "LT"),
    (313, "RT"),
    (314, hmark("Select")),
    (315, hmark("Start")),
    (317, "L3"),
    (318, "R3"),
    (544, "↑"),
    (545, "↓"),
    (546, "←"),
    (547, "→"),
];
fn link_controls(app: &Rc<App>, body: &gtk::Box, s: &State) {
    let group = section(body, &htr("Gamepad"));
    let refresh = action(app, "Refresh", || Command::Gamepads {});
    let Some(first) = s.pads.first() else {
        group.add(&setting(&htr("No gamepad connected"), &refresh));
        return;
    };
    let config = s.link.clone().unwrap_or_else(|| Link {
        input: first.input,
        mirror: first.rumble,
        ..Default::default()
    });
    let pads = s.pads.clone();
    let names = pads.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
    let select = choice(
        &names,
        pads.iter()
            .position(|p| p.input == config.input)
            .unwrap_or_default(),
    );
    let top = line();
    top.append(&select);
    top.append(&refresh);
    group.add(&top);
    let mirror = gtk::CheckButton::with_label(&htr("Mirror gamepad vibration"));
    mirror.set_active(config.mirror);
    mirror.set_sensitive(pads[select.selected() as usize].rumble);
    let list = pads.clone();
    let weak = mirror.downgrade();
    select.connect_selected_notify(move |menu| {
        if let Some(sw) = weak.upgrade() {
            let rumble = list.get(menu.selected() as usize).is_some_and(|p| p.rumble);
            sw.set_sensitive(rumble);
            sw.set_active(rumble);
        }
    });
    let (target, names) = choose_group(s, &config.group, "All connected devices");
    let r = line();
    r.append(&mirror);
    r.append(&target);
    group.add(&r);
    let mut routes = vec![];
    for d in &s.devices {
        for f in d.inputs.iter().filter(|f| f.sensor()) {
            let key = f.key();
            let saved = config
                .routes
                .iter()
                .find(|r| r.id == d.id && r.feature == key);
            let options = AXES.iter().chain(BUTTONS).copied().collect::<Vec<_>>();
            let mut labels = vec![htr("Off").to_string()];
            labels.extend(options.iter().map(|o| htr(o.1).to_string()));
            let menu = choice(
                &labels,
                options
                    .iter()
                    .position(|o| saved.is_some_and(|r| r.code == o.0))
                    .map_or(0, |i| i + 1),
            );
            let toggle = gtk::CheckButton::with_label(&htr("Toggle"));
            toggle.set_active(saved.is_some_and(|r| r.toggle));
            let axis_count = AXES.len() as u32;
            toggle.set_sensitive(menu.selected() > axis_count);
            let weak = toggle.downgrade();
            menu.connect_selected_notify(move |pick| {
                if let Some(button) = weak.upgrade() {
                    button.set_sensitive(pick.selected() > axis_count)
                }
            });
            let r = line();
            r.append(&caption(&format!("{}  ·  {}", d.name, feature_name(f))));
            r.append(&menu);
            r.append(&toggle);
            group.add(&r);
            routes.push((d.id.clone(), key, menu, toggle, options));
        }
    }
    let apply = action(app, "Apply", move || {
        let routes = routes
            .iter()
            .filter_map(|(id, feature, menu, toggle, options)| {
                let i = (menu.selected() as usize).checked_sub(1)?;
                let code = options.get(i)?.0;
                Some(Route {
                    id: id.clone(),
                    feature: feature.clone(),
                    code,
                    toggle: code >= 304 && toggle.is_active(),
                })
            })
            .collect();
        Command::Link {
            config: Some(Link {
                input: pads[select.selected() as usize].input,
                mirror: mirror.is_active(),
                group: selected_group(&target, &names),
                routes,
            }),
        }
    });
    let row = line();
    row.append(&apply);
    if s.link.is_some() {
        row.append(&action(app, "Disconnect", || Command::Link {
            config: None,
        }));
        if s.controllers.iter().any(|id| id == "physical-gamepad") {
            row.append(&caption(&htr("Connected")))
        }
    }
    group.add(&row);
}

pub fn page(app: &Rc<App>, parent: &gtk::Box) {
    mapped(app, parent, Surface::Full, |app, body, s| {
        if !s.visible() {
            return;
        }
        let top = line();
        let heading = caption(&htr("Buttplug"));
        heading.add_css_class("title-2");
        top.append(&heading);
        let all = stop(app, None);
        all.set_widget_name("haptics-stop");
        top.append(&all);
        body.append(&top);
        if let Some(error) = &s.error {
            body.append(&hint(error));
        }
        body.append(&hint(
            "Set safe limits before use. Outputs expire after 30 seconds without a new command.",
        ));
        server(app, body, s);
        groups(app, body, s);
        link_controls(app, body, s);
        for d in &s.devices {
            device(app, body, d, s);
        }
    });
}

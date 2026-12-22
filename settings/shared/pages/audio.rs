use super::*;
mod picker;
use std::cell::{Cell, RefCell};

const OUTPUT_ICON: &str = "audio-speakers-symbolic";
const INPUT_ICON: &str = "audio-input-microphone-symbolic";

/// Compact controls for the status menu. Full Settings retains its detailed selectors.
pub fn quick(app: &Rc<App>, parent: &gtk::Box) {
    let main = column();
    flyout::header(app, &main, "sound");
    unavailable(app, &main, Surface::Quick);
    let frame = column();
    main.append(&frame);
    let pages = flyout::navigation(&main, &tr("Sound"));
    parent.append(&pages);
    let pages = pages.downgrade();
    let target = frame.downgrade();
    let weak = Rc::downgrade(app);
    app.bind_for(Surface::Quick, &frame, move |s| {
        let (Some(frame), Some(app)) = (target.upgrade(), weak.upgrade()) else {
            return;
        };
        frame.set_visible(s.audio.available);
        if s.audio.available
            && frame.first_child().is_none()
            && let Some(pages) = pages.upgrade()
        {
            quick_tabs(&app, &frame, &picker::Picker::new(&app, &pages));
        }
    });
}

fn quick_tabs(app: &Rc<App>, frame: &gtk::Box, picker: &Rc<picker::Picker>) {
    let (stack, switcher) = flyout::tabs();
    frame.append(&switcher);
    frame.append(&stack);
    let output = column();
    quick_device(app, &output, false, picker);
    applications(app, &output, Surface::Quick, false);
    stack.add_titled_with_icon(&output, Some("output"), &tr("Output"), OUTPUT_ICON);
    let input = column();
    quick_device(app, &input, true, picker);
    applications(app, &input, Surface::Quick, true);
    stack.add_titled_with_icon(&input, Some("input"), &tr("Input"), INPUT_ICON);
}

fn unavailable(app: &Rc<App>, parent: &gtk::Box, surface: Surface) {
    let label = description("Audio is unavailable or still starting.");
    parent.append(&label);
    let target = label.downgrade();
    app.bind_for(surface, &label, move |state| {
        if let Some(label) = target.upgrade() {
            label.set_visible(!state.audio.available);
        }
    });
}

fn direction_devices(audio: &Audio, input: bool) -> &[AudioDevice] {
    if input { &audio.inputs } else { &audio.outputs }
}

fn default_device(audio: &Audio, input: bool) -> Option<&AudioDevice> {
    let name = if input {
        &audio.default_input
    } else {
        &audio.default_output
    };
    direction_devices(audio, input)
        .iter()
        .find(|device| &device.name == name)
}

fn no_devices(parent: &gtk::Box, input: bool) -> adw::StatusPage {
    let empty = if input {
        flyout::empty_state(INPUT_ICON, &tr("No input devices"))
    } else {
        flyout::empty_state(OUTPUT_ICON, &tr("No output devices"))
    };
    parent.append(&empty);
    empty
}

fn bind_device_controls(
    app: &Rc<App>,
    surface: Surface,
    input: bool,
    group: &Group,
    empty: &adw::StatusPage,
    levels: &[gtk::Widget],
) {
    let target = group.downgrade();
    let empty = empty.downgrade();
    let levels: Vec<_> = levels.iter().map(|level| level.downgrade()).collect();
    app.bind_for(surface, group, move |s| {
        if let (Some(group), Some(empty)) = (target.upgrade(), empty.upgrade()) {
            let present = !direction_devices(&s.audio, input).is_empty();
            group.set_visible(s.audio.available && present);
            empty.set_visible(s.audio.available && !present);
            let has_default = default_device(&s.audio, input).is_some();
            for level in &levels {
                if let Some(level) = level.upgrade() {
                    level.set_sensitive(has_default);
                }
            }
        }
    });
}

pub(super) fn mute_button(
    app: &Rc<App>,
    input: bool,
    name: &str,
    read: impl Fn(&Snapshot) -> bool + 'static,
    action: impl Fn(bool) -> Action + 'static,
) -> gtk::ToggleButton {
    let mute = gtk::ToggleButton::new();
    mute.add_css_class("flat");
    mute.add_css_class("circular");
    flyout::named(&mute, name);
    let weak = Rc::downgrade(app);
    let updating = Rc::new(Cell::new(false));
    let guard = updating.clone();
    mute.connect_toggled(move |button| {
        if !guard.get()
            && let Some(app) = weak.upgrade()
        {
            app.execute(action(button.is_active()), None);
        }
    });
    let target = mute.downgrade();
    app.bind_for(Surface::Quick, &mute, move |s| {
        if let Some(button) = target.upgrade() {
            let muted = read(s);
            updating.set(true);
            button.set_active(muted);
            updating.set(false);
            let icon = match (input, muted) {
                (true, true) => "microphone-sensitivity-muted-symbolic",
                (true, false) => "microphone-sensitivity-high-symbolic",
                (false, true) => "audio-volume-muted-symbolic",
                (false, false) => "audio-volume-high-symbolic",
            };
            if button.icon_name().as_deref() != Some(icon) {
                button.set_icon_name(icon);
            }
        }
    });
    mute
}

fn quick_device(app: &Rc<App>, parent: &gtk::Box, input: bool, picker: &Rc<picker::Picker>) {
    let group = adw::PreferencesGroup::new();
    parent.append(&group);
    let empty = no_devices(parent, input);
    let device = adw::ActionRow::builder().use_markup(false).build();
    let menu = flyout::icon_button("go-next-symbolic", &picker::title(input));
    menu.set_valign(gtk::Align::Center);
    device.add_suffix(&menu);
    device.set_activatable_widget(Some(&menu));
    // Keep the action name stable as the row title tracks the default device.
    menu.reset_relation(gtk::AccessibleRelation::LabelledBy);
    group.add(&device);
    let heading = device.downgrade();
    app.bind_for(Surface::Quick, &device, move |s| {
        if let Some(heading) = heading.upgrade() {
            if let Some(current) = default_device(&s.audio, input) {
                heading.set_title(picker::display_name(current));
            } else {
                heading.set_title(&tr("Choose a device"));
            }
        }
    });
    let control = flyout::line();
    control.add_css_class("quick-row");
    control.append(&mute_button(
        app,
        input,
        &if input {
            tr("Mute microphone")
        } else {
            tr("Mute output")
        },
        move |s| default_device(&s.audio, input).is_some_and(|d| d.muted),
        move |muted| Action::SetMute {
            input,
            device: String::new(),
            muted,
        },
    ));
    let scale = slider_control(
        app,
        Surface::Quick,
        if input {
            flyout::mark("Input volume")
        } else {
            flyout::mark("Output volume")
        },
        move |s| default_device(&s.audio, input).map_or(0., |device| device.volume),
        move |percent| Action::SetVolume {
            input,
            device: String::new(),
            percent,
        },
    );
    flyout::percent(&scale);
    control.append(&scale);
    let level = adw::PreferencesRow::builder().child(&control).build();
    group.add(&level);
    bind_device_controls(
        app,
        Surface::Quick,
        input,
        &group,
        &empty,
        &[level.upcast()],
    );
    let picker = picker.clone();
    let weak = Rc::downgrade(app);
    menu.connect_clicked(move |button| {
        if let Some(app) = weak.upgrade() {
            picker.open(button, input, &app.state.borrow().audio);
        }
    });
}

pub fn page(app: &Rc<App>, parent: &gtk::Box) {
    unavailable(app, parent, Surface::Full);
    // One size-homogeneous stack for both directions: switching tabs never
    // resizes the page, and only one device list is realized at a time.
    let (stack, switcher) = flyout::tabs();
    stack.set_widget_name("page-tabs");
    switcher.set_halign(gtk::Align::Center);
    let frame = column();
    frame.append(&switcher);
    frame.append(&stack);
    parent.append(&frame);
    let target = frame.downgrade();
    app.bind_for(Surface::Full, &frame, move |s| {
        if let Some(frame) = target.upgrade() {
            frame.set_visible(s.audio.available);
        }
    });
    let output = column();
    output.set_widget_name("output");
    let controls = group_box(NO_TEXT);
    output.append(&controls);
    let empty = no_devices(&output, false);
    selector(app, &controls, Surface::Full, false);
    let volume = slider(
        app,
        Surface::Full,
        &controls,
        "Output volume",
        "audio-volume-high-symbolic",
        |s| default_device(&s.audio, false).map_or(0., |device| device.volume),
        |percent| Action::SetVolume {
            input: false,
            device: String::new(),
            percent,
        },
    );
    let mute = toggle_with_icon(
        app,
        Surface::Full,
        &controls,
        "Mute output",
        "audio-volume-muted-symbolic",
        false,
        |s| default_device(&s.audio, false).is_some_and(|device| device.muted),
        |muted| Action::SetMute {
            input: false,
            device: String::new(),
            muted,
        },
    );
    bind_device_controls(
        app,
        Surface::Full,
        false,
        &controls,
        &empty,
        &[volume.upcast(), mute.upcast()],
    );
    devices(app, &output, Surface::Full, false);
    profiles(app, &output);
    applications(app, &output, Surface::Full, false);
    stack.add_titled_with_icon(&output, Some("output"), &tr("Output"), OUTPUT_ICON);
    let input = column();
    input.set_widget_name("input");
    let controls = group_box(NO_TEXT);
    input.append(&controls);
    let empty = no_devices(&input, true);
    selector(app, &controls, Surface::Full, true);
    let volume = slider(
        app,
        Surface::Full,
        &controls,
        "Input volume",
        "audio-input-microphone-symbolic",
        |s| default_device(&s.audio, true).map_or(0., |device| device.volume),
        |percent| Action::SetVolume {
            input: true,
            device: String::new(),
            percent,
        },
    );
    let mute = toggle_with_icon(
        app,
        Surface::Full,
        &controls,
        "Mute microphone",
        "microphone-sensitivity-muted-symbolic",
        false,
        |s| default_device(&s.audio, true).is_some_and(|device| device.muted),
        |muted| Action::SetMute {
            input: true,
            device: String::new(),
            muted,
        },
    );
    bind_device_controls(
        app,
        Surface::Full,
        true,
        &controls,
        &empty,
        &[volume.upcast(), mute.upcast()],
    );
    devices(app, &input, Surface::Full, true);
    applications(app, &input, Surface::Full, true);
    stack.add_titled_with_icon(&input, Some("input"), &tr("Input"), INPUT_ICON);
}

fn profiles(app: &Rc<App>, parent: &gtk::Box) {
    let group = column();
    group.set_widget_name("Device profiles");
    group.set_visible(false);
    parent.append(&group);
    // One binding for the whole group. Each row used to register a binding of its
    // own from inside the group's binding, every time the group was rebuilt, so a
    // machine with four sound cards collected four more observers on every change
    // to the card list, all of them reading the snapshot the group had just read.
    type Profiles = Rc<Vec<(String, String)>>;
    let rows: RefCell<Vec<(u32, glib::WeakRef<Combo>, Profiles, Rc<Cell<bool>>)>> =
        RefCell::new(Vec::new());
    let built = RefCell::new(String::new());
    let target = group.downgrade();
    let weak = Rc::downgrade(app);
    app.bind_for(Surface::Full, &group, move |state| {
        // What a card offers changes when a card appears, disappears or gains a
        // profile; which one is in use changes on its own. Only the first is a
        // reason to throw the rows away — and the answer to the second belongs to
        // the row, which is why it is written here rather than by a second binding.
        let shape = state
            .audio
            .cards
            .iter()
            .map(|c| format!("{}:{}:{:?}", c.index, c.description, c.profiles))
            .collect::<String>();
        let chosen = state
            .audio
            .cards
            .iter()
            .map(|c| (c.index, c.profile.clone()))
            .collect::<Vec<_>>();
        if *built.borrow() != shape {
            built.replace(shape);
            let (Some(app), Some(group)) = (weak.upgrade(), target.upgrade()) else {
                return;
            };
            clear(&group);
            group.set_visible(!state.audio.cards.is_empty());
            rows.borrow_mut().clear();
            section(&group, "Device profiles");
            for card in &state.audio.cards {
                let labels = card
                    .profiles
                    .iter()
                    .map(|p| p.1.as_str())
                    .collect::<Vec<_>>();
                let dropdown = combo_row(&group, &card.description, &labels, 0);
                let profiles: Profiles = Rc::new(card.profiles.clone());
                let id = card.index;
                let guard = Rc::new(Cell::new(false));
                let flag = guard.clone();
                let listed = profiles.clone();
                let weak = Rc::downgrade(&app);
                dropdown.connect_selected_notify(move |d| {
                    if !flag.get() {
                        if let (Some(app), Some(profile)) =
                            (weak.upgrade(), listed.get(d.selected() as usize))
                        {
                            app.execute(
                                Action::SetProfile {
                                    card: id,
                                    profile: profile.0.clone(),
                                },
                                None,
                            );
                        }
                    }
                });
                rows.borrow_mut()
                    .push((id, dropdown.downgrade(), profiles, guard));
            }
        }
        for (id, dropdown, profiles, guard) in rows.borrow().iter() {
            let (Some(combo), Some(profile)) = (
                dropdown.upgrade(),
                chosen.iter().find(|(index, _)| index == id).map(|(_, p)| p),
            ) else {
                continue;
            };
            // A row answering a question the service asked, not one the user is
            // about to answer again: the guard keeps this write from reading as a
            // request to change the profile back to what it already is.
            guard.set(true);
            combo.set_selected(profiles.iter().position(|p| p.0 == *profile).unwrap_or(0) as u32);
            guard.set(false);
        }
    });
}

/// Per-application volume sliders, restricted to the tab's direction.
fn applications(app: &Rc<App>, parent: &gtk::Box, surface: Surface, direction: bool) {
    let group = column();
    if matches!(surface, Surface::Full) {
        let area = column();
        area.set_widget_name("Applications");
        section(&area, "Applications");
        let blank = description("Applications using this device will appear here.");
        area.append(&blank);
        parent.append(&area);
        let target = area.downgrade();
        let empty = blank.downgrade();
        app.bind_for(surface, &area, move |s| {
            if let (Some(area), Some(empty)) = (target.upgrade(), empty.upgrade()) {
                let active = s
                    .audio
                    .streams
                    .iter()
                    .any(|stream| stream.input == direction);
                area.set_visible(active || !direction_devices(&s.audio, direction).is_empty());
                empty.set_visible(!active);
            }
        });
        area.append(&group);
    } else {
        let area = column();
        let heading = flyout::label(&tr("Applications"));
        heading.add_css_class("heading");
        area.append(&heading);
        group.add_css_class("card");
        group.set_spacing(0);
        area.append(&flyout::scroll(&group));
        parent.append(&area);
        let blank = description("Applications using this device will appear here.");
        blank.set_halign(gtk::Align::Center);
        blank.set_valign(gtk::Align::Center);
        blank.set_justify(gtk::Justification::Center);
        blank.set_vexpand(true);
        parent.append(&blank);
        let target = area.downgrade();
        app.bind_for(surface, &area, move |s| {
            if let Some(area) = target.upgrade() {
                let active = s.audio.streams.iter().any(|v| v.input == direction);
                let devices = if direction {
                    &s.audio.inputs
                } else {
                    &s.audio.outputs
                };
                area.set_visible(active);
                blank.set_visible(!active && !devices.is_empty() && !s.audio.streams.is_empty());
            }
        });
    }
    let target = group.downgrade();
    let weak = Rc::downgrade(app);
    let last = RefCell::new(Vec::<(u32, bool, String)>::new());
    let rows = RefCell::new(std::collections::HashMap::<(u32, bool, String), gtk::Box>::new());
    app.bind_for(surface, &group, move |s| {
        let signature = s
            .audio
            .streams
            .iter()
            .filter(|v| v.input == direction)
            .map(|v| (v.index, v.input, v.name.clone()))
            .collect::<Vec<_>>();
        if *last.borrow() == signature {
            return;
        }
        last.replace(signature);
        let (Some(app), Some(group)) = (weak.upgrade(), target.upgrade()) else {
            return;
        };
        let wanted: std::collections::HashSet<_> = s
            .audio
            .streams
            .iter()
            .filter(|stream| stream.input == direction)
            .map(|stream| (stream.index, stream.input, stream.name.clone()))
            .collect();
        let mut rows = rows.borrow_mut();
        rows.retain(|key, row| {
            if wanted.contains(key) {
                true
            } else {
                group.remove(row);
                false
            }
        });
        let mut previous: Option<gtk::Box> = None;
        for stream in s.audio.streams.iter().filter(|v| v.input == direction) {
            let id = stream.index;
            let input = stream.input;
            let name = stream.name.clone();
            let key = (id, input, name.clone());
            if let Some(row) = rows.get(&key) {
                group.reorder_child_after(row, previous.as_ref());
                previous = Some(row.clone());
                continue;
            }
            let weak = Rc::downgrade(&app);
            let volume = move |s: &Snapshot| {
                s.audio
                    .streams
                    .iter()
                    .find(|v| v.index == id && v.input == input)
                    .map_or(0., |stream| stream.volume)
            };
            let muted = move |s: &Snapshot| {
                s.audio
                    .streams
                    .iter()
                    .find(|v| v.index == id && v.input == input)
                    .is_some_and(|stream| stream.muted)
            };
            let set_volume = move |percent| Action::SetStream {
                input,
                index: id,
                percent,
                muted: weak.upgrade().is_some_and(|a| muted(&a.state.borrow())),
            };
            let weak = Rc::downgrade(&app);
            let set_mute = move |muted| Action::SetStream {
                input,
                index: id,
                muted,
                percent: weak.upgrade().map_or(0., |a| volume(&a.state.borrow())),
            };
            let stream_row = if matches!(surface, Surface::Quick) {
                let row = flyout::line();
                row.add_css_class("quick-row");
                let mute_name = format!("{} · {name}", tr("Mute application"));
                row.append(&mute_button(&app, input, &mute_name, muted, set_mute));
                row.append(&flyout::slider_label(&name));
                let scale = slider_control(&app, surface, &name, volume, set_volume);
                flyout::percent(&scale);
                row.append(&scale);
                row
            } else {
                let row = column();
                slider(
                    &app,
                    surface,
                    &row,
                    &name,
                    "audio-x-generic-symbolic",
                    volume,
                    set_volume,
                );
                toggle(&app, surface, &row, "Mute application", muted, set_mute);
                row
            };
            group.append(&stream_row);
            group.reorder_child_after(&stream_row, previous.as_ref());
            previous = Some(stream_row.clone());
            rows.insert(key, stream_row);
        }
    });
}

fn selector(app: &Rc<App>, parent: &Group, surface: Surface, input: bool) {
    let model = gtk::StringList::new(&[]);
    let dropdown = combo_model(
        parent,
        if input {
            "Choose input device"
        } else {
            "Choose output device"
        },
        &model,
    );
    let guard = Rc::new(Cell::new(false));
    let ids = Rc::new(RefCell::new(Vec::<String>::new()));
    let weak = Rc::downgrade(app);
    let names = ids.clone();
    let flag = guard.clone();
    dropdown.connect_selected_notify(move |d| {
        if !flag.get() {
            if let (Some(app), Some(name)) =
                (weak.upgrade(), names.borrow().get(d.selected() as usize))
            {
                app.execute(
                    Action::SetDefault {
                        input,
                        device: name.clone(),
                    },
                    None,
                );
            }
        }
    });
    let target = dropdown.downgrade();
    let weak_model = model.downgrade();
    app.bind_for(surface, &dropdown, move |s| {
        let devices = if input {
            &s.audio.inputs
        } else {
            &s.audio.outputs
        };
        let current = if input {
            &s.audio.default_input
        } else {
            &s.audio.default_output
        };
        if let (Some(drop), Some(model)) = (target.upgrade(), weak_model.upgrade()) {
            guard.set(true);
            let changed = !ids.borrow().iter().eq(devices.iter().map(|d| &d.name))
                || devices.iter().enumerate().any(|(i, device)| {
                    model.string(i as u32).as_deref() != Some(picker::display_name(device))
                });
            if changed {
                ids.replace(devices.iter().map(|d| d.name.clone()).collect());
                let values = devices.iter().map(picker::display_name).collect::<Vec<_>>();
                model.splice(0, model.n_items(), &values);
            }
            drop.set_sensitive(!devices.is_empty());
            drop.set_selected(
                devices
                    .iter()
                    .position(|d| &d.name == current)
                    .map(|p| p as u32)
                    .unwrap_or(gtk::INVALID_LIST_POSITION),
            );
            guard.set(false);
        }
    });
}
fn devices(app: &Rc<App>, parent: &gtk::Box, surface: Surface, input: bool) {
    let group = column();
    parent.append(&group);
    let target = group.downgrade();
    let weak = Rc::downgrade(app);
    let last = RefCell::new(Vec::<AudioDevice>::new());
    app.bind_for(surface, &group, move |s| {
        let devices = if input {
            &s.audio.inputs
        } else {
            &s.audio.outputs
        };
        // Volume, mute and default-device changes only update existing controls.
        if last.borrow().len() == devices.len()
            && last.borrow().iter().zip(devices).all(|(old, device)| {
                old.name == device.name
                    && old.description == device.description
                    && old.ports == device.ports
            })
        {
            return;
        }
        last.borrow_mut().clone_from(devices);
        let (Some(app), Some(group)) = (weak.upgrade(), target.upgrade()) else {
            return;
        };
        clear(&group);
        for device in devices {
            #[cfg(uflinux_adwaita)]
            let controls = adw::ExpanderRow::builder()
                .title(picker::display_name(device))
                .use_markup(false)
                .build();
            #[cfg(uflinux_adwaita)]
            {
                controls.add_css_class("device-row");
                let symbol = if input {
                    "audio-input-microphone-symbolic"
                } else if device.name.starts_with("bluez_output.") {
                    "audio-headphones-symbolic"
                } else {
                    "audio-speakers-symbolic"
                };
                let icon = device_icon(symbol, false);
                controls.add_prefix(&icon);
                let target = icon.downgrade();
                let row = controls.downgrade();
                let id = device.name.clone();
                let direction = if input { tr("Input") } else { tr("Output") };
                let selected = format!("{direction}{}", tr(" · default"));
                let previous = Cell::new(None);
                app.bind_for(surface, &icon, move |s| {
                    if let (Some(icon), Some(row)) = (target.upgrade(), row.upgrade()) {
                        let current = if input {
                            &s.audio.default_input
                        } else {
                            &s.audio.default_output
                        };
                        let active = *current == id;
                        if previous.replace(Some(active)) != Some(active) {
                            highlight_icon(&icon, active);
                            row.set_subtitle(if active { &selected } else { &direction });
                        }
                    }
                });
            }
            #[cfg(not(uflinux_adwaita))]
            let controls = group_box(&device.description);
            let name = device.name.clone();
            let id = name.clone();
            slider(
                &app,
                surface,
                &controls,
                "Volume",
                "audio-volume-high-symbolic",
                move |s| {
                    let devices = if input {
                        &s.audio.inputs
                    } else {
                        &s.audio.outputs
                    };
                    devices
                        .iter()
                        .find(|d| d.name == id)
                        .map(|d| d.volume)
                        .unwrap_or(0.)
                },
                move |percent| Action::SetVolume {
                    input,
                    device: name.clone(),
                    percent,
                },
            );
            let name = device.name.clone();
            let id = name.clone();
            toggle(
                &app,
                surface,
                &controls,
                "Mute",
                move |s| {
                    let devices = if input {
                        &s.audio.inputs
                    } else {
                        &s.audio.outputs
                    };
                    devices
                        .iter()
                        .find(|d| d.name == id)
                        .is_some_and(|d| d.muted)
                },
                move |muted| Action::SetMute {
                    input,
                    device: name.clone(),
                    muted,
                },
            );
            let name = device.name.clone();
            let id = name.clone();
            slider(
                &app,
                surface,
                &controls,
                "Balance (left → right)",
                "audio-speakers-symbolic",
                move |s| {
                    let devices = if input {
                        &s.audio.inputs
                    } else {
                        &s.audio.outputs
                    };
                    (devices
                        .iter()
                        .find(|d| d.name == id)
                        .map(|d| d.balance)
                        .unwrap_or(0.)
                        + 1.)
                        * 50.
                },
                move |percent| Action::SetBalance {
                    input,
                    device: name.clone(),
                    balance: percent / 50. - 1.,
                },
            );
            if !device.ports.is_empty() {
                let pairs = device
                    .ports
                    .iter()
                    .map(|(id, label)| (id.as_str(), label.as_str()))
                    .collect::<Vec<_>>();
                let drop = choose(&controls, "Port", &pairs, &device.port);
                let ports = device.ports.clone();
                let name = device.name.clone();
                let weak = Rc::downgrade(&app);
                let guard = Rc::new(Cell::new(false));
                let flag = guard.clone();
                drop.connect_selected_notify(move |drop| {
                    if flag.get() {
                        return;
                    }
                    if let (Some(app), Some(port)) =
                        (weak.upgrade(), ports.get(drop.selected() as usize))
                    {
                        app.execute(
                            Action::SetPort {
                                input,
                                device: name.clone(),
                                port: port.0.clone(),
                            },
                            None,
                        );
                    }
                });
                let target = drop.downgrade();
                let ports = device.ports.clone();
                let name = device.name.clone();
                app.bind_for(surface, &drop, move |s| {
                    let devices = if input {
                        &s.audio.inputs
                    } else {
                        &s.audio.outputs
                    };
                    if let (Some(drop), Some(device)) =
                        (target.upgrade(), devices.iter().find(|d| d.name == name))
                    {
                        guard.set(true);
                        drop.set_selected(
                            ports
                                .iter()
                                .position(|p| p.0 == device.port)
                                .map(|n| n as u32)
                                .unwrap_or(gtk::INVALID_LIST_POSITION),
                        );
                        guard.set(false);
                    }
                });
            }
            group.append_row(&controls);
        }
    });
}

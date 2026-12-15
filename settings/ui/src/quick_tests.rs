//! Exercise the resident GTK backend with deterministic hardware snapshots.
//! Run in a private Wayland session. No daemon or real hardware is needed.
use super::{app::App, popup};
use gtk::prelude::*;
use settings_core::*;
use std::{cell::RefCell, rc::Rc, time::Duration};

fn fixture() -> Snapshot {
    let mut s = Snapshot::default();
    s.network.available = true;
    for kind in ["wifi", "ethernet"] {
        s.network.technologies.push(Technology {
            kind: kind.into(),
            powered: true,
            ..Default::default()
        });
    }
    for (name, state, strength) in [
        ("Studio", "online", 98),
        (
            "Guest network with a very long name that needs truncation",
            "idle",
            74,
        ),
        ("Library", "idle", 48),
    ] {
        s.network.services.push(Service {
            name: name.into(),
            state: state.into(),
            strength,
            kind: "wifi".into(),
            security: vec!["wpa2".into()],
            ..Default::default()
        });
    }
    s.vpn.available = true;
    s.vpn.tunnels.push(VpnTunnel {
        name: "Home".into(),
        kind: "WireGuard".into(),
        state: "idle".into(),
        ..Default::default()
    });
    let bt = &mut s.bluetooth;
    bt.available = true;
    bt.enabled = true;
    bt.powered = true;
    bt.running = true;
    bt.devices.push(BluetoothDevice {
        path: "/org/bluez/hci0/dev_11_22_33_44_55_66".into(),
        address: "11:22:33:44:55:66".into(),
        name: "Studio Buds".into(),
        icon: "audio-headphones".into(),
        connected: true,
        paired: true,
        controls: [
            ("left", "Left", "86%"),
            ("right", "Right", "79%"),
            ("case", "Case", "60%"),
        ]
        .into_iter()
        .map(|(id, label, value)| BluetoothControl {
            id: id.into(),
            label: label.into(),
            value: value.into(),
            ..Default::default()
        })
        .collect(),
        ..Default::default()
    });
    s.audio.available = true;
    s.audio.default_output = "speakers".into();
    s.audio.outputs.push(AudioDevice {
        name: "speakers".into(),
        description: "Built-in speakers".into(),
        volume: 67.,
        ..Default::default()
    });
    s.audio.outputs.push(AudioDevice {
        name: "bluez_output.11_22_33_44_55_66.1".into(),
        description: "Studio Buds".into(),
        volume: 35.,
        ..Default::default()
    });
    s.audio.default_input = "microphone".into();
    s.audio.inputs.push(AudioDevice {
        name: "microphone".into(),
        description: "Internal microphone".into(),
        volume: 40.,
        muted: true,
        ..Default::default()
    });
    for (index, name) in ["Music", "Web Browser"].into_iter().enumerate() {
        s.audio.streams.push(AudioStream {
            name: name.into(),
            index: index as u32,
            volume: 80. - 40. * index as f64,
            muted: index == 1,
            ..Default::default()
        });
    }
    s.power.available = true;
    s.power.profile = Some(PowerProfile::Balanced);
    s.power.batteries.push(Battery {
        name: "BAT0".into(),
        percent: Some(84),
        status: "Charging".into(),
        ..Default::default()
    });
    for (name, percent, ddc) in [
        ("Built-in display", 75., false),
        ("Studio monitor", 55., true),
    ] {
        s.displays.brightness.push(Brightness {
            id: name.into(),
            name: name.into(),
            percent,
            ddc,
        });
    }
    s
}

fn find(root: &gtk::Widget, predicate: &impl Fn(&gtk::Widget) -> bool) -> Option<gtk::Widget> {
    if !root.is_mapped() {
        return None;
    }
    if predicate(root) {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(w) = child {
        if let Some(found) = find(&w, predicate) {
            return Some(found);
        }
        child = w.next_sibling();
    }
    None
}

fn paint(name: &str) {
    glib::MainContext::default().block_on(glib::timeout_future(Duration::from_millis(180)));
    if let Some(dir) = std::env::var_os("UFLINUX_QUICK_SCREENSHOTS") {
        assert!(
            std::process::Command::new("grim")
                .arg(std::path::Path::new(&dir).join(format!("{name}.png")))
                .status()
                .unwrap()
                .success()
        );
    }
}

#[test]
#[ignore = "requires a private Wayland display and D-Bus session"]
fn quick_panels() {
    gtk::init().unwrap();
    let application = gtk::Application::builder()
        .application_id("org.uflinux.QuickTest")
        .build();
    application.register(gio::Cancellable::NONE).unwrap();
    let css = gtk::CssProvider::new();
    css.load_from_string(popup::CSS);
    gtk::style_context_add_provider_for_display(
        &gtk::gdk::Display::default().unwrap(),
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let app = App::for_desktop(&application);
    let actions = Rc::new(RefCell::new(Vec::new()));
    let writes = actions.clone();
    app.local_action.replace(Some(Rc::new(move |action| {
        writes.borrow_mut().push(action);
        Box::pin(async { Ok(serde_json::Value::Null) })
    })));
    let mut state = fixture();
    for panel in ["network", "sound", "power", "bluetooth"] {
        app.receive_snapshot(&Snapshot::default());
        app.open_quick(String::new(), panel);
        paint(&format!("{panel}-empty"));
        let empty = app.quick_window().unwrap().upcast::<gtk::Widget>();
        assert!(
            find(&empty, &|w| w.is::<gtk::StackSwitcher>()
                || w.is::<gtk::Switch>())
            .is_none()
        );
        app.receive_snapshot(&state);
        paint(panel);
        let window = app.quick_window().unwrap().upcast::<gtk::Widget>();
        let card = find(&window, &|w| w.has_css_class("uflinux-popup-card")).unwrap();
        let size = || (card.width(), card.height());
        let original = size();
        assert!(
            card.width() <= 400 && card.width() < window.width(),
            "{panel} {original:?}"
        );
        let header = find(&card, &|w| w.has_css_class("quick-header")).unwrap();
        assert!(find(&header, &|w| w.has_css_class("quick-icon")).is_some());
        if panel == "network" || panel == "bluetooth" {
            assert!(find(&header, &|w| w.is::<gtk::Switch>()).is_some());
            assert!(find(&card, &|w| w.is::<gtk::MenuButton>()).is_some());
        }
        match panel {
            "network" | "sound" => {
                let stack = find(&card, &|w| w.is::<gtk::Stack>())
                    .unwrap()
                    .downcast::<gtk::Stack>()
                    .unwrap();
                for page in if panel == "network" {
                    &["ethernet", "vpn", "wifi"][..]
                } else {
                    &["input", "output"][..]
                } {
                    stack.set_visible_child_name(page);
                    paint(page);
                    assert_eq!(size(), original, "switched to {page}");
                    if panel == "network" {
                        assert_eq!(
                            find(&header, &|w| w.is::<gtk::Switch>()).is_some(),
                            *page == "wifi"
                        );
                    }
                }
                if panel == "network" {
                    let wifi = find(&header, &|w| w.is::<gtk::Switch>())
                        .unwrap()
                        .downcast::<gtk::Switch>()
                        .unwrap();
                    wifi.set_active(false);
                    state.network.technologies.truncate(1);
                    state.network.technologies[0].powered = false;
                    state.vpn.tunnels.clear();
                    app.receive_snapshot(&state);
                    paint("wifi-off");
                    assert!(find(&card, &|w| w.is::<gtk::StackSwitcher>()).is_none());
                    assert!(
                        actions
                            .borrow()
                            .iter()
                            .any(|a| matches!(a, Action::Wifi { enabled: false }))
                    );
                    state.network.technologies[0].powered = true;
                    state.network.authentication = Some(AuthRequest {
                        id: 1,
                        name: "Studio".into(),
                        fields: vec![AuthField {
                            name: "Passphrase".into(),
                            secret: true,
                            required: true,
                        }],
                        ..Default::default()
                    });
                    app.receive_snapshot(&state);
                    paint("auth");
                    assert!(find(&card, &|w| w.is::<gtk::Entry>()).is_some());
                    state.network.authentication = None;
                    app.receive_snapshot(&state);
                } else {
                    let mute = find(&card, &|w| {
                        w.has_css_class("quick-icon") && w.is::<gtk::ToggleButton>()
                    })
                    .unwrap();
                    mute.downcast::<gtk::ToggleButton>()
                        .unwrap()
                        .set_active(true);
                    state.audio.streams.clear();
                    app.receive_snapshot(&state);
                    paint("no-streams");
                    assert!(card.height() < original.1);
                    assert!(actions.borrow().iter().any(|a| matches!(
                        a,
                        Action::SetMute {
                            muted: true,
                            input: false,
                            ..
                        }
                    )));
                }
            }
            "power" => {
                let steps = [
                    PowerProfile::PowerSaver,
                    PowerProfile::Balanced,
                    PowerProfile::Performance,
                ]
                .map(|mode| {
                    find(&card, &|w| {
                        w.downcast_ref::<gtk::ToggleButton>().is_some_and(|b| {
                            b.action_target_value().as_ref().and_then(|v| v.str())
                                == Some(mode.name())
                        })
                    })
                    .unwrap()
                    .downcast::<gtk::ToggleButton>()
                    .unwrap()
                });
                assert!(steps[1].is_active());
                for (i, mode) in [
                    (0, PowerProfile::PowerSaver),
                    (2, PowerProfile::Performance),
                    (1, PowerProfile::Balanced),
                ] {
                    steps[i].emit_clicked();
                    assert!(!steps[i].is_active(), "wait for the mode to be confirmed");
                    state.power.profile = Some(mode);
                    app.receive_snapshot(&state);
                    paint(mode.name());
                    assert!(actions.borrow().iter().any(|a| matches!(a,
                        Action::SetPowerProfile { profile } if *profile == mode)));
                    assert_eq!(size(), original);
                    for (j, step) in steps.iter().enumerate() {
                        assert_eq!(step.is_active(), j == i);
                    }
                }
                steps[1].emit_clicked();
                state.power.profile = Some(PowerProfile::Performance);
                app.receive_snapshot(&state);
                paint("external");
                assert!(steps[2].is_active());
                assert!(steps[2].grab_focus());
                let group = steps[2].parent().unwrap();
                assert!(group.child_focus(gtk::DirectionType::Left));
                assert!(steps[1].is_focus());
                state.power.profile = None;
                app.receive_snapshot(&state);
                assert!(steps.iter().all(|step| !step.is_active()));
                state.power.available = false;
                app.receive_snapshot(&state);
                paint("no-modes");
                assert!(!group.is_mapped());
                assert_eq!(
                    actions
                        .borrow()
                        .iter()
                        .filter(|a| matches!(a, Action::SetPowerProfile { .. }))
                        .count(),
                    3
                );
                let scale = find(&card, &|w| w.is::<gtk::Scale>())
                    .unwrap()
                    .downcast::<gtk::Scale>()
                    .unwrap();
                scale.set_value(30.);
                glib::MainContext::default()
                    .block_on(glib::timeout_future(Duration::from_millis(250)));
                assert!(
                    actions
                        .borrow()
                        .iter()
                        .any(|a| matches!(a, Action::Brightness { percent: 30., .. }))
                );
            }
            _ => {
                let device = find(&card, &|w| w.has_css_class("bt-device")).unwrap();
                device
                    .first_child()
                    .unwrap()
                    .downcast::<gtk::Button>()
                    .unwrap()
                    .emit_clicked();
                paint("detail");
                let back = find(&card, &|w| {
                    w.downcast_ref::<gtk::Button>()
                        .is_some_and(|b| b.icon_name().as_deref() == Some("go-previous-symbolic"))
                })
                .unwrap();
                back.downcast::<gtk::Button>().unwrap().emit_clicked();
                for index in 1..=12 {
                    state.bluetooth.devices.push(BluetoothDevice {
                        name: format!("Keyboard {index}"),
                        path: format!("/device/{index}"),
                        icon: "input-keyboard".into(),
                        ..Default::default()
                    });
                }
                app.receive_snapshot(&state);
                paint("many");
                assert!(card.height() > original.1 && card.height() < window.height());
                state.bluetooth.pairing = Some(state.bluetooth.devices[0].path.clone());
                state.bluetooth.prompt = Some(BluetoothPrompt {
                    id: 3,
                    message: "123456".into(),
                    ..Default::default()
                });
                app.receive_snapshot(&state);
                paint("pair");
                assert!(
                    find(&card, &|w| w
                        .downcast_ref::<gtk::Label>()
                        .is_some_and(|l| l.text() == "123456"))
                    .is_some()
                );
                state.bluetooth.pairing = None;
                state.bluetooth.prompt = None;
                state.bluetooth.powered = false;
                state.bluetooth.enabled = false;
                app.receive_snapshot(&state);
                paint("off");
                assert!(card.height() < original.1);
                assert!(
                    !actions
                        .borrow()
                        .iter()
                        .any(|a| matches!(a, Action::BluetoothPower { .. }))
                );
            }
        }
        app.hide_quick();
    }
}

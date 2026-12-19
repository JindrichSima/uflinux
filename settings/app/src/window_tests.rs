//! Run in an isolated graphical session with no daemon or hardware.
use super::*;
use adw::prelude::PreferencesRowExt;
use std::time::Duration;

#[path = "../../shared/test_snapshot.rs"]
mod test_snapshot;
use test_snapshot::{check_name, find};

fn settle() {
    let main = glib::MainLoop::new(None, false);
    let timer = main.clone();
    glib::timeout_add_local_once(Duration::from_millis(250), move || timer.quit());
    main.run();
}

#[test]
#[ignore = "requires a private GTK display"]
fn settings_window() {
    gettextrs::setlocale(gettextrs::LocaleCategory::LcAll, "");
    adw::init().unwrap();
    let application = gtk::Application::builder()
        .application_id("org.uflinux.TestSettings")
        .build();
    application.register(gio::Cancellable::NONE).unwrap();
    let mut app = App::for_desktop(&application);
    Rc::get_mut(&mut app).unwrap().desktop_mode = false;
    app.local_action.replace(Some(Rc::new(|_| {
        Box::pin(async { Ok(serde_json::Value::Null) })
    })));
    let css = gtk::CssProvider::new();
    css.load_from_string(include_str!("settings.css"));
    gtk::style_context_add_provider_for_display(
        &gtk::gdk::Display::default().unwrap(),
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let settings = gtk::Settings::default().unwrap();
    if let Ok(theme) = std::env::var("TEST_ICONS") {
        settings.set_gtk_icon_theme_name(Some(&theme));
    }
    if let Ok(font) = std::env::var("TEST_FONT") {
        settings.set_gtk_font_name(Some(&font));
    }
    let mut snapshot = test_snapshot::fixture();
    snapshot.printing.installed = true;
    snapshot.printing.running = true;
    snapshot.printing.enabled = true;
    snapshot.printing.queues.push(PrinterQueue {
        name: "Studio".into(),
        uri: "ipp://studio.local".into(),
        driver: String::new(),
        detail: String::new(),
        kind: DeviceKind::Network,
        is_default: true,
        accepting: true,
        state: PrinterState::Idle,
    });
    snapshot.nvidia.available = true;
    snapshot.nvidia.installed = true;
    snapshot.nvidia.modules_loaded = true;
    snapshot.nvidia.gpu_unlock = Some(NvidiaUnlock {
        enabled: true,
        reboot_required: true,
    });
    let results = [
        NvidiaUnlockStatus::Working,
        NvidiaUnlockStatus::Disabled,
        NvidiaUnlockStatus::Error {
            reason: "Firmware load failed".into(),
        },
    ];
    for (index, result) in results.into_iter().enumerate() {
        snapshot.nvidia.gpus.push(NvidiaGpu {
            pci_address: format!("0000:0{}:00.0", index + 1),
            unlock: Some(result),
            device_id: "2204".into(),
            name: Some("Studio GPU".into()),
            open_compatible: true,
        });
    }
    let buds = &mut snapshot.bluetooth.devices[0];
    buds.name = "Zařízení Buds4 uživatele Studio".into();
    buds.icon = "audio-headset".into();
    for (control, value) in buds.controls.iter_mut().zip(["100%", "99%", "0%"]) {
        control.value = value.into();
    }
    snapshot.bluetooth.devices.push(BluetoothDevice {
        path: "/org/bluez/hci0/dev_00_11_22_33_44_55".into(),
        address: "00:11:22:33:44:55".into(),
        name: "Mechanical Keyboard".into(),
        icon: "input-keyboard".into(),
        paired: true,
        ..Default::default()
    });
    snapshot.bluetooth.devices.push(BluetoothDevice {
        path: "/org/bluez/hci0/dev_00_11_22_33_44_56".into(),
        address: "00:11:22:33:44:56".into(),
        name: "North Studio • Bluetooth audio interface with a very long device name".into(),
        icon: "nonexistent-device".into(),
        ..Default::default()
    });
    app.create_full("network");
    if std::env::var_os("TEST_NARROW").is_some() {
        app.parent().unwrap().set_default_size(420, 620);
    }
    let directory = std::env::var_os("UFLINUX_SETTINGS_SCREENSHOTS");
    for scheme in [theme::DARK, theme::LIGHT] {
        snapshot.appearance.color_scheme = scheme.into();
        app.receive_snapshot(&snapshot);
        for &(page, _, _) in PAGES {
            eprintln!("{scheme} {page}");
            app.open_page(page);
            settle();
            let stack = app.stack.borrow().clone().unwrap();
            assert_eq!(stack.visible_child_name().as_deref(), Some(page));
            let root = stack.visible_child().unwrap();
            if page == "network" {
                check_name(&root, &snapshot.network.services[1].name);
            }
            if page == "nvidia" {
                assert!(
                    find(&root, &|widget| widget
                        .downcast_ref::<adw::SwitchRow>()
                        .is_some_and(
                            |row| row.title() == "GPU unlock" && row.is_active()
                        ))
                    .is_some()
                );
                let badges = ["success", "warning", "error"].map(|status| {
                    find(&root, &|widget| {
                        widget.has_css_class("gpu-unlock-status") && widget.has_css_class(status)
                    })
                    .unwrap()
                    .color()
                });
                assert_ne!(badges[0], badges[1]);
                assert_ne!(badges[1], badges[2]);
            }
            if page == "displays" {
                assert!(
                    find(&root, &|w| w.downcast_ref::<gtk::Label>().is_some_and(
                        |label| label.text() == "Studio monitor (card0-DP-2)"
                    ))
                    .is_some()
                );
            }
            if page == "power" {
                let profile = find(&root, &|w| {
                    w.has_css_class("icon-active")
                        && find(w, &|child| child.is::<gtk::CheckButton>()).is_some()
                })
                .unwrap();
                let mut switched = snapshot.clone();
                switched.power.profile = Some(PowerProfile::Performance);
                app.receive_snapshot(&switched);
                assert!(!profile.has_css_class("icon-active"));
                app.receive_snapshot(&snapshot);
                assert!(profile.has_css_class("icon-active"));
                settle();
            }
            if page == "bluetooth" {
                for device in &snapshot.bluetooth.devices {
                    check_name(&root, &device.name);
                }
                let headset = find(&root, &|w| {
                    w.downcast_ref::<gtk::Image>()
                        .is_some_and(|i| i.icon_name().as_deref() == Some("audio-headset-symbolic"))
                })
                .unwrap();
                assert!(headset.has_css_class("icon-active"));
                let active_color = headset.color();
                assert!(
                    find(&root, &|w| w.downcast_ref::<gtk::Image>().is_some_and(
                        |i| i.icon_name().as_deref() == Some("bluetooth-active-symbolic")
                    ) && w.has_css_class("device-icon")
                        && !w.has_css_class("icon-active"))
                    .is_some()
                );
                let mut disconnected = snapshot.clone();
                disconnected.bluetooth.devices[0].connected = false;
                app.receive_snapshot(&disconnected);
                assert!(!headset.has_css_class("icon-active"));
                assert_ne!(headset.color(), active_color);
                app.receive_snapshot(&snapshot);
                assert!(headset.has_css_class("icon-active"));
                settle();
            }
            if page == "audio" {
                let icon = find(&root, &|w| {
                    w.has_css_class("device-icon") && w.has_css_class("icon-active")
                })
                .unwrap();
                let mut switched = snapshot.clone();
                switched.audio.default_output = switched.audio.outputs[1].name.clone();
                app.receive_snapshot(&switched);
                assert!(!icon.has_css_class("icon-active"));
                app.receive_snapshot(&snapshot);
                assert!(icon.has_css_class("icon-active"));
                settle();
            }
            if let Some(dir) = &directory {
                let file = std::path::Path::new(dir).join(format!("{scheme}-{page}.png"));
                assert!(
                    std::process::Command::new("grim")
                        .arg(file)
                        .status()
                        .unwrap()
                        .success()
                );
            }
        }
    }
}

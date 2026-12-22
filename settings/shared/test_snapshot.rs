//! Hardware snapshot shared by both GTK test backends.
use gtk::prelude::*;
use settings_core::*;

pub fn fixture() -> Snapshot {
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
            "Guest network for the North Studio and Listening Room",
            "idle",
            74,
        ),
        ("Library", "idle", 48),
    ] {
        s.network.services.push(Service {
            path: format!("/net/connman/service/wifi_{strength}"),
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
        name: "Design studio • Main office network".into(),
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
    for (name, percent, ddc) in [("Built-in display", 75., false), ("card0-DP-2", 55., true)] {
        s.displays.brightness.push(Brightness {
            id: name.into(),
            name: name.into(),
            model: ddc.then(|| "Studio monitor".into()),
            percent,
            ddc,
        });
    }
    s
}

pub fn find(root: &gtk::Widget, predicate: &impl Fn(&gtk::Widget) -> bool) -> Option<gtk::Widget> {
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

pub fn check_name(card: &gtk::Widget, name: &str) {
    let label = find(card, &|w| {
        w.downcast_ref::<gtk::Label>()
            .is_some_and(|l| l.text() == name)
    })
    .unwrap_or_else(|| panic!("missing {name}"))
    .downcast::<gtk::Label>()
    .unwrap();
    assert!(!label.layout().is_ellipsized());
    let (width, height) = label.layout().pixel_size();
    assert!(
        width <= label.width() + 1 && height <= label.height() + 1,
        "{name} clipped"
    );
}

pub fn power_limits() -> settings_core::power_limits::Status {
    use settings_core::power_limits::{Kind, Limit, MICROWATTS_PER_WATT as WATT, Status};
    Status {
        limits: vec![
            Limit {
                id: "gpu".into(),
                kind: Kind::Gpu,
                name: "Studio GPU".into(),
                current_uw: 80 * WATT,
                min_uw: 40 * WATT,
                max_uw: 100 * WATT,
                restore_uw: Some(100 * WATT),
                factory_default: true,
            },
            Limit {
                id: "cpu".into(),
                kind: Kind::Cpu,
                name: "0".into(),
                current_uw: 18 * WATT,
                min_uw: 9 * WATT,
                max_uw: 25 * WATT,
                restore_uw: Some(25 * WATT),
                factory_default: false,
            },
        ],
        error: None,
    }
}

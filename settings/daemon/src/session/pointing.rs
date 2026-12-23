use gio::prelude::*;
use settings_core::{files, pointing::*};
use std::path::PathBuf;

#[derive(Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    input: Input,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
struct Input {
    #[serde(default, skip_serializing_if = "MouseProfiles::is_empty")]
    mice: MouseProfiles,
    #[serde(flatten)]
    profiles: Profiles,
}

fn path() -> PathBuf {
    files::config_dir().join("pointing.toml")
}

fn parse(text: &str) -> settings_core::Result<Input> {
    let Layer { input } = toml::from_str(text).map_err(|error| error.to_string())?;
    for (kind, profile) in &input.profiles {
        profile.validate(*kind)?;
    }
    for (id, profile) in &input.mice {
        if !valid_mouse_profile_id(id) {
            return Err(crate::mark("Invalid mouse profile identifier").into());
        }
        profile.validate(Kind::Mouse)?;
    }
    Ok(input)
}

pub(super) fn load() -> State {
    let input = std::fs::read_to_string(path())
        .ok()
        .and_then(|text| parse(&text).ok())
        .unwrap_or_default();
    State {
        devices: None,
        profiles: input.profiles,
        mice: input.mice,
    }
}

/// Mutter uses class-wide input preferences. Only reset keys this session
/// previously managed, so an unrelated dconf preference survives migration.
fn apply_profiles(previous: &Profiles, next: &Profiles) -> settings_core::Result<()> {
    for (kind, schema) in [
        (Kind::Mouse, "org.gnome.desktop.peripherals.mouse"),
        (Kind::Touchpad, "org.gnome.desktop.peripherals.touchpad"),
    ] {
        if previous.get(&kind) == next.get(&kind) {
            continue;
        }
        let settings = gio::Settings::new(schema);
        settings.delay();
        let old = previous.get(&kind).cloned().unwrap_or_default();
        let p = next.get(&kind).cloned().unwrap_or_default();
        let set =
            |key: &str, value: Option<glib::Variant>, managed: bool| -> settings_core::Result<()> {
                if let Some(value) = value {
                    settings.set_value(key, &value).map_err(|e| e.to_string())?;
                } else if managed {
                    settings.reset(key);
                }
                Ok(())
            };
        set(
            "accel-profile",
            p.accel_profile.map(|v| match v {
                Profile::Adaptive => "adaptive".to_variant(),
                Profile::Flat => "flat".to_variant(),
            }),
            old.accel_profile.is_some(),
        )?;
        set(
            "speed",
            p.accel_speed.map(|v| v.to_variant()),
            old.accel_speed.is_some(),
        )?;
        set(
            "natural-scroll",
            p.natural_scroll.map(|v| v.to_variant()),
            old.natural_scroll.is_some(),
        )?;
        if kind == Kind::Mouse {
            set(
                "left-handed",
                p.left_handed.map(|v| v.to_variant()),
                old.left_handed.is_some(),
            )?;
            set(
                "middle-click-emulation",
                p.middle_emulation.map(|v| v.to_variant()),
                old.middle_emulation.is_some(),
            )?;
        } else {
            set(
                "tap-to-click",
                p.tap.map(|v| v.to_variant()),
                old.tap.is_some(),
            )?;
            set(
                "disable-while-typing",
                p.disable_while_typing.map(|v| v.to_variant()),
                old.disable_while_typing.is_some(),
            )?;
        }
        settings.apply();
    }
    Ok(())
}

fn values(p: &ProfileSettings) -> std::collections::BTreeMap<&'static str, f64> {
    [
        ("speed", p.accel_speed),
        ("scroll", p.scroll_factor),
        (
            "flat",
            p.accel_profile.map(|v| u8::from(v == Profile::Flat) as f64),
        ),
        ("natural", p.natural_scroll.map(|v| u8::from(v) as f64)),
        ("left", p.left_handed.map(|v| u8::from(v) as f64)),
        ("middle", p.middle_emulation.map(|v| u8::from(v) as f64)),
    ]
    .into_iter()
    .filter_map(|(name, v)| v.map(|value| (name, value)))
    .collect()
}

fn send_profiles(bus: &gio::DBusConnection, profiles: &Profiles, mice: &MouseProfiles) {
    let mut options = std::collections::BTreeMap::new();
    for (kind, name) in [
        (Kind::Mouse, "mouse"),
        (Kind::Touchpad, "touchpad"),
        (Kind::Trackpoint, "trackpoint"),
        (Kind::Trackball, "trackball"),
    ] {
        if let Some(profile) = profiles.get(&kind) {
            options.insert(name, values(profile));
        }
    }
    let base = profiles.get(&Kind::Mouse).cloned().unwrap_or_default();
    for (id, mouse) in mice {
        options.insert(id.as_str(), values(&mouse.with_fallback(&base)));
    }
    bus.call(
        Some("org.uflinux.Compositor1"),
        "/org/uflinux/Compositor1",
        "org.uflinux.Compositor1",
        "InputProfiles",
        Some(&(options,).to_variant()),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        2000,
        gio::Cancellable::NONE,
        |result| {
            if let Err(error) = result {
                eprintln!("Input profiles: {error}");
            }
        },
    );
}

type DeviceInfo = (String, String, String, String);
fn device((kind, name, node, id): DeviceInfo) -> Option<Device> {
    use Control::*;
    let (kind, controls) = match kind.as_str() {
        "mouse" => (
            Kind::Mouse,
            vec![
                AccelProfile,
                AccelSpeed,
                ScrollFactor,
                NaturalScroll,
                LeftHanded,
                MiddleEmulation,
            ],
        ),
        "touchpad" => (
            Kind::Touchpad,
            vec![
                AccelProfile,
                AccelSpeed,
                ScrollFactor,
                NaturalScroll,
                Tap,
                DisableWhileTyping,
            ],
        ),
        "trackball" => (
            Kind::Trackball,
            vec![
                AccelProfile,
                AccelSpeed,
                ScrollFactor,
                NaturalScroll,
                LeftHanded,
                MiddleEmulation,
            ],
        ),
        "trackpoint" => (
            Kind::Trackpoint,
            vec![AccelProfile, AccelSpeed, ScrollFactor, NaturalScroll],
        ),
        "tablet" => (Kind::GraphicsTablet, vec![]),
        _ => return None,
    };
    Some(Device {
        kind,
        name,
        controls,
        connection_id: (!node.is_empty()).then_some(node),
        profile_id: valid_mouse_profile_id(&id).then_some(id),
    })
}

async fn watch_mutter(update: impl Fn(Option<Vec<Device>>)) {
    const BUS: &str = "org.uflinux.Compositor1";
    const PATH: &str = "/org/uflinux/Compositor1";
    let Ok(bus) = gio::bus_get_future(gio::BusType::Session).await else {
        return;
    };
    let (tx, rx) = async_channel::bounded(1);
    let _subscription = bus.subscribe_to_signal(
        Some(BUS),
        Some(BUS),
        Some("DevicesChanged"),
        Some(PATH),
        None,
        gio::DBusSignalFlags::NONE,
        move |_| {
            let _ = tx.try_send(());
        },
    );
    loop {
        let reply = bus
            .call_future(
                Some(BUS),
                PATH,
                BUS,
                "ListPointing",
                None,
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                2000,
            )
            .await;
        if let Some((list,)) = reply.ok().and_then(|v| v.get::<(Vec<DeviceInfo>,)>()) {
            let state = load();
            send_profiles(&bus, &state.profiles, &state.mice);
            update(Some(list.into_iter().filter_map(device).collect()));
            if rx.recv().await.is_err() {
                break;
            }
        } else {
            update(None);
            glib::timeout_future_seconds(2).await;
        }
    }
}

pub(super) fn save(profiles: &Profiles, mice: &MouseProfiles) -> settings_core::Result<()> {
    let layer = Layer {
        input: Input {
            profiles: profiles.clone(),
            mice: mice.clone(),
        },
    };
    let text = toml::to_string(&layer).map_err(|error| error.to_string())?;
    let previous = crate::compositor::active().then(|| load().profiles);
    files::atomic(&path(), text.as_bytes(), 0o600)?;
    if let Some(previous) = previous {
        apply_profiles(&previous, profiles)?;
        if let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
            send_profiles(&bus, profiles, mice);
        }
    }
    Ok(())
}

pub(super) async fn watch(update: impl Fn(Option<Vec<Device>>)) {
    if crate::compositor::active() {
        if let Err(e) = apply_profiles(&Profiles::default(), &load().profiles) {
            eprintln!("Input settings: {e}");
        }
        return watch_mutter(update).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_mouse_profiles_keep_identity_and_fallback_values() {
        let mouse = device((
            "mouse".into(),
            "USB Mouse".into(),
            "/dev/input/event1".into(),
            "abcd".into(),
        ))
        .unwrap();
        assert_eq!(mouse.mouse_target().unwrap().profile_id, "abcd");
        let p = ProfileSettings {
            left_handed: Some(false),
            scroll_factor: Some(1.25),
            ..Default::default()
        };
        assert_eq!(values(&p)["left"], 0.);
        assert_eq!(values(&p)["scroll"], 1.25);
        assert!(!values(&p).contains_key("speed"));
    }

    #[test]
    fn managed_profiles_round_trip_and_reject_invalid_values() {
        let input = parse(
            "[input.mouse]\naccel-profile = 'flat'\naccel-speed = -0.5\n\
                           [input.trackball]\nscroll-factor = 2.0\n",
        )
        .unwrap();
        assert_eq!(
            input.profiles[&Kind::Mouse].accel_profile,
            Some(Profile::Flat)
        );
        assert_eq!(input.profiles[&Kind::Trackball].scroll_factor, Some(2.0));
        let serialized = toml::to_string(&Layer {
            input: input.clone(),
        })
        .unwrap();
        assert_eq!(parse(&serialized).unwrap(), input);
        assert!(parse("[input.mouse]\naccel-speed = nan").is_err());
        assert!(parse("[input.trackball]\nscroll-factor = 0.0").is_err());
        assert!(parse("[input.graphics-tablet]\naccel-speed = 0.0").is_err());
    }

    #[test]
    fn individual_mouse_profiles_preserve_the_old_class_baseline() {
        let input = parse(
            "[input.mouse]\naccel-profile='flat'\naccel-speed=0.25\n\
             [input.mice.aa]\naccel-profile='adaptive'\nleft-handed=true\n\
             [input.mice.bb]\nscroll-factor=2.0\n",
        )
        .unwrap();
        let state = State {
            profiles: input.profiles.clone(),
            mice: input.mice.clone(),
            ..Default::default()
        };
        let target = |id: &str| MouseTarget {
            connection_id: "attached".into(),
            profile_id: id.into(),
        };
        assert_eq!(
            state
                .profile(Kind::Mouse, Some(&target("aa")))
                .accel_profile,
            Some(Profile::Adaptive)
        );
        assert_eq!(
            state.profile(Kind::Mouse, Some(&target("aa"))).accel_speed,
            Some(0.25)
        );
        assert_eq!(
            state
                .profile(Kind::Mouse, Some(&target("bb")))
                .accel_profile,
            Some(Profile::Flat)
        );
        assert_eq!(
            state.profile(Kind::Mouse, Some(&target("bb"))).left_handed,
            None
        );
        let serialized = toml::to_string(&Layer {
            input: input.clone(),
        })
        .unwrap();
        assert_eq!(parse(&serialized).unwrap(), input);
        assert!(parse("[input.mice.bad_id]\naccel-speed=0.1").is_err());
        assert!(parse("[input.mice.aa]\ntap=true").is_err());
    }
}

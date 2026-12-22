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
    files::config_dir().with_file_name("pila/uflinux-pointing.toml")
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

pub(super) fn save(profiles: &Profiles, mice: &MouseProfiles) -> settings_core::Result<()> {
    let layer = Layer {
        input: Input {
            profiles: profiles.clone(),
            mice: mice.clone(),
        },
    };
    let text = toml::to_string(&layer).map_err(|error| error.to_string())?;
    files::atomic(&path(), text.as_bytes(), 0o600)
}

#[derive(serde::Deserialize)]
struct Message {
    pointing_devices: Option<Inventory>,
}

#[derive(serde::Deserialize)]
struct Inventory {
    available: bool,
    devices: Vec<Device>,
}

pub(super) async fn watch(update: impl Fn(Option<Vec<Device>>)) {
    let Some(socket) = std::env::var_os("PILA_SOCKET").map(PathBuf::from) else {
        return;
    };
    loop {
        listen(&socket, &update).await;
        update(None);
        glib::timeout_future_seconds(2).await;
    }
}

async fn listen(socket: &std::path::Path, update: &impl Fn(Option<Vec<Device>>)) -> Option<()> {
    let client = gio::SocketClient::new();
    client.set_timeout(2);
    let stream = client
        .connect_future(&gio::UnixSocketAddress::new(socket))
        .await
        .ok()?;
    // The stream is idle between hotplug events. Only the connect needs a timeout.
    stream.socket().set_timeout(0);
    let request = b"{\"request\":\"subscribe\",\"events\":[\"pointing-devices\"]}\n";
    let (_, written, error) = stream
        .output_stream()
        .write_all_future(request, glib::Priority::DEFAULT)
        .await
        .ok()?;
    if written != request.len() || error.is_some() {
        return None;
    }
    let input = gio::DataInputStream::new(&stream.input_stream());
    while let Ok(Some(line)) = input.read_line_future(glib::Priority::DEFAULT).await {
        if line.len() > settings_core::MAX_REQUEST {
            break;
        }
        if let Ok(Message {
            pointing_devices: Some(event),
        }) = serde_json::from_slice(&line)
        {
            update(event.available.then_some(event.devices));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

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

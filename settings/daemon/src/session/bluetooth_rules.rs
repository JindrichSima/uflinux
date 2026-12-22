//! Built-in actions run once on a connection edge. A Pulse endpoint can
//! appear later than Device1.Connected, so consume subsequent audio events.
use super::*;

#[derive(Default)]
pub(super) struct Rules {
    pending: RefCell<BTreeMap<String, Instant>>,
    routed: RefCell<BTreeMap<u32, (String, u32)>>,
    profiles: RefCell<BTreeMap<String, String>>,
}
fn connected(bt: &Bluetooth, path: &str) -> bool {
    bt.devices
        .iter()
        .any(|d| d.path == path && d.connected && d.paired)
}
fn locked() -> bool {
    glib::user_runtime_dir().join("uflinux-locked").exists()
}

fn output_for(view: &Snapshot, stream: &AudioStream) -> Option<u32> {
    if stream.input || stream.application.is_empty() {
        return None;
    }
    view.bluetooth
        .devices
        .iter()
        .filter(|d| {
            d.paired && d.connected && d.preferences.route_apps.contains(&stream.application)
        })
        .find_map(|d| {
            view.audio
                .outputs
                .iter()
                .find(|o| d.matches_audio(&o.name))
                .map(|sink| sink.index)
        })
}

fn playback_preset<'a>(p: &'a DevicePreferences, streams: &[AudioStream]) -> Option<&'a String> {
    streams
        .iter()
        .filter(|a| !a.input && !a.application.is_empty())
        .filter_map(|a| {
            p.app_presets
                .get(&a.application)
                .map(|name| (a.index, name))
        })
        .max_by_key(|(i, _)| *i)
        .map(|(_, n)| n)
}

impl App {
    pub(super) fn bluetooth_changed(self: &Rc<Self>, next: Bluetooth) {
        let old = std::mem::replace(&mut self.view.borrow_mut().bluetooth, next);
        let view = self.view.borrow();
        let bt = &view.bluetooth;
        let mut pending = self.rules.pending.borrow_mut();
        pending.retain(|path, _| connected(bt, path));
        let pause = old
            .devices
            .iter()
            .any(|d| d.connected && d.paired && d.preferences.pause && !connected(bt, &d.path));
        if pause && !locked() {
            let bus = self.bus.clone();
            glib::MainContext::default().spawn_local(async move { pause_players(&bus).await });
        }
        for d in bt
            .devices
            .iter()
            .filter(|d| d.connected && d.paired && !connected(&old, &d.path))
        {
            let p = &d.preferences;
            if p.output || p.volume.is_some() {
                pending.insert(d.path.clone(), Instant::now());
            }
            if let Some(profile) = p.power {
                let path = d.path.clone();
                let weak = Rc::downgrade(self);
                glib::MainContext::default().spawn_local(async move {
                    let Some(app) = weak.upgrade() else { return };
                    if !locked() && connected(&app.view.borrow().bluetooth, &path) {
                        if let Err(e) = app
                            .execute(Action::SetPowerProfile { profile }, "", None)
                            .await
                        {
                            app.view.borrow_mut().error = Some(e);
                            app.publish();
                        }
                    }
                });
            }
        }
        drop(pending);
        drop(view);
        self.apply_audio_rules();
    }
    fn apply_application_rules(self: &Rc<Self>) {
        let s = self.view.borrow();
        let mut sent = self.rules.routed.borrow_mut();
        let mut applied = self.rules.profiles.borrow_mut();
        if !s.bluetooth.powered || !s.audio.available {
            sent.clear();
            applied.clear();
            return;
        }
        let devices = || {
            s.bluetooth
                .devices
                .iter()
                .filter(|d| d.connected && d.paired)
        };
        if sent.is_empty()
            && applied.is_empty()
            && !devices().any(|d| {
                !d.preferences.route_apps.is_empty() || !d.preferences.app_presets.is_empty()
            })
        {
            return;
        }
        if locked() {
            return;
        }
        // Route each stream once. Do not fight a user's subsequent manual move.
        let mut next = BTreeMap::new();
        for stream in &s.audio.streams {
            let Some(sink) = output_for(&s, stream) else {
                continue;
            };
            let key = (stream.application.clone(), sink);
            if sent.get(&stream.index) != Some(&key) && stream.endpoint != sink {
                let Some(audio) = self.audio.borrow().clone() else {
                    continue;
                };
                audio.route_playback(stream.index, sink);
            }
            next.insert(stream.index, key);
        }
        *sent = next;
        applied.retain(|path, _| connected(&s.bluetooth, path));
        for d in devices() {
            if d.busy || d.controls.is_empty() {
                continue;
            }
            let p = &d.preferences;
            let name = playback_preset(p, &s.audio.streams);
            let name = match name {
                Some(n) if applied.get(&d.path) != Some(n) => {
                    applied.insert(d.path.clone(), n.clone());
                    n
                }
                None if applied.remove(&d.path).is_some() && !p.on_connect.is_empty() => {
                    &p.on_connect
                }
                _ => continue,
            };
            let device = d.path.clone();
            let name = name.clone();
            let weak = Rc::downgrade(self);
            glib::MainContext::default().spawn_local(async move {
                let Some(app) = weak.upgrade() else { return };
                {
                    let s = app.view.borrow();
                    let Some(d) = s
                        .bluetooth
                        .devices
                        .iter()
                        .find(|d| d.path == device && d.paired && d.connected)
                    else {
                        return;
                    };
                    let expected = playback_preset(&d.preferences, &s.audio.streams)
                        .unwrap_or(&d.preferences.on_connect);
                    if *expected != name || locked() {
                        return;
                    }
                }
                if let Err(e) = app
                    .execute(Action::BluetoothPreset { device, name }, "", None)
                    .await
                {
                    app.view.borrow_mut().error = Some(e);
                    app.publish();
                }
            });
        }
    }
    pub(super) fn apply_audio_rules(self: &Rc<Self>) {
        self.apply_application_rules();
        let mut pending = self.rules.pending.borrow_mut();
        if pending.is_empty() {
            return;
        }
        let state = self.view.borrow();
        pending.retain(|path, started| {
            if started.elapsed() > Duration::from_secs(15) || locked() {
                return false;
            }
            let Some(d) = state
                .bluetooth
                .devices
                .iter()
                .find(|d| d.path == *path && d.connected && d.paired)
            else {
                return false;
            };
            let Some(sink) = state
                .audio
                .outputs
                .iter()
                .find(|a| d.matches_audio(&a.name))
            else {
                return true;
            };
            let device = sink.name.clone();
            let path = path.clone();
            let weak = Rc::downgrade(self);
            glib::MainContext::default().spawn_local(async move {
                let Some(app) = weak.upgrade() else { return };
                let Ok(audio) = app.wait_for_audio().await else {
                    return;
                };
                let prefs = || {
                    app.view
                        .borrow()
                        .bluetooth
                        .devices
                        .iter()
                        .find(|d| {
                            d.path == path && d.paired && d.matches_audio(&device) && !locked()
                        })
                        .map(|d| (d.preferences.volume, d.preferences.output))
                };
                if let Some((Some(volume), _)) = prefs() {
                    if audio
                        .execute(&Action::SetVolume {
                            input: false,
                            device: device.clone(),
                            percent: volume as f64,
                        })
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                if matches!(prefs(), Some((_, true))) {
                    let _ = audio
                        .execute(&Action::SetDefault {
                            input: false,
                            device: device.clone(),
                        })
                        .await;
                }
            });
            false
        });
    }
}
async fn pause_players(session: &gio::DBusConnection) {
    let Ok(reply) = bus::call(
        session,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ListNames",
        None,
    )
    .await
    else {
        return;
    };
    let Some((names,)) = reply.get::<(Vec<String>,)>() else {
        return;
    };
    for name in names
        .iter()
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
        .take(16)
    {
        if locked() {
            return;
        }
        let _ = session
            .call_future(
                Some(name),
                "/org/mpris/MediaPlayer2",
                "org.mpris.MediaPlayer2.Player",
                "Pause",
                None,
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                500,
            )
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn playback_matching_never_moves_capture() {
        let mut s = Snapshot::default();
        let mut d = BluetoothDevice {
            connected: true,
            paired: true,
            address: "AB:12:34:56:78:90".into(),
            ..Default::default()
        };
        d.preferences.route_apps.push("player".into());
        d.preferences
            .app_presets
            .insert("player".into(), "Movie".into());
        s.bluetooth.devices.push(d);
        let mut stream = AudioStream {
            application: "player".into(),
            index: 5,
            ..Default::default()
        };
        assert_eq!(output_for(&s, &stream), None);
        s.audio.outputs.push(AudioDevice {
            index: 17,
            name: "bluez_output.AB_12_34_56_78_90.1".into(),
            ..Default::default()
        });
        assert_eq!(output_for(&s, &stream), Some(17));
        let p = &s.bluetooth.devices[0].preferences;
        assert_eq!(
            playback_preset(p, std::slice::from_ref(&stream)).map(String::as_str),
            Some("Movie")
        );
        stream.input = true;
        assert_eq!(output_for(&s, &stream), None);
        assert!(playback_preset(p, &[stream]).is_none());
    }
}

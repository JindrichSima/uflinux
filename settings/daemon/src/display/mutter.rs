use super::*;
use crate::compositor;
use glib::{Variant, variant::ToVariant};

type Props = HashMap<String, Variant>;
type Spec = (String, String, String, String);
type Timing = (String, i32, i32, f64, f64, Vec<f64>, Props);
type Monitor = (Spec, Vec<Timing>, Props);
type Logical = (i32, i32, f64, u32, bool, Vec<Spec>, Props);
type State = (u32, Vec<Monitor>, Vec<Logical>, Props);

fn variable(props: &Props) -> bool {
    props.get("refresh-rate-mode").and_then(Variant::str) == Some("variable")
}
fn flag(props: &Props, key: &str) -> bool {
    props.get(key).and_then(Variant::get) == Some(true)
}
fn rate(hz: f64) -> i32 {
    (hz * 1000.).round() as i32
}

fn outputs(state: &State) -> Vec<Output> {
    state
        .1
        .iter()
        .filter(|(_, _, p)| !flag(p, "is-for-lease"))
        .map(|(spec, modes, props)| {
            let mut o = Output {
                name: spec.0.clone(),
                make: spec.1.clone(),
                model: spec.2.clone(),
                serial: spec.3.clone(),
                scale: 1.,
                hdr: props.get("color-mode").and_then(Variant::get) == Some(1u32),
                hdr_control: props
                    .get("supported-color-modes")
                    .and_then(Variant::get::<Vec<u32>>)
                    .is_some_and(|v| v.contains(&1)),
                six_bpc: flag(props, "uflinux-six-bpc"),
                six_bpc_control: props.contains_key("uflinux-six-bpc"),
                ..Output::default()
            };
            if let Some((x, y, scale, transform, ..)) = state.2.iter().find(|l| l.5.contains(spec))
            {
                (o.enabled, o.x, o.y, o.scale, o.transform) = (true, *x, *y, *scale, *transform);
            }
            for (_, w, h, hz, _, _, p) in modes {
                let m = Mode {
                    width: *w,
                    height: *h,
                    refresh: rate(*hz),
                    preferred: flag(p, "is-preferred"),
                };
                o.adaptive_sync_control |= variable(p);
                if flag(p, "is-current") {
                    o.current = Some(m.clone());
                    o.adaptive_sync = variable(p);
                }
                if let Some(old) = o
                    .modes
                    .iter_mut()
                    .find(|a| (a.width, a.height, a.refresh) == (*w, *h, m.refresh))
                {
                    old.preferred |= m.preferred;
                } else {
                    o.modes.push(m);
                }
            }
            o
        })
        .collect()
}

fn request(state: &State, configs: &[OutputConfig], method: u32) -> Result<Variant> {
    validate::displays(configs, &outputs(state))?;
    let enabled = || configs.iter().filter(|c| c.enabled);
    let primary = enabled()
        .find(|c| {
            state
                .2
                .iter()
                .any(|l| l.4 && l.5.iter().any(|s| s.0 == c.name))
        })
        .or_else(|| enabled().next())
        .ok_or("Missing primary display")?;
    let left = enabled().map(|c| c.x).min().unwrap_or(0);
    let top = enabled().map(|c| c.y).min().unwrap_or(0);
    let mut logical = Vec::new();
    for c in enabled() {
        let m = c.mode.as_ref().ok_or("Missing display mode")?;
        let (_, modes, _) = state
            .1
            .iter()
            .find(|(s, ..)| s.0 == c.name)
            .ok_or("Display disconnected")?;
        let timing = modes
            .iter()
            .find(|(_, w, h, hz, _, scales, p)| {
                (m.width, m.height, m.refresh) == (*w, *h, rate(*hz))
                    && variable(p) == c.adaptive_sync
                    && scales.iter().any(|s| (*s - c.scale).abs() < 0.0001)
            })
            .ok_or("The display does not support this combination of mode, VRR and scale")?;
        let props = Props::from([
            ("color-mode".into(), u32::from(c.hdr).to_variant()),
            ("uflinux-six-bpc".into(), c.six_bpc.to_variant()),
        ]);
        logical.push((
            c.x - left,
            c.y - top,
            c.scale,
            c.transform,
            c.name == primary.name,
            vec![(c.name.clone(), timing.0.clone(), props)],
        ));
    }
    Ok((state.0, method, logical, Props::new()).to_variant())
}

fn current(bus: &compositor::Service) -> Result<State> {
    bus.call("GetCurrentState", None)?
        .get()
        .ok_or_else(|| "Invalid Mutter display state".into())
}

pub(super) fn worker(
    wake: UnixStream,
    rx: mpsc::Receiver<Command>,
    events: async_channel::Sender<Event>,
) -> Result<()> {
    compositor::watch(
        wake,
        "org.gnome.Mutter.DisplayConfig",
        "/org/gnome/Mutter/DisplayConfig",
        "MonitorsChanged",
        |bus, changed| {
            if changed {
                let _ = events.send_blocking(Event::Outputs(outputs(&current(bus)?)));
            }
            while let Ok(Command::Apply(configs, reply, canceled)) = rx.try_recv() {
                let result = (|| {
                    let state = current(bus)?;
                    // Verify then apply temporarily. The settings journal owns confirmation/recovery.
                    for method in [0, 1] {
                        let args = request(&state, &configs, method)?;
                        if canceled.load(Ordering::Acquire) {
                            return Err("Display change canceled".into());
                        }
                        bus.call("ApplyMonitorsConfig", Some(&args))?;
                    }
                    Ok(())
                })();
                let _ = reply.try_send(result);
            }
            Ok(true)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_round_trip_and_conflicting_color_requests_fail() {
        let spec = ("DP-1".into(), "UF".into(), "Panel".into(), "12".into());
        let modes = vec![
            (
                "fixed".into(),
                1920,
                1080,
                59.94,
                1.,
                vec![1.],
                Props::from([("is-current".into(), true.to_variant())]),
            ),
            (
                "variable".into(),
                1920,
                1080,
                59.94,
                1.,
                vec![1.],
                Props::from([("refresh-rate-mode".into(), "variable".to_variant())]),
            ),
        ];
        let props = Props::from([
            ("supported-color-modes".into(), vec![0u32, 1].to_variant()),
            ("uflinux-six-bpc".into(), false.to_variant()),
        ]);
        let state: State = (
            12,
            vec![(spec.clone(), modes, props)],
            vec![(0, 0, 1., 0, true, vec![spec], Props::new())],
            Props::new(),
        );
        assert_eq!(
            state.to_variant().type_().as_str(),
            "(ua((ssss)a(siiddada{sv})a{sv})a(iiduba(ssss)a{sv})a{sv})"
        );
        let o = &outputs(&state)[0];
        assert!(o.adaptive_sync_control && o.hdr_control && o.six_bpc_control);
        assert_eq!(o.modes.len(), 1);
        let mut c = [o.config()];
        c[0].adaptive_sync = true;
        c[0].six_bpc = true;
        let args = request(&state, &c, 0).unwrap();
        assert_eq!(args.type_().as_str(), "(uua(iiduba(ssa{sv}))a{sv})");
        assert!(args.print(true).contains("variable"));
        c[0].hdr = true;
        assert!(request(&state, &c, 0).is_err());
        c[0].six_bpc = false;
        assert!(request(&state, &c, 0).is_ok());
        c[0].scale = 1.25;
        assert!(request(&state, &c, 0).is_err());
    }

    #[test]
    #[ignore = "requires a disposable compositor on the session bus"]
    fn verify_virtual_display() {
        let (_writer, reader) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        compositor::watch(
            reader,
            "org.gnome.Mutter.DisplayConfig",
            "/org/gnome/Mutter/DisplayConfig",
            "MonitorsChanged",
            |bus, _| {
                let state = current(bus)?;
                let outputs = outputs(&state);
                assert_eq!(outputs[0].name, "Meta-0");
                let configs: Vec<_> = outputs.iter().map(Output::config).collect();
                bus.call("ApplyMonitorsConfig", Some(&request(&state, &configs, 0)?))?;
                Ok(false)
            },
        )
        .unwrap();
    }
}

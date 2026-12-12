use super::*;
use std::cell::{Cell, RefCell};

fn extent(c: &OutputConfig) -> (f64, f64) {
    let (w, h) = c.mode.as_ref().map_or((1024., 768.), |m| {
        (m.width as f64 / c.scale, m.height as f64 / c.scale)
    });
    if c.transform % 2 == 1 { (h, w) } else { (w, h) }
}

// Threshold is in preview pixels, independent of resolution.
fn snap(position: f64, size: f64, others: impl Iterator<Item = (f64, f64)>, factor: f64) -> i32 {
    let mut best = 8. / factor;
    let mut result = position;
    for (start, span) in others {
        for candidate in [
            start - size,
            start,
            start + (span - size) * 0.5,
            start + span - size,
            start + span,
        ] {
            let d = (candidate - position).abs();
            if d < best {
                best = d;
                result = candidate;
            }
        }
    }
    result.round().clamp(-32768., 32768.) as i32
}

pub fn page(app: &Rc<App>, parent: &gtk::Box) {
    let arrangement = column();
    parent.append(&arrangement);
    let draft = Rc::new(RefCell::new(Vec::<OutputConfig>::new()));
    let dirty = gtk::ActionBar::new();
    dirty.set_revealed(false);
    let monitors = gtk::Stack::new();
    monitors.set_widget_name("monitors");
    let switcher = gtk::StackSwitcher::new();
    switcher.set_stack(Some(&monitors));
    switcher.set_halign(gtk::Align::Center);
    type PositionControls = std::collections::BTreeMap<
        String,
        (
            glib::WeakRef<gtk::SpinButton>,
            glib::WeakRef<gtk::SpinButton>,
        ),
    >;
    let positions = Rc::new(RefCell::new(PositionControls::new()));
    let syncing = Rc::new(Cell::new(false));
    let canvas = gtk::DrawingArea::builder()
        .content_height(216)
        .hexpand(true)
        .build();
    let preview = gtk::Frame::builder().child(&canvas).build();
    preview.update_property(&[gtk::accessible::Property::Label("Display layout")]);
    preview.set_widget_name("Display layout");
    preview.add_css_class("preview");
    arrangement.append(&preview);
    let hint = description(
        "Drag displays to arrange them. Confirm changes within 15 seconds to keep them.",
    );
    hint.set_xalign(0.5);
    hint.set_justify(gtk::Justification::Center);
    arrangement.append(&hint);
    arrangement.append(&switcher);
    let selected = monitors.downgrade();
    let target = canvas.downgrade();
    monitors.connect_visible_child_name_notify(move |_| {
        if let Some(view) = target.upgrade() {
            view.queue_draw();
        }
    });
    let rectangles = Rc::new(RefCell::new(Vec::<(String, f64, f64, f64, f64, f64)>::new()));
    let boxes = rectangles.clone();
    let configurations = draft.clone();
    canvas.set_draw_func(move |widget, cr, width, height| {
        let configs = configurations.borrow();
        let enabled = configs.iter().filter(|c| c.enabled).collect::<Vec<_>>();
        boxes.borrow_mut().clear();
        if enabled.is_empty() {
            return;
        }
        let current = selected.upgrade().and_then(|m| m.visible_child_name());
        #[cfg(uflinux_adwaita)]
        let accent = adw::StyleManager::default().accent_color_rgba();
        #[cfg(not(uflinux_adwaita))]
        let accent = widget.color();
        let left = enabled
            .iter()
            .map(|c| c.x as f64)
            .fold(f64::INFINITY, f64::min);
        let top = enabled
            .iter()
            .map(|c| c.y as f64)
            .fold(f64::INFINITY, f64::min);
        let right = enabled
            .iter()
            .map(|c| c.x as f64 + extent(c).0)
            .fold(f64::NEG_INFINITY, f64::max);
        let bottom = enabled
            .iter()
            .map(|c| c.y as f64 + extent(c).1)
            .fold(f64::NEG_INFINITY, f64::max);
        let scale = ((width as f64 - 24.) / (right - left).max(1.))
            .min((height as f64 - 24.) / (bottom - top).max(1.));
        for c in enabled {
            let (w, h) = extent(c);
            let x = (width as f64 - (right - left) * scale) / 2. + (c.x as f64 - left) * scale;
            let y = (height as f64 - (bottom - top) * scale) / 2. + (c.y as f64 - top) * scale;
            let active = current.as_deref() == Some(c.name.as_str());
            let fg = widget.color();
            let color = if active { accent } else { fg };
            let (r, g, b) = (
                color.red() as f64,
                color.green() as f64,
                color.blue() as f64,
            );
            let (pw, ph) = (w * scale, h * scale);
            let _ = cr.save();
            cr.rectangle(x + 2., y + 2., (pw - 4.).max(1.), (ph - 4.).max(1.));
            cr.set_source_rgba(r, g, b, if active { 0.24 } else { 0.06 });
            let _ = cr.fill_preserve();
            cr.set_source_rgba(r, g, b, if active { 1. } else { 0.45 });
            cr.set_line_width(if active { 3. } else { 1.5 });
            let _ = cr.stroke_preserve();
            cr.clip();
            cr.set_source_rgb(fg.red() as f64, fg.green() as f64, fg.blue() as f64);
            let index = configs
                .iter()
                .position(|o| o.name == c.name)
                .unwrap_or_default()
                + 1;
            for (label, size, offset) in [(index.to_string(), 32., 0.), (c.name.clone(), 13., 26.)]
            {
                cr.set_font_size(size);
                if let Ok(ext) = cr.text_extents(&label) {
                    cr.move_to(x + (pw - ext.width()) / 2., y + ph / 2. + offset);
                    let _ = cr.show_text(&label);
                }
            }
            let _ = cr.restore();
            boxes
                .borrow_mut()
                .push((c.name.clone(), x, y, w * scale, h * scale, scale));
        }
    });
    let drag = gtk::GestureDrag::new();
    let picked = Rc::new(RefCell::new(None::<(String, i32, i32, f64)>));
    let active = picked.clone();
    let boxes = rectangles.clone();
    let configs = draft.clone();
    let selection = monitors.downgrade();
    drag.connect_drag_begin(move |_, x, y| {
        active.replace(None);
        let selected = boxes
            .borrow()
            .iter()
            .find(|(_, rx, ry, w, h, _)| x >= *rx && x <= rx + w && y >= *ry && y <= ry + h)
            .cloned();
        if let Some((name, _, _, _, _, factor)) = selected {
            if let Some(c) = configs.borrow().iter().find(|c| c.name == name) {
                if let Some(stack) = selection.upgrade() {
                    stack.set_visible_child_name(&name);
                }
                active.replace(Some((name, c.x, c.y, factor)));
            }
        }
    });
    let active = picked.clone();
    let configs = draft.clone();
    let changed = dirty.clone();
    let target = canvas.downgrade();
    let fields = positions.clone();
    let guard = syncing.clone();
    drag.connect_drag_update(move |_, dx, dy| {
        if let Some((name, x, y, factor)) = &*active.borrow() {
            let updated = {
                let mut draft = configs.borrow_mut();
                let index = draft.iter().position(|c| &c.name == name);
                index.map(|i| {
                    let (w, h) = extent(&draft[i]);
                    let others = draft.iter().filter(|o| o.enabled && &o.name != name);
                    let left = snap(
                        *x as f64 + dx / factor,
                        w,
                        others.clone().map(|o| (o.x as f64, extent(o).0)),
                        *factor,
                    );
                    let top = snap(
                        *y as f64 + dy / factor,
                        h,
                        others.map(|o| (o.y as f64, extent(o).1)),
                        *factor,
                    );
                    let c = &mut draft[i];
                    if (left, top) != (c.x, c.y) {
                        changed.set_revealed(true);
                    }
                    c.x = left;
                    c.y = top;
                    (c.x, c.y)
                })
            };
            if let (Some((x, y)), Some((horizontal, vertical))) =
                (updated, fields.borrow().get(name))
            {
                guard.set(true);
                if let Some(control) = horizontal.upgrade() {
                    control.set_value(x as f64);
                }
                if let Some(control) = vertical.upgrade() {
                    control.set_value(y as f64);
                }
                guard.set(false);
            }
            if let Some(canvas) = target.upgrade() {
                canvas.queue_draw();
            }
        }
    });
    canvas.add_controller(drag);
    let group = column();
    parent.append(&group);
    group.append(&monitors);
    let target = monitors.downgrade();
    let weak = Rc::downgrade(app);
    let configurations = draft.clone();
    let changed = dirty.clone();
    let drawing = canvas.downgrade();
    let signature = RefCell::new(None::<(bool, Vec<Output>)>);
    let pending = Cell::new(false);
    let controls = positions.clone();
    let controls_sync = syncing.clone();
    app.bind_for(Surface::Full, &group, move |s| {
        let settled = pending.replace(s.displays.pending.is_some()) && s.displays.pending.is_none();
        if settled {
            changed.set_revealed(false);
        }
        // Preserve edits across unrelated publishes. Compare the output
        // descriptions directly instead of formatting every mode per signal.
        let outputs = &s.displays.outputs;
        if !settled
            && signature.borrow().as_ref().is_some_and(|(available, old)| {
                *available == s.displays.available
                    && outputs.len() == old.len()
                    && old.iter().zip(outputs).all(|(a, b)| {
                        a.name == b.name
                            && a.modes == b.modes
                            && a.make == b.make
                            && a.model == b.model
                            && a.adaptive_sync_control == b.adaptive_sync_control
                            && (changed.is_revealed()
                                || (a.enabled == b.enabled
                                    && a.current == b.current
                                    && a.x == b.x
                                    && a.y == b.y
                                    && a.transform == b.transform
                                    && a.scale == b.scale
                                    && a.adaptive_sync == b.adaptive_sync))
                    })
            })
        {
            return;
        }
        signature.replace(Some((s.displays.available, outputs.clone())));
        if let Some(canvas) = drawing.upgrade() {
            canvas.queue_draw();
        }
        let (Some(_app), Some(group)) = (weak.upgrade(), target.upgrade()) else {
            return;
        };
        let selected = group.visible_child_name();
        while let Some(w) = group.first_child() {
            group.remove(&w);
        }
        switcher.set_visible(s.displays.outputs.len() > 1);
        controls.borrow_mut().clear();
        if !s.displays.available {
            group.add_child(&empty("Display configuration unavailable"));
            return;
        }
        configurations.replace(s.displays.outputs.iter().map(Output::config).collect());
        changed.set_revealed(false);
        for (index, output) in s.displays.outputs.iter().enumerate() {
            let title = format!(
                "{} · {} {} {}",
                index + 1,
                output.name,
                output.make,
                output.model
            );
            let form = group_box(title.trim());
            let enabled = gtk::CheckButton::new();
            enabled.set_active(output.enabled);
            form.append(&row("Enabled", &enabled));
            let modes = output
                .modes
                .iter()
                .map(|m| {
                    if m.refresh == 0 {
                        return format!("{} × {}", m.width, m.height);
                    }
                    format!(
                        "{} × {} · {:.3} Hz{}",
                        m.width,
                        m.height,
                        m.refresh as f64 / 1000.,
                        if m.preferred { " · preferred" } else { "" }
                    )
                })
                .collect::<Vec<_>>();
            let strings = modes.iter().map(String::as_str).collect::<Vec<_>>();
            let mode = combo_row(
                &form,
                "Resolution and refresh rate",
                &strings,
                output
                    .current
                    .as_ref()
                    .and_then(|current| {
                        output.modes.iter().position(|m| {
                            m.width == current.width
                                && m.height == current.height
                                && m.refresh == current.refresh
                        })
                    })
                    .unwrap_or(0) as u32,
            );
            let scale = gtk::SpinButton::with_range(0.5, 4., 0.25);
            scale.set_digits(2);
            scale.set_value(output.scale);
            form.append(&row("Scale", &scale));
            scale.set_tooltip_text(Some("1.25 is 125%"));
            let rotation = choose(
                &form,
                "Orientation",
                &[
                    ("0", "Normal"),
                    ("1", "90°"),
                    ("2", "180°"),
                    ("3", "270°"),
                    ("4", "Flipped"),
                    ("5", "Flipped 90°"),
                    ("6", "Flipped 180°"),
                    ("7", "Flipped 270°"),
                ],
                &output.transform.to_string(),
            );
            let x = gtk::SpinButton::with_range(-32768., 32768., 10.);
            x.set_value(output.x as f64);
            let y = gtk::SpinButton::with_range(-32768., 32768., 10.);
            y.set_value(output.y as f64);
            form.append(&row("Horizontal position", &x));
            form.append(&row("Vertical position", &y));
            x.update_property(&[gtk::accessible::Property::Label(&format!(
                "Horizontal position · {}",
                output.name
            ))]);
            y.update_property(&[gtk::accessible::Property::Label(&format!(
                "Vertical position · {}",
                output.name
            ))]);
            controls
                .borrow_mut()
                .insert(output.name.clone(), (x.downgrade(), y.downgrade()));
            let vrr = gtk::CheckButton::new();
            vrr.set_active(output.adaptive_sync);
            vrr.set_sensitive(output.adaptive_sync_control);
            form.append(&row("Variable refresh rate", &vrr));
            let name = output.name.clone();
            let state = configurations.clone();
            let dirty = changed.clone();
            let draw = drawing.clone();
            enabled.connect_toggled(move |b| {
                if let Some(c) = state.borrow_mut().iter_mut().find(|c| c.name == name) {
                    c.enabled = b.is_active();
                    dirty.set_revealed(true);
                }
                if let Some(draw) = draw.upgrade() {
                    draw.queue_draw();
                }
            });
            let name = output.name.clone();
            let state = configurations.clone();
            let dirty = changed.clone();
            let available = output.modes.clone();
            let draw = drawing.clone();
            mode.connect_selected_notify(move |d| {
                if let (Some(c), Some(m)) = (
                    state.borrow_mut().iter_mut().find(|c| c.name == name),
                    available.get(d.selected() as usize),
                ) {
                    c.mode = Some(m.clone());
                    dirty.set_revealed(true);
                }
                if let Some(draw) = draw.upgrade() {
                    draw.queue_draw();
                }
            });
            let name = output.name.clone();
            let state = configurations.clone();
            let dirty = changed.clone();
            let draw = drawing.clone();
            scale.connect_value_changed(move |b| {
                if let Some(c) = state.borrow_mut().iter_mut().find(|c| c.name == name) {
                    c.scale = b.value();
                    dirty.set_revealed(true);
                }
                if let Some(draw) = draw.upgrade() {
                    draw.queue_draw();
                }
            });
            let name = output.name.clone();
            let state = configurations.clone();
            let dirty = changed.clone();
            let draw = drawing.clone();
            rotation.connect_selected_notify(move |b| {
                if let Some(c) = state.borrow_mut().iter_mut().find(|c| c.name == name) {
                    c.transform = b.selected();
                    dirty.set_revealed(true);
                }
                if let Some(draw) = draw.upgrade() {
                    draw.queue_draw();
                }
            });
            for (control, horizontal) in [(x, true), (y, false)] {
                let name = output.name.clone();
                let state = configurations.clone();
                let dirty = changed.clone();
                let draw = drawing.clone();
                let guard = controls_sync.clone();
                control.connect_value_changed(move |b| {
                    if guard.get() {
                        return;
                    }
                    if let Some(c) = state.borrow_mut().iter_mut().find(|c| c.name == name) {
                        if horizontal {
                            c.x = b.value_as_int();
                        } else {
                            c.y = b.value_as_int();
                        }
                        dirty.set_revealed(true);
                    }
                    if let Some(draw) = draw.upgrade() {
                        draw.queue_draw();
                    }
                });
            }
            let name = output.name.clone();
            let state = configurations.clone();
            let dirty = changed.clone();
            vrr.connect_toggled(move |b| {
                if let Some(c) = state.borrow_mut().iter_mut().find(|c| c.name == name) {
                    c.adaptive_sync = b.is_active();
                    dirty.set_revealed(true);
                }
            });
            let title = if s.displays.outputs.len() > 2 {
                (index + 1).to_string()
            } else {
                format!("{} · {}", index + 1, output.name)
            };
            group.add_titled(&form, Some(&output.name), &title);
        }
        if let Some(selected) = selected
            && group.child_by_name(&selected).is_some()
        {
            group.set_visible_child_name(&selected);
        }
    });
    let hdr = gtk::CheckButton::new();
    hdr.set_active(app.state.borrow().displays.hdr_requested);
    let global = group_box("");
    global.append(&row("High dynamic range", &hdr));
    global.append(&description(
        "Use HDR on all supported displays. Requires a Vulkan hardware renderer.",
    ));
    parent.append(&global);
    let bar = dirty.downgrade();
    hdr.connect_toggled(move |_| {
        if let Some(bar) = bar.upgrade() {
            bar.set_revealed(true);
        }
    });
    let configs = draft.clone();
    let apply = button(app, "Apply display settings", move || {
        Action::ApplyDisplays {
            outputs: configs.borrow().clone(),
            hdr: hdr.is_active(),
        }
    });
    apply.add_css_class("suggested-action");
    dirty.pack_end(&apply);
    let cancel = gtk::Button::with_label("Cancel");
    let weak = Rc::downgrade(app);
    cancel.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            if app.state.borrow().displays.pending.is_some() {
                app.execute(Action::RevertDisplays {}, None);
            } else {
                app.build_page("displays");
            }
        }
    });
    dirty.pack_start(&cancel);
    if let Some(frame) = parent
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_then(|w| w.parent())
        .and_downcast::<gtk::Box>()
    {
        frame.append(&dirty);
    } else {
        parent.append(&dirty);
    }
    brightness(app, parent, Surface::Full);
    app.execute(
        Action::System {
            operation: SystemAction::DdcDiscover {},
        },
        None,
    );
}
pub fn brightness(app: &Rc<App>, parent: &gtk::Box, surface: Surface) {
    let container = column();
    parent.append(&container);
    if matches!(surface, Surface::Quick) {
        let target = container.downgrade();
        app.bind_for(surface, &container, move |state| {
            if let Some(container) = target.upgrade() {
                container.set_visible(!state.displays.brightness.is_empty());
            }
        });
    }
    container.set_widget_name("Brightness");
    section(&container, "Brightness");
    let group = column();
    container.append(&group);
    let target = group.downgrade();
    let weak = Rc::downgrade(app);
    let signature = RefCell::new(None);
    app.bind_for(surface, &group, move |s| {
        let next = s
            .displays
            .brightness
            .iter()
            .map(|b| b.id.as_str())
            .collect::<Vec<_>>()
            .join("|");
        let next = (next, s.displays.brightness_status.clone());
        if signature.borrow().as_ref() == Some(&next) {
            return;
        }
        signature.replace(Some(next));
        let (Some(app), Some(group)) = (weak.upgrade(), target.upgrade()) else {
            return;
        };
        clear(&group);
        if s.displays.brightness.is_empty() {
            group.append(&description(if s.displays.brightness_status.is_empty() {
                "No controllable backlight or DDC/CI display detected."
            } else {
                &s.displays.brightness_status
            }));
        }
        for device in &s.displays.brightness {
            let id = device.id.clone();
            let source = id.clone();
            slider(
                &app,
                surface,
                &group,
                &format!(
                    "{}{}",
                    device.name,
                    if device.ddc { " (DDC/CI)" } else { "" }
                ),
                move |s| {
                    s.displays
                        .brightness
                        .iter()
                        .find(|b| b.id == source)
                        .map(|b| b.percent)
                        .unwrap_or(0.)
                },
                move |percent| Action::Brightness {
                    id: id.clone(),
                    percent,
                },
            );
        }
    });
}
pub fn confirmation(app: &Rc<App>, id: u64) {
    let (window, parent) = dialog(app, "Keep these display settings?");
    window.set_height(180);
    parent.append(&description(
        "The previous configuration returns automatically in 15 seconds if you do not confirm.",
    ));
    let keep = button(app, "Keep settings", move || Action::ConfirmDisplays { id });
    keep.add_css_class("suggested-action");
    parent.append(&keep);
    parent.append(&button(app, "Revert", || Action::RevertDisplays {}));
    let weak = window.downgrade();
    let application = Rc::downgrade(app);
    glib::timeout_add_local(std::time::Duration::from_millis(200), move || {
        let (Some(window), Some(app)) = (weak.upgrade(), application.upgrade()) else {
            return glib::ControlFlow::Break;
        };
        if app.state.borrow().displays.pending != Some(id) {
            window.close();
            app.open_page("displays");
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
    window.present();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_snaps_to_edges_and_centers_only_inside_threshold() {
        for (position, want) in [
            (-298., -300),
            (4., 0),
            (353., 350),
            (695., 700),
            (1006., 1000),
            (520., 520),
        ] {
            assert_eq!(snap(position, 300., [(0., 1000.)].into_iter(), 1.), want);
        }
        assert_eq!(snap(1006., 300., [(0., 1000.)].into_iter(), 2.), 1006);
    }
}

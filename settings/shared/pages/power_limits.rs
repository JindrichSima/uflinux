use super::*;
use settings_core::power_limits::{Kind, Limit, MICROWATTS_PER_WATT as WATT, Request, Status};
use std::{
    cell::{Cell, RefCell},
    rc::Weak,
    time::Duration,
};

fn action(request: Request) -> Action {
    Action::System {
        operation: SystemAction::PowerLimits { request },
    }
}

fn name(limit: &Limit) -> String {
    match (limit.kind, limit.name.as_str()) {
        (Kind::Cpu, "APU") => limit.name.clone(),
        (Kind::Cpu, package) => tr("CPU package {package}").replace("{package}", package),
        _ => limit.name.clone(),
    }
}

fn watt_label(uw: u64) -> String {
    let digits = if uw.is_multiple_of(WATT) {
        0
    } else if uw.is_multiple_of(100_000) {
        1
    } else if uw.is_multiple_of(10_000) {
        2
    } else {
        3
    };
    tr("{value} W").replace(
        "{value}",
        &uflinux_locale::format::number(uw as f64 / WATT as f64, digits),
    )
}

struct Control {
    app: Weak<App>,
    area: gtk::Box,
    scale: gtk::Scale,
    value: gtk::Label,
    restore: Option<gtk::Button>,
    latest: RefCell<Option<Limit>>,
    syncing: Cell<bool>,
    pressed: Cell<bool>,
    pending: Cell<bool>,
    timer: RefCell<Option<glib::SourceId>>,
}

impl Control {
    fn new(app: &Rc<App>, with_restore: bool) -> Rc<Self> {
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 1., 2., 1.);
        scale.set_draw_value(false);
        scale.set_hexpand(true);
        scale.set_valign(gtk::Align::Center);
        if with_restore {
            scale.add_css_class("settings-slider");
        }
        let value = gtk::Label::builder()
            .width_chars(6)
            .xalign(1.)
            .css_classes(["numeric"])
            .build();
        let area = flyout::line();
        area.set_hexpand(true);
        area.append(&scale);
        area.append(&value);
        let restore = with_restore.then(|| {
            let button = gtk::Button::from_icon_name("edit-undo-symbolic");
            button.add_css_class("flat");
            button.set_valign(gtk::Align::Center);
            area.append(&button);
            button
        });
        let control = Rc::new(Self {
            app: Rc::downgrade(app),
            area,
            scale,
            value,
            restore,
            latest: RefCell::new(None),
            syncing: Cell::new(false),
            pressed: Cell::new(false),
            pending: Cell::new(false),
            timer: RefCell::new(None),
        });
        let target = Rc::downgrade(&control);
        control.scale.connect_change_value(move |_, _, _| {
            if target
                .upgrade()
                .is_some_and(|control| control.pending.get())
            {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        let target = Rc::downgrade(&control);
        control.scale.connect_value_changed(move |scale| {
            let Some(control) = target.upgrade() else {
                return;
            };
            if !control.syncing.get() && !control.pending.get() {
                control.label((scale.value() * WATT as f64).round() as u64);
                if !control.pressed.get() {
                    control.schedule();
                }
            }
        });
        let target = Rc::downgrade(&control);
        let pointer = gtk::EventControllerLegacy::new();
        pointer.set_propagation_phase(gtk::PropagationPhase::Capture);
        pointer.connect_event(move |_, event| {
            use gtk::gdk::EventType::*;
            if let Some(control) = target.upgrade() {
                match event.event_type() {
                    ButtonPress | TouchBegin => {
                        control.cancel();
                        control.pressed.set(true);
                    }
                    ButtonRelease | TouchEnd if control.pressed.replace(false) => {
                        control.schedule()
                    }
                    TouchCancel | GrabBroken => control.reset_preview(),
                    _ => {}
                }
            }
            glib::Propagation::Proceed
        });
        control.scale.add_controller(pointer);
        let target = Rc::downgrade(&control);
        control.scale.connect_unmap(move |_| {
            if let Some(control) = target.upgrade() {
                control.reset_preview();
            }
        });
        if let Some(button) = &control.restore {
            let target = Rc::downgrade(&control);
            button.connect_clicked(move |_| {
                if let Some(control) = target.upgrade() {
                    let id = control
                        .latest
                        .borrow()
                        .as_ref()
                        .map(|limit| limit.id.clone());
                    if let Some(id) = id {
                        control.apply(Request::Restore { id });
                    }
                }
            });
        }
        control
    }

    fn label(&self, value: u64) {
        let label = watt_label(value);
        self.value.set_label(&label);
        self.scale
            .update_property(&[gtk::accessible::Property::ValueText(&label)]);
    }

    fn cancel(&self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }

    fn reset_preview(&self) {
        self.cancel();
        self.pressed.set(false);
        if !self.pending.get()
            && let Some(limit) = self.latest.borrow().as_ref()
        {
            self.sync(limit);
        }
    }

    fn sync(&self, limit: &Limit) {
        self.syncing.set(true);
        self.scale.set_range(
            limit.min_uw as f64 / WATT as f64,
            limit.max_uw as f64 / WATT as f64,
        );
        self.scale.set_value(limit.current_uw as f64 / WATT as f64);
        self.label(limit.current_uw);
        self.syncing.set(false);
    }

    fn update(&self, limit: Option<&Limit>) {
        let old = self.latest.replace(limit.cloned());
        let Some(limit) = limit else {
            self.cancel();
            self.pressed.set(false);
            self.area.set_sensitive(false);
            return;
        };
        let same_target = old.as_ref().is_some_and(|old| old.id == limit.id);
        if !same_target {
            self.cancel();
            self.pressed.set(false);
        }
        if !same_target
            || !(self.pressed.get() || self.timer.borrow().is_some() || self.pending.get())
        {
            self.sync(limit);
        }
        self.scale
            .update_property(&[gtk::accessible::Property::Label(
                &tr("{device} power limit").replace("{device}", &name(limit)),
            )]);
        self.area.set_sensitive(true);
        if let Some(restore) = &self.restore {
            let text = if limit.factory_default {
                tr("Restore default")
            } else {
                tr("Restore original")
            };
            flyout::named(restore, &text);
            restore.set_visible(limit.restore_uw.is_some());
            restore.set_sensitive(
                limit
                    .restore_uw
                    .is_some_and(|original| original != limit.current_uw),
            );
        }
    }

    fn schedule(self: &Rc<Self>) {
        self.cancel();
        let target = Rc::downgrade(self);
        self.timer.replace(Some(glib::timeout_add_local_once(
            Duration::from_millis(180),
            move || {
                let Some(control) = target.upgrade() else {
                    return;
                };
                control.timer.take();
                let request = control.latest.borrow().as_ref().and_then(|limit| {
                    let value = (control.scale.value() * WATT as f64).round() as u64;
                    let unchanged = limit.current_uw.clamp(limit.min_uw, limit.max_uw) == value;
                    (control.scale.is_mapped() && !control.pressed.get() && !unchanged).then(|| {
                        Request::Set {
                            id: limit.id.clone(),
                            microwatts: value,
                        }
                    })
                });
                if let Some(request) = request {
                    control.apply(request);
                }
            },
        )));
    }

    fn apply(self: &Rc<Self>, request: Request) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if self.pending.replace(true) {
            return;
        }
        self.cancel();
        self.scale
            .update_state(&[gtk::accessible::State::Busy(true)]);
        let target = Rc::downgrade(self);
        app.execute_with_reply(action(request), None, move |_, reply| {
            let Some(control) = target.upgrade() else {
                return;
            };
            control.pending.set(false);
            control
                .scale
                .update_state(&[gtk::accessible::State::Busy(false)]);
            let latest = control.latest.borrow().clone();
            let status = reply
                .ok()
                .and_then(|value| serde_json::from_value::<Status>(value).ok());
            let confirmed = if let Some(status) = &status {
                status
                    .limits
                    .iter()
                    .find(|limit| latest.as_ref().is_some_and(|old| old.id == limit.id))
            } else {
                latest.as_ref()
            };
            control.update(confirmed);
        });
    }
}

fn watch(
    app: &Rc<App>,
    surface: Surface,
    widget: &impl IsA<gtk::Widget>,
    update: impl Fn(Option<&Status>) + 'static,
) {
    let weak = Rc::downgrade(app);
    let update = Rc::new(update);
    let update_error = update.clone();
    let refresh = Rc::new(move || {
        if let Some(app) = weak.upgrade() {
            let update = update_error.clone();
            app.refresh_quick(action(Request::Status {}), move |result| {
                if result.is_err() {
                    update(Some(&Status {
                        limits: Vec::new(),
                        error: Some("Could not read device power limits".into()),
                    }));
                }
            });
        }
    });
    let target = widget.as_ref().downgrade();
    let read = refresh.clone();
    let known = Cell::new(false);
    app.bind_for(surface, widget, move |state| {
        let status = state.power_limits.as_ref();
        update(status);
        if known.replace(status.is_some())
            && status.is_none()
            && target.upgrade().is_some_and(|widget| widget.is_mapped())
        {
            read();
        }
    });
    let read = refresh.clone();
    widget.connect_map(move |_| read());
    if widget.is_mapped() {
        refresh();
    }
}

#[cfg(uflinux_adwaita)]
pub fn page(app: &Rc<App>, parent: &gtk::Box) {
    let group = group(parent, "Power limits");
    group.set_widget_name("Power limits");
    let rows = RefCell::new(Vec::<(Limit, adw::ActionRow, Rc<Control>)>::new());
    let target = group.downgrade();
    let weak = Rc::downgrade(app);
    watch(app, Surface::Full, &group, move |status| {
        let (Some(group), Some(app)) = (target.upgrade(), weak.upgrade()) else {
            return;
        };
        let mut rows = rows.borrow_mut();
        let Some(status) = status else {
            group.set_description(Some(&tr("Checking device power limits…")));
            for (_, _, control) in rows.iter() {
                control.update(None);
            }
            return;
        };
        let description = if let Some(error) = &status.error {
            tr(error)
        } else if status.limits.is_empty() {
            tr("No adjustable power limits were found on this system.")
        } else {
            tr("Firmware or a power-mode change can reset these limits.")
        };
        group.set_description(Some(&description));
        if !rows
            .iter()
            .map(|(limit, _, _)| (&limit.id, &limit.name))
            .eq(status.limits.iter().map(|limit| (&limit.id, &limit.name)))
        {
            for (_, row, _) in rows.drain(..) {
                group.remove(&row);
            }
            for limit in &status.limits {
                let symbol = match limit.kind {
                    Kind::Cpu => "cpu-symbolic",
                    Kind::Gpu => "video-display-symbolic",
                    Kind::Other => "power-profile-balanced-symbolic",
                };
                let row = info(&name(limit), "", symbol);
                let control = Control::new(&app, true);
                control.area.set_size_request(215, -1);
                row.add_suffix(&control.area);
                group.add(&row);
                rows.push((limit.clone(), row, control));
            }
        }
        for ((_, _, control), limit) in rows.iter().zip(&status.limits) {
            control.update(Some(limit));
        }
    });
}

pub fn quick(app: &Rc<App>, parent: &gtk::Box) {
    let card = flyout::compound_list(parent);
    card.set_widget_name("Power limit");
    let single = adw::ActionRow::builder()
        .title(tr("Power limit"))
        .use_markup(false)
        .build();
    card.append(&single);
    let picker = adw::ComboRow::builder()
        .title(tr("Power limit"))
        .use_markup(false)
        .build();
    flyout::named(&picker, &tr("Power limit device"));
    card.append(&picker);
    let control = Control::new(app, false);
    control.area.add_css_class("quick-row");
    card.append(&flyout::compound_row(&control.area));
    card.set_visible(false);

    let limits = Rc::new(RefCell::new(Vec::<Limit>::new()));
    let syncing = Rc::new(Cell::new(false));
    let selected = limits.clone();
    let target = Rc::downgrade(&control);
    let guard = syncing.clone();
    picker.connect_selected_notify(move |picker| {
        if !guard.get()
            && let Some(control) = target.upgrade()
        {
            control.update(selected.borrow().get(picker.selected() as usize));
        }
    });
    let target = picker.downgrade();
    let selected = limits.clone();
    parent.connect_map(move |_| {
        if let Some(picker) = target.upgrade() {
            let default = selected
                .borrow()
                .iter()
                .position(|limit| limit.kind == Kind::Cpu)
                .unwrap_or(0);
            picker.set_selected(default as u32);
        }
    });
    watch(app, Surface::Quick, parent, move |status| {
        let Some(status) = status else {
            control.update(None);
            return;
        };
        card.set_visible(!status.limits.is_empty());
        picker.set_visible(status.limits.len() > 1);
        single.set_visible(status.limits.len() == 1);
        if let [limit] = status.limits.as_slice() {
            single.set_subtitle(&name(limit));
        }
        let mut limits = limits.borrow_mut();
        let names_changed = !limits
            .iter()
            .map(|limit| (&limit.id, &limit.name))
            .eq(status.limits.iter().map(|limit| (&limit.id, &limit.name)));
        let index = if names_changed {
            let old = limits
                .get(picker.selected() as usize)
                .map(|limit| &limit.id);
            status
                .limits
                .iter()
                .position(|limit| Some(&limit.id) == old)
                .or_else(|| {
                    status
                        .limits
                        .iter()
                        .position(|limit| limit.kind == Kind::Cpu)
                })
                .unwrap_or(0)
        } else {
            picker.selected() as usize
        };
        limits.clone_from(&status.limits);
        if names_changed {
            let names: Vec<_> = limits.iter().map(name).collect();
            let model = gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>());
            syncing.set(true);
            picker.set_model(Some(&model));
            picker.set_selected(index as u32);
            syncing.set(false);
        }
        control.update(limits.get(index));
    });
}

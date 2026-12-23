use super::*;
use settings_core::pointing::{
    Control, Device, Kind, MouseTarget, Profile, ProfileSettings, Setting, State,
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Weak,
};

fn tab(kind: Kind) -> (&'static str, &'static str, &'static [&'static str]) {
    match kind {
        Kind::Mouse => ("mouse", mark("Mouse"), &["input-mouse-symbolic"]),
        Kind::Touchpad => (
            "touchpad",
            mark("Touchpad"),
            &["input-touchpad-symbolic", "input-mouse-symbolic"],
        ),
        Kind::Trackpoint => (
            "trackpoint",
            mark("Trackpoint"),
            &["uflinux-trackpoint-symbolic"],
        ),
        Kind::Trackball => (
            "trackball",
            mark("Trackball"),
            &["uflinux-trackball-symbolic"],
        ),
        Kind::GraphicsTablet => (
            "graphics-tablet",
            mark("Graphics Tablet"),
            &[
                "input-tablet-symbolic",
                "tablet-symbolic",
                "input-mouse-symbolic",
            ],
        ),
    }
}

fn available(state: &State, kind: Kind, control: Control) -> bool {
    control.applies_to(kind)
        && state
            .devices
            .iter()
            .flatten()
            .any(|device| device.kind == kind && device.controls.contains(&control))
}

pub fn page(app: &Rc<App>, parent: &gtk::Box) {
    static ICONS: std::sync::Once = std::sync::Once::new();
    ICONS.call_once(|| {
        gio::resources_register_include!("settings-icons.gresource")
            .expect("Invalid Settings icon resource");
    });
    let theme = gtk::IconTheme::for_display(&parent.display());
    let icon_path = "/org/uflinux/Settings/icons";
    if !theme.resource_path().iter().any(|path| path == icon_path) {
        theme.add_resource_path(icon_path);
    }

    let stack = adw::ViewStack::builder()
        .vhomogeneous(false)
        .enable_transitions(true)
        .transition_duration(150)
        .build();
    stack.set_widget_name("page-tabs");
    let switcher = flyout::inline_switcher(&stack);
    let navigation = flyout::scrolling_tabs(&switcher);
    parent.append(&navigation);
    parent.append(&stack);
    let status = adw::StatusPage::builder()
        .icon_name("input-mouse-symbolic")
        .css_classes(["compact"])
        .build();
    parent.append(&status);
    for kind in Kind::ALL {
        let (id, label, icons) = tab(kind);
        let body = if kind == Kind::Mouse {
            mouse_page(app)
        } else {
            device_page(app, kind)
        };
        body.set_widget_name(id);
        let icon = icons
            .iter()
            .copied()
            .find(|icon| theme.has_icon(icon))
            .unwrap_or(icons[0]);
        stack.add_titled_with_icon(&body, Some(id), &tr(label), icon);
    }

    let previous = Cell::new(None);
    let widgets = (
        navigation.downgrade(),
        switcher.downgrade(),
        stack.downgrade(),
        status.downgrade(),
    );
    app.bind_for(Surface::Full, parent, move |snapshot| {
        let (Some(navigation), Some(switcher), Some(stack), Some(status)) = (
            widgets.0.upgrade(),
            widgets.1.upgrade(),
            widgets.2.upgrade(),
            widgets.3.upgrade(),
        ) else {
            return;
        };
        let present = Kind::ALL.map(|kind| {
            snapshot
                .pointing
                .devices
                .iter()
                .flatten()
                .any(|device| device.kind == kind)
        });
        if previous.replace(Some(present)) != Some(present) {
            let selected = stack.visible_child_name();
            // Libadwaita 1.10 expects a selected page during selection changes.
            switcher.set_stack(None);
            let mut first_available = None;
            let mut selected_available = None;
            for (kind, visible) in Kind::ALL.into_iter().zip(present) {
                let (id, _, _) = tab(kind);
                if let Some(child) = stack.child_by_name(id) {
                    stack.page(&child).set_visible(visible);
                    child.set_visible(visible);
                }
                if visible {
                    first_available.get_or_insert(id);
                    if selected.as_deref() == Some(id) {
                        selected_available = Some(id);
                    }
                }
            }
            let target = selected_available.or(first_available);
            navigation.set_visible(target.is_some());
            stack.set_visible(target.is_some());
            status.set_visible(target.is_none());
            if let Some(id) = target {
                stack.set_visible_child_name(id);
                switcher.set_stack(Some(&stack));
            }
        }
        status.set_title(&tr(if snapshot.pointing.devices.is_some() {
            mark("No pointing devices connected")
        } else {
            mark("Local pointing devices are unavailable in this session")
        }));
    });
}

fn device_page(app: &Rc<App>, kind: Kind) -> gtk::Box {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 16);
    let names = gtk::Label::builder().xalign(0.0).wrap(true).build();
    names.add_css_class("dim-label");
    body.append(&names);
    let target = names.downgrade();
    app.bind_for(Surface::Full, &names, move |s| {
        if let Some(label) = target.upgrade() {
            let names = s
                .pointing
                .devices
                .iter()
                .flatten()
                .filter(|device| device.kind == kind)
                .map(|device| device.name.as_str())
                .collect::<Vec<_>>();
            label.set_label(&names.join("\n"));
        }
    });
    if kind == Kind::GraphicsTablet {
        body.append(&description(mark(
            "Stylus input is managed by the compositor.",
        )));
    } else {
        let editor = Editor::new(app, EditorTarget { kind, device: None });
        body.append(&editor.body);
        app.bind_for(Surface::Full, &body, move |s| (editor.sync)(s));
    }
    body
}

fn mouse_card(name: &str) -> gtk::FlowBoxChild {
    let graphic = gtk::Image::from_icon_name("input-mouse-symbolic");
    graphic.set_pixel_size(28);
    graphic.set_halign(gtk::Align::Center);
    graphic.add_css_class("mouse-device-icon");

    let title = gtk::Label::builder()
        .label(name)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .lines(2)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .justify(gtk::Justification::Center)
        .css_classes(["heading"])
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.append(&graphic);
    content.append(&title);

    let check = gtk::Image::from_icon_name("object-select-symbolic");
    check.set_halign(gtk::Align::End);
    check.set_valign(gtk::Align::Start);
    check.set_can_target(false);
    check.add_css_class("mouse-device-check");
    let overlay = gtk::Overlay::builder().child(&content).build();
    overlay.add_overlay(&check);

    let card = gtk::FlowBoxChild::builder()
        .child(&overlay)
        .tooltip_text(name)
        .css_classes(["mouse-device-card"])
        .build();
    card.update_property(&[gtk::accessible::Property::Label(name)]);
    card
}

fn mouse_page(app: &Rc<App>) -> gtk::Box {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 16);
    let picker = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .activate_on_single_click(true)
        .homogeneous(true)
        .min_children_per_line(1)
        .max_children_per_line(3)
        .column_spacing(10)
        .row_spacing(10)
        .build();
    picker.set_widget_name("connected-mice");
    let heading = title("Connected mice");
    let selector = gtk::Box::new(gtk::Orientation::Vertical, 10);
    selector.append(&heading);
    selector.append(&picker);
    picker.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
        heading.upcast_ref()
    ])]);
    body.append(&selector);

    let stack = gtk::Stack::builder()
        .vhomogeneous(false)
        .hhomogeneous(false)
        .build();
    body.append(&stack);

    let mice = Rc::new(RefCell::new(Vec::<(Device, Editor)>::new()));
    let syncing = Rc::new(Cell::new(false));
    let entries = Rc::downgrade(&mice);
    let target = stack.downgrade();
    let guard = syncing.clone();
    picker.connect_selected_children_changed(move |picker| {
        if !guard.get()
            && let (Some(entries), Some(stack)) = (entries.upgrade(), target.upgrade())
            && let Some(card) = picker.selected_children().first()
            && let Some((_, editor)) = entries.borrow().get(card.index() as usize)
        {
            stack.set_visible_child(&editor.body);
        }
    });

    let widgets = (selector.downgrade(), picker.downgrade(), stack.downgrade());
    let weak = Rc::downgrade(app);
    app.bind_for(Surface::Full, &body, move |snapshot| {
        let (Some(selector), Some(picker), Some(stack), Some(app)) = (
            widgets.0.upgrade(),
            widgets.1.upgrade(),
            widgets.2.upgrade(),
            weak.upgrade(),
        ) else {
            return;
        };
        let mut connected: Vec<_> = snapshot
            .pointing
            .devices
            .iter()
            .flatten()
            .filter(|device| device.kind == Kind::Mouse)
            .cloned()
            .collect();
        connected.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.connection_id.cmp(&b.connection_id))
                .then_with(|| a.profile_id.cmp(&b.profile_id))
        });
        let mut mice = mice.borrow_mut();
        if !connected.iter().eq(mice.iter().map(|(device, _)| device)) {
            let selected = picker
                .selected_children()
                .first()
                .and_then(|card| mice.get(card.index() as usize))
                .and_then(|(device, _)| device.connection_id.clone());
            syncing.set(true);
            let mut old = std::mem::take(&mut *mice);
            for device in connected {
                let editor = match old.iter().position(|(existing, _)| *existing == device) {
                    Some(index) => old.swap_remove(index).1,
                    None => {
                        let editor = Editor::new(
                            &app,
                            EditorTarget {
                                kind: Kind::Mouse,
                                device: Some(device.clone()),
                            },
                        );
                        stack.add_child(&editor.body);
                        editor
                    }
                };
                mice.push((device, editor));
            }
            for (_, editor) in old {
                stack.remove(&editor.body);
            }

            picker.remove_all();
            for (index, (device, _)) in mice.iter().enumerate() {
                let same_name = |entry: &&(Device, Editor)| entry.0.name == device.name;
                let label = if mice.iter().filter(same_name).count() > 1 {
                    let occurrence = mice[..=index].iter().filter(same_name).count();
                    format!("{} ({occurrence})", device.name)
                } else {
                    device.name.clone()
                };
                picker.append(&mouse_card(&label));
            }
            selector.set_visible(!mice.is_empty());
            if !mice.is_empty() {
                let index = selected
                    .as_ref()
                    .and_then(|id| {
                        mice.iter()
                            .position(|(device, _)| device.connection_id.as_ref() == Some(id))
                    })
                    .unwrap_or(0);
                if let Some(card) = picker.child_at_index(index as i32) {
                    picker.select_child(&card);
                    stack.set_visible_child(&mice[index].1.body);
                }
            }
            syncing.set(false);
        }
        for (_, editor) in mice.iter() {
            (editor.sync)(snapshot);
        }
    });
    body
}

#[derive(Clone)]
struct EditorTarget {
    kind: Kind,
    device: Option<Device>,
}

impl EditorTarget {
    fn mouse(&self) -> Option<MouseTarget> {
        self.device.as_ref().and_then(Device::mouse_target)
    }

    fn editable(&self, state: &State) -> bool {
        self.kind != Kind::Mouse
            || self.device.is_none()
            || self
                .mouse()
                .is_some_and(|mouse| state.mouse(&mouse).is_some())
    }

    fn supports(&self, state: &State, control: Control) -> bool {
        match &self.device {
            Some(device) => device.controls.contains(&control),
            None => available(state, self.kind, control),
        }
    }

    fn profile(&self, state: &State) -> ProfileSettings {
        state.profile(self.kind, self.mouse().as_ref())
    }

    fn change(&self, setting: Setting) -> Action {
        match self.mouse() {
            Some(mouse) => Action::SetMouse { mouse, setting },
            None => Action::SetPointing {
                kind: self.kind,
                setting,
            },
        }
    }

    fn reset(&self) -> Action {
        match self.mouse() {
            Some(mouse) => Action::ResetMouse { mouse },
            None => Action::ResetPointing { kind: self.kind },
        }
    }
}

type Sync = Box<dyn Fn(&Snapshot)>;
type Completion = Box<dyn FnOnce(&Snapshot, bool)>;

struct Writes {
    app: Weak<App>,
    target: EditorTarget,
    queue: RefCell<VecDeque<(Action, Completion)>>,
    busy: Cell<bool>,
    reset: Cell<u64>,
}

impl Writes {
    fn submit(self: &Rc<Self>, action: Action, done: impl FnOnce(&Snapshot, bool) + 'static) {
        self.queue.borrow_mut().push_back((action, Box::new(done)));
        self.advance();
    }

    fn advance(self: &Rc<Self>) {
        if self.busy.get() {
            return;
        }
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if !self.target.editable(&app.state.borrow().pointing) {
            self.queue.borrow_mut().clear();
            return;
        }
        let Some((action, done)) = self.queue.borrow_mut().pop_front() else {
            return;
        };
        self.busy.set(true);
        let writes = self.clone();
        app.execute_with_completion(action, None, move |app, success| {
            writes.busy.set(false);
            done(&app.state.borrow(), success);
            writes.advance();
        });
    }
}

struct Editor {
    body: gtk::Box,
    sync: Rc<dyn Fn(&Snapshot)>,
}

impl Editor {
    fn new(app: &Rc<App>, target: EditorTarget) -> Self {
        use Control::*;
        use Setting as Value;
        let body = gtk::Box::new(gtk::Orientation::Vertical, 16);
        let writes = Rc::new(Writes {
            app: Rc::downgrade(app),
            target,
            queue: Default::default(),
            busy: Cell::new(false),
            reset: Cell::new(0),
        });
        let kind = writes.target.kind;
        if kind == Kind::Mouse && writes.target.device.is_some() && writes.target.mouse().is_none()
        {
            body.append(&description(mark("This mouse shares the default settings because it cannot be identified separately.")));
        }
        let pointer = group(&body, "Pointer");
        let scrolling = group(&body, "Scrolling");
        let buttons = group(
            &body,
            if kind == Kind::Touchpad {
                mark("Buttons and tapping")
            } else {
                mark("Buttons")
            },
        );
        let acceleration = if matches!(kind, Kind::Mouse | Kind::Trackball) {
            &[mark("Flat"), mark("Adaptive")][..]
        } else {
            &[mark("Flat"), mark("Adaptive"), mark("Device default")][..]
        };
        let mut bindings = vec![
            choice(
                &writes,
                &pointer,
                AccelProfile,
                mark("Acceleration profile"),
                acceleration,
                move |state, target| match target.profile(state).accel_profile {
                    Some(Profile::Flat) => 0,
                    Some(Profile::Adaptive) => 1,
                    None if matches!(kind, Kind::Mouse | Kind::Trackball) => 0,
                    None => 2,
                },
                |index| {
                    Value::AccelProfile([Some(Profile::Flat), Some(Profile::Adaptive), None][index])
                },
            ),
            speed(
                &writes,
                &pointer,
                AccelSpeed,
                mark("Pointer speed"),
                (-1.0, 1.0, 0.05),
            ),
            speed(
                &writes,
                &scrolling,
                ScrollFactor,
                mark("Scroll speed"),
                (0.1, 10.0, 0.1),
            ),
            boolean(
                &writes,
                &scrolling,
                NaturalScroll,
                mark("Natural scrolling"),
                |p| p.natural_scroll,
                Value::NaturalScroll,
            ),
        ];
        type Toggle = (
            Control,
            &'static str,
            fn(&ProfileSettings) -> Option<bool>,
            fn(Option<bool>) -> Setting,
        );
        let toggles: [Toggle; 4] = [
            (
                LeftHanded,
                mark("Left-handed buttons"),
                |p| p.left_handed,
                Value::LeftHanded,
            ),
            (
                MiddleEmulation,
                mark("Middle-click emulation"),
                |p| p.middle_emulation,
                Value::MiddleEmulation,
            ),
            (Tap, mark("Tap to click"), |p| p.tap, Value::Tap),
            (
                DisableWhileTyping,
                mark("Disable while typing"),
                |p| p.disable_while_typing,
                Value::DisableWhileTyping,
            ),
        ];
        for (control, title, get, set) in toggles {
            if control.applies_to(kind) {
                bindings.push(boolean(&writes, &buttons, control, title, get, set));
            }
        }
        for (group, controls) in [
            (pointer, &[AccelProfile, AccelSpeed][..]),
            (scrolling, &[ScrollFactor, NaturalScroll][..]),
            (
                buttons,
                &[LeftHanded, MiddleEmulation, Tap, DisableWhileTyping][..],
            ),
        ] {
            let group = group.downgrade();
            let target = writes.target.clone();
            bindings.push(Box::new(move |s| {
                if let Some(group) = group.upgrade() {
                    group.set_visible(
                        controls
                            .iter()
                            .any(|control| target.supports(&s.pointing, *control)),
                    );
                }
            }));
        }
        let reset = gtk::Button::with_label(&tr("Restore Defaults"));
        reset.set_halign(gtk::Align::End);
        body.append(&reset);
        let button = reset.downgrade();
        let target = writes.target.clone();
        bindings.push(Box::new(move |s| {
            if let Some(button) = button.upgrade() {
                button.set_visible(target.editable(&s.pointing));
            }
        }));
        let sync = Rc::new(move |s: &Snapshot| {
            for binding in &bindings {
                binding(s);
            }
        });
        reset.connect_clicked({
            let sync = sync.clone();
            move |_| {
                writes.reset.set(writes.reset.get() + 1);
                writes.queue.borrow_mut().clear();
                let sync = sync.clone();
                writes.submit(writes.target.reset(), move |s, _| sync(s));
            }
        });
        Self { body, sync }
    }
}

fn choice(
    writes: &Rc<Writes>,
    group: &Group,
    control: Control,
    title: &str,
    labels: &[&str],
    get: impl Fn(&State, &EditorTarget) -> u32 + 'static,
    set: impl Fn(usize) -> Setting + 'static,
) -> Sync {
    let widget = combo_row(group, title, labels, 0);
    let guard = Rc::new(Cell::new(false));
    let target = writes.target.clone();
    let row = widget.downgrade();
    let sync = Rc::new({
        let guard = guard.clone();
        move |s: &Snapshot| {
            if let Some(row) = row.upgrade() {
                row.set_visible(target.supports(&s.pointing, control));
                row.set_sensitive(target.editable(&s.pointing));
                guard.set(true);
                row.set_selected(get(&s.pointing, &target));
                guard.set(false);
            }
        }
    });
    let count = labels.len();
    let writes = writes.clone();
    let redraw = sync.clone();
    widget.connect_selected_notify(move |widget| {
        let index = widget.selected() as usize;
        if !guard.get() && index < count {
            let sync = redraw.clone();
            writes.submit(writes.target.change(set(index)), move |s, success| {
                if !success {
                    sync(s);
                }
            });
        }
    });
    Box::new(move |s| sync(s))
}

fn boolean(
    writes: &Rc<Writes>,
    group: &Group,
    control: Control,
    title: &str,
    get: impl Fn(&ProfileSettings) -> Option<bool> + 'static,
    set: impl Fn(Option<bool>) -> Setting + 'static,
) -> Sync {
    let default = if writes.target.mouse().is_some() {
        mark("Use shared setting")
    } else {
        mark("Device default")
    };
    choice(
        writes,
        group,
        control,
        title,
        &[default, mark("Off"), mark("On")],
        move |state, target| {
            let selected = match target.mouse() {
                Some(mouse) => state.mice.get(&mouse.profile_id).and_then(&get),
                None => get(&target.profile(state)),
            };
            match selected {
                None => 0,
                Some(false) => 1,
                Some(true) => 2,
            }
        },
        move |index| set([None, Some(false), Some(true)][index]),
    )
}

fn speed(
    writes: &Rc<Writes>,
    group: &Group,
    control: Control,
    title: &str,
    (min, max, step): (f64, f64, f64),
) -> Sync {
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max, step);
    scale.set_hexpand(true);
    scale.set_width_request(106);
    scale.set_draw_value(true);
    scale.set_digits(2);
    let row = row(title, &scale);
    group.add(&row);

    let pointer = control == Control::AccelSpeed;
    let (row, widget) = (row.downgrade(), scale.downgrade());
    let guard = Rc::new(Cell::new(false));
    let serial = Rc::new(Cell::new(0));
    let draft = Rc::new(Cell::new(None::<(u64, f64)>));
    let sync = Rc::new({
        let (guard, draft, writes) = (guard.clone(), draft.clone(), writes.clone());
        move |s: &Snapshot| {
            if let (Some(row), Some(scale)) = (row.upgrade(), widget.upgrade()) {
                row.set_visible(writes.target.supports(&s.pointing, control));
                row.set_sensitive(writes.target.editable(&s.pointing));
                let profile = writes.target.profile(&s.pointing);
                let saved = if pointer {
                    profile.accel_speed.unwrap_or(0.0)
                } else {
                    profile.scroll_factor.unwrap_or(1.0)
                };
                let shown = draft
                    .get()
                    .filter(|(reset, _)| *reset == writes.reset.get())
                    .map_or(saved, |(_, value)| value);
                guard.set(true);
                scale.set_value(shown);
                guard.set(false);
            }
        }
    });
    let writes = writes.clone();
    let redraw = sync.clone();
    scale.connect_value_changed(move |scale| {
        if guard.get() {
            return;
        }
        let value = (scale.value() * 100.0).round() / 100.0;
        let version = serial.get() + 1;
        serial.set(version);
        let reset = writes.reset.get();
        draft.set(Some((reset, value)));
        let setting = if pointer {
            Setting::AccelSpeed(Some(value))
        } else {
            Setting::ScrollFactor(Some(value))
        };
        let (serial, draft, writes, sync) = (
            serial.clone(),
            draft.clone(),
            writes.clone(),
            redraw.clone(),
        );
        glib::timeout_add_local_once(std::time::Duration::from_millis(150), move || {
            if serial.get() != version || writes.reset.get() != reset {
                return;
            }
            writes.submit(writes.target.change(setting), move |s, success| {
                if serial.get() == version {
                    draft.set(None);
                    if !success {
                        sync(s);
                    }
                }
            });
        });
    });
    Box::new(move |s| sync(s))
}

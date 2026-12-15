use super::*;

pub(super) struct Navigation {
    stack: glib::WeakRef<gtk::Stack>,
    detail: gtk::Box,
    focus: RefCell<glib::WeakRef<gtk::Button>>,
}
impl Navigation {
    pub fn new(parent: &gtk::Box, list: &gtk::Box) -> Rc<Self> {
        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::SlideLeftRight)
            .transition_duration(165)
            .build();
        let detail = column();
        stack.add_named(list, Some("list"));
        stack.add_named(&detail, Some("detail"));
        parent.append(&stack);
        let nav = Rc::new(Self {
            stack: stack.downgrade(),
            detail,
            focus: Default::default(),
        });
        let keys = gtk::EventControllerKey::new();
        let n = nav.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape && n.detail.first_child().is_some() {
                n.back();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        stack.add_controller(keys);
        let n = nav.clone();
        stack.connect_unmap(move |_| n.back());
        let n = nav.clone();
        stack.connect_transition_running_notify(move |stack| {
            if !stack.is_transition_running()
                && stack.visible_child_name().as_deref() == Some("list")
            {
                clear(&n.detail);
            }
        });
        nav
    }
    pub fn back(&self) {
        if let Some(stack) = self.stack.upgrade() {
            stack.set_visible_child_name("list");
            if stack.is_mapped()
                && let Some(b) = self.focus.take().upgrade()
            {
                b.grab_focus();
            }
            if stack.is_transition_running() && stack.is_mapped() {
                return;
            }
        }
        clear(&self.detail);
    }
    fn open(self: &Rc<Self>, app: &Rc<App>, path: &str, button: &gtk::Button) {
        let Some(stack) = self.stack.upgrade() else {
            return;
        };
        self.focus.replace(button.downgrade());
        clear(&self.detail);
        let back = gtk::Button::from_icon_name("go-previous-symbolic");
        back.add_css_class("flat");
        back.set_tooltip_text(Some(&crate::widgets::tr("Back")));
        let n = Rc::downgrade(self);
        back.connect_clicked(move |_| {
            if let Some(n) = n.upgrade() {
                n.back()
            }
        });
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        header.append(&back);
        let heading = line_label();
        heading.add_css_class("heading");
        header.append(&heading);
        self.detail.append(&header);
        let body = column();
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&body)
            .build();
        self.detail.append(&scroll);
        let more = gtk::Button::with_label(&crate::widgets::tr("More Settings…"));
        let p = path.to_string();
        let weak = Rc::downgrade(app);
        more.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.open_bluetooth_device(&p)
            }
        });
        self.detail.append(&more);
        stack.set_visible_child_name("detail");
        back.grab_focus();
        let n = Rc::downgrade(self);
        bind_detail(app, &body, path, Surface::Quick, Some(heading), move || {
            if let Some(n) = n.upgrade() {
                n.back()
            }
        });
    }
}
pub(super) fn line_label() -> gtk::Label {
    gtk::Label::builder()
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .xalign(0.)
        .hexpand(true)
        .build()
}

pub(super) struct DeviceRow {
    pub root: gtk::Box,
    icon: gtk::Image,
    label: gtk::Label,
    subtitle: gtk::Box,
    connect: gtk::Button,
    last: Option<(String, String, bool, bool, bool, Vec<BatteryPart>)>,
}
impl DeviceRow {
    pub fn new(app: &Rc<App>, path: &str, nav: Option<&Rc<Navigation>>) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        root.set_height_request(66);
        root.add_css_class("bt-device");
        let button = gtk::Button::new();
        button.add_css_class("flat");
        button.set_hexpand(true);
        let h = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let icon = gtk::Image::new();
        icon.set_pixel_size(21);
        icon.set_valign(gtk::Align::Center);
        icon.add_css_class("bt-icon");
        h.append(&icon);
        let labels = column();
        labels.set_spacing(3);
        let label = line_label();
        label.add_css_class("heading");
        let subtitle = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        subtitle.add_css_class("bt-secondary");
        labels.append(&label);
        labels.append(&subtitle);
        h.append(&labels);
        h.append(&gtk::Image::from_icon_name("go-next-symbolic"));
        button.set_child(Some(&h));
        let p = path.to_owned();
        let weak = Rc::downgrade(app);
        let n = nav.map(Rc::downgrade);
        button.connect_clicked(move |b| {
            if let Some(app) = weak.upgrade() {
                if let Some(nav) = n.as_ref().and_then(|n| n.upgrade()) {
                    nav.open(&app, &p, b)
                } else {
                    show_detail(&app, &p);
                }
            }
        });
        root.append(&button);
        let connect = gtk::Button::new();
        connect.set_valign(gtk::Align::Center);
        connect.add_css_class("flat");
        let p = path.to_owned();
        let weak = Rc::downgrade(app);
        connect.connect_clicked(move |b| {
            if let Some(app) = weak.upgrade() {
                let action = app
                    .state
                    .borrow()
                    .bluetooth
                    .devices
                    .iter()
                    .find(|d| d.path == p)
                    .map(connection);
                if let Some(action) = action {
                    app.execute(action, Some(b.clone().upcast()));
                }
            }
        });
        root.append(&connect);
        Self {
            root,
            icon,
            label,
            subtitle,
            connect,
            last: None,
        }
    }
    pub fn update(&mut self, d: &BluetoothDevice) {
        let parts = d.batteries();
        let key = (
            name(d).to_owned(),
            d.icon.clone(),
            d.connected,
            d.paired,
            d.preferences.favorite,
            parts,
        );
        if self.last.as_ref() == Some(&key) {
            return;
        }
        self.label.set_text(&if d.preferences.favorite {
            format!("★  {}", name(d))
        } else {
            name(d).into()
        });
        let icon = format!("{}-symbolic", d.icon);
        self.icon.set_icon_name(Some(
            if gtk::IconTheme::for_display(&self.icon.display()).has_icon(&icon) {
                &icon
            } else {
                "bluetooth-active-symbolic"
            },
        ));
        if d.connected {
            self.icon.add_css_class("bt-connected");
        } else {
            self.icon.remove_css_class("bt-connected");
        }
        let (state, action, icon) = if d.connected {
            ("Connected", "Disconnect", "network-offline-symbolic")
        } else if d.paired {
            ("Saved", "Connect", "network-transmit-receive-symbolic")
        } else {
            ("Nearby", "Pair", "list-add-symbolic")
        };
        self.connect.set_icon_name(icon);
        self.connect.set_tooltip_text(Some(action));
        self.connect
            .update_property(&[gtk::accessible::Property::Label(&format!(
                "{action} {}",
                name(d)
            ))]);
        clear(&self.subtitle);
        if key.5.len() <= 1 {
            let l = description(state);
            l.set_wrap(false);
            self.subtitle.append(&l);
        }
        if !key.5.is_empty() {
            self.subtitle.append(&battery::group(&key.5, true));
        }
        self.last = Some(key);
    }
}

//! Settings Network page host for the self-contained kiosk sessions.
use crate::{Ui, Update, connectivity::Link, network_page, widgets};
use adw::prelude::*;
use gtk::{gio, glib};
use settings_core::{Action, Network, Result, Snapshot, Vpn, connman, network, vpn};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use uflinux_installer_core::{Language, translate};

/// Flags a label this file hands to a surface that translates it later, so the
/// message extractor still picks it up.
const fn mark(text: &str) -> &str {
    text
}

thread_local! {
    static LANGUAGE: Cell<Language> = Cell::new(Language::from_code("en"));
}

pub fn set_language(language: Language) {
    LANGUAGE.set(language);
}

pub fn tr(text: &str) -> glib::GString {
    LANGUAGE.with(|language| translate(text, language.get()).into())
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub enum Surface {
    Full,
    Quick,
}

type Binding = Box<dyn Fn(&Snapshot) -> bool>;

pub struct App {
    parent: glib::WeakRef<gtk::Window>,
    error: glib::WeakRef<gtk::Label>,
    bus: RefCell<Option<gio::DBusConnection>>,
    network: RefCell<Option<Rc<connman::Client>>>,
    vpn: RefCell<Option<Rc<vpn::Client>>>,
    pub state: RefCell<Snapshot>,
    bindings: RefCell<Vec<Binding>>,
    updates: async_channel::Sender<Update>,
    connecting: Cell<u32>,
    reported_attempt: Cell<bool>,
    active: Cell<bool>,
    auth_id: Cell<Option<u64>>,
    pub quick_auth: RefCell<Option<gtk::Box>>,
    pub auth_window: RefCell<Option<widgets::Dialog>>,
}

impl App {
    pub fn new(ui: &Ui) -> Rc<Self> {
        let installer = ui.borrow();
        let app = Rc::new(Self {
            parent: installer.window.clone().upcast::<gtk::Window>().downgrade(),
            error: installer.error.downgrade(),
            bus: RefCell::default(),
            network: RefCell::default(),
            vpn: RefCell::default(),
            state: RefCell::default(),
            bindings: RefCell::default(),
            updates: installer.sender.clone(),
            connecting: Cell::new(0),
            reported_attempt: Cell::new(false),
            active: Cell::new(false),
            auth_id: Cell::default(),
            quick_auth: RefCell::default(),
            auth_window: RefCell::default(),
        });
        let owner = Rc::downgrade(&app);
        glib::spawn_future_local(async move {
            let Ok(bus) = gio::bus_get_future(gio::BusType::System).await else {
                if let Some(app) = owner.upgrade() {
                    app.error(mark("Network unavailable"));
                }
                return;
            };
            let Some(app) = owner.upgrade() else { return };
            app.bus.replace(Some(bus.clone()));
            drop(app);
            let weak = owner.clone();
            let client = connman::Client::new(
                &bus,
                Rc::new(move |network| {
                    let Some(app) = weak.upgrade() else { return };
                    let link = Link::from(&network);
                    app.update_network(network);
                    let _ = app.updates.try_send(Update::Link(link));
                    app.publish_attempt();
                }),
            )
            .await;
            if let Some(app) = owner.upgrade() {
                app.network.replace(client.ok());
                app.sync_auth();
            } else {
                return;
            }
            // Let the first ConnMan snapshot pick the initial tab before
            // exposing VPN, which may answer discovery sooner.
            let weak = owner.clone();
            let client = vpn::Client::new(
                &bus,
                Rc::new(move |vpn| {
                    if let Some(app) = weak.upgrade() {
                        app.update_vpn(vpn);
                    }
                }),
            )
            .await;
            if let Some(app) = owner.upgrade() {
                app.vpn.replace(client.ok());
            }
        });
        app
    }

    pub fn build(self: &Rc<Self>, parent: &gtk::Box) {
        self.active.set(true);
        let auth = gtk::Box::new(gtk::Orientation::Vertical, 12);
        auth.set_visible(false);
        self.quick_auth.replace(Some(auth.clone()));
        network_page::page(self, parent);
        parent.append(&auth);
        self.sync_auth();
    }

    pub fn leave(self: &Rc<Self>) {
        self.active.set(false);
        self.auth_id.set(None);
        self.sync_auth();
        self.bindings.borrow_mut().clear();
        self.quick_auth.take();
    }

    pub fn parent(&self) -> Option<gtk::Window> {
        self.parent.upgrade()
    }

    pub fn bind_for(
        &self,
        _surface: Surface,
        widget: &impl IsA<gtk::Widget>,
        callback: impl Fn(&Snapshot) + 'static,
    ) {
        // Snapshot callbacks can add bindings while they build a new tab.
        callback(&self.state.borrow());
        let target = widget.as_ref().downgrade();
        self.bindings.borrow_mut().push(Box::new(move |snapshot| {
            if target.upgrade().is_none() {
                return false;
            }
            callback(snapshot);
            true
        }));
    }

    pub fn error(&self, message: &str) {
        if self.active.get()
            && let Some(label) = self.error.upgrade()
        {
            label.set_text(&tr(settings_core::bus::error_message(message)));
        }
    }

    pub async fn network_request(&self, action: Action) -> Result<serde_json::Value> {
        let bus = self.bus.borrow().clone().ok_or("Network unavailable")?;
        let connman = self.network.borrow().clone();
        let vpn = self.vpn.borrow().clone();
        network::execute(&bus, connman.as_deref(), vpn.as_deref(), &action).await
    }

    pub fn execute(self: &Rc<Self>, action: Action, button: Option<gtk::Widget>) {
        if !self.active.get() && !matches!(action, Action::AuthCancel { .. }) {
            return;
        }
        if let Some(button) = &button {
            button.set_sensitive(false);
        }
        let connecting = matches!(
            action,
            Action::Connect { .. } | Action::ConnectHidden { .. }
        );
        if connecting {
            self.connecting.set(self.connecting.get() + 1);
            self.publish_attempt();
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(app) = weak.upgrade() else { return };
            if !app.active.get() && !matches!(action, Action::AuthCancel { .. }) {
                if connecting {
                    app.end_connect();
                }
                return;
            }
            app.error("");
            let result = app.network_request(action).await;
            if connecting {
                app.end_connect();
            }
            if let Some(button) = button {
                button.set_sensitive(true);
            }
            if let Err(message) = result {
                app.error(&message);
            }
        });
    }

    fn end_connect(&self) {
        self.connecting.set(self.connecting.get() - 1);
        self.publish_attempt();
    }

    fn publish_attempt(&self) {
        let pending =
            self.connecting.get() != 0 || self.state.borrow().network.authentication.is_some();
        if self.reported_attempt.replace(pending) != pending {
            let _ = self.updates.try_send(Update::ConnectAttempt(pending));
        }
    }

    fn publish(&self) {
        let mut previous = self.bindings.take();
        previous.retain(|callback| callback(&self.state.borrow()));
        self.bindings.borrow_mut().extend(previous);
    }

    fn update_network(self: &Rc<Self>, network: Network) {
        self.state.borrow_mut().network = network;
        self.publish();
        self.sync_auth();
    }

    fn update_vpn(&self, vpn: Vpn) {
        self.state.borrow_mut().vpn = vpn;
        self.publish();
    }

    fn sync_auth(self: &Rc<Self>) {
        let request = self.state.borrow().network.authentication.clone();
        let id = request.as_ref().map(|request| request.id);
        if !self.active.get() {
            if let Some(id) = id
                && self.network.borrow().is_some()
                && self.auth_id.replace(Some(id)) != Some(id)
            {
                self.execute(Action::AuthCancel { id }, None);
            }
            return;
        }
        if self.auth_id.replace(id) == id {
            return;
        }
        if let Some(area) = self.quick_auth.borrow().as_ref() {
            widgets::clear(area);
            area.set_visible(id.is_some());
        }
        if let Some(request) = request {
            network_page::authentication(self, request);
        }
    }
}

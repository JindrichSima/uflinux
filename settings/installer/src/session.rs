//! Shared controls for the live installer and the first-boot Cage session.
use super::*;

pub(super) fn power(state: &Installer) {
    let s = &state.setup;
    let tr = |key| translate(key, state.wizard.language);
    s.power.set_sensitive(!state.runs);
    s.power.set_tooltip_text(Some(&tr(mark("Power"))));
    let menu = power_actions(state, false);
    s.power
        .set_popover(Some(&gtk::Popover::builder().child(&menu).build()));
}

pub(super) fn power_actions(state: &Installer, complete: bool) -> gtk::Box {
    let language = state.wizard.language;
    let group = gtk::Box::new(gtk::Orientation::Vertical, 8);
    group.set_halign(if complete {
        gtk::Align::Center
    } else {
        gtk::Align::Fill
    });
    let restart = settings_core::power::SESSION_RESTART;
    let restart = if complete {
        (install_msg("Restart now"), restart.1, restart.2)
    } else {
        restart
    };
    for (title, icon, verb) in [restart, settings_core::power::SESSION_SHUTDOWN] {
        let text = translate(title, language);
        let window = state.window.downgrade();
        let button = gtk::Button::builder()
            .child(
                &adw::ButtonContent::builder()
                    .icon_name(icon)
                    .label(&text)
                    .build(),
            )
            .build();
        button.update_property(&[gtk::accessible::Property::Label(&text)]);
        button.add_css_class(if complete { "suggested-action" } else { "flat" });
        if complete {
            button.add_css_class("pill");
        }
        button.connect_clicked(move |button| {
            button.set_sensitive(false);
            let window = window.clone();
            let weak = button.downgrade();
            glib::MainContext::default().spawn_local(async move {
                let result = settings_core::power::session_action(verb).await;
                if let Some(button) = weak.upgrade() {
                    button.set_sensitive(true);
                }
                if let (Err(e), Some(window)) = (result, window.upgrade()) {
                    let dialog = adw::AlertDialog::builder()
                        .heading(translate(title, language))
                        .body(&e)
                        .body_use_markup(false)
                        .build();
                    dialog.add_response("ok", &translate(CONTINUE, language));
                    dialog.present(Some(&window));
                }
            });
        });
        group.append(&button);
    }
    group
}

pub(super) fn network(ui: &Ui, page: &gtk::Box) {
    let existing = ui.borrow().setup.network_view.clone();
    if let Some(view) = existing {
        page.append(&view);
        refresh_network_notice(ui);
        return;
    }
    let app = network_app(ui);
    let view = widgets::column();
    view.add_css_class("setup-network");
    app.build(&view);
    let notice = widgets::column();
    view.append(&notice);
    page.append(&view);
    {
        let mut state = ui.borrow_mut();
        state.setup.network_view = Some(view);
        state.setup.network_notice = Some(notice);
    }
    refresh_network_notice(ui);
}

pub(super) fn network_app(ui: &Ui) -> Rc<app::App> {
    let existing = ui.borrow().setup.network.clone();
    existing.unwrap_or_else(|| {
        let app = app::App::new(ui);
        ui.borrow_mut().setup.network = Some(app.clone());
        app
    })
}

fn refresh_network_notice(ui: &Ui) {
    let notice = ui.borrow().setup.network_notice.clone();
    if let Some(notice) = notice {
        widgets::clear(&notice);
        software::notice(ui, &notice);
    }
}

pub(super) fn desktop_network(ui: &Ui) {
    if let Err(error) = gtk::gio::Subprocess::newv(
        &["/usr/bin/uflinux-settings", "--page", "network"].map(std::ffi::OsStr::new),
        gtk::gio::SubprocessFlags::NONE,
    ) {
        ui.borrow().error.set_text(error.message());
    }
}

// The network page is a graphical live-session detour. Keep disk step 3
// and all other IDs stable for the text installer and the backend.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ConnectionPage {
    BeforeStorage,
    Detour,
}

pub(super) fn open_network_setup(ui: &Ui) {
    if ui.borrow().embedded_network() {
        connect(ui, ConnectionPage::Detour);
    } else {
        desktop_network(ui);
    }
}

pub(super) fn connect(ui: &Ui, page: ConnectionPage) {
    {
        let mut state = ui.borrow_mut();
        if state.runs || !state.embedded_network() || state.on_network() {
            return;
        }
        if page == ConnectionPage::BeforeStorage {
            state.wizard.step = 3;
        }
        state.connection_page = Some(page);
    }
    software::probe(ui);
    render(ui);
}

pub(super) fn leave_network(state: &mut Installer) {
    if let Some(app) = &state.setup.network {
        app.leave();
    }
    state.setup.network_view.take();
    state.setup.network_notice.take();
}

pub(super) fn return_from_network(ui: &Ui, back: bool) -> bool {
    let mut state = ui.borrow_mut();
    let Some(page) = state.connection_page.take() else {
        return false;
    };
    leave_network(&mut state);
    if page == ConnectionPage::BeforeStorage && back {
        state.wizard.previous();
    }
    drop(state);
    software::probe(ui);
    render(ui);
    true
}

pub(super) fn desktop(ui: &Ui) {
    let state = ui.borrow();
    if state.runs {
        return;
    }
    let window = state.window.clone();
    if let Some(dir) = &state.live {
        let result = live::save_preferences(&state.wizard)
            .and_then(|_| std::fs::write(dir.join("desktop"), b"ready").map_err(|e| e.to_string()));
        if let Err(e) = result {
            state.error.set_text(&e);
            state.footer.set_visible(true);
            return;
        }
        drop(state);
        window.destroy();
    } else {
        drop(state);
        window.close();
    }
}

pub(super) fn first_frame(window: &adw::ApplicationWindow, dir: Option<std::path::PathBuf>) {
    // By the second tick the first GTK frame has been submitted to Cage.
    let first = std::cell::Cell::new(true);
    window.add_tick_callback(move |_, _| {
        if first.take() {
            return glib::ControlFlow::Continue;
        }
        let owner = if dir.is_some() { "installer" } else { "setup" };
        let _ = std::fs::write("/run/uflinux-first-frame", owner);
        if let Some(dir) = &dir {
            let _ = std::fs::write(dir.join("painted"), b"ready");
        }
        glib::ControlFlow::Break
    });
}

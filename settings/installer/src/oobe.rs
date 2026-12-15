use super::*;

#[derive(Default)]
pub(super) struct Setup {
    pub lock: Option<std::fs::File>,
    pub keyboard: bool,
    pub done: bool,
    pub network: Network,
    pub client: Option<NetworkSender>,
    pub dots: gtk::Box,
    pub power: gtk::MenuButton,
    pub stack: gtk::Stack,
    pub last_page: Option<usize>,
}

pub(super) fn shell(window: &adw::ApplicationWindow, content: &gtk::Box, setup: &Setup) {
    window.set_decorated(false);
    window.fullscreen();
    let background = gtk::Box::new(gtk::Orientation::Vertical, 0);
    background.add_css_class("setup-background");
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
    panel.add_css_class("setup-panel");
    let top = gtk::CenterBox::new();
    top.add_css_class("setup-header");
    let brand = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let logo = gtk::Image::from_icon_name("uflinux");
    logo.set_pixel_size(24);
    brand.append(&logo);
    brand.append(
        &gtk::Label::builder()
            .label("UFlinux")
            .css_classes(["heading"])
            .build(),
    );
    top.set_start_widget(Some(&brand));
    setup.dots.set_spacing(6);
    setup.dots.set_valign(gtk::Align::Center);
    top.set_center_widget(Some(&setup.dots));
    setup.power.set_icon_name("system-shutdown-symbolic");
    setup.power.add_css_class("flat");
    top.set_end_widget(Some(&setup.power));
    panel.append(&top);
    panel.append(content);
    let horizontal = adw::Clamp::builder()
        .maximum_size(740)
        .tightening_threshold(640)
        .child(&panel)
        .build();
    let vertical = adw::Clamp::builder()
        .orientation(gtk::Orientation::Vertical)
        .maximum_size(690)
        .tightening_threshold(540)
        .vexpand(true)
        .margin_top(14)
        .margin_bottom(14)
        .margin_start(14)
        .margin_end(14)
        .child(&horizontal)
        .build();
    background.append(&vertical);
    window.set_content(Some(&background));
}

pub(super) fn navigation(state: &Installer) {
    let w = &state.wizard;
    let s = &state.setup;
    let tr = |key| translate(key, w.language);
    state.window.set_title(Some(&tr(mark("UFlinux Setup"))));
    state.footer.set_visible(w.step != 7 || s.done);
    state.back.set_visible(w.step > 0 && w.step < 7);
    state.back.set_label(&tr("Back"));
    state.next.set_label(&tr(match w.step {
        6 => APPLY,
        7 => START,
        3 if !w.software.connected => mark("Continue offline"),
        _ => CONTINUE,
    }));
    state
        .next
        .set_sensitive(!state.runs && (w.step != 6 || !state.network_busy));
    let current = index(state);
    while let Some(dot) = s.dots.first_child() {
        s.dots.remove(&dot);
    }
    for i in 0..9 {
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("setup-dot");
        if i <= current {
            dot.add_css_class("filled");
        }
        if i == current {
            dot.add_css_class("current");
        }
        s.dots.append(&dot);
    }
    s.dots
        .update_property(&[gtk::accessible::Property::Label(&format!(
            "{} / 9",
            current + 1
        ))]);
    session::power(state);
}

fn index(state: &Installer) -> usize {
    match state.wizard.step {
        0 => 0,
        1 if !state.setup.keyboard => 1,
        step => step + 1,
    }
}

pub(super) fn page(state: &mut Installer) {
    let current = index(state);
    let s = &mut state.setup;
    if s.last_page == Some(current) {
        return;
    }
    let old = state.page.clone();
    state.page = gtk::Box::new(gtk::Orientation::Vertical, 16);
    state.page.add_css_class("installer-page");
    state.page.set_valign(gtk::Align::Center);
    s.stack.add_child(&state.page);
    s.stack
        .set_transition_type(if s.last_page.is_some_and(|last| last > current) {
            gtk::StackTransitionType::SlideRight
        } else {
            gtk::StackTransitionType::SlideLeft
        });
    s.stack.set_visible_child(&state.page);
    if s.last_page.is_some() {
        let stack = s.stack.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(260), move || {
            stack.remove(&old)
        });
    }
    s.last_page = Some(current);
}

pub(super) fn heading(state: &Installer) {
    let tr = |key| translate(key, state.wizard.language);
    let page = &state.page;
    let (icon, title, caption) = match index(state) {
        0 => (
            "uflinux",
            mark("Welcome to UFlinux"),
            mark("Choose your language to get started."),
        ),
        1 => (
            "web-browser-symbolic",
            mark("Regional formats"),
            mark("Choose how dates, times and numbers appear."),
        ),
        2 => (
            "input-keyboard-symbolic",
            mark("Keyboard layout"),
            mark("Try your keyboard before entering a password."),
        ),
        3 => ("preferences-system-time-symbolic", mark("Time zone"), ""),
        4 => (
            "network-wireless-symbolic",
            mark("Connect to a network"),
            mark("Connect now to download apps, or continue offline."),
        ),
        5 => (
            "avatar-default-symbolic",
            mark("Create your account"),
            mark("Use at least eight characters for your password."),
        ),
        6 => (
            "view-app-grid-symbolic",
            mark("Software suites"),
            mark("Choose the apps you want. You can always add more later."),
        ),
        7 => (
            "object-select-symbolic",
            mark("Review your choices"),
            mark("Select a setting to change it."),
        ),
        _ if state.setup.done => (
            "object-select-symbolic",
            mark("You're all set"),
            mark("Your UFlinux desktop is ready."),
        ),
        _ => (
            "preferences-system-symbolic",
            mark("Getting ready"),
            mark("Keep your computer powered on until setup finishes."),
        ),
    };
    if index(state) != 3 {
        let image = gtk::Image::from_icon_name(icon);
        image.set_pixel_size(if index(state) == 0 { 92 } else { 36 });
        if index(state) != 0 {
            image.add_css_class("accent");
        }
        page.append(&image);
    }
    let heading = gtk::Label::builder()
        .label(tr(title))
        .wrap(true)
        .justify(gtk::Justification::Center)
        .css_classes(["title-1"])
        .build();
    page.append(&heading);
    if !caption.is_empty() {
        page.append(
            &gtk::Label::builder()
                .label(tr(caption))
                .wrap(true)
                .justify(gtk::Justification::Center)
                .css_classes(["dim-label"])
                .build(),
        );
    }
}

pub(super) fn review(ui: &Ui, summary: &adw::PreferencesGroup, rows: Vec<(String, String)>) {
    // Match the shared personal summary: language, region, layout, zone, account, apps.
    for ((title, value), (step, keyboard)) in rows.into_iter().zip([
        (0, false),
        (1, false),
        (1, true),
        (2, false),
        (4, false),
        (5, false),
    ]) {
        let row = adw::ActionRow::builder()
            .title(title)
            .subtitle(value)
            .use_markup(false)
            .activatable(true)
            .build();
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let weak = Rc::downgrade(ui);
        row.connect_activated(move |_| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            {
                let mut state = ui.borrow_mut();
                state.wizard.step = step;
                state.setup.keyboard = keyboard;
            }
            if step == 5 {
                software::probe(&ui);
            }
            render(&ui);
        });
        summary.add(&row);
    }
}

pub(super) fn sign_in(ui: &Ui) {
    let mut state = ui.borrow_mut();
    state.next.set_sensitive(false);
    let user = state.wizard.account.user.clone();
    let password = std::mem::take(&mut state.wizard.account.password);
    let sender = state.sender.clone();
    std::thread::spawn(move || {
        let _ = sender.send_blocking(Update::SignedIn(open_desktop(&user, &password).is_ok()));
    });
}

// Relaunch the private Cage session when the keymap changes, before the
// owner types Wi-Fi or account credentials. Never carry input fields across.
pub(super) fn resume(state: &mut Installer) {
    let (Ok(language), Ok(region), Ok(layout), Ok(variant)) = (
        std::env::var("UFLINUX_SETUP_LANGUAGE"),
        std::env::var("UFLINUX_SETUP_REGION"),
        std::env::var("XKB_DEFAULT_LAYOUT"),
        std::env::var("XKB_DEFAULT_VARIANT"),
    ) else {
        return;
    };
    let p = Preferences {
        locale: language,
        region,
        keyboard: layout,
        variant,
    };
    if !p.validate() {
        return;
    }
    let Ok(lock) = claim() else {
        return;
    };
    state.setup.lock = Some(lock);
    state.setup.keyboard = true;
    let w = &mut state.wizard;
    w.select(Kind::Display, &p.locale);
    w.select(Kind::Region, &p.region);
    w.select(Kind::Keyboard, &p.keyboard_id());
    w.reached = 1;
    w.step = 1;
}

#[path = "../../shared/locale_ui.rs"]
mod locale_ui;
mod software;
use adw::prelude::*;
use gtk::glib;
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
use uflinux_installer_core::*;

type Ui = Rc<RefCell<Installer>>;
enum Update {
    Disks(Result<Discovery, String>),
    Phase(Event),
    Network(Software),
    Sizes(Sizes),
    Logs,
    Finished(Result<(), String>),
    ZoneTime(String, String),
}

struct Installer {
    wizard: Wizard,
    window: adw::ApplicationWindow,
    sidebar: gtk::Box,
    page: gtk::Box,
    scroll: gtk::ScrolledWindow,
    back: gtk::Button,
    next: gtk::Button,
    footer: gtk::Box,
    error: gtk::Label,
    phase: gtk::Label,
    network_busy: bool,
    sizing: bool,
    bar: gtk::ProgressBar,
    detail: gtk::Label,
    stages: gtk::Label,
    skipped: Vec<String>,
    reply: Option<std::sync::mpsc::Sender<bool>>,
    log: gtk::TextBuffer,
    loading: bool,
    runs: bool,
    sender: async_channel::Sender<Update>,
    pending_logs: std::sync::Arc<std::sync::Mutex<VecDeque<String>>>,
    zone_time: Option<gtk::Label>,
}

fn label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .build()
}

fn group(page: &gtk::Box) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    page.append(&group);
    group
}

fn text_row(group: &adw::PreferencesGroup, title: &str, subtitle: &str) {
    group.add(
        &adw::ActionRow::builder()
            .title(title)
            .subtitle(subtitle)
            .use_markup(false)
            .subtitle_selectable(true)
            .build(),
    );
}

fn choice(
    group: &adw::PreferencesGroup,
    title: &str,
    options: Vec<(String, String)>,
    selected: &str,
    cb: impl Fn(String) + 'static,
) {
    let labels: Vec<_> = options.iter().map(|(_, label)| label.as_str()).collect();
    let model = gtk::StringList::new(&labels);
    let row = adw::ComboRow::builder().title(title).model(&model).build();
    row.set_selected(
        options
            .iter()
            .position(|(id, _)| id == selected)
            .map_or(gtk::INVALID_LIST_POSITION, |i| i as u32),
    );
    row.connect_selected_notify(move |row| {
        if let Some((id, _)) = options.get(row.selected() as usize) {
            cb(id.clone());
        }
    });
    group.add(&row);
}

fn action(page: &gtk::Box, title: &str, callback: impl Fn() + 'static) -> gtk::Button {
    let button = gtk::Button::with_label(title);
    button.set_halign(gtk::Align::Start);
    button.connect_clicked(move |_| callback());
    page.append(&button);
    button
}

fn edit(ui: &Ui, step: usize, apply: impl FnOnce(&mut Wizard)) {
    let repaint_navigation = {
        let mut state = ui.borrow_mut();
        let before = (state.wizard.reached, state.wizard.language);
        apply(&mut state.wizard);
        state.wizard.edit(step);
        if !state.error.text().is_empty() {
            state.error.set_text("");
        }
        before != (state.wizard.reached, state.wizard.language)
    };
    if repaint_navigation {
        navigation(ui);
    }
}

fn navigation(ui: &Ui) {
    let state = ui.borrow();
    let w = &state.wizard;
    let tr = |key: &str| translate(key, w.language);
    while let Some(child) = state.sidebar.first_child() {
        state.sidebar.remove(&child);
    }
    for (i, title) in STEPS.iter().enumerate() {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let icon = gtk::Image::from_icon_name(if i < w.step {
            "object-select-symbolic"
        } else if i == w.step {
            "media-playback-start-symbolic"
        } else {
            "pan-end-symbolic"
        });
        row.append(&icon);
        row.append(&label(&tr(title)));
        row.add_css_class("installer-step");
        if i == w.step {
            row.add_css_class("installer-current");
        }
        if i > w.reached || i == w.step || w.step == 7 {
            state.sidebar.append(&row);
            continue;
        }
        let button = gtk::Button::builder().child(&row).build();
        button.add_css_class("flat");
        let link = Rc::downgrade(ui);
        button.connect_clicked(move |_| {
            let Some(ui) = link.upgrade() else {
                return;
            };
            if ui.borrow().wizard.step != i {
                ui.borrow_mut().wizard.step = i;
                if matches!(i, 0 | 5 | 6) {
                    software::probe(&ui);
                }
                render(&ui);
            }
        });
        state.sidebar.append(&button);
    }
    state.window.set_title(Some(&tr("Install UFlinux")));
    state.back.set_label(&tr("Back"));
    state.back.set_visible(w.step > 0 && w.step < 7);
    state.next.set_label(&tr(if w.step == 6 {
        mark("Install")
    } else {
        mark("Next")
    }));
    state.next.set_visible((1..7).contains(&w.step));
    state.next.set_sensitive(w.step != 6 || !state.network_busy);
    state.footer.set_visible(w.step != 0);
}

fn refresh(ui: &Ui) {
    {
        let mut state = ui.borrow_mut();
        if state.loading {
            return;
        }
        state.loading = true;
    }
    let sender = ui.borrow().sender.clone();
    std::thread::spawn(move || {
        let _ = sender.send_blocking(Update::Disks(discover()));
    });
}

fn zone_time(sender: async_channel::Sender<Update>, zone: String) {
    std::thread::spawn(move || {
        let time = zones::local_time(&zone);
        let _ = sender.send_blocking(Update::ZoneTime(zone, time));
    });
}

fn timezone(ui: &Ui, page: &gtk::Box, language: Language) {
    let tr = |s: &str| translate(s, language);
    let map = gtk::DrawingArea::builder()
        .height_request(245)
        .hexpand(true)
        .build();
    map.add_css_class("installer-map");
    let link = Rc::downgrade(ui);
    map.set_draw_func(move |_, cr, width, height| {
        let (w, h) = (f64::from(width), f64::from(height));
        let to_screen = |x: f64, y: f64| ((x + 180.0) * w / 360.0, (90.0 - y) * h / 180.0);
        let dark = adw::StyleManager::default().is_dark();
        let base = if dark {
            (0.10, 0.16, 0.19)
        } else {
            (0.86, 0.92, 0.94)
        };
        let land = if dark {
            (0.25, 0.38, 0.41)
        } else {
            (0.60, 0.74, 0.71)
        };
        cr.set_source_rgb(base.0, base.1, base.2);
        let _ = cr.paint();
        cr.set_source_rgb(land.0, land.1, land.2);
        for ring in zones::land() {
            if let Some((first, rest)) = ring.split_first() {
                let (x, y) = to_screen(first.0, first.1);
                cr.move_to(x, y);
                for &(lon, lat) in rest {
                    let (x, y) = to_screen(lon, lat);
                    cr.line_to(x, y);
                }
                cr.close_path();
            }
        }
        let _ = cr.fill();
        if let Some(ui) = link.upgrade() {
            let state = ui.borrow();
            if let Some((lon, lat)) = zones::all()
                .iter()
                .find(|zone| zone.id == state.wizard.timezone)
                .and_then(|z| z.point)
            {
                let (x, y) = to_screen(lon, lat);
                cr.set_source_rgb(1.0, 1.0, 1.0);
                cr.arc(x, y, 7.0, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
                cr.set_source_rgb(0.13, 0.34, 0.7);
                cr.arc(x, y, 5.0, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
        }
    });
    page.append(&map);
    let summary = label(&ui.borrow().wizard.timezone);
    summary.add_css_class("heading");
    page.append(&summary);
    ui.borrow_mut().zone_time = Some(summary.clone());
    zone_time(
        ui.borrow().sender.clone(),
        ui.borrow().wizard.timezone.clone(),
    );

    let search = gtk::SearchEntry::builder()
        .placeholder_text(tr("Find a city or time zone"))
        .build();
    page.append(&search);
    let model = gtk::StringList::new(&[]);
    let selection = gtk::SingleSelection::new(Some(model.clone()));
    selection.set_autoselect(false);
    selection.set_can_unselect(true);
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, object| {
        let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let row = label("");
        row.set_margin_top(7);
        row.set_margin_bottom(7);
        row.set_margin_start(10);
        item.set_child(Some(&row));
    });
    factory.connect_bind(|_, object| {
        let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        if let (Some(row), Some(value)) = (
            item.child().and_downcast::<gtk::Label>(),
            item.item().and_downcast::<gtk::StringObject>(),
        ) {
            row.set_label(&value.string().replace('_', " "));
        }
    });
    let list = gtk::ListView::new(Some(selection.clone()), Some(factory));
    list.add_css_class("boxed-list");
    let zone_scroll = gtk::ScrolledWindow::builder()
        .min_content_height(100)
        .max_content_height(175)
        .propagate_natural_height(true)
        .child(&list)
        .build();
    page.append(&zone_scroll);
    let populate = |model: &gtk::StringList, query: &str| {
        let names = zones::search(query)
            .map(|zone| zone.id.as_str())
            .collect::<Vec<_>>();
        model.splice(0, model.n_items(), &names);
    };
    populate(&model, "");
    if let Some(i) = zones::all()
        .iter()
        .position(|z| z.id == ui.borrow().wizard.timezone)
    {
        selection.set_selected(i as u32);
    }
    search.connect_search_changed({
        let model = model.clone();
        move |entry| populate(&model, &entry.text())
    });
    let select = {
        let link = Rc::downgrade(ui);
        let map = map.clone();
        move |zone: String| {
            let Some(ui) = link.upgrade() else {
                return;
            };
            if ui.borrow().wizard.timezone == zone {
                return;
            }
            edit(&ui, 2, |w| w.timezone = zone.clone());
            summary.set_text(&zone);
            map.queue_draw();
            zone_time(ui.borrow().sender.clone(), zone);
        }
    };
    list.connect_activate({
        let select = select.clone();
        let model = model.clone();
        move |_, index| {
            if let Some(zone) = model.string(index) {
                select(zone.into());
            }
        }
    });
    list.set_single_click_activate(true);
    let gesture = gtk::GestureClick::new();
    gesture.connect_released(move |gesture, _, x, y| {
        let Some(widget) = gesture.widget() else {
            return;
        };
        if let Some(zone) = zones::nearest(
            x / f64::from(widget.width()) * 360.0 - 180.0,
            90.0 - y / f64::from(widget.height()) * 180.0,
        ) {
            select(zone.id.clone());
            if let Some(i) = (0..model.n_items())
                .find(|&i| model.string(i).is_some_and(|s| s == zone.id.as_str()))
            {
                selection.set_selected(i);
            }
        }
    });
    map.add_controller(gesture);
}

fn storage(ui: &Ui, page: &gtk::Box, language: Language) {
    let tr = |key: &str| translate(key, language);
    let regional = ui.borrow().wizard.preferences();
    let options = group(page);
    let load = ui.borrow().loading;
    action(
        page,
        &tr(if load {
            mark("Looking for disks…")
        } else {
            mark("Refresh drives")
        }),
        {
            let link = Rc::downgrade(ui);
            move || {
                if let Some(ui) = link.upgrade() {
                    refresh(&ui);
                }
            }
        },
    )
    .set_sensitive(!load);
    let flow = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .max_children_per_line(3)
        .min_children_per_line(1)
        .column_spacing(10)
        .row_spacing(10)
        .homogeneous(true)
        .build();
    page.append(&flow);
    let disks = ui.borrow().wizard.discovery.disks.clone();
    let mut previous: Option<gtk::ToggleButton> = None;
    for disk in disks {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let icon = gtk::Image::from_icon_name("drive-harddisk-symbolic");
        icon.set_pixel_size(42);
        card.append(&icon);
        let title = label(
            disk.device
                .model
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Drive"),
        );
        title.set_halign(gtk::Align::Center);
        title.add_css_class("heading");
        card.append(&title);
        let info = format!(
            "{} GiB · {}{}",
            gib(disk.device.size, regional.formats()),
            disk.device.path,
            disk.device
                .tran
                .as_ref()
                .map(|s| format!(" · {s}"))
                .unwrap_or_default()
        );
        let meta = label(&info);
        meta.set_halign(gtk::Align::Center);
        meta.add_css_class("dim-label");
        card.append(&meta);
        let button = gtk::ToggleButton::builder().child(&card).build();
        button.add_css_class("drive-card");
        if let Some(reason) = disk.unavailable {
            let message = label(&tr(&reason));
            message.add_css_class("warning");
            card.append(&message);
            button.set_sensitive(false);
        } else {
            if let Some(item) = &previous {
                button.set_group(Some(item));
            }
            previous = Some(button.clone());
            button.set_active(
                ui.borrow()
                    .wizard
                    .selected_disk()
                    .is_some_and(|selected| selected.fingerprint == disk.fingerprint),
            );
            let link = Rc::downgrade(ui);
            let path = disk.device.path;
            let fingerprint = disk.fingerprint;
            button.connect_toggled(move |button| {
                let Some(ui) = link.upgrade() else {
                    return;
                };
                if !button.is_active() {
                    let button = button.downgrade();
                    let weak = Rc::downgrade(&ui);
                    let fingerprint = fingerprint.clone();
                    glib::idle_add_local_once(move || {
                        if let (Some(button), Some(ui)) = (button.upgrade(), weak.upgrade()) {
                            let selected = ui
                                .borrow()
                                .wizard
                                .selected_disk()
                                .is_some_and(|disk| disk.fingerprint == fingerprint);
                            if selected {
                                button.set_active(true);
                            }
                        }
                    });
                    return;
                }
                edit(&ui, 3, |w| w.select_disk(path.clone(), fingerprint.clone()));
                if ui.borrow().wizard.prepared {
                    glib::idle_add_local_once(move || render(&ui));
                }
            });
        }
        flow.append(&button);
    }
    let state = ui.borrow();
    let w = &state.wizard;
    if w.discovery.disks.is_empty() && !state.loading {
        page.append(&label(&tr("No available disks found.")));
    }
    let link = Rc::downgrade(ui);
    choice(
        &options,
        &tr("Installation method"),
        vec![
            ("erase".into(), tr("Erase disk and install UFlinux")),
            ("prepared".into(), tr("Use prepared partitions")),
        ],
        if w.prepared { "prepared" } else { "erase" },
        move |value| {
            if let Some(ui) = link.upgrade() {
                edit(&ui, 3, |w| w.prepared = value == "prepared");
                glib::idle_add_local_once(move || render(&ui));
            }
        },
    );
    if w.prepared {
        for (root, title, value) in [
            (true, mark("Root partition"), &w.root),
            (false, mark("Boot partition"), &w.boot),
        ] {
            let partitions = w
                .selected_disk()
                .map(|disk| w.discovery.partitions(disk, root))
                .unwrap_or_default();
            let link = Rc::downgrade(ui);
            choice(
                &options,
                &tr(title),
                partitions
                    .into_iter()
                    .map(|p| {
                        (
                            p.path.clone(),
                            format!(
                                "{} · {} · {} GiB",
                                p.path,
                                p.fstype.as_deref().unwrap_or(""),
                                gib(p.size, regional.formats())
                            ),
                        )
                    })
                    .collect(),
                value,
                move |value| {
                    if let Some(ui) = link.upgrade() {
                        edit(
                            &ui,
                            3,
                            |w| if root { w.root = value } else { w.boot = value },
                        );
                    }
                },
            );
        }
    } else {
        let link = Rc::downgrade(ui);
        choice(
            &options,
            &tr("Root filesystem"),
            vec![("xfs".into(), "XFS".into()), ("f2fs".into(), "F2FS".into())],
            w.filesystem.name(),
            move |value| {
                if let Some(ui) = link.upgrade() {
                    edit(&ui, 3, |w| {
                        w.filesystem = if value == "f2fs" {
                            Filesystem::F2fs
                        } else {
                            Filesystem::Xfs
                        }
                    });
                }
            },
        );
    }
}

fn locale_choice(ui: &Ui, page: &gtk::Box, kind: Kind, language: Language) {
    let weak = Rc::downgrade(ui);
    let p = ui.borrow().wizard.preferences();
    locale_ui::row(
        page,
        kind,
        &p,
        language.locale,
        Rc::new(move |s| translate(s, language)),
        move |id| {
            if let Some(ui) = weak.upgrade() {
                edit(&ui, if kind == Kind::Display { 0 } else { 1 }, |w| {
                    w.select(kind, &id)
                });
                glib::idle_add_local_once(move || render(&ui));
            }
        },
    );
}

fn render(ui: &Ui) {
    let (page, step, language) = {
        let mut state = ui.borrow_mut();
        while let Some(child) = state.page.first_child() {
            state.page.remove(&child);
        }
        state.scroll.vadjustment().set_value(0.0);
        state.error.set_text("");
        state.zone_time = None;
        (state.page.clone(), state.wizard.step, state.wizard.language)
    };
    navigation(ui);
    let tr = |key: &str| translate(key, language);
    let headline = label(&tr(if step == 0 {
        mark("Welcome to UFlinux")
    } else {
        STEPS[step]
    }));
    headline.add_css_class("title-1");
    page.append(&headline);
    match step {
        0 => {
            locale_choice(ui, &page, Kind::Display, language);
            if language.fallback("uflinux-installer") {
                page.append(&label(&tr(
                    "The installer will use English. Your selected language will be installed.",
                )));
            }
            let choices = gtk::FlowBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .homogeneous(true)
                .max_children_per_line(2)
                .column_spacing(14)
                .row_spacing(14)
                .build();
            for (install, title, description, icon) in [
                (
                    false,
                    mark("Try UFlinux"),
                    mark("Explore the live desktop without installing UFlinux."),
                    "video-display-symbolic",
                ),
                (
                    true,
                    mark("Install UFlinux"),
                    mark("Choose how to install UFlinux on this computer."),
                    "drive-harddisk-symbolic",
                ),
            ] {
                let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
                let image = gtk::Image::from_icon_name(icon);
                image.set_pixel_size(40);
                card.append(&image);
                let heading = gtk::Label::new(Some(&tr(title)));
                heading.add_css_class("title-3");
                card.append(&heading);
                let description = gtk::Label::builder()
                    .label(tr(description))
                    .wrap(true)
                    .max_width_chars(27)
                    .justify(gtk::Justification::Center)
                    .build();
                description.add_css_class("welcome-description");
                card.append(&description);
                let button = gtk::Button::builder().child(&card).build();
                button.update_property(&[gtk::accessible::Property::Label(&tr(title))]);
                button.add_css_class("welcome-choice");
                if install {
                    button.add_css_class("suggested-action");
                }
                let link = Rc::downgrade(ui);
                button.connect_clicked(move |_| {
                    let Some(ui) = link.upgrade() else {
                        return;
                    };
                    if install {
                        advance(&ui);
                    } else {
                        let window = ui.borrow().window.clone();
                        window.close();
                    }
                });
                choices.append(&button);
            }
            page.append(&choices);
            software::notice(ui, &page);
        }
        1 => {
            locale_choice(ui, &page, Kind::Region, language);
            let p = ui.borrow().wizard.preferences();
            let translate: locale_ui::Translate = Rc::new(move |s| translate(s, language));
            locale_ui::preview(&page, p.formats(), &translate);
            locale_choice(ui, &page, Kind::Keyboard, language);
        }
        2 => timezone(ui, &page, language),
        3 => storage(ui, &page, language),
        4 => {
            let form = group(&page);
            let state = ui.borrow();
            let account = &state.wizard.account;
            for (i, (title, value)) in [
                (mark("Your name"), &account.name),
                (mark("Username"), &account.user),
                (mark("Computer name"), &account.hostname),
                (mark("Password"), &account.password),
                (mark("Repeat password"), &state.wizard.repeat),
            ]
            .into_iter()
            .enumerate()
            {
                let link = Rc::downgrade(ui);
                let changed = move |value| {
                    if let Some(ui) = link.upgrade() {
                        edit(&ui, 4, |w| match i {
                            0 => w.account.name = value,
                            1 => w.account.user = value,
                            2 => w.account.hostname = value,
                            3 => w.account.password = value,
                            _ => w.repeat = value,
                        });
                    }
                };
                if i < 3 {
                    let row = adw::EntryRow::builder()
                        .title(tr(title))
                        .text(value)
                        .build();
                    row.connect_changed(move |row| changed(row.text().into()));
                    form.add(&row);
                } else {
                    let row = adw::PasswordEntryRow::builder()
                        .title(tr(title))
                        .text(value)
                        .build();
                    row.connect_changed(move |row| changed(row.text().into()));
                    form.add(&row);
                }
            }
        }
        5 => software::cards(ui, &page),
        6 => {
            software::notice(ui, &page);
            let state = ui.borrow();
            let summary = group(&page);
            if let Ok(rows) = state.wizard.review() {
                for (title, value) in rows {
                    text_row(&summary, &title, &value);
                }
            }
            let warning = label(&tr(if state.wizard.prepared {
                mark("Boot files and bootloader sectors may be replaced.")
            } else {
                mark("All data on the selected disk will be erased.")
            }));
            warning.add_css_class("warning");
            page.append(&warning);
            let acknowledge =
                gtk::CheckButton::with_label(&tr("I understand the listed disk changes"));
            acknowledge.set_active(state.wizard.acknowledgement);
            let link = Rc::downgrade(ui);
            acknowledge.connect_toggled(move |button| {
                if let Some(ui) = link.upgrade() {
                    ui.borrow_mut().wizard.acknowledgement = button.is_active();
                }
            });
            page.append(&acknowledge);
        }
        _ => {
            let state = ui.borrow();
            if state.phase.parent().is_none() {
                page.append(&state.phase);
            }
            state.bar.add_css_class("install-progress");
            state.stages.add_css_class("install-stages");
            state.detail.add_css_class("dim-label");
            page.append(&state.bar);
            page.append(&state.detail);
            page.append(&state.stages);
            if !state.skipped.is_empty() {
                let warning = label(&format!("{} · {}", tr(SKIPPED), state.skipped.join(", ")));
                warning.add_css_class("warning");
                page.append(&warning);
            }
            let log = gtk::TextView::builder()
                .buffer(&state.log)
                .editable(false)
                .cursor_visible(false)
                .monospace(true)
                .build();
            let details = gtk::Expander::builder()
                .label(tr("Installation details"))
                .child(
                    &gtk::ScrolledWindow::builder()
                        .min_content_height(180)
                        .child(&log)
                        .build(),
                )
                .build();
            page.append(&details);
        }
    }
}

fn advance(ui: &Ui) {
    let request = {
        let mut state = ui.borrow_mut();
        if state.wizard.step < 6 {
            match state.wizard.next_step() {
                Ok(()) => {
                    let refresh = matches!(state.wizard.step, 5 | 6);
                    drop(state);
                    if refresh {
                        software::probe(ui);
                    }
                    render(ui);
                }
                Err(e) => state.error.set_text(&translate(&e, state.wizard.language)),
            }
            return;
        }
        if state.wizard.step != 6 {
            return;
        }
        match state.wizard.request() {
            Ok(request) => {
                state.wizard.step = 7;
                state.wizard.account.password.clear();
                state.wizard.repeat.clear();
                state.runs = true;
                software::progress(&state, &Progress::default());
                state
                    .phase
                    .set_text(&translate(mark("Preparing storage"), state.wizard.language));
                request
            }
            Err(e) => {
                state.error.set_text(&translate(&e, state.wizard.language));
                return;
            }
        }
    };
    render(ui);
    let sender = ui.borrow().sender.clone();
    let pending = ui.borrow().pending_logs.clone();
    let (reply, replies) = std::sync::mpsc::channel();
    ui.borrow_mut().reply = Some(reply);
    std::thread::spawn(move || {
        let result = install(
            request,
            |event| {
                if event.event == "log" {
                    let mut logs = pending.lock().expect("log buffer");
                    let empty = logs.is_empty();
                    if logs.len() >= 500 {
                        logs.pop_front();
                    }
                    logs.push_back(event.message);
                    if empty {
                        let _ = sender.try_send(Update::Logs);
                    }
                } else {
                    let _ = sender.send_blocking(Update::Phase(event));
                }
            },
            replies,
        );
        let _ = sender.send_blocking(Update::Finished(result));
    });
}

fn build(app: &adw::Application) {
    let view = adw::ToolbarView::new();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    view.set_content(Some(&content));
    let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 5);
    sidebar.add_css_class("installer-sidebar");
    let sidebar_panel = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let brand = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    brand.add_css_class("installer-brand");
    let logo = gtk::Image::from_icon_name("uflinux");
    logo.set_pixel_size(34);
    brand.append(&logo);
    let name = label("UFlinux");
    name.add_css_class("title-3");
    brand.append(&name);
    sidebar_panel.append(&brand);
    sidebar_panel.add_css_class("installer-sidebar-panel");
    sidebar_panel.append(
        &gtk::ScrolledWindow::builder()
            .child(&sidebar)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build(),
    );
    let split = adw::OverlaySplitView::builder()
        .sidebar(&sidebar_panel)
        .content(&view)
        .min_sidebar_width(210.0)
        .max_sidebar_width(244.0)
        .show_sidebar(true)
        .build();
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(mark("Install UFlinux"))
        .default_width(960)
        .default_height(680)
        .content(&split)
        .build();
    let breakpoint = adw::Breakpoint::new(
        adw::BreakpointCondition::parse("max-width: 700px").expect("valid breakpoint"),
    );
    breakpoint.add_setter(&split, "collapsed", Some(&true.to_value()));
    breakpoint.add_setter(&split, "show-sidebar", Some(&false.to_value()));
    window.add_breakpoint(breakpoint);
    let header = adw::HeaderBar::new();
    let menu = gtk::ToggleButton::builder()
        .icon_name("sidebar-show-symbolic")
        .tooltip_text(mark("Steps"))
        .build();
    split
        .bind_property("show-sidebar", &menu, "active")
        .bidirectional()
        .sync_create()
        .build();
    split
        .bind_property("collapsed", &menu, "visible")
        .sync_create()
        .build();
    let compact_logo = gtk::Image::from_icon_name("uflinux");
    compact_logo.set_pixel_size(26);
    split
        .bind_property("collapsed", &compact_logo, "visible")
        .sync_create()
        .build();
    header.pack_start(&compact_logo);
    header.pack_start(&menu);
    view.add_top_bar(&header);
    let page = gtk::Box::new(gtk::Orientation::Vertical, 16);
    page.add_css_class("installer-page");
    let clamp = adw::Clamp::builder().maximum_size(880).child(&page).build();
    let scroll = gtk::ScrolledWindow::builder()
        .child(&clamp)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    content.append(&scroll);
    let footer = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    footer.add_css_class("installer-footer");
    let back = gtk::Button::with_label(mark("Back"));
    let next = gtk::Button::with_label(mark("Next"));
    next.add_css_class("suggested-action");
    let error = label("");
    error.set_hexpand(true);
    error.add_css_class("error");
    footer.append(&back);
    footer.append(&error);
    footer.append(&next);
    content.append(&footer);
    let (sender, receiver) = async_channel::unbounded();
    let ui = Rc::new(RefCell::new(Installer {
        wizard: Wizard::default(),
        window: window.clone(),
        sidebar,
        page,
        scroll,
        back: back.clone(),
        next: next.clone(),
        footer,
        error,
        phase: label(""),
        network_busy: false,
        sizing: false,
        bar: gtk::ProgressBar::builder().show_text(true).build(),
        detail: label(""),
        stages: label(""),
        skipped: Vec::new(),
        reply: None,
        log: gtk::TextBuffer::new(None),
        loading: false,
        runs: false,
        sender,
        pending_logs: Default::default(),
        zone_time: None,
    }));
    back.connect_clicked({
        let link = Rc::downgrade(&ui);
        move |_| {
            if let Some(ui) = link.upgrade() {
                let step = ui.borrow().wizard.step;
                if step > 0 && step < 7 {
                    ui.borrow_mut().wizard.step -= 1;
                    if matches!(step, 1 | 6) {
                        software::probe(&ui);
                    }
                    render(&ui);
                }
            }
        }
    });
    next.connect_clicked({
        let link = Rc::downgrade(&ui);
        move |_| {
            if let Some(ui) = link.upgrade() {
                advance(&ui);
            }
        }
    });
    window.connect_close_request({
        let link = Rc::downgrade(&ui);
        move |win| {
            if let Some(ui) = link.upgrade() {
                let state = ui.borrow();
                if state.runs {
                    win.set_visible(false);
                    return glib::Propagation::Stop;
                }
                state.sender.close();
            }
            glib::Propagation::Proceed
        }
    });
    let status = Rc::downgrade(&ui);
    window.connect_destroy(move |_| {
        if let Some(ui) = status.upgrade() {
            ui.borrow().sender.close();
        }
    });
    glib::spawn_future_local({
        let ui = ui.clone();
        async move {
            while let Ok(update) = receiver.recv().await {
                match update {
                    Update::Disks(result) => {
                        let mut state = ui.borrow_mut();
                        state.loading = false;
                        let step = state.wizard.step;
                        let error = result.as_ref().err().cloned();
                        state.wizard.update_disks(result.unwrap_or_default());
                        let rerender = state.wizard.step != step || step == 3;
                        drop(state);
                        if rerender {
                            render(&ui);
                        }
                        if let Some(e) = error {
                            let state = ui.borrow();
                            state.error.set_text(&translate(&e, state.wizard.language));
                        }
                    }
                    Update::Network(status) => {
                        let mut state = ui.borrow_mut();
                        state.network_busy = false;
                        if state.wizard.step == 7 {
                            continue;
                        }
                        state.wizard.update_software(status);
                        if state.wizard.step == 5
                            && state.wizard.software.connected
                            && !state.sizing
                            && state.wizard.sizes.is_empty()
                        {
                            state.sizing = true;
                            let sender = state.sender.clone();
                            std::thread::spawn(move || {
                                let _ = sender.send_blocking(Update::Sizes(suite_sizes()));
                            });
                        }
                        let refresh = matches!(state.wizard.step, 0 | 5 | 6);
                        drop(state);
                        if refresh {
                            render(&ui);
                        }
                    }
                    Update::Sizes(sizes) => {
                        let mut state = ui.borrow_mut();
                        state.sizing = false;
                        state.wizard.sizes = sizes;
                        let refresh = state.wizard.step == 5;
                        drop(state);
                        if refresh {
                            render(&ui);
                        }
                    }
                    Update::Phase(event) => {
                        let mut state = ui.borrow_mut();
                        let language = state.wizard.language;
                        let name = software_name(&event.message, language);
                        match event.event.as_str() {
                            "retry" => {
                                let dialog = adw::AlertDialog::builder()
                                    .heading(translate(FAILED, language))
                                    .body(name)
                                    .build();
                                dialog.add_response("skip", &translate(SKIP, language));
                                dialog.add_response("retry", &translate(RETRY, language));
                                dialog.set_close_response("skip");
                                dialog.set_default_response(Some("retry"));
                                let reply = state.reply.clone();
                                dialog.connect_response(None, move |_, answer| {
                                    if let Some(tx) = &reply {
                                        let _ = tx.send(answer == "retry");
                                    }
                                });
                                state.window.present();
                                dialog.present(Some(&state.window));
                            }
                            "skipped" => state.skipped.push(name),
                            "progress" => {
                                if let Some(progress) = event.progress {
                                    software::progress(&state, &progress);
                                    state
                                        .phase
                                        .set_text(&translate(STAGES[progress.stage], language));
                                }
                            }
                            _ => state.phase.set_text(&translate(&event.message, language)),
                        }
                    }
                    Update::Logs => {
                        let weak = Rc::downgrade(&ui);
                        glib::timeout_add_local_once(
                            std::time::Duration::from_millis(60),
                            move || {
                                if let Some(ui) = weak.upgrade() {
                                    let state = ui.borrow();
                                    let lines = state
                                        .pending_logs
                                        .lock()
                                        .expect("log buffer")
                                        .drain(..)
                                        .collect::<Vec<_>>();
                                    state.log.insert(
                                        &mut state.log.end_iter(),
                                        &(lines.join("\n") + "\n"),
                                    );
                                    let excess = state.log.line_count().saturating_sub(501);
                                    if excess > 0 {
                                        if let Some(mut end) = state.log.iter_at_line(excess) {
                                            state.log.delete(&mut state.log.start_iter(), &mut end);
                                        }
                                    }
                                }
                            },
                        );
                    }
                    Update::Finished(result) => {
                        let language = ui.borrow().wizard.language;
                        {
                            let mut state = ui.borrow_mut();
                            state.runs = false;
                            state.reply = None;
                            if result.is_ok() {
                                software::progress(
                                    &state,
                                    &Progress {
                                        percent: 100,
                                        ..Default::default()
                                    },
                                );
                            }
                            state.phase.set_text(&translate(
                                if result.is_ok() {
                                    mark("Installation complete")
                                } else {
                                    mark("Installation failed. The target may be incomplete.")
                                },
                                language,
                            ));
                        }
                        render(&ui);
                        let state = ui.borrow();
                        match result {
                            Err(e) => state.error.set_text(&translate(&e, language)),
                            Ok(()) => {
                                let window = state.window.downgrade();
                                action(&state.page, &translate(mark("Restart now"), language), {
                                    let weak = Rc::downgrade(&ui);
                                    move || {
                                        if let Err(e) = reboot() {
                                            if let Some(ui) = weak.upgrade() {
                                                ui.borrow().error.set_text(&e.to_string());
                                            }
                                        }
                                    }
                                })
                                .add_css_class("suggested-action");
                                action(
                                    &state.page,
                                    &translate(mark("Continue live session"), language),
                                    move || {
                                        if let Some(window) = window.upgrade() {
                                            window.close();
                                        }
                                    },
                                );
                            }
                        }
                        state.window.present();
                    }
                    Update::ZoneTime(zone, time) => {
                        let state = ui.borrow();
                        if state.wizard.timezone == zone {
                            if let Some(label) = &state.zone_time {
                                label.set_text(&format!("{zone}  ·  {time}"));
                            }
                        }
                    }
                }
            }
        }
    });
    software::probe(&ui);
    render(&ui);
    window.present();
    refresh(&ui);
    std::thread::spawn(|| {
        zones::all();
        zones::land();
    });
}

fn main() -> glib::ExitCode {
    let app = adw::Application::builder()
        .application_id("org.uflinux.Installer")
        .build();
    app.connect_startup(|_| {
        // The live session can start before the desktop portal is available.
        let style = adw::StyleManager::default();
        if let Some(schema) = gtk::gio::SettingsSchemaSource::default()
            .and_then(|source| source.lookup("org.gnome.desktop.interface", true))
            .filter(|schema| schema.has_key("color-scheme"))
        {
            gtk::gio::Settings::new_full(&schema, gtk::gio::SettingsBackend::NONE, None)
                .bind("color-scheme", &style, "color-scheme")
                .get_only()
                .mapping(|value, _| {
                    let scheme = match value.str()? {
                        "prefer-light" => adw::ColorScheme::ForceLight,
                        "prefer-dark" => adw::ColorScheme::ForceDark,
                        _ => adw::ColorScheme::PreferDark,
                    };
                    Some(scheme.to_value())
                })
                .build();
        } else {
            style.set_color_scheme(adw::ColorScheme::PreferDark);
        }
        let css = gtk::CssProvider::new();
        css.load_from_string(include_str!("installer.css"));
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &css,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    });
    app.connect_activate(|app| {
        if let Some(window) = app.windows().first() {
            window.present();
        } else {
            build(app);
        }
    });
    app.run()
}

const fn mark(s: &str) -> &str {
    s
}

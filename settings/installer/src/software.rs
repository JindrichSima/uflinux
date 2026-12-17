use super::*;

pub(super) fn probe(ui: &Ui) {
    let sender = {
        let mut state = ui.borrow_mut();
        if state.network_busy {
            return;
        }
        state.network_busy = true;
        state.sender.clone()
    };
    std::thread::spawn(move || {
        let _ = sender.send_blocking(Update::Network(software_status()));
    });
}

pub(super) fn notice(ui: &Ui, page: &gtk::Box) {
    let state = ui.borrow();
    let w = &state.wizard;
    let tr = |s| translate(s, w.language);
    if w.step == 0 && state.connection_page.is_none() {
        page.append(&label(&tr(NETWORK_NOTE)));
    }
    if w.software.connected && !state.network_busy {
        return;
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("connection-note");
    let icon = gtk::Image::from_icon_name("network-offline-symbolic");
    let message = label(&tr(if state.network_busy {
        CHECKING
    } else {
        OFFLINE
    }));
    message.set_hexpand(true);
    row.append(&icon);
    row.append(&message);
    if !state.network_busy {
        row.add_css_class("warning");
        let link = Rc::downgrade(ui);
        action(&row, &tr(CHECK), move || {
            if let Some(ui) = link.upgrade() {
                probe(&ui);
                if ui.borrow().setup.network_notice.is_some() {
                    navigation(&ui);
                    session::refresh_network_notice(&ui);
                } else {
                    render(&ui);
                }
            }
        });
    }
    page.append(&row);
}

pub(super) fn cards(ui: &Ui, page: &gtk::Box) {
    notice(ui, page);
    let state = ui.borrow();
    let w = &state.wizard;
    let tr = |s| translate(s, w.language);
    let summary = label(&w.software_summary());
    summary.add_css_class("dim-label");
    let grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .min_children_per_line(1)
        .max_children_per_line(2)
        .homogeneous(true)
        .column_spacing(10)
        .row_spacing(10)
        .build();
    for suite in suites(&w.discovery.arch) {
        let content = gtk::Box::new(gtk::Orientation::Vertical, 7);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        for id in suite.icons {
            let icon = gtk::Image::from_file(format!(
                "/usr/share/uflinux/{}-icons/{id}.svg",
                if setup_process() { "oobe" } else { "installer" }
            ));
            icon.set_pixel_size(28);
            icon.add_css_class("suite-icon");
            header.append(&icon);
        }
        let tick = gtk::Image::new();
        tick.set_hexpand(true);
        tick.set_halign(gtk::Align::End);
        tick.add_css_class("accent");
        let selected = w.suites.contains(suite.id);
        header.append(&tick);
        let online = w.software.connected;
        let update_tick = move |on| {
            tick.set_icon_name(Some(if on {
                "object-select-symbolic"
            } else if online {
                "list-add-symbolic"
            } else {
                "changes-prevent-symbolic"
            }))
        };
        update_tick(selected);
        content.append(&header);
        let title = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let name = label(&tr(suite.name));
        name.add_css_class("heading");
        name.set_hexpand(true);
        title.append(&name);
        let badge = if suite.id == "gaming" {
            Some("Flatpak".into())
        } else {
            w.sizes
                .get(suite.id)
                .map(|sizes| format!("≈ {} MiB", sizes[0].div_ceil(1 << 20)))
        };
        if let Some(text) = badge {
            let badge = label(&text);
            badge.add_css_class("caption");
            badge.add_css_class("suite-badge");
            title.append(&badge);
        }
        content.append(&title);
        let description = label(&tr(suite.description));
        description.set_max_width_chars(29);
        description.add_css_class("welcome-description");
        description.add_css_class("dim-label");
        content.append(&description);
        let card = gtk::ToggleButton::builder()
            .child(&content)
            .active(selected)
            .sensitive(w.software.connected || selected)
            .build();
        card.add_css_class("suite-card");
        card.update_property(&[
            gtk::accessible::Property::Label(&tr(suite.name)),
            gtk::accessible::Property::Description(&tr(suite.description)),
        ]);
        let link = Rc::downgrade(ui);
        let summary = summary.clone();
        card.connect_toggled(move |button| {
            if let Some(ui) = link.upgrade() {
                let on = button.is_active();
                update_tick(on);
                edit(&ui, 5, |w| {
                    if on {
                        w.suites.insert(suite.id.into());
                    } else {
                        w.suites.remove(suite.id);
                    }
                });
                let state = ui.borrow();
                button.set_sensitive(state.wizard.software.connected || on);
                summary.set_text(&state.wizard.software_summary());
            }
        });
        grid.append(&card);
    }
    page.append(&summary);
    page.append(&grid);
}

pub(super) fn progress(state: &Installer, p: &Progress) {
    let w = &state.wizard;
    state.bar.set_fraction(f64::from(p.percent) / 100.0);
    state.detail.set_text(&p.detail(w.language));
    let mut lines = Vec::new();
    for i in 0..STAGES.len() {
        if (w.mode == Mode::FirstBoot && i < 3)
            || (i == 2 && !(w.software.nvidia && w.software.connected))
            || (i == 3 && w.suites.is_empty())
        {
            continue;
        }
        let glyph = if p.percent == 100 || i < p.stage {
            "✓"
        } else if i == p.stage {
            "●"
        } else {
            "○"
        };
        lines.push(format!(
            "{glyph}   {}",
            translate(stage_title(i), w.language)
        ));
    }
    state.stages.set_text(&lines.join("\n"));
}

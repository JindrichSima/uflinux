//! Compact GTK controls shared by the shell and the standalone --panel path.
use super::*;
use std::cell::Cell;

// Flag translatable labels passed to helpers that look them up at display time.
pub(super) const fn mark(text: &str) -> &str {
    text
}

pub(super) fn line() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, 8)
}

pub(super) fn group() -> gtk::Box {
    let group = gtk::Box::new(gtk::Orientation::Vertical, 0);
    group.add_css_class("quick-group");
    group
}

pub(super) fn label(text: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .hexpand(true)
        .xalign(0.)
        .build();
    label.set_has_tooltip(true);
    label.connect_query_tooltip(|label, _, _, _, tooltip| {
        if !label.layout().is_ellipsized() {
            return false;
        }
        tooltip.set_text(Some(&label.text()));
        true
    });
    label.set_label(text);
    label
}

pub(super) fn named(widget: &impl IsA<gtk::Widget>, name: &str) {
    widget.set_tooltip_text(Some(name));
    widget
        .as_ref()
        .update_property(&[gtk::accessible::Property::Label(name)]);
}

pub(super) fn icon_button(icon: &str, name: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("flat");
    button.add_css_class("quick-icon");
    named(&button, name);
    button
}

/// The returned slot shares the title row with the gear.
pub(super) fn header(app: &Rc<App>, parent: &gtk::Box, panel: &str) -> gtk::Box {
    let (title, icon, settings, page) = match panel {
        "bluetooth" => (
            tr("Bluetooth"),
            "bluetooth-active-symbolic",
            tr("Bluetooth Settings…"),
            "bluetooth",
        ),
        "sound" => (
            tr("Sound"),
            "audio-volume-high-symbolic",
            tr("Sound Settings…"),
            "audio",
        ),
        "power" => (
            tr("Power"),
            "battery-symbolic",
            tr("Power Settings…"),
            "power",
        ),
        _ => (
            tr("Network"),
            "network-workgroup-symbolic",
            tr("Network Settings…"),
            "network",
        ),
    };
    let bar = line();
    bar.add_css_class("quick-header");
    let symbol = gtk::Image::from_icon_name(icon);
    symbol.set_pixel_size(20);
    bar.append(&symbol);
    let heading = label(&title);
    heading.add_css_class("quick-title");
    bar.append(&heading);
    let slot = line();
    slot.set_valign(gtk::Align::Center);
    bar.append(&slot);
    let gear = icon_button("emblem-system-symbolic", &settings);
    let weak = Rc::downgrade(app);
    gear.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.open_page(page);
        }
    });
    bar.append(&gear);
    parent.append(&bar);
    slot
}

pub(super) fn switch(
    app: &Rc<App>,
    name: &str,
    read: impl Fn(&Snapshot) -> bool + 'static,
    action: impl Fn(bool) -> Action + 'static,
) -> gtk::Switch {
    let switch = gtk::Switch::new();
    named(&switch, name);
    switch.set_valign(gtk::Align::Center);
    let updating = Rc::new(Cell::new(false));
    let guard = updating.clone();
    let weak = Rc::downgrade(app);
    switch.connect_state_set(move |_, enabled| {
        if !guard.get()
            && let Some(app) = weak.upgrade()
        {
            app.execute(action(enabled), None);
        }
        glib::Propagation::Proceed
    });
    let target = switch.downgrade();
    app.bind_for(Surface::Quick, &switch, move |s| {
        if let Some(switch) = target.upgrade() {
            updating.set(true);
            switch.set_active(read(s));
            updating.set(false);
        }
    });
    switch
}

/// Reserve one label column so that all tracks have the same endpoints.
pub(super) fn slider_label(text: &str) -> gtk::Label {
    let name = label(text);
    name.set_hexpand(false);
    name.set_width_chars(12);
    name.set_max_width_chars(12);
    name
}

pub(super) fn percent(scale: &gtk::Scale) {
    scale.set_width_request(64);
    scale.set_valign(gtk::Align::Center);
    scale.set_value_pos(gtk::PositionType::Right);
    scale.set_format_value_func(|_, value| format!("{value:.0}%"));
    scale.add_css_class("quick-percent");
}

/// Let short lists shrink. Recompute the cap when a cached panel changes monitor.
pub(super) fn scroll(child: &impl IsA<gtk::Widget>, cap: i32) -> gtk::ScrolledWindow {
    bounded_scroll(child, cap, 300)
}

pub(super) fn bounded_scroll(
    child: &impl IsA<gtk::Widget>,
    cap: i32,
    reserved: i32,
) -> gtk::ScrolledWindow {
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .max_content_height(cap)
        .propagate_natural_height(true)
        .child(child)
        .build();
    scroll.connect_map(move |w| {
        let height = w
            .native()
            .and_then(|n| n.surface())
            .and_then(|s| s.display().monitor_at_surface(&s))
            .map_or(cap, |m| (m.geometry().height() - reserved).clamp(96, cap));
        w.set_max_content_height(height);
    });
    scroll
}

pub(super) fn more(app: &Rc<App>, items: &[&gtk::Button]) -> gtk::MenuButton {
    let popover = popover(app);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    for &item in items {
        item.add_css_class("flat");
        let target = popover.downgrade();
        item.connect_clicked(move |_| {
            if let Some(popover) = target.upgrade() {
                popover.popdown();
            }
        });
        list.append(item);
    }
    popover.set_child(Some(&list));
    let menu = gtk::MenuButton::builder()
        .direction(gtk::ArrowType::Up)
        .icon_name("view-more-symbolic")
        .popover(&popover)
        .build();
    menu.add_css_class("quick-menu");
    named(&menu, &tr("More options"));
    menu
}

pub(super) fn popover(app: &Rc<App>) -> gtk::Popover {
    let popover = gtk::Popover::builder().has_arrow(false).build();
    let weak = Rc::downgrade(app);
    popover.connect_show(move |_| {
        if let Some(app) = weak.upgrade() {
            app.submenu_epoch
                .set(app.submenu_epoch.get().wrapping_add(1));
            app.submenu_open.set(true);
        }
    });
    let weak = Rc::downgrade(app);
    popover.connect_closed(move |_| {
        // The compositor can report focus loss while the popup is being dismissed.
        let epoch = weak.upgrade().map(|app| app.submenu_epoch.get());
        let weak = weak.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
            if let Some(app) = weak.upgrade() {
                if Some(app.submenu_epoch.get()) == epoch {
                    app.submenu_open.set(false);
                }
            }
        });
    });
    popover.add_css_class("uflinux-popup-surface");
    popover
}

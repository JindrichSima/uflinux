//! Compact controls shared by the shell and the standalone --panel path.
#![cfg_attr(uflinux_setup, allow(dead_code, unused_imports))]
use super::*;
use gtk::glib;
#[cfg(not(uflinux_setup))]
use std::cell::Cell;

// Flag translatable labels passed to helpers that look them up at display time.
pub(super) const fn mark(text: &str) -> &str {
    text
}

pub(super) fn line() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, 8)
}

/// Homogeneous pages keep controls stationary while switching views.
pub(super) fn tabs() -> (adw::ViewStack, adw::InlineViewSwitcher) {
    let stack = adw::ViewStack::builder()
        .enable_transitions(false)
        .hhomogeneous(true)
        .vhomogeneous(true)
        .build();
    let switcher = inline_switcher(&stack);
    (stack, switcher)
}

pub(super) fn inline_switcher(stack: &adw::ViewStack) -> adw::InlineViewSwitcher {
    adw::InlineViewSwitcher::builder()
        .stack(stack)
        .homogeneous(true)
        .can_shrink(true)
        .display_mode(adw::InlineViewSwitcherDisplayMode::Both)
        .css_classes(["round"])
        .build()
}

#[cfg(not(uflinux_setup))]
pub(super) fn scrolling_tabs(switcher: &adw::InlineViewSwitcher) -> gtk::ScrolledWindow {
    switcher.set_halign(gtk::Align::Center);
    switcher.set_homogeneous(false);
    switcher.set_can_shrink(false);
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .child(switcher)
        .build()
}

#[cfg(not(uflinux_setup))]
pub(super) fn navigation(root: &gtk::Box, title: &str) -> adw::NavigationView {
    let view = adw::NavigationView::builder()
        .animate_transitions(false)
        .vhomogeneous(false)
        .build();
    view.add(&adw::NavigationPage::new(root, title));
    view
}

#[cfg(not(uflinux_setup))]
pub(super) fn back_button() -> gtk::Button {
    let back = icon_button("go-previous-symbolic", &tr("Back"));
    back.set_action_name(Some("navigation.pop"));
    back
}

pub(super) fn empty_state(icon: &str, message: &str) -> adw::StatusPage {
    adw::StatusPage::builder()
        .icon_name(icon)
        .title(message)
        .css_classes(["compact"])
        .vexpand(true)
        .build()
}

pub(super) fn group() -> gtk::Box {
    let group = gtk::Box::new(gtk::Orientation::Vertical, 0);
    group.add_css_class("card");
    group
}

/// Compound rows contain independently operable buttons. The list supplies
/// row boundaries, while focus and activation belong to those controls.
pub(super) fn compound_list(parent: &gtk::Box) -> gtk::ListBox {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    list.add_css_class("boxed-list");
    parent.append(&list);
    list
}

pub(super) fn compound_row(child: &gtk::Box) -> gtk::ListBoxRow {
    gtk::ListBoxRow::builder()
        .child(child)
        .activatable(false)
        .selectable(false)
        .focusable(false)
        .build()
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
    button.add_css_class("circular");
    named(&button, name);
    button
}

/// The returned slot shares the title row with the gear.
#[cfg(not(uflinux_setup))]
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
    heading.add_css_class("title-3");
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

#[cfg(not(uflinux_setup))]
pub(super) fn switch(
    app: &Rc<App>,
    surface: Surface,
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
    app.bind_for(surface, &switch, move |s| {
        if let Some(switch) = target.upgrade() {
            updating.set(true);
            switch.set_active(read(s));
            updating.set(false);
        }
    });
    switch
}

/// Reserve one label column so that all tracks have the same endpoints. The
/// floor is CSS (`label.settings-slider`), not a character count: a device name
/// that needs more room takes it instead of losing its end to an ellipsis.
pub(super) fn slider_label(text: &str) -> gtk::Label {
    let name = label(text);
    name.set_hexpand(false);
    name.add_css_class("settings-slider");
    name
}

pub(super) fn percent(scale: &gtk::Scale) {
    scale.set_width_request(64);
    scale.set_valign(gtk::Align::Center);
    scale.set_value_pos(gtk::PositionType::Right);
    scale
        .set_format_value_func(|_, value| format!("{}%", uflinux_locale::format::number(value, 0)));
    scale.add_css_class("numeric");
}

/// Names distinguish devices that often share a long prefix. Let the row grow
/// even for identifiers without spaces, leaving trailing actions their own space.
pub(super) fn name_label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .hexpand(true)
        .xalign(0.)
        .build()
}

pub(super) fn list_scroll(view: &gtk::ListView) -> gtk::ScrolledWindow {
    let scroll = scroll(view);
    scroll.add_css_class("card");
    scroll.set_overflow(gtk::Overflow::Hidden);
    scroll
}

/// Only the outer card has a height budget. Inner lists contribute their
/// natural height but can shrink to the space left by headers and controls.
pub(crate) fn scroll(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .child(child)
        .build();
    let target = child.as_ref().downgrade();
    let owner = scroll.downgrade();
    scroll.vadjustment().connect_changed(move |adj| {
        let (Some(child), Some(owner)) = (target.upgrade(), owner.upgrade()) else {
            return;
        };
        // Keep a gap even when GTK expands its overlay thumb on hover.
        let gutter = if owner.is_overlay_scrolling() && adj.upper() > adj.page_size() {
            owner
                .vscrollbar()
                .measure(gtk::Orientation::Horizontal, -1)
                .1
                .max(12)
                + 4
        } else {
            0
        };
        if child.margin_end() != gutter {
            child.set_margin_end(gutter);
            // ListView updates the adjustment during allocation. Request a
            // fresh allocation after GTK finishes the current pass.
            let owner = owner.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(scroll) = owner.upgrade() {
                    scroll.queue_resize();
                }
            });
        }
    });
    scroll
}

#[cfg(not(uflinux_setup))]
pub(crate) fn panel_height(height: i32, full: bool) -> i32 {
    // Preserve the taskbar, the gap above it, top clearance and card padding.
    let available = (height - crate::popup::PANEL_HEIGHT - 8 - 16).max(160);
    let card = if full {
        available
    } else {
        available.min((height * 3 / 4).max(416))
    };
    card - 24
}

#[cfg(not(uflinux_setup))]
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
    menu.add_css_class("flat");
    menu.add_css_class("circular");
    named(&menu, &tr("More options"));
    menu
}

#[cfg(not(uflinux_setup))]
fn popover(app: &Rc<App>) -> gtk::Popover {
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

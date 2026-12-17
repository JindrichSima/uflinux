//! Native preference rows and selector shared by the installer and Settings.
//! Callers supply their translation domain and own the draft preferences.
use adw::prelude::*;
use gtk::{gdk, glib};
use std::{cell::RefCell, rc::Rc};
use uflinux_locale::{self as locale, Kind, Language, Preferences};
pub type Translate = Rc<dyn Fn(&str) -> String>;

fn title(kind: Kind, tr: &Translate) -> String {
    match kind {
        Kind::Display => tr("Display language"),
        Kind::Region => tr("Regional formats"),
        Kind::Keyboard => tr("Keyboard layout"),
    }
}

pub fn row(
    parent: &gtk::Box,
    kind: Kind,
    p: &Preferences,
    display: &str,
    setup_domain: &'static str,
    tr: Translate,
    change: impl Fn(String) + 'static,
) {
    let selected = p.selected(kind);
    let (icon, value) = match kind {
        Kind::Display => (locale::flag(&p.locale), locale::name(&p.locale, &p.locale)),
        Kind::Region => (
            locale::flag(p.formats()),
            if selected == "auto" {
                format!(
                    "{} · {}",
                    tr("Follow display language"),
                    locale::name(p.formats(), display)
                )
            } else {
                locale::name(p.formats(), display)
            },
        ),
        Kind::Keyboard => (
            locale::keyboard_flag(&selected),
            locale::keyboard_name(&selected, display),
        ),
    };
    let group = adw::PreferencesGroup::new();
    let row = adw::ActionRow::builder()
        .title(title(kind, &tr))
        .subtitle(value)
        .use_markup(false)
        .activatable(true)
        .build();
    let flag = gtk::Label::new(Some(&icon));
    flag.add_css_class("title-2");
    row.add_prefix(&flag);
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    let display = display.to_owned();
    let change = Rc::new(change);
    row.connect_activated(move |row| {
        picker(
            row,
            kind,
            &display,
            &selected,
            setup_domain,
            tr.clone(),
            change.clone(),
        )
    });
    group.add(&row);
    parent.append(&group);
}

pub fn preview(parent: &gtk::Box, id: &str, tr: &Translate) {
    let group = adw::PreferencesGroup::builder()
        .title(tr("Regional preview"))
        .build();
    for (key, value) in [tr("Number"), tr("Short date"), tr("Long date"), tr("Time")]
        .into_iter()
        .zip(locale::preview(id))
    {
        let row = adw::ActionRow::builder()
            .title(key)
            .use_markup(false)
            .build();
        let label = gtk::Label::builder()
            .label(value)
            .wrap(true)
            .width_chars(24)
            .max_width_chars(30)
            .justify(gtk::Justification::Right)
            .xalign(1.)
            .selectable(true)
            .build();
        label.add_css_class("dim-label");
        row.add_suffix(&label);
        group.add(&row);
    }
    parent.append(&group);
}

pub fn keyboard_test_entry(tr: &dyn Fn(&str) -> String) -> gtk::Entry {
    gtk::Entry::builder()
        .placeholder_text(tr("Test the selected keyboard layout"))
        .build()
}

fn test_field(tr: &Translate, keyboard: Rc<RefCell<Option<locale::Keyboard>>>) -> gtk::Entry {
    let entry = keyboard_test_entry(tr.as_ref());
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = entry.downgrade();
    let state = keyboard.clone();
    keys.connect_key_pressed(move |_, key, code, mods| {
        if matches!(
            key,
            gdk::Key::Tab
                | gdk::Key::ISO_Left_Tab
                | gdk::Key::Escape
                | gdk::Key::Return
                | gdk::Key::BackSpace
                | gdk::Key::Delete
                | gdk::Key::Left
                | gdk::Key::Right
        ) || mods.contains(gdk::ModifierType::CONTROL_MASK)
        {
            return glib::Propagation::Proceed;
        }
        if let (Some(entry), Some(state)) = (weak.upgrade(), state.borrow_mut().as_mut()) {
            let text = state.key(code, true);
            if !text.is_empty() && !text.chars().any(char::is_control) {
                entry.delete_selection();
                let mut pos = entry.position();
                entry.insert_text(&text, &mut pos);
                entry.set_position(pos);
            }
        }
        glib::Propagation::Stop
    });
    keys.connect_key_released(move |_, _, code, _| {
        if let Some(state) = keyboard.borrow_mut().as_mut() {
            state.key(code, false);
        }
    });
    entry.add_controller(keys);
    entry
}

fn picker(
    parent: &adw::ActionRow,
    kind: Kind,
    display: &str,
    selected: &str,
    setup_domain: &'static str,
    tr: Translate,
    change: Rc<dyn Fn(String)>,
) {
    let dialog = adw::Dialog::builder()
        .title(title(kind, &tr))
        .content_width(460)
        .content_height(550)
        .build();
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::builder()
        .show_end_title_buttons(false)
        .show_start_title_buttons(false)
        .build();
    let cancel = gtk::Button::with_label(&tr("Cancel"));
    let select = gtk::Button::with_label(&tr("Select"));
    select.add_css_class("suggested-action");
    header.pack_start(&cancel);
    header.pack_end(&select);
    toolbar.add_top_bar(&header);
    let search = gtk::SearchEntry::builder()
        .placeholder_text(tr("Search by name or code"))
        .margin_start(12)
        .margin_end(12)
        .margin_bottom(10)
        .build();
    toolbar.add_top_bar(&search);
    let choices = Rc::new(locale::choices(
        kind,
        display,
        selected,
        &tr("Follow display language"),
    ));
    let ids = gtk::StringList::new(&choices.iter().map(|r| r.id.as_str()).collect::<Vec<_>>());
    let query = Rc::new(RefCell::new(String::new()));
    let q = query.clone();
    let data = choices.clone();
    let index: Rc<std::collections::HashMap<String, usize>> = Rc::new(
        choices
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id.clone(), i))
            .collect(),
    );
    let lookup = index.clone();
    let filter = gtk::CustomFilter::new(move |obj| {
        let id = obj.downcast_ref::<gtk::StringObject>().unwrap().string();
        data[lookup[id.as_str()]].matches(&q.borrow())
    });
    let filtered = gtk::FilterListModel::new(Some(ids), Some(filter.clone()));
    let model = gtk::SingleSelection::new(Some(filtered));
    if let Some(&i) = index.get(selected) {
        model.set_selected(i as u32)
    }
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().unwrap();
        let row = gtk::Box::builder()
            .spacing(12)
            .margin_top(7)
            .margin_bottom(7)
            .margin_start(14)
            .margin_end(14)
            .build();
        let flag = gtk::Label::new(None);
        flag.add_css_class("title-2");
        row.append(&flag);
        let labels = gtk::Box::new(gtk::Orientation::Vertical, 2);
        for css in ["heading", "dim-label"] {
            let label = gtk::Label::builder()
                .hexpand(true)
                .xalign(0.)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            label.add_css_class(css);
            labels.append(&label);
        }
        row.append(&labels);
        row.append(&gtk::Image::from_icon_name("object-select-symbolic"));
        item.set_child(Some(&row));
    });
    let current = selected.to_owned();
    factory.connect_bind(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().unwrap();
        let id = item
            .item()
            .unwrap()
            .downcast::<gtk::StringObject>()
            .unwrap()
            .string();
        let choice = &choices[index[id.as_str()]];
        let row = item.child().unwrap();
        row.first_child()
            .unwrap()
            .downcast::<gtk::Label>()
            .unwrap()
            .set_text(&choice.flag);
        let labels = row.first_child().unwrap().next_sibling().unwrap();
        labels
            .first_child()
            .unwrap()
            .downcast::<gtk::Label>()
            .unwrap()
            .set_text(&choice.title);
        labels
            .last_child()
            .unwrap()
            .downcast::<gtk::Label>()
            .unwrap()
            .set_text(&choice.detail);
        row.last_child().unwrap().set_visible(choice.id == current);
        row.set_tooltip_text(Some(&choice.title));
    });
    let list = gtk::ListView::new(Some(model.clone()), Some(factory));
    list.add_css_class("navigation-sidebar");
    let scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .build();
    let stack = gtk::Stack::new();
    stack.add_named(&scroll, Some("results"));
    let empty = adw::StatusPage::builder()
        .icon_name("system-search-symbolic")
        .title(tr("No matches"))
        .build();
    let clear = gtk::Button::builder()
        .label(tr("Clear search"))
        .halign(gtk::Align::Center)
        .build();
    let weak = search.downgrade();
    clear.connect_clicked(move |_| {
        if let Some(search) = weak.upgrade() {
            search.set_text("");
            search.grab_focus();
        }
    });
    empty.set_child(Some(&clear));
    stack.add_named(&empty, Some("empty"));
    toolbar.set_content(Some(&stack));
    let hint = gtk::Label::builder()
        .wrap(true)
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(12)
        .margin_end(12)
        .build();
    let keyboard = Rc::new(RefCell::new(None));
    if kind == Kind::Keyboard {
        let entry = test_field(&tr, keyboard.clone());
        entry.set_margin_start(12);
        entry.set_margin_end(12);
        entry.set_margin_bottom(12);
        toolbar.add_bottom_bar(&entry);
    }
    toolbar.add_bottom_bar(&hint);
    let current = |m: &gtk::SingleSelection| {
        m.selected_item()?
            .downcast::<gtk::StringObject>()
            .ok()
            .map(|s| s.string().to_string())
    };
    let button = select.downgrade();
    let stack = stack.downgrade();
    let display = display.to_owned();
    let update = move |m: &gtk::SingleSelection| {
        let (Some(button), Some(stack)) = (button.upgrade(), stack.upgrade()) else {
            return;
        };
        let id = current(m);
        button.set_sensitive(id.is_some());
        stack.set_visible_child_name(if id.is_some() { "results" } else { "empty" });
        hint.set_visible(id.is_some());
        let Some(id) = id else { return };
        match kind {
            Kind::Keyboard => {
                let (k, v) = id.split_once(':').unwrap_or((&id, ""));
                keyboard.replace(locale::Keyboard::new(k, v));
                hint.set_visible(keyboard.borrow().is_none());
                hint.set_text(&tr("Keyboard layout unavailable"));
                button.set_sensitive(keyboard.borrow().is_some());
            }
            Kind::Display => {
                let lang = Language::from_code(&id);
                let message = if !lang.fallback("uflinux-settings") && !lang.fallback(setup_domain)
                {
                    tr("Translation available")
                } else if [
                    "uflinux-settings",
                    "uflinux-portal",
                    setup_domain,
                    "uflinux-files",
                    "uflinux-software",
                ]
                .iter()
                .any(|d| !lang.fallback(d))
                {
                    tr("Partially translated · English fallback")
                } else {
                    tr("UFlinux will use English where translations are unavailable")
                };
                hint.set_text(&message);
            }
            Kind::Region => {
                let [n, d, _, t] = locale::preview(if id == "auto" { &display } else { &id });
                hint.set_text(&format!("{n}  ·  {d}  ·  {t}"));
            }
        }
    };
    update(&model);
    model.connect_selected_item_notify(update);
    let weak_list = list.downgrade();
    let weak_model = model.downgrade();
    let weak_dialog = dialog.downgrade();
    search.connect_stop_search(move |_| {
        if let Some(dialog) = weak_dialog.upgrade() {
            dialog.close();
        }
    });
    search.connect_changed(move |entry| {
        query.replace(locale::fold(entry.text().as_str()));
        filter.changed(gtk::FilterChange::Different);
        if let Some(model) = weak_model.upgrade() {
            if model.n_items() > 0 {
                model.set_selected(0)
            }
        }
        if let Some(list) = weak_list.upgrade() {
            if let Some(adj) = list.vadjustment() {
                adj.set_value(0.0)
            }
        }
    });
    let weak = dialog.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(dialog) = weak.upgrade() {
            dialog.close();
        }
    });
    let weak = dialog.downgrade();
    select.connect_clicked(move |_| {
        if let (Some(dialog), Some(id)) = (weak.upgrade(), current(&model)) {
            dialog.close();
            change(id);
        }
    });
    let weak = select.downgrade();
    list.connect_activate(move |_, _| {
        if let Some(b) = weak.upgrade() {
            if b.is_sensitive() {
                b.emit_clicked()
            }
        }
    });
    let weak = select.downgrade();
    search.connect_activate(move |_| {
        if let Some(b) = weak.upgrade() {
            if b.is_sensitive() {
                b.emit_clicked()
            }
        }
    });
    dialog.set_child(Some(&toolbar));
    dialog.set_focus(Some(&search));
    dialog.present(Some(parent));
}

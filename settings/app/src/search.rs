//! The index contains strings only. Resolve a target against the active page
//! after activation, including when the initial snapshot has not arrived yet.
use crate::{
    app::{App, PAGES},
    widgets::{page_icon, tr},
};
use adw::prelude::*;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Destination {
    page: &'static str,
    target: &'static str,
}

// Page id, displayed result, native row/group title or stack child, aliases.
#[rustfmt::skip]
const SETTINGS: &[(&str,&str,&str,&str)] = &[
    ("network", "Wi-Fi", "wifi", "wifi wireless internet scan hidden enterprise dns proxy routes addressing"),
    ("network", "Ethernet", "ethernet", "wired lan internet dns proxy ip address routes"),
    ("bluetooth", "Add device", "Bluetooth", "pair scan connect devices headphones earbuds radio noise cancelling anc"),
    ("bluetooth", "Receive files", "Bluetooth", "send transfer obex sharing"),
    ("network", "VPN", "vpn", "wireguard import tunnel"),
    ("displays", "Display arrangement", "Display layout", "monitors screen position layout drag"),
    ("displays", "Resolution and refresh rate", "Resolution and refresh rate", "screen frequency hz"),
    ("displays", "Scale", "Scale", "zoom dpi size"),
    ("displays", "Orientation", "Orientation", "rotation rotate"),
    ("displays", "Variable refresh rate", "Variable refresh rate", "vrr adaptive sync"),
    ("displays", "High dynamic range", "High dynamic range", "hdr"),
    ("displays", "Brightness", "Brightness", "backlight ddc"),
    ("audio", "Output volume", "output", "sound speakers headphones mute balance playback"),
    ("audio", "Microphone", "input", "sound mic input volume mute recording"),
    ("audio", "Mute microphone", "Mute microphone", "mic input"),
    ("audio", "Mute output", "Mute output", "sound speakers"),
    ("audio", "Device profiles", "Device profiles", "sound cards output"),
    ("audio", "Application volume", "Applications", "mixer stream playback"),
    ("power", "Battery", "Battery", "charge energy"),
    ("power", "Power mode", "Power mode", "saver balanced performance profile tlp"),
    ("power", "Power button", "Power button", "press shutdown suspend"),
    ("power", "Inactivity", "Inactivity", "idle sleep dim lock screen suspend timeout displays"),
    ("performance", "CPU vulnerability mitigations", "Workarounds for CPU vulnerabilities", "vulnerabilities speculative spectre meltdown security speed slowdown restart"),
    ("performance", "Startup menu", "Show the boot menu", "boot recovery console firmware"),
    ("default-apps", "Web browser", "Web browser", "internet http https"),
    ("default-apps", "Email", "Email", "mail mailto"),
    ("default-apps", "File manager", "File manager", "files folders directory"),
    ("default-apps", "Text", "Text", "editor documents"),
    ("default-apps", "PDF", "PDF", "viewer documents"),
    ("default-apps", "Images", "Images", "photos pictures"),
    ("default-apps", "Music", "Music", "player audio"),
    ("default-apps", "Video", "Video", "player movies"),
    ("default-apps", "Other file types", "Other file types", "mime associations extensions"),
    ("datetime", "Automatic date and time", "Automatic date and time", "clock sntp synchronization sync"),
    ("datetime", "Time zone", "Region / city", "timezone region city"),
    ("datetime", "Time servers", "Time servers", "ntp sntp"),
    ("datetime", "Manual date and time", "Manual date and time", "clock calendar set time"),
    ("appearance", "Style", "Style", "theme dark light color scheme"),
    ("appearance", "Background", "Background", "wallpaper desktop picture solid color photo"),
    ("appearance", "Image fit", "Fit", "crop stretch tile"),
    ("tiling", "Tiling flyout", "Tiling flyout", "snap layouts windows drag top assistant"),
    ("tiling", "Show drag indicator", "Show drag indicator", "window tiling guide"),
    ("tiling", "Activation sensitivity", "Activation sensitivity", "tiling trigger"),
    ("tiling", "Placement preview", "Placement preview", "snap highlight"),
    ("tiling", "Window gaps", "Window gaps", "space padding margins"),
    ("tiling", "Open with Super+Z", "Open with Super+Z", "keyboard shortcut snap layouts"),
    ("tiling", "Layouts", "Layouts", "custom layout editor create tiles split"),
    ("screen-capture", "Screenshots", "Screenshots", "print screen"),
    ("screen-capture", "Image format", "Image format", "screenshot png webp jpeg"),
    ("screen-capture", "Save location", "Save location", "screenshot folder recording directory path"),
    ("screen-capture", "Copy to clipboard", "Copy to clipboard", "screenshot paste"),
    ("screen-capture", "Include mouse cursor", "Include mouse cursor", "pointer screenshot"),
    ("screen-capture", "Flash screen when capturing", "Flash screen when capturing", "flash screenshot"),
    ("screen-capture", "Delay before capture", "Delay before capture (seconds)", "timer screenshot"),
    ("screen-capture", "Capture target", "Capture target", "area window recording"),
    ("screen-capture", "Audio source", "Audio", "microphone recording"),
    ("appearance", "Window previews", "Window previews", "taskbar thumbnails alt tab"),
    ("screen-capture", "Video quality", "Video quality", "recording bitrate"),
    ("screen-capture", "Frame rate", "Frame rate (frames per second)", "fps video recording"),
    ("screen-capture", "Screen recording", "Screen recording", "video audio capture"),
    ("screen-capture", "Advanced recording", "Advanced", "video codec container encoding"),
    ("screen-capture", "Recorder backend", "Backend", "gpu screen recorder"),
    ("screen-capture", "Keyboard shortcuts", "Keyboard shortcuts", "printscreen keys"),
    ("remote-desktop", "Share this desktop", "Share this desktop", "rdp connect server"),
    ("remote-desktop", "Moonlight", "Moonlight", "gamestream pin pairing streaming"),
    ("remote-desktop", "Connectivity", "Connectivity", "rdp port web https"),
    ("remote-desktop", "Certificate", "Certificate", "tls key security"),
    ("remote-desktop", "Codecs", "Codecs", "video compression hardware acceleration"),
    ("remote-desktop", "Sessions", "Sessions", "connected clients disconnect"),
    ("printing", "Printers", "Printers", "printer cups queue add test page"),
    ("printing", "Scanners", "Scanners", "scan document sane"),
    ("printing", "Sharing and discovery", "Sharing and discovery", "printer network share"),
    ("nvidia", "NVIDIA driver", "Install the NVIDIA driver", "gpu graphics nouveau open kernel module turing cuda geforce quadro"),
    ("nvidia", "NVIDIA graphics cards", "NVIDIA graphics cards", "gpu hardware compatibility"),
    ("about", "Hardware", "Hardware", "system information memory ram processor cpu storage"),
    ("about", "Software", "Software", "distribution linux kernel version"),
    ("about", "Graphics", "Graphics", "renderer displays monitors"),
];

struct Entry {
    destination: Destination,
    name: String,
    parent: String,
    label: String,
    words: String,
}
fn normalize(text: &str) -> String {
    text.to_lowercase()
        .replace(['‐', '‑', '-'], "")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
fn index() -> Vec<Entry> {
    let mut entries = Vec::new();
    for &(page, title) in PAGES {
        let parent = tr(title).to_string();
        let mut add = |title: &str, target, aliases: &str| {
            let name = tr(title).to_string();
            let label = normalize(&name);
            let words = normalize(&format!(
                "{label} {title} {} {aliases} {parent}",
                tr(aliases)
            ));
            entries.push(Entry {
                destination: Destination { page, target },
                name,
                parent: parent.clone(),
                label,
                words,
            });
        };
        add(title, "", page);
        for &(id, label, target, aliases) in SETTINGS {
            if id == page {
                add(label, target, aliases);
            }
        }
    }
    entries
}

// One insertion, deletion, substitution or transposition. Bound the work on
// pasted text and avoid fuzzy matches for short terms like IP or VRR.
fn close(a: &str, b: &str) -> bool {
    if a.len() < 5 || a.len().abs_diff(b.len()) > 1 || !a.is_ascii() || !b.is_ascii() {
        return false;
    }
    let (a, b) = if a.len() >= b.len() {
        (a.as_bytes(), b.as_bytes())
    } else {
        (b.as_bytes(), a.as_bytes())
    };
    let i = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    if a.len() != b.len() {
        return a[i + 1..] == b[i..];
    }
    i == a.len()
        || a[i + 1..] == b[i + 1..]
        || (i + 1 < a.len() && a[i] == b[i + 1] && a[i + 1] == b[i] && a[i + 2..] == b[i + 2..])
}
fn rank(entries: &[Entry], query: &str) -> Vec<usize> {
    if query.len() > 512 {
        return vec![];
    }
    let query = normalize(query);
    if query.is_empty() {
        return vec![];
    }
    let mut results = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let score = if e.label == query {
            0
        } else if e.label.starts_with(&query) {
            1
        } else {
            let score = query
                .split_whitespace()
                .map(|q| {
                    if e.label.split_whitespace().any(|w| w == q) {
                        2
                    } else if e.words.split_whitespace().any(|w| w == q) {
                        3
                    } else if e.words.split_whitespace().any(|w| w.starts_with(q)) {
                        4
                    } else if e.words.contains(q) {
                        5
                    } else if e.words.split_whitespace().any(|w| close(q, w)) {
                        6
                    } else {
                        7
                    }
                })
                .max()
                .unwrap_or(7);
            if score == 7 {
                continue;
            }
            score
        };
        results.push((score, i));
    }
    results.sort_unstable();
    results.into_iter().map(|(_, i)| i).collect()
}

pub fn install(
    app: &Rc<App>,
    window: &adw::ApplicationWindow,
    split: &adw::NavigationSplitView,
    search: &gtk::SearchEntry,
    sidebar: &gtk::Stack,
) {
    let entries = Rc::new(std::cell::LazyCell::new(index));
    let matches = Rc::new(RefCell::new(Vec::new()));
    let list = gtk::ListBox::new();
    list.add_css_class("navigation-sidebar");
    let scroll = gtk::ScrolledWindow::builder()
        .child(&list)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    sidebar.add_named(&scroll, Some("matches"));
    let (pages, rows, found, index) = (
        sidebar.downgrade(),
        list.downgrade(),
        matches.clone(),
        entries.clone(),
    );

    let settings = Rc::downgrade(app);
    search.connect_changed(move |entry| {
        let (Some(pages), Some(rows)) = (pages.upgrade(), rows.upgrade()) else {
            return;
        };
        let text = entry.text();
        if !text.is_empty() && std::env::var_os("UFLINUX_SETTINGS_BENCH").is_some() {
            let started = std::time::Instant::now();
            entry.add_tick_callback(move |_, _| {
                eprintln!("UFLINUX_SEARCH_READY_US={}", started.elapsed().as_micros());
                glib::ControlFlow::Break
            });
        }
        let mut found = found.borrow_mut();
        if text.is_empty() {
            found.clear();
        } else {
            *found = rank(&index, &text);
            if !settings.upgrade().is_some_and(|app| app.state.borrow().bluetooth.available) {
                found.retain(|i| index[*i].destination.page != "bluetooth");
            }
        }
        rows.remove_all();
        if text.trim().is_empty() {
            pages.set_visible_child_name("pages");
            return;
        }
        if found.is_empty() {
            if pages.child_by_name("empty").is_none() {
                let empty = adw::StatusPage::builder()
                    .icon_name("system-search-symbolic")
                    .title(tr("No Results"))
                    .description(tr("Try a different search."))
                    .build();
                empty.add_css_class("compact");
                pages.add_named(&empty, Some("empty"));
            }
            pages.set_visible_child_name("empty");
            return;
        }
        for &idx in found.iter() {
            let e = &index[idx];
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            line.append(&gtk::Image::from_icon_name(page_icon(e.destination.page)));
            let labels = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let label = gtk::Label::builder()
                .label(&e.name)
                .xalign(0.)
                .wrap(true)
                .build();
            labels.append(&label);
            if !e.destination.target.is_empty() {
                let parent = gtk::Label::builder()
                    .label(&e.parent)
                    .xalign(0.)
                    .wrap(true)
                    .build();
                parent.add_css_class("caption");
                parent.add_css_class("dim-label");
                labels.append(&parent);
            }
            line.append(&labels);
            rows.append(&line);
        }
        pages.set_visible_child_name("matches");
        rows.select_row(rows.row_at_index(0).as_ref());
        if let Some(scroll) = rows
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
        {
            scroll.vadjustment().set_value(0.);
        }
    });
    let weak = Rc::downgrade(app);
    let entry = search.downgrade();
    list.connect_row_activated(move |_, row| {
        let Some(app) = weak.upgrade() else { return };
        let Some(idx) = matches.borrow().get(row.index() as usize).copied() else {
            return;
        };
        let dest = entries[idx].destination;
        if let Some(entry) = entry.upgrade() {
            entry.set_text("");
        }
        app.open_page(dest.page);
        app.destination.set(Some(dest));
        reveal(&app);
    });
    let rows = list.downgrade();
    search.connect_activate(move |_| {
        if let Some(list) = rows.upgrade()
            && let Some(row) = list.selected_row()
        {
            list.emit_by_name::<()>("row-activated", &[&row]);
        }
    });
    search.connect_stop_search(|entry| entry.set_text(""));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (entry, layout, rows) = (search.downgrade(), split.downgrade(), list.downgrade());
    let host = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, state| {
        use gtk::gdk::{Key, ModifierType};
        if host
            .upgrade()
            .is_some_and(|window| window.visible_dialog().is_some())
        {
            return glib::Propagation::Proceed;
        }
        let (Some(entry), Some(layout), Some(rows)) =
            (entry.upgrade(), layout.upgrade(), rows.upgrade())
        else {
            return glib::Propagation::Proceed;
        };
        if key == Key::f && state.contains(ModifierType::CONTROL_MASK) {
            if layout.is_collapsed() {
                layout.set_show_content(false);
            }
            entry.grab_focus();
            entry.select_region(0, -1);
        } else if !entry.text().is_empty() && key == Key::Escape {
            entry.set_text("");
            entry.grab_focus();
        } else if !entry.text().is_empty()
            && matches!(key, Key::Up | Key::Down)
            && entry
                .root()
                .and_then(|root| root.focus())
                .is_some_and(|w| w.is_ancestor(&entry) || w.is_ancestor(&rows))
        {
            let idx =
                rows.selected_row().map_or(0, |r| r.index()) + if key == Key::Up { -1 } else { 1 };
            if let Some(row) = rows.row_at_index(idx.max(0)) {
                rows.select_row(Some(&row));
                row.grab_focus();
                entry.grab_focus();
                entry.set_position(-1);
            }
        } else {
            return glib::Propagation::Proceed;
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
}

fn find(root: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if !root.is_visible() {
        return None;
    }
    if root.widget_name() == name
        || root
            .downcast_ref::<adw::PreferencesRow>()
            .is_some_and(|row| row.title() == tr(name))
        || root
            .downcast_ref::<adw::PreferencesGroup>()
            .is_some_and(|group| group.title() == tr(name))
    {
        return Some(root.clone());
    }
    if let Some(stack) = root.downcast_ref::<gtk::Stack>() {
        return stack
            .visible_child()
            .and_then(|current| find(&current, name));
    }
    let mut child = root.first_child();
    while let Some(w) = child {
        if let Some(found) = find(&w, name) {
            return Some(found);
        }
        child = w.next_sibling();
    }
    None
}

pub fn reveal(app: &Rc<App>) {
    let Some(dest) = app.destination.get() else {
        return;
    };
    let Some(root) = app.stack.borrow().as_ref().and_then(|s| s.visible_child()) else {
        return;
    };
    let Some(body) = find(&root, "page-content") else {
        return;
    };
    if body.has_css_class("loading") {
        return;
    }
    app.destination.set(None);
    if let Some(tabs) = find(&body, "page-tabs").and_downcast::<gtk::Stack>() {
        let tab = match dest.target {
            "Device profiles" | "Applications" | "Mute output" => "output",
            "Mute microphone" => "input",
            name => name,
        };
        if let Some(child) = tabs.child_by_name(tab)
            && tabs.page(&child).is_visible()
        {
            tabs.set_visible_child_name(tab);
        }
    }
    if dest.target.is_empty() {
        if let Some(scroll) = body
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
        {
            scroll.vadjustment().set_value(0.);
        }
        body.child_focus(gtk::DirectionType::TabForward);
        return;
    }
    let Some(target) = find(&body, dest.target) else {
        app.toast("This setting is unavailable on this device.");
        return;
    };
    if target.has_css_class("subpage")
        && let Some(row) = target.downcast_ref::<adw::ActionRow>()
    {
        adw::prelude::ActionRowExt::activate(row);
        return;
    }
    target.add_css_class("search-target");
    let waited = std::cell::Cell::new(false);
    target.add_tick_callback(move |target, _| {
        // A newly selected tab may need a layout pass before scrolling.
        if target.height() == 0 && !waited.replace(true) {
            return glib::ControlFlow::Continue;
        }
        if !target.grab_focus() {
            target.child_focus(gtk::DirectionType::TabForward);
        }
        if let Some(scroll) = target
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
            && let Some(content) = scroll.child()
            && let Some(bounds) = target.compute_bounds(&content)
        {
            scroll.vadjustment().set_value(f64::from(bounds.y()) - 16.);
        }
        glib::ControlFlow::Break
    });
    let weak = target.downgrade();
    glib::timeout_add_local_once(std::time::Duration::from_millis(1600), move || {
        if let Some(target) = weak.upgrade() {
            target.remove_css_class("search-target");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranked_destinations() {
        let entries = index();
        for (q, page, target) in [
            (" Wi-Fi ", "network", "wifi"),
            ("microhpone", "audio", "input"),
            ("clock", "datetime", "Automatic date and time"),
            ("flash", "screen-capture", "Flash screen when capturing"),
            ("delay", "screen-capture", "Delay before capture (seconds)"),
            ("capture target", "screen-capture", "Capture target"),
            ("audio source", "screen-capture", "Audio"),
            ("window previews", "appearance", "Window previews"),
            ("sleep", "power", "Inactivity"),
            (
                "spectre",
                "performance",
                "Workarounds for CPU vulnerabilities",
            ),
            ("printer", "printing", "Printers"),
            ("wallpaper", "appearance", "Background"),
            ("Sound", "audio", ""),
            ("screen codec", "screen-capture", "Advanced"),
            ("power mode", "power", "Power mode"),
        ] {
            assert_eq!(
                entries[rank(&entries, q)[0]].destination,
                Destination { page, target },
                "{q}"
            );
        }
        for q in ["", "  ", "xyzzy"] {
            assert!(rank(&entries, q).is_empty());
        }
        let hits = rank(&entries, "codec");
        for page in ["screen-capture", "remote-desktop"] {
            assert!(hits.iter().any(|i| entries[*i].destination.page == page));
        }
        assert!(
            entries
                .iter()
                .all(|e| PAGES.iter().any(|p| p.0 == e.destination.page))
        );
    }
}

//! The index contains strings only. Resolve a target against the active page
//! after activation, including when the initial snapshot has not arrived yet.
use crate::{
    app::{App, PAGES},
    widgets::{page_icon, tr},
};
use adw::prelude::*;
use settings_core::Displays;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Destination {
    page: &'static str,
    target: &'static str,
}

const fn mark(s: &str) -> &str { s }

// Page id, displayed result, native row/group title or stack child, aliases.
#[rustfmt::skip]
const SETTINGS: &[(&str,&str,&str,&str)] = &[
    ("network", mark("Wi-Fi"), "wifi", mark("wifi wireless internet scan hidden enterprise dns proxy routes addressing")),
    ("network", mark("Ethernet"), "ethernet", mark("wired lan internet dns proxy ip address routes")),
    ("bluetooth", mark("Add device"), "Bluetooth", mark("pair scan connect devices headphones earbuds radio noise cancelling anc")),
    ("bluetooth", mark("Receive files"), "Bluetooth", mark("send transfer obex sharing")),
    ("network", mark("VPN"), "vpn", mark("wireguard import tunnel")),
    ("displays", mark("Display arrangement"), "Display layout", mark("monitors screen position layout drag")),
    ("displays", mark("Resolution and refresh rate"), "Resolution and refresh rate", mark("screen frequency hz")),
    ("displays", mark("Scale"), "Scale", mark("zoom dpi size")),
    ("displays", mark("Orientation"), "Orientation", mark("rotation rotate")),
    ("displays", mark("Variable refresh rate"), "Variable refresh rate", mark("vrr adaptive sync")),
    ("displays", mark("Brightness"), "Brightness", mark("backlight ddc")),
    ("audio", mark("Output volume"), "output", mark("sound speakers headphones mute balance playback")),
    ("audio", mark("Microphone"), "input", mark("sound mic input volume mute recording")),
    ("audio", mark("Mute microphone"), "Mute microphone", mark("mic input")),
    ("audio", mark("Mute output"), "Mute output", mark("sound speakers")),
    ("audio", mark("Device profiles"), "Device profiles", mark("sound cards output")),
    ("audio", mark("Application volume"), "Applications", mark("mixer stream playback")),
    ("power", mark("Battery"), "Battery", mark("charge energy")),
    ("power", mark("Power mode"), "Power mode", mark("saver balanced performance profile tlp")),
    ("power", mark("Power button"), "Power button", mark("press shutdown suspend")),
    ("power", mark("Inactivity"), "Inactivity", mark("idle sleep dim screen suspend timeout displays")),
    ("performance", mark("CPU vulnerability mitigations"), "Workarounds for CPU vulnerabilities", mark("vulnerabilities speculative spectre meltdown security speed slowdown restart")),
    ("performance", mark("Startup menu"), "Show the boot menu", mark("boot recovery console firmware")),
    ("default-apps", mark("Web browser"), "Web browser", mark("internet http https")),
    ("default-apps", mark("Email"), "Email", mark("mail mailto")),
    ("default-apps", mark("File manager"), "File manager", mark("files folders directory")),
    ("default-apps", mark("Text"), "Text", mark("editor documents")),
    ("default-apps", mark("PDF"), "PDF", mark("viewer documents")),
    ("default-apps", mark("Images"), "Images", mark("photos pictures")),
    ("default-apps", mark("Music"), "Music", mark("player audio")),
    ("default-apps", mark("Video"), "Video", mark("player movies")),
    ("default-apps", mark("Other file types"), "Other file types", mark("mime associations extensions")),
    ("language", mark("Display language"), "Display language", mark("language locale translation")),
    ("language", mark("Regional formats"), "Regional formats", mark("region date number format currency")),
    ("language", mark("Keyboard layout"), "Keyboard layout", mark("keyboard layout variant input")),
    ("datetime", mark("Automatic date and time"), "Automatic date and time", mark("clock sntp synchronization sync")),
    ("datetime", mark("Time zone"), "Region / city", mark("timezone region city")),
    ("datetime", mark("Time servers"), "Time servers", mark("ntp sntp")),
    ("datetime", mark("Manual date and time"), "Manual date and time", mark("clock calendar set time")),
    ("appearance", mark("Style"), "Style", mark("theme dark light color scheme")),
    ("appearance", mark("Background"), "Background", mark("wallpaper desktop picture solid color photo")),
    ("appearance", mark("Image fit"), "Fit", mark("crop stretch tile")),
    ("desktop", mark("Search"), "Search", mark("files apps launcher box icon hidden")),
    ("desktop", mark("Show search in Start menu"), "Show search in Start menu", mark("launcher box hide show")),
    ("desktop", mark("Overview button"), "Overview button", mark("windows spread super tab")),
    ("desktop", mark("Show desktop button"), "Show desktop button", mark("minimize restore super d")),
    ("desktop", mark("Running apps"), "Running apps", mark("current all taskbar workspaces")),
    ("desktop", mark("Include files"), "Include files", mark("documents folders index")),
    ("desktop", mark("Include hidden files"), "Include hidden files", mark("dotfiles")),
    ("desktop", mark("Search file contents"), "Search file contents", mark("index full text")),
    ("desktop", mark("Desktops"), "Desktops", mark("dynamic single virtual workspaces")),
    ("desktop", mark("Open Overview from a hot corner"), "Open Overview from a hot corner", mark("overview mouse")),
    ("desktop", mark("Hot corner"), "Hot corner", mark("position top left right bottom")),
    ("desktop", mark("Corner delay (ms)"), "Corner delay (ms)", mark("delay milliseconds")),
    ("desktop", mark("Reduced motion"), "Reduced motion", mark("animation accessibility software rendering")),
    ("desktop", mark("Open windows"), "Open windows", mark("animations")),
    ("desktop", mark("Close windows"), "Close windows", mark("animations")),
    ("desktop", mark("Minimize and restore"), "Minimize and restore", mark("animations")),
    ("desktop", mark("Switch desktops"), "Switch desktops", mark("workspace animation slide")),
    ("desktop", mark("Overview"), "Overview", mark("spread windows animation")),
    ("desktop", mark("Shell popups"), "Shell popups", mark("menu animation")),
    ("tiling", mark("Tiling flyout"), "Tiling flyout", mark("snap layouts windows drag top assistant")),
    ("tiling", mark("Show drag indicator"), "Show drag indicator", mark("window tiling guide")),
    ("tiling", mark("Activation sensitivity"), "Activation sensitivity", mark("tiling trigger")),
    ("tiling", mark("Placement preview"), "Placement preview", mark("snap highlight")),
    ("tiling", mark("Window gaps"), "Window gaps", mark("space padding margins")),
    ("tiling", mark("Open with Super+Z"), "Open with Super+Z", mark("keyboard shortcut snap layouts")),
    ("tiling", mark("Layouts"), "Layouts", mark("custom layout editor create tiles split")),
    ("screen-capture", mark("Screenshots"), "Screenshots", mark("print screen")),
    ("screen-capture", mark("Image format"), "Image format", mark("screenshot png webp jpeg")),
    ("screen-capture", mark("Save location"), "Save location", mark("screenshot folder recording directory path")),
    ("screen-capture", mark("Copy to clipboard"), "Copy to clipboard", mark("screenshot paste")),
    ("screen-capture", mark("Include mouse cursor"), "Include mouse cursor", mark("pointer screenshot")),
    ("screen-capture", mark("Flash screen when capturing"), "Flash screen when capturing", mark("flash screenshot")),
    ("screen-capture", mark("Delay before capture"), "Delay before capture (seconds)", mark("timer screenshot")),
    ("screen-capture", mark("Capture target"), "Capture target", mark("area window recording")),
    ("screen-capture", mark("Audio source"), "Audio", mark("microphone recording")),
    ("appearance", mark("Window previews"), "Window previews", mark("taskbar thumbnails alt tab")),
    ("screen-capture", mark("Video quality"), "Video quality", mark("recording bitrate")),
    ("screen-capture", mark("Frame rate"), "Frame rate (frames per second)", mark("fps video recording")),
    ("screen-capture", mark("Screen recording"), "Screen recording", mark("video audio capture")),
    ("screen-capture", mark("Advanced recording"), "Advanced", mark("video codec container encoding")),
    ("screen-capture", mark("Recorder backend"), "Backend", mark("gpu screen recorder")),
    ("screen-capture", mark("Keyboard shortcuts"), "Keyboard shortcuts", mark("printscreen keys")),
    ("remote-desktop", mark("Share this desktop"), "Share this desktop", mark("rdp connect server")),
    ("remote-desktop", mark("Moonlight"), "Moonlight", mark("gamestream pin pairing streaming")),
    ("remote-desktop", mark("Connectivity"), "Connectivity", mark("rdp port web https")),
    ("remote-desktop", mark("Certificate"), "Certificate", mark("tls key security")),
    ("remote-desktop", mark("Codecs"), "Codecs", mark("video compression hardware acceleration")),
    ("remote-desktop", mark("Sessions"), "Sessions", mark("connected clients disconnect")),
    ("printing", mark("Printers"), "Printers", mark("printer cups queue add test page")),
    ("printing", mark("Scanners"), "Scanners", mark("scan document sane")),
    ("printing", mark("Sharing and discovery"), "Sharing and discovery", mark("printer network share")),
    ("nvidia", mark("NVIDIA driver"), "Install the NVIDIA driver", mark("gpu graphics nouveau open kernel module turing cuda geforce quadro")),
    ("nvidia", mark("NVIDIA graphics cards"), "NVIDIA graphics cards", mark("gpu hardware compatibility")),
    ("about", mark("Hardware"), "Hardware", mark("system information memory ram processor cpu storage")),
    ("about", mark("Software"), "Software", mark("distribution linux kernel version")),
    ("about", mark("Graphics"), "Graphics", mark("renderer displays monitors")),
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

fn vrr_monitor<'a>(displays: &'a Displays, selected: Option<&str>) -> Option<&'a str> {
    if !displays.available {
        return None;
    }
    displays
        .outputs
        .iter()
        .filter(|o| o.adaptive_sync_control)
        .min_by_key(|o| (Some(o.name.as_str()) != selected, !o.enabled))
        .map(|o| o.name.as_str())
}

pub fn refresh_availability(app: &App, previous: &Displays, current: &Displays) {
    if vrr_monitor(previous, None).is_some() != vrr_monitor(current, None).is_some()
        && let Some(entry) = app.search_entry.upgrade()
        && !entry.text().is_empty()
    {
        entry.emit_by_name::<()>("changed", &[]);
    }
}

pub fn install(
    app: &Rc<App>,
    window: &adw::ApplicationWindow,
    split: &adw::NavigationSplitView,
    search: &gtk::SearchEntry,
    sidebar: &gtk::Stack,
) {
    app.search_entry.set(Some(search));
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
            if let Some(app) = settings.upgrade() {
                let state = app.state.borrow();
                let vrr = vrr_monitor(&state.displays, None).is_some();
                found.retain(|i| {
                    let dest = index[*i].destination;
                    (state.bluetooth.available || dest.page != "bluetooth")
                        && (vrr || dest.target != "Variable refresh rate")
                });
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
    if dest.target == "Variable refresh rate"
        && let Some(monitors) = find(&body, "monitors").and_downcast::<gtk::Stack>()
        && let Some(name) = vrr_monitor(
            &app.state.borrow().displays,
            monitors.visible_child_name().as_deref(),
        )
    {
        monitors.set_visible_child_name(name);
    }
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
    fn vrr_search_selects_a_capable_monitor_even_when_vrr_is_off() {
        let mut displays = Displays {
            available: true,
            outputs: ["HDMI-1", "DP-1", "DP-2"]
                .map(|name| settings_core::Output {
                    name: name.into(),
                    enabled: true,
                    ..Default::default()
                })
                .into(),
            ..Default::default()
        };
        assert_eq!(vrr_monitor(&displays, None), None);
        displays.outputs[1].adaptive_sync_control = true;
        displays.outputs[2].adaptive_sync_control = true;
        assert_eq!(vrr_monitor(&displays, Some("HDMI-1")), Some("DP-1"));
        assert_eq!(vrr_monitor(&displays, Some("DP-2")), Some("DP-2"));
        displays.available = false;
        assert_eq!(vrr_monitor(&displays, None), None);
    }

    #[test]
    fn ranked_destinations() {
        let entries = index();
        for (q, page, target) in [
            (" Wi-Fi ", "network", "wifi"),
            ("microhpone", "audio", "input"),
            ("clock", "datetime", "Automatic date and time"),
            ("flash", "screen-capture", "Flash screen when capturing"),
            ("vrr", "displays", "Variable refresh rate"),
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
        for q in ["", "  ", "xyzzy", "hdr", "high dynamic range"] {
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

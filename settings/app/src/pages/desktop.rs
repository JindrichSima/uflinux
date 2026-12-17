use super::*;
use settings_core::desktop::Desktop;
use std::cell::Cell;

const fn mark(s: &str) -> &str {
    s
}
fn choice(
    app: &Rc<App>,
    group: &adw::PreferencesGroup,
    title: &str,
    items: &[&str],
    get: fn(&Desktop) -> u32,
    set: fn(&mut Desktop, u32),
) {
    let translated = items.iter().map(|s| tr(s)).collect::<Vec<_>>();
    let combo = combo_row(
        group,
        title,
        &translated.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
        0,
    );
    let flag = Rc::new(Cell::new(false));
    let guard = flag.clone();
    let weak = Rc::downgrade(app);
    combo.connect_selected_notify(move |c| {
        if !guard.get()
            && let Some(app) = weak.upgrade()
        {
            let mut appearance = app.appearance();
            set(&mut appearance.desktop, c.selected());
            app.execute(Action::SetAppearance { appearance }, None);
        }
    });
    let target = combo.downgrade();
    app.bind_for(Surface::Full, &combo, move |s| {
        if let Some(c) = target.upgrade() {
            flag.set(true);
            c.set_selected(get(&s.appearance.desktop));
            flag.set(false);
        }
    });
}
pub fn page(app: &Rc<App>, parent: &gtk::Box) {
    macro_rules! switch {
        ($group:expr,$title:literal,$key:ident) => {{
            let weak = Rc::downgrade(app);
            toggle(
                app,
                Surface::Full,
                &$group,
                $title,
                |s| s.appearance.desktop.$key,
                move |enabled| {
                    let mut appearance = weak
                        .upgrade()
                        .map(|app| app.appearance())
                        .unwrap_or_default();
                    appearance.desktop.$key = enabled;
                    Action::SetAppearance { appearance }
                },
            );
        }};
    }
    let bar = group(parent, "Taskbar");
    choice(
        app,
        &bar,
        "Search",
        &[mark("Search box"), mark("Search icon"), mark("Hidden")],
        |d| d.search,
        |d, i| d.search = i,
    );
    switch!(bar, "Overview button", overview);
    switch!(bar, "Show desktop button", show_desktop);
    choice(
        app,
        &bar,
        "Running apps",
        &[mark("Current desktop"), mark("All desktops")],
        |d| d.all_desktops as u32,
        |d, i| d.all_desktops = i == 1,
    );

    let files = group(parent, "Search in Start and the taskbar");
    files.set_description(Some(&tr("Search requires UFlinux Files. Content matches are limited to folders with content indexing enabled.")));
    switch!(files, "Show search in Start menu", start_menu_search);
    switch!(files, "Include files", files);
    switch!(files, "Include hidden files", hidden);
    switch!(files, "Search file contents", content);

    let spaces = group(parent, "Virtual desktops");
    spaces.set_description(Some(&tr("Open Overview with Super+Tab. Drag a window to another desktop or press Super+Ctrl+Shift+Left or Right.")));
    choice(
        app,
        &spaces,
        "Desktops",
        &[mark("Dynamic"), mark("Single desktop")],
        |d| (!d.dynamic) as u32,
        |d, i| d.dynamic = i == 0,
    );
    switch!(spaces, "Open Overview from a hot corner", hot_corner);
    choice(
        app,
        &spaces,
        "Hot corner",
        &[
            mark("Top left"),
            mark("Top right"),
            mark("Bottom left"),
            mark("Bottom right"),
        ],
        |d| d.corner,
        |d, i| d.corner = i,
    );
    let delay = gtk::SpinButton::with_range(0., 1000., 50.);
    delay.set_numeric(true);
    spaces.add(&row("Corner delay (ms)", &delay));
    let weak = Rc::downgrade(app);
    delay.connect_value_changed(move |spin| {
        if let Some(app) = weak.upgrade() {
            let mut appearance = app.appearance();
            let value = spin.value_as_int() as u32;
            if appearance.desktop.delay != value {
                appearance.desktop.delay = value;
                app.execute(Action::SetAppearance { appearance }, None);
            }
        }
    });
    let target = delay.downgrade();
    app.bind_for(Surface::Full, &delay, move |s| {
        if let Some(spin) = target.upgrade() {
            spin.set_value(s.appearance.desktop.delay as f64)
        }
    });

    let motion = group(parent, "Motion");
    motion.set_description(Some(&tr(
        "Automatic disables animations when software rendering is in use.",
    )));
    choice(
        app,
        &motion,
        "Reduced motion",
        &[mark("Automatic"), mark("On"), mark("Off")],
        |d| d.reduced_motion,
        |d, i| d.reduced_motion = i,
    );
    let effects = group(parent, "Animations");
    switch!(effects, "Open windows", open);
    switch!(effects, "Close windows", close);
    switch!(effects, "Minimize and restore", minimize);
    switch!(effects, "Switch desktops", slide);
    switch!(effects, "Overview", spread);
    switch!(effects, "Shell popups", popups);
    let target = effects.downgrade();
    app.bind_for(Surface::Full, &effects, move |s| {
        if let Some(group) = target.upgrade() {
            group.set_sensitive(s.appearance.desktop.motion())
        }
    });
}

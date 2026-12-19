//! The full Settings window. The module tree below is the same set of sources
//! the desktop shell compiles, with libadwaita available: `pages` is
//! `shared/pages/mod.rs`, which pulls in `app/src/pages/mod.rs` for the pages
//! only this window draws, and `widgets` is this crate's libadwaita backend.
#[path = "../../shared/app.rs"]
pub mod app;
#[path = "../../shared/append.rs"]
mod append;
#[path = "../../shared/auth.rs"]
mod auth;
#[path = "../../shared/locale_ui.rs"]
mod locale_ui;
#[path = "../../shared/metrics.rs"]
mod metrics;
#[path = "../../shared/pages/mod.rs"]
mod pages;
#[path = "../../shared/popup.rs"]
mod popup;
mod search;
#[path = "../../shared/timezone_ui.rs"]
mod timezone_ui;
mod widgets;

fn main() {
    gettextrs::setlocale(gettextrs::LocaleCategory::LcAll, "");
    let _ = gettextrs::bindtextdomain(
        "uflinux-settings",
        option_env!("LOCALEDIR").unwrap_or("/usr/share/locale"),
    );
    let _ = gettextrs::bind_textdomain_codeset("uflinux-settings", "UTF-8");

    // Compatibility for existing user key bindings; the launcher owns its process.
    if std::env::args().any(|arg| arg == "--start-menu") {
        use std::os::unix::process::CommandExt;
        let error = std::process::Command::new("uflinux-desktop")
            .args(std::env::args_os().skip(1))
            .exec();
        eprintln!("Could not start the launcher: {error}");
        std::process::exit(1);
    }
    app::run();
}

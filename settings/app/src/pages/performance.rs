use super::*;

/// The Performance page owns the two decisions the boot entries carry: whether
/// the kernel applies its runtime workarounds for CPU vulnerabilities, and
/// whether those entries are drawn at all. Each switch shows what the system was
/// configured to do, and the status line compares that with the command line of
/// the kernel that is running now, since the boot entries are read by the
/// firmware before anything is running. The menu has no running-kernel half: its
/// entries are the whole of it, so its note says what the next restart will do.
pub fn page(app: &Rc<App>, parent: &gtk::Box) {
    let security = group(parent, "CPU security");
    let active = info("Running kernel", "", "security-high-symbolic");
    let target = active.downgrade();
    app.bind_for(Surface::Full, &active, move |s| {
        if let Some(row) = target.upgrade() {
            row.set_subtitle(match s.boot.applied {
                Some(Mitigations::Auto) => "Automatic mitigations enabled",
                Some(Mitigations::Off) => "Mitigations disabled",
                None => "Current status unknown",
            });
        }
    });
    security.add(&active);
    let status = description("");
    security.set_description(Some(&crate::widgets::tr("Disabling mitigations can expose sensitive information to untrusted code, including websites. Performance impact varies by processor and workload.")));
    let target = status.downgrade();
    app.bind_for(Surface::Full, &status, move |state| {
        if let Some(label) = target.upgrade() {
            label.set_text(&status_text(state));
        }
    });
    toggle(
        app,
        Surface::Full,
        &security,
        "Workarounds for CPU vulnerabilities",
        |s| s.boot.configured == Mitigations::Auto,
        |enabled| Action::System {
            operation: SystemAction::SetMitigations { enabled },
        },
    );
    parent.append(&status);
    let restart = adw::Banner::new("Restart to apply the new CPU security setting.");
    parent.prepend(&restart);
    let target = restart.downgrade();
    app.bind_for(Surface::Full, &restart, move |s| {
        if let Some(b) = target.upgrade() {
            b.set_revealed(s.boot.reboot_required);
        }
    });
    let startup = group(parent, "Startup");
    startup.set_description(Some(
        &crate::widgets::tr("The boot menu provides access to recovery, verbose startup and firmware settings."),
    ));
    toggle(
        app,
        Surface::Full,
        &startup,
        "Show the boot menu",
        |s| s.boot.menu.configured == BootMenu::Menu,
        |visible| Action::System {
            operation: SystemAction::SetBootMenu { visible },
        },
    );
    let menu_note = description("");
    parent.append(&menu_note);
    let target = menu_note.downgrade();
    app.bind_for(Surface::Full, &menu_note, move |state| {
        if let Some(label) = target.upgrade() {
            label.set_text(if state.boot.menu.available {
                if state.boot.menu.configured == BootMenu::Menu {
                    "The menu will appear at the next restart."
                } else {
                    "The next restart will skip the menu."
                }
            } else {
                state.boot.menu.reason.as_str()
            });
        }
    });
}

fn status_text(state: &Snapshot) -> String {
    let wanted = state.boot.configured.label();
    if !state.boot.available {
        return format!(
            "Configured: {wanted}. {}",
            if state.boot.reason.is_empty() {
                "The boot entries could not be read."
            } else {
                &state.boot.reason
            }
        );
    }
    match state.boot.applied {
        Some(applied) if state.boot.reboot_required => format!(
            "Configured: {wanted}. The system is still running with the workarounds {}; restart to apply the change.",
            match applied {
                Mitigations::Off => "off",
                Mitigations::Auto => "on",
            }
        ),
        Some(applied) => format!(
            "Configured: {wanted}. The system is running with the workarounds {}.",
            match applied {
                Mitigations::Off => "off",
                Mitigations::Auto => "on",
            }
        ),
        None => format!("Configured: {wanted}. {}", state.boot.reason),
    }
}

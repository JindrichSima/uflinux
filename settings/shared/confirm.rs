//! The sheet that asks before something the user made goes away.
//!
//! Every destructive row in either interface goes through here, because one
//! click on the wrong row should not be a command: removing a printer, forgetting
//! a network and deleting a VPN tunnel are all unrecoverable in the same way, and
//! they should look and answer the same. The verb is on the button, Cancel is the
//! answer Escape gives, and the sheet is gone before the action runs, so a row
//! that no longer exists cannot stay on screen showing the values it had.

use crate::{app::App, widgets::*};
use adw::prelude::*;
use std::rc::Rc;

/// `title` asks the question, `body` names the thing at stake, `action` is the
/// destructive verb. `on_confirm` runs against the live application once the
/// answer is in, which is where a caller closes its own dialog or refreshes the
/// page the row came from.
pub fn confirm(
    app: &Rc<App>,
    title: &str,
    body: &str,
    action: &str,
    on_confirm: impl FnOnce(&Rc<App>) + 'static,
) {
    let dialog = adw::AlertDialog::builder()
        .heading(tr(title))
        .body(tr(body))
        .build();
    dialog.add_response("cancel", &tr("Cancel"));
    dialog.add_response("confirm", &tr(action));
    dialog.set_response_appearance("confirm", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let target = Rc::downgrade(app);
    let on_confirm = std::cell::Cell::new(Some(on_confirm));
    dialog.connect_response(Some("confirm"), move |_, _| {
        if let (Some(app), Some(on_confirm)) = (target.upgrade(), on_confirm.take()) {
            on_confirm(&app);
        }
    });
    #[cfg(not(uflinux_setup))]
    if app.quick_window().is_some() {
        // The confirmation may use a separate window. Keep its flyout open
        // while focus is in the dialog.
        app.quick_confirmation.set(Some(&dialog));
        let target = Rc::downgrade(app);
        dialog.connect_closed(move |dialog| {
            if let Some(app) = target.upgrade()
                && app.quick_confirmation.upgrade().as_ref() == Some(dialog)
            {
                app.quick_confirmation.set(None);
            }
        });
    }
    dialog.present(app.parent().as_ref());
}

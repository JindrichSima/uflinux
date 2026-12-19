//! The sheet that asks before something the user made goes away.
//!
//! Every destructive row in either interface goes through here, because one
//! click on the wrong row should not be a command: removing a printer, forgetting
//! a network and deleting a VPN tunnel are all unrecoverable in the same way, and
//! they should look and answer the same. The verb is on the button, Cancel is the
//! answer Escape gives, and the sheet is gone before the action runs, so a row
//! that no longer exists cannot stay on screen showing the values it had.

use crate::{app::App, widgets::*};
use gtk::prelude::*;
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
    let (window, parent) = sheet(app, title);
    parent.append(&description(body));
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    buttons.set_hexpand(true);
    let cancel = gtk::Button::with_label(&tr("Cancel"));
    cancel.add_css_class("flat");
    let closed = window.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(window) = closed.upgrade() {
            window.close();
        }
    });
    let answer = gtk::Button::with_label(&tr(action));
    answer.add_css_class("destructive-action");
    window.set_default(&answer);
    let closed = window.downgrade();
    let target = Rc::downgrade(app);
    // A button answers more than once until the sheet is gone, and the caller's
    // follow-up is a `FnOnce`, so it is taken rather than called.
    let on_confirm = std::cell::Cell::new(Some(on_confirm));
    answer.connect_clicked(move |_| {
        // Away first: the caller's own dialog may be about to lose the thing it
        // was showing details of.
        if let Some(window) = closed.upgrade() {
            window.close();
        }
        if let (Some(app), Some(on_confirm)) = (target.upgrade(), on_confirm.take()) {
            on_confirm(&app);
        }
    });
    buttons.append(&cancel);
    buttons.append(&answer);
    parent.append(&buttons);
    window.present();
}

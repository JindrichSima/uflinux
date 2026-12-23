use super::*;
use crate::locale_ui;
use std::cell::RefCell;
use uflinux_locale::{Kind, Language, Preferences};

struct Editor {
    body: gtk::Box,
    draft: RefCell<Preferences>,
    saved: RefCell<Preferences>,
    system: Preferences,
    controls: gtk::Box,
    pending: RefCell<Option<Preferences>>,
}

impl Editor {
    fn render(self: &Rc<Self>) {
        while let Some(w) = self.body.first_child() {
            self.body.remove(&w)
        }
        let draft = self.draft.borrow();
        let effective = draft.effective(&self.system);
        let translate: locale_ui::Translate = Rc::new(|s| tr(s).to_string());
        let display = Language::session().locale;
        for kind in [Kind::Display, Kind::Region, Kind::Keyboard] {
            let weak = Rc::downgrade(self);
            locale_ui::row(
                &self.body,
                kind,
                &effective,
                if kind == Kind::Region {
                    &effective.locale
                } else {
                    display
                },
                "uflinux-installer",
                translate.clone(),
                move |id| {
                    if let Some(editor) = weak.upgrade() {
                        editor.draft.borrow_mut().select(kind, &id);
                        editor.render();
                    }
                },
            );
            if kind == Kind::Region {
                locale_ui::preview(&self.body, effective.formats(), &translate)
            }
        }
        self.controls.set_visible(*draft != *self.saved.borrow());
    }
}
pub fn page(app: &Rc<App>, parent: &gtk::Box) {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    parent.append(&body);
    let timezone = gtk::Button::with_label(&tr("Date & Time"));
    timezone.set_halign(gtk::Align::Start);
    timezone.add_css_class("flat");
    let weak = Rc::downgrade(app);
    timezone.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.open_page("datetime")
        }
    });
    let reset = gtk::Button::with_label(&tr("Restore system defaults"));
    reset.set_halign(gtk::Align::Start);
    reset.add_css_class("flat");
    let links = actions();
    links.append(&reset);
    links.append(&timezone);
    parent.append(&links);
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    controls.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label(&tr("Cancel"));
    let apply = gtk::Button::with_label(&tr("Apply"));
    apply.add_css_class("suggested-action");
    controls.append(&cancel);
    controls.append(&apply);
    parent.append(&controls);
    let saved = app.state.borrow().localization.clone();
    let editor = Rc::new(Editor {
        body,
        controls,
        system: Preferences::system(),
        draft: RefCell::new(saved.clone()),
        saved: RefCell::new(saved),
        pending: RefCell::new(None),
    });
    editor.render();
    let weak = Rc::downgrade(&editor);
    reset.connect_clicked(move |_| {
        if let Some(editor) = weak.upgrade() {
            editor.draft.replace(Preferences::default());
            editor.render();
        }
    });
    let weak = Rc::downgrade(&editor);
    cancel.connect_clicked(move |_| {
        if let Some(editor) = weak.upgrade() {
            editor.draft.replace(editor.saved.borrow().clone());
            editor.render();
        }
    });
    let weak = Rc::downgrade(&editor);
    let app_weak = Rc::downgrade(app);
    apply.connect_clicked(move |button| {
        if let (Some(editor), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
            let preferences = editor.draft.borrow().clone();
            editor.pending.replace(Some(preferences.clone()));
            app.execute(
                Action::SetLocalization { preferences },
                Some(button.clone().upcast()),
            );
        }
    });
    let app_weak = Rc::downgrade(app);
    app.bind_for(Surface::Full, parent, move |s| {
        if s.error.is_some() {
            editor.pending.take();
        }
        if *editor.saved.borrow() == s.localization {
            return;
        }
        let applied = editor.pending.borrow().as_ref() == Some(&s.localization);
        if *editor.draft.borrow() == *editor.saved.borrow() || applied {
            editor.draft.replace(s.localization.clone());
        }
        editor.saved.replace(s.localization.clone());
        editor.render();
        if applied {
            editor.pending.take();
            let Some(window) = app_weak.upgrade().and_then(|a| a.parent()) else {
                return;
            };
            let dialog = adw::AlertDialog::new(
                Some(&tr("Log out to apply changes")),
                Some(&tr("Save your work before logging out.")),
            );
            dialog.add_response("later", &tr("Later"));
            dialog.add_response("logout", &tr("Log out"));
            dialog.set_close_response("later");
            dialog.connect_response(Some("logout"), move |_, _| {
                glib::spawn_future_local(async {
                    if let Err(error) = settings_core::power::logout().await {
                        eprintln!("Logout failed: {error}");
                    }
                });
            });
            dialog.present(Some(&window));
        }
    });
}

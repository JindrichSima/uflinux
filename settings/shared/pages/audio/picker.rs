use super::*;

pub(super) fn title(input: bool) -> glib::GString {
    if input {
        tr("Choose input device")
    } else {
        tr("Choose output device")
    }
}

pub(super) fn display_name(device: &AudioDevice) -> &str {
    if device.description.is_empty() {
        &device.name
    } else {
        &device.description
    }
}

struct Choice {
    id: String,
    label: String,
    current: bool,
}

/// Both directions share a picker. The volume page stays alive behind it so
/// going back preserves the tab, sliders and per-application controls.
pub(super) struct Picker {
    pages: glib::WeakRef<adw::NavigationView>,
    input: Cell<bool>,
    title: gtk::Label,
    model: gio::ListStore,
    view: gtk::ListView,
}

impl Picker {
    pub(super) fn new(app: &Rc<App>, pages: &adw::NavigationView) -> Rc<Self> {
        let page = column();
        let header = flyout::line();
        header.add_css_class("quick-header");
        let back = flyout::back_button();
        header.append(&back);
        let title = flyout::name_label(&title(false));
        title.add_css_class("title-3");
        header.append(&title);
        page.append(&header);
        let model = gio::ListStore::new::<glib::BoxedAnyObject>();
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, object| {
            let item = object.downcast_ref::<gtk::ListItem>().unwrap();
            let row = flyout::line();
            row.add_css_class("quick-row");
            row.append(&flyout::name_label(""));
            let check = gtk::Image::from_icon_name("object-select-symbolic");
            check.add_css_class("accent");
            row.append(&check);
            item.set_child(Some(&row));
        });
        factory.connect_bind(|_, object| {
            let item = object.downcast_ref::<gtk::ListItem>().unwrap();
            let value = item.item().and_downcast::<glib::BoxedAnyObject>().unwrap();
            let choice = value.borrow::<Choice>();
            let row = item.child().unwrap();
            let label = row.first_child().and_downcast::<gtk::Label>().unwrap();
            label.set_label(&choice.label);
            row.last_child()
                .unwrap()
                .set_opacity(if choice.current { 1. } else { 0. });
            if choice.current {
                label.add_css_class("heading");
                item.set_accessible_label(&format!("{} {}", choice.label, tr("(selected)")));
            } else {
                label.remove_css_class("heading");
                item.set_accessible_label(&choice.label);
            }
        });
        let view = gtk::ListView::new(
            Some(gtk::NoSelection::new(Some(model.clone()))),
            Some(factory),
        );
        view.set_single_click_activate(true);
        view.set_show_separators(true);
        view.add_css_class("audio-devices");
        page.append(&flyout::list_scroll(&view));
        let devices = adw::NavigationPage::new(&page, title.text().as_str());
        devices.set_tag(Some("devices"));
        pages.add(&devices);
        let picker = Rc::new(Self {
            pages: pages.downgrade(),
            input: Cell::new(false),
            title,
            model,
            view,
        });
        let weak = Rc::downgrade(app);
        let target = Rc::downgrade(&picker);
        picker.view.connect_activate(move |_, index| {
            let (Some(app), Some(picker)) = (weak.upgrade(), target.upgrade()) else {
                return;
            };
            let Some(item) = picker
                .model
                .item(index)
                .and_downcast::<glib::BoxedAnyObject>()
            else {
                return;
            };
            let choice = item.borrow::<Choice>();
            picker.back();
            if !choice.current {
                app.execute(
                    Action::SetDefault {
                        input: picker.input.get(),
                        device: choice.id.clone(),
                    },
                    None,
                );
            }
        });
        let target = Rc::downgrade(&picker);
        app.bind_for(Surface::Quick, &page, move |s| {
            if let Some(picker) = target.upgrade()
                && picker
                    .pages
                    .upgrade()
                    .is_some_and(|p| p.visible_page_tag().as_deref() == Some("devices"))
            {
                picker.refresh(&s.audio);
            }
        });
        picker
    }

    fn back(&self) {
        if let Some(pages) = self.pages.upgrade() {
            pages.pop();
        }
    }

    pub(super) fn open(&self, origin: &gtk::Button, input: bool, audio: &Audio) {
        let Some(pages) = self.pages.upgrade() else {
            return;
        };
        // NavigationView restores the focused control on pop, including pointer activation.
        origin.grab_focus();
        self.input.set(input);
        self.title.set_label(&title(input));
        if let Some(index) = self.refresh(audio) {
            if let Some(page) = pages.find_page("devices") {
                page.set_title(&title(input));
                pages.push(&page);
            }
            self.view
                .scroll_to(index, gtk::ListScrollFlags::FOCUS, None);
        }
    }

    fn refresh(&self, audio: &Audio) -> Option<u32> {
        let (devices, default) = if self.input.get() {
            (&audio.inputs, &audio.default_input)
        } else {
            (&audio.outputs, &audio.default_output)
        };
        if !audio.available || devices.is_empty() {
            self.back();
            return None;
        }
        // Keep unchanged items (including the focused row) across hotplug and
        // volume updates. Match by backend ID, never by the display label.
        let matches = |index: usize, device: &AudioDevice| {
            let Some(item) = self
                .model
                .item(index as u32)
                .and_downcast::<glib::BoxedAnyObject>()
            else {
                return false;
            };
            let old = item.borrow::<Choice>();
            old.id == device.name
                && old.label == display_name(device)
                && old.current == (device.name == *default)
        };
        let old_len = self.model.n_items() as usize;
        let start = devices
            .iter()
            .enumerate()
            .take_while(|(i, d)| matches(*i, d))
            .count();
        let end = devices[start..]
            .iter()
            .rev()
            .take(old_len - start)
            .enumerate()
            .take_while(|(i, d)| matches(old_len - 1 - i, d))
            .count();
        if start != old_len || start != devices.len() {
            let changed = devices[start..devices.len() - end]
                .iter()
                .map(|d| {
                    glib::BoxedAnyObject::new(Choice {
                        id: d.name.clone(),
                        label: display_name(d).to_owned(),
                        current: d.name == *default,
                    })
                })
                .collect::<Vec<_>>();
            self.model
                .splice(start as u32, (old_len - start - end) as u32, &changed);
        }
        Some(devices.iter().position(|d| d.name == *default).unwrap_or(0) as u32)
    }
}

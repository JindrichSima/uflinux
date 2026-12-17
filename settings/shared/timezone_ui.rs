use gtk::prelude::*;
use settings_core::zones;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone)]
pub struct Picker {
    model: gtk::StringList,
    selection: gtk::SingleSelection,
    selected: Rc<RefCell<String>>,
}

impl Picker {
    pub fn new(
        parent: &gtk::Box,
        selected: &str,
        tr: &dyn Fn(&str) -> String,
        changed: impl Fn(String) + 'static,
    ) -> Self {
        let search = gtk::SearchEntry::builder()
            .placeholder_text(tr("Find a city or time zone"))
            .build();
        parent.append(&search);
        let model = gtk::StringList::new(&[]);
        let selection = gtk::SingleSelection::new(Some(model.clone()));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, object| {
            let item = object.downcast_ref::<gtk::ListItem>().unwrap();
            let label = gtk::Label::builder()
                .xalign(0.)
                .margin_top(7)
                .margin_bottom(7)
                .margin_start(10)
                .build();
            item.set_child(Some(&label));
        });
        factory.connect_bind(|_, object| {
            let item = object.downcast_ref::<gtk::ListItem>().unwrap();
            if let (Some(label), Some(zone)) = (
                item.child().and_downcast::<gtk::Label>(),
                item.item().and_downcast::<gtk::StringObject>(),
            ) {
                label.set_label(&zone.string().replace('_', " "));
            }
        });
        let list = gtk::ListView::new(Some(selection.clone()), Some(factory));
        list.add_css_class("boxed-list");
        list.set_single_click_activate(true);
        parent.append(
            &gtk::ScrolledWindow::builder()
                .min_content_height(100)
                .max_content_height(175)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .child(&list)
                .build(),
        );
        let picker = Self {
            model,
            selection,
            selected: Rc::new(RefCell::new(selected.into())),
        };
        picker.populate("");
        let filtered = picker.clone();
        search.connect_search_changed(move |entry| filtered.populate(&entry.text()));
        let current = picker.clone();
        list.connect_activate(move |_, index| {
            if let Some(zone) = current.model.string(index) {
                current.select(&zone);
                changed(zone.into());
            }
        });
        picker
    }

    fn populate(&self, query: &str) {
        let names = zones::search(query)
            .map(|zone| zone.id.as_str())
            .collect::<Vec<_>>();
        self.model.splice(0, self.model.n_items(), &names);
        self.sync_selection(&self.selected.borrow());
    }

    pub fn select(&self, zone: &str) {
        self.selected.replace(zone.into());
        self.sync_selection(zone);
    }

    fn sync_selection(&self, zone: &str) {
        let index = (0..self.model.n_items())
            .find(|&index| self.model.string(index).as_deref() == Some(zone));
        self.selection
            .set_selected(index.unwrap_or(gtk::INVALID_LIST_POSITION));
    }
}

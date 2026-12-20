use super::*;
use std::cell::{Cell, RefCell};

const PRESETS: [FontRenderingPreset; 3] = [
    FontRenderingPreset::Natural,
    FontRenderingPreset::Balanced,
    FontRenderingPreset::Sharp,
];

fn description(preset: FontRenderingPreset) -> glib::GString {
    tr(match preset {
        FontRenderingPreset::Natural => mark("Smooth letter shapes and spacing"),
        FontRenderingPreset::Balanced => mark("Adapt text to the display automatically"),
        FontRenderingPreset::Sharp => mark("Align letters to pixels for small text"),
    })
}

pub(super) fn controls(app: &Rc<App>, parent: &gtk::Box) {
    let section = group(parent, "Text");
    section.set_description(Some(&tr(
        "Some applications need to be reopened to show changes.",
    )));
    let combo = combo_row(
        &section,
        "Font rendering",
        &[mark("Natural"), mark("Balanced"), mark("Sharp")],
        1,
    );
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 80., 200., 5.);
    scale.set_hexpand(true);
    scale.set_draw_value(true);
    scale.set_digits(0);
    scale.set_format_value_func(|_, v| format!("{v:.0}%"));
    scale.add_mark(100., gtk::PositionType::Bottom, None);
    scale.update_property(&[gtk::accessible::Property::Label(&tr("Text size"))]);
    let reset = gtk::Button::with_label(&tr("Reset"));
    reset.set_valign(gtk::Align::Center);
    let size = adw::ActionRow::builder()
        .title(tr("Text size"))
        .activatable_widget(&scale)
        .build();
    size.add_suffix(&reset);
    section.add(&size);
    let slider = adw::PreferencesRow::new();
    slider.set_child(Some(&scale));
    section.add(&slider);
    let sample = gtk::Box::new(gtk::Orientation::Vertical, 5);
    sample.add_css_class("text-sample");
    for (value, class) in [
        (tr("Text preview"), "heading"),
        (tr("The quick brown fox jumps over the lazy dog."), "body"),
        (
            "Příliš žluťoučký kůň   ·   日本語   中文   한국어   🌍".into(),
            "dim-label",
        ),
        ("09:41    12.5 GB    100%".into(), "numeric"),
        ("user@uflinux ~ ❯  ls -la".into(), "monospace"),
    ] {
        let label = gtk::Label::new(Some(&value));
        label.add_css_class(class);
        label.set_xalign(0.);
        label.set_wrap(true);
        label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        sample.append(&label);
    }
    let row = adw::PreferencesRow::new();
    row.set_child(Some(&sample));
    section.add(&row);

    // Keep an external, non-step value intact until the slider itself moves.
    let updating = Rc::new(Cell::new(false));
    let pending = Rc::new(RefCell::new(None::<glib::SourceId>));
    let current = Rc::new(Cell::new(1.0));
    let weak = Rc::downgrade(app);
    let flag = updating.clone();
    let value = current.clone();
    let timer = pending.clone();
    combo.connect_selected_notify(move |combo| {
        if flag.get() {
            return;
        }
        if let Some(id) = timer.take() {
            id.remove();
        }
        if let Some(app) = weak.upgrade()
            && let Some(&preset) = PRESETS.get(combo.selected() as usize)
        {
            combo.set_subtitle(&description(preset));
            app.execute(
                Action::SetTextRendering {
                    preset,
                    scale: value.get(),
                },
                None,
            );
        }
    });
    let weak = Rc::downgrade(app);
    let flag = updating.clone();
    let value = current.clone();
    let timer = pending.clone();
    let select = combo.downgrade();
    scale.connect_value_changed(move |slider| {
        if flag.get() {
            return;
        }
        let Some(combo) = select.upgrade() else {
            return;
        };
        let Some(&preset) = PRESETS.get(combo.selected() as usize) else {
            return;
        };
        let scale = (slider.value() / 5.).round() / 20.;
        flag.set(true);
        slider.set_value(scale * 100.);
        flag.set(false);
        value.set(scale);
        if let Some(id) = timer.take() {
            id.remove();
        }
        let weak = weak.clone();
        let timer2 = timer.clone();
        timer.replace(Some(glib::timeout_add_local_once(
            std::time::Duration::from_millis(180),
            move || {
                timer2.take();
                if let Some(app) = weak.upgrade() {
                    app.execute(Action::SetTextRendering { preset, scale }, None);
                }
            },
        )));
    });
    let timer = pending.clone();
    let weak = Rc::downgrade(app);
    reset.connect_clicked(move |_| {
        if let Some(id) = timer.take() {
            id.remove();
        }
        if let Some(app) = weak.upgrade() {
            app.execute(
                Action::SetTextRendering {
                    preset: FontRenderingPreset::Balanced,
                    scale: 1.0,
                },
                None,
            );
        }
    });
    let select = combo.downgrade();
    let slider = scale.downgrade();
    app.bind_for(Surface::Full, &section, move |s| {
        if pending.borrow().is_some() {
            return;
        }
        let (Some(combo), Some(slider)) = (select.upgrade(), slider.upgrade()) else {
            return;
        };
        updating.set(true);
        let preset = s.appearance.font_rendering;
        combo.set_selected(PRESETS.iter().position(|p| *p == preset).unwrap_or(1) as u32);
        combo.set_subtitle(&description(preset));
        current.set(s.appearance.text_scale);
        slider.set_value(s.appearance.text_scale * 100.);
        updating.set(false);
    });
}

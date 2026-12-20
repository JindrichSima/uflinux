use super::*;
use std::f64::consts::TAU;

// The same symbolic silhouettes scale from list rows to the detail sheet.
fn symbol(id: &str, size: i32) -> gtk::Widget {
    if !matches!(id, "left" | "right" | "case" | "earbud") {
        let image = gtk::Image::from_icon_name("battery-good-symbolic");
        image.set_pixel_size(size);
        return image.upcast();
    }
    let area = gtk::DrawingArea::builder()
        .content_width(size)
        .content_height(size)
        .build();
    let id = id.to_owned();
    area.set_draw_func(move |w, c, width, height| {
        let color = w.color();
        c.set_source_rgba(
            color.red() as f64,
            color.green() as f64,
            color.blue() as f64,
            color.alpha() as f64,
        );
        c.scale(width as f64 / 32., height as f64 / 32.);
        if id == "case" {
            c.arc(9., 13., 7., TAU / 2., TAU * 0.75);
            c.arc(23., 13., 7., TAU * 0.75, TAU);
            c.line_to(2., 13.);
            let _ = c.fill();
            c.move_to(2., 15.);
            c.line_to(30., 15.);
            c.arc(22., 19., 8., 0., TAU / 4.);
            c.arc(10., 19., 8., TAU / 4., TAU / 2.);
            c.close_path();
            c.new_sub_path();
            c.arc(16., 19., 1.4, 0., TAU);
            c.set_fill_rule(gtk::cairo::FillRule::EvenOdd);
            let _ = c.fill();
        } else {
            if id == "right" {
                c.translate(32., 0.);
                c.scale(-1., 1.);
            }
            c.move_to(16., 3.);
            c.curve_to(30., 3., 30., 18., 18., 18.);
            c.line_to(16., 27.);
            c.curve_to(15., 32., 8., 31., 9., 26.);
            c.line_to(10., 16.);
            c.curve_to(3., 11., 7., 3., 16., 3.);
            c.close_path();
            c.new_sub_path();
            c.arc(19., 9., 2.8, 0., TAU);
            c.new_sub_path();
            c.arc(11., 10., 1.2, 0., TAU);
            c.set_fill_rule(gtk::cairo::FillRule::EvenOdd);
            let _ = c.fill();
        }
    });
    area.upcast()
}

pub(super) fn group(parts: &[BatteryPart], compact: bool) -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, if compact { 12 } else { 6 });
    line.set_homogeneous(!compact);
    if !compact && parts.len() > 3 {
        let rows = column();
        for row in parts.chunks(3) {
            rows.append(&group(row, false));
        }
        return rows;
    }
    for part in parts.iter().take(3) {
        let cell = gtk::Box::new(
            if compact {
                gtk::Orientation::Horizontal
            } else {
                gtk::Orientation::Vertical
            },
            if compact { 3 } else { 5 },
        );
        let graphic = symbol(&part.id, if compact { 16 } else { 32 });
        graphic.set_halign(gtk::Align::Center);
        cell.append(&graphic);
        let text = format!(
            "{}%{}",
            part.percent,
            if part.charging == Some(true) {
                " ⚡"
            } else {
                ""
            }
        );
        let label = gtk::Label::new(Some(&text));
        label.add_css_class("numeric");
        if !compact {
            cell.set_hexpand(true);
            cell.add_css_class("bt-component");
            let title = gtk::Label::new(Some(&part.label));
            title.set_ellipsize(gtk::pango::EllipsizeMode::End);
            title.add_css_class("dim-label");
            cell.append(&title);
            label.add_css_class("heading");
        }
        cell.append(&label);
        if !compact {
            let meter = gtk::ProgressBar::new();
            meter.set_fraction(part.percent as f64 / 100.);
            meter.update_property(&[gtk::accessible::Property::Label(&part.label)]);
            cell.append(&meter);
        }
        if part.percent <= 10 {
            cell.add_css_class("bt-critical");
        } else if part.percent < 20 {
            cell.add_css_class("bt-low");
        }
        // The screen-reader and tooltip text, as one sentence per state: a language
        // that puts the percentage before the device name, or that spells "charging"
        // as a verb phrase, cannot be served by gluing ", charging" onto the end.
        let accessible = crate::widgets::tr(if part.charging == Some(true) {
            flyout::mark("{label} {percent}% · charging")
        } else {
            flyout::mark("{label} {percent}%")
        })
        .replace("{label}", &part.label)
        .replace("{percent}", &part.percent.to_string());
        label.update_property(&[gtk::accessible::Property::Label(&accessible)]);
        cell.set_tooltip_text(Some(&accessible));
        line.append(&cell);
    }
    if compact && parts.len() > 3 {
        line.append(&gtk::Label::new(Some(&format!("+{}", parts.len() - 3))));
    }
    line
}

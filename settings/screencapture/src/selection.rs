//! Monitor-local selection. Drag the interior to move, or an edge to resize.
use crate::backend::Region;
use gtk::{gdk, prelude::*};
use std::{cell::Cell, rc::Rc};

const MIN: i32 = 8;
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Draw,
    Move,
    Resize(i32, i32),
}

impl Rect {
    fn hit(self, x: i32, y: i32) -> Drag {
        if x < self.left - 7 || x > self.right + 7 || y < self.top - 7 || y > self.bottom + 7 {
            return Drag::Draw;
        }
        let edge = |v: i32, a: i32, b: i32| {
            if (v - a).abs() <= 7 {
                -1
            } else if (v - b).abs() <= 7 {
                1
            } else {
                0
            }
        };
        match (
            edge(x, self.left, self.right),
            edge(y, self.top, self.bottom),
        ) {
            (0, 0) => Drag::Move,
            (a, b) => Drag::Resize(a, b),
        }
    }

    fn change(self, drag: Drag, dx: i32, dy: i32, w: i32, h: i32) -> Self {
        let mut r = self;
        match drag {
            Drag::Draw => {
                let x = (r.left + dx).clamp(0, w);
                let y = (r.top + dy).clamp(0, h);
                r.right = x.max(r.left);
                r.bottom = y.max(r.top);
                r.left = x.min(r.left);
                r.top = y.min(r.top);
            }
            Drag::Move => {
                let dx = dx.clamp(-r.left, w - r.right);
                let dy = dy.clamp(-r.top, h - r.bottom);
                r.left += dx;
                r.right += dx;
                r.top += dy;
                r.bottom += dy;
            }
            Drag::Resize(x, y) => {
                if x < 0 {
                    r.left = (r.left + dx).clamp(0, r.right - MIN)
                }
                if x > 0 {
                    r.right = (r.right + dx).clamp(r.left + MIN, w)
                }
                if y < 0 {
                    r.top = (r.top + dy).clamp(0, r.bottom - MIN)
                }
                if y > 0 {
                    r.bottom = (r.bottom + dy).clamp(r.top + MIN, h)
                }
            }
        }
        r
    }
}

pub fn area(
    output: gdk::Rectangle,
    scale: f64,
    on_change: impl Fn(Option<Region>) + 'static,
) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_cursor_from_name(Some("crosshair"));
    let selection = Rc::new(Cell::new(None::<Rect>));
    let state = selection.clone();
    area.set_draw_func(move |_, cr, width, height| {
        cr.set_fill_rule(gtk::cairo::FillRule::EvenOdd);
        cr.rectangle(0., 0., width.into(), height.into());
        if let Some(r) = state.get() {
            cr.rectangle(
                r.left.into(),
                r.top.into(),
                (r.right - r.left).into(),
                (r.bottom - r.top).into(),
            );
        }
        cr.set_source_rgba(0., 0., 0., 0.46);
        let _ = cr.fill();
        let Some(r) = state.get() else { return };
        let (x, y, w, h) = (
            r.left as f64,
            r.top as f64,
            (r.right - r.left) as f64,
            (r.bottom - r.top) as f64,
        );
        cr.rectangle(x, y, w, h);
        cr.set_source_rgb(0.25, 0.61, 1.);
        cr.set_line_width(2.);
        let _ = cr.stroke();
        for (u, v) in [
            (0., 0.),
            (0.5, 0.),
            (1., 0.),
            (1., 0.5),
            (1., 1.),
            (0.5, 1.),
            (0., 1.),
            (0., 0.5),
        ] {
            cr.arc(x + w * u, y + h * v, 4.5, 0., std::f64::consts::TAU);
            cr.set_source_rgb(1., 1., 1.);
            let _ = cr.fill_preserve();
            cr.set_source_rgb(0.16, 0.46, 0.92);
            let _ = cr.stroke();
        }
        let label = format!(
            "{} × {}",
            (w * scale).round() as i32,
            (h * scale).round() as i32
        );
        cr.select_font_face(
            "sans",
            gtk::cairo::FontSlant::Normal,
            gtk::cairo::FontWeight::Bold,
        );
        cr.set_font_size(13.);
        let tw = cr.text_extents(&label).map(|t| t.width()).unwrap_or(80.);
        let cx = (x + w / 2.).clamp(
            tw / 2. + 18.,
            (width as f64 - tw / 2. - 18.).max(tw / 2. + 18.),
        );
        let cy = if y >= 42. { y - 23. } else { y + 23. };
        cr.set_source_rgba(0.08, 0.09, 0.12, 0.94);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        cr.set_line_width(28.);
        cr.move_to(cx - tw / 2., cy);
        cr.line_to(cx + tw / 2., cy);
        let _ = cr.stroke();
        cr.move_to(cx - tw / 2., cy + 4.5);
        cr.set_source_rgb(1., 1., 1.);
        let _ = cr.show_text(&label);
    });
    let hover = gtk::EventControllerMotion::new();
    let state = selection.clone();
    hover.connect_motion(move |motion, x, y| {
        let cursor = match state.get().map(|r| r.hit(x as i32, y as i32)) {
            Some(Drag::Move) => "move",
            Some(Drag::Resize(0, _)) => "ns-resize",
            Some(Drag::Resize(_, 0)) => "ew-resize",
            Some(Drag::Resize(a, b)) if a == b => "nwse-resize",
            Some(Drag::Resize(..)) => "nesw-resize",
            _ => "crosshair",
        };
        if let Some(area) = motion.widget() {
            area.set_cursor_from_name(Some(cursor));
        }
    });
    area.add_controller(hover);
    let drag = gtk::GestureDrag::new();
    let start = Rc::new(Cell::new(None));
    let state = selection.clone();
    let origin = start.clone();
    drag.connect_drag_begin(move |_, x, y| {
        let (x, y) = (x.round() as i32, y.round() as i32);
        let hit = state.get().map_or(Drag::Draw, |r| r.hit(x, y));
        let rect = state.get().filter(|_| hit != Drag::Draw).unwrap_or(Rect {
            left: x,
            top: y,
            right: x,
            bottom: y,
        });
        origin.set(Some((rect, hit)));
    });
    let weak = area.downgrade();
    let update = Rc::new(move |dx: f64, dy: f64, finished: bool| {
        let (Some(area), Some((r, hit))) = (weak.upgrade(), start.get()) else {
            return;
        };
        let r = r.change(
            hit,
            dx.round() as i32,
            dy.round() as i32,
            output.width(),
            output.height(),
        );
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        let valid = width >= MIN && height >= MIN;
        selection.set((valid || !finished).then_some(r));
        on_change((finished && valid).then_some(Region {
            output,
            x: r.left,
            y: r.top,
            width,
            height,
        }));
        area.queue_draw();
    });
    let motion = update.clone();
    drag.connect_drag_update(move |_, x, y| motion(x, y, false));
    drag.connect_drag_end(move |_, x, y| update(x, y, true));
    area.add_controller(drag);
    area
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn move_and_resize_stay_on_output() {
        let r = Rect {
            left: 10,
            right: 130,
            top: 15,
            bottom: 95,
        };
        assert_eq!(r.hit(10, 95), Drag::Resize(-1, 1));
        assert_eq!(r.hit(60, 45), Drag::Move);
        assert_eq!(
            r.change(Drag::Move, -90, 300, 200, 100),
            Rect {
                left: 0,
                right: 120,
                top: 20,
                bottom: 100
            }
        );
        assert_eq!(
            r.change(Drag::Resize(1, -1), -300, 300, 200, 100),
            Rect {
                right: 18,
                top: 87,
                ..r
            }
        );
    }
}

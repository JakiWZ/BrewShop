//! Vector icons drawn with the painter: egui's bundled fonts have no symbol glyphs and nothing is fetched from the network.
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, vec2};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    Search,
    Browse,
    Installed,
    Updates,
    Services,
    Settings,
    Warning,
    Back,
    Close,
    Info,
    Package,
    Log,
    Star,
    StarFilled,
}

#[cfg(test)]
pub const ALL: [Icon; 14] = [
    Icon::Search,
    Icon::Browse,
    Icon::Installed,
    Icon::Updates,
    Icon::Services,
    Icon::Settings,
    Icon::Warning,
    Icon::Back,
    Icon::Close,
    Icon::Info,
    Icon::Package,
    Icon::Log,
    Icon::Star,
    Icon::StarFilled,
];

/// Draws `icon` inside `rect` (square) in `color`.
pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let u = rect.width().min(rect.height()) / 24.0; // the design grid is 24x24
    let st = Stroke::new((1.6 * u).max(1.0), color);
    let pt = |x: f32, y: f32| c + vec2(x, y) * u; // grid coords relative to the centre
    let line = |a: Pos2, b: Pos2| {
        p.line_segment([a, b], st);
    };
    let poly = |pts: Vec<Pos2>| {
        p.add(Shape::line(pts, st));
    };
    match icon {
        Icon::Search => {
            p.circle_stroke(pt(-2.0, -2.0), 7.0 * u, st);
            line(pt(3.0, 3.0), pt(9.0, 9.0));
        }
        Icon::Browse => {
            for (x, y) in [(-9.0, -9.0), (1.0, -9.0), (-9.0, 1.0), (1.0, 1.0)] {
                p.rect_stroke(Rect::from_min_size(pt(x, y), vec2(8.0, 8.0) * u), 2.0 * u, st, egui::StrokeKind::Inside);
            }
        }
        Icon::Installed => {
            p.circle_stroke(c, 9.5 * u, st);
            poly(vec![pt(-4.5, 0.5), pt(-1.5, 3.5), pt(4.5, -3.0)]);
        }
        Icon::Updates => {
            p.circle_stroke(c, 9.5 * u, st);
            line(pt(0.0, 5.0), pt(0.0, -5.0));
            poly(vec![pt(-4.0, -1.0), pt(0.0, -5.0), pt(4.0, -1.0)]);
        }
        Icon::Services => {
            p.rect_stroke(Rect::from_center_size(c, vec2(19.0, 19.0) * u), 4.0 * u, st, egui::StrokeKind::Inside);
            p.add(Shape::convex_polygon(vec![pt(-2.5, -5.0), pt(-2.5, 5.0), pt(5.0, 0.0)], color, Stroke::NONE));
        }
        Icon::Settings => {
            p.circle_stroke(c, 3.2 * u, st);
            p.circle_stroke(c, 7.0 * u, st);
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                line(c + d * 7.0 * u, c + d * 10.0 * u);
            }
        }
        Icon::Warning => {
            poly(vec![pt(0.0, -9.5), pt(10.0, 8.0), pt(-10.0, 8.0), pt(0.0, -9.5)]);
            line(pt(0.0, -3.0), pt(0.0, 2.5));
            p.circle_filled(pt(0.0, 5.5), 1.1 * u, color);
        }
        Icon::Back => poly(vec![pt(3.5, -8.0), pt(-4.5, 0.0), pt(3.5, 8.0)]),
        Icon::Close => {
            line(pt(-6.0, -6.0), pt(6.0, 6.0));
            line(pt(6.0, -6.0), pt(-6.0, 6.0));
        }
        Icon::Info => {
            p.circle_stroke(c, 9.5 * u, st);
            line(pt(0.0, -1.0), pt(0.0, 5.5));
            p.circle_filled(pt(0.0, -4.5), 1.1 * u, color);
        }
        Icon::Log => {
            p.rect_stroke(Rect::from_center_size(c, vec2(18.0, 20.0) * u), 3.0 * u, st, egui::StrokeKind::Inside);
            for y in [-4.5, 0.0, 4.5] {
                line(pt(-5.0, y), pt(5.0, y));
            }
        }
        Icon::Star | Icon::StarFilled => {
            let pts: Vec<Pos2> = (0..10)
                .map(|k| {
                    let a = k as f32 * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2;
                    let r = if k % 2 == 0 { 10.5 } else { 4.5 };
                    pt(a.cos() * r, a.sin() * r + 0.8)
                })
                .collect();
            if icon == Icon::StarFilled {
                p.add(Shape::convex_polygon(pts, color, st));
            } else {
                let mut closed = pts;
                closed.push(closed[0]);
                poly(closed);
            }
        }
        Icon::Package => {
            let hex: Vec<Pos2> =
                (0..=6).map(|k| k as f32 * std::f32::consts::TAU / 6.0 + std::f32::consts::FRAC_PI_6).map(|a| c + vec2(a.cos(), a.sin()) * 10.0 * u).collect();
            poly(hex);
            line(c, pt(0.0, -10.0 * 0.0 + 10.0));
            line(c, pt(8.66, -5.0));
            line(c, pt(-8.66, -5.0));
        }
    }
}

/// Allocates a square of `size` and paints the icon in it.
pub fn show(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    paint(ui.painter(), rect, icon, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    /// Every icon paints something, and stays within its box (plus stroke width).
    #[test]
    fn icons_draw_inside_their_box() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(10.0, 10.0), Vec2::splat(24.0));
        for icon in ALL {
            let mut out = ctx.run_ui(Default::default(), |ui| paint(ui.painter(), rect, icon, Color32::WHITE));
            out.textures_delta.clear();
            let bounds = out.shapes.iter().map(|s| s.shape.visual_bounding_rect()).filter(|r| r.is_finite()).fold(Rect::NOTHING, |a, b| a.union(b));
            assert!(bounds.is_positive(), "{icon:?} drew nothing");
            assert!(rect.expand(2.0).contains_rect(bounds), "{icon:?} {bounds:?} leaves {rect:?}");
        }
    }
}

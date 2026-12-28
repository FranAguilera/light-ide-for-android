//! The icons drawn by the app itself.

use super::*;

/// Icons drawn with lines, so they're sharp at any size and use theme colors.
#[derive(Clone, Copy)]
pub(super) enum Glyph {
    Search,
    Settings,
    Branch,
    Folder,
    Changes,
    Hammer,
    Results,
    Log,
    Play,
    Stop,
    Phone,
}

pub(super) fn glyph(ui: &mut egui::Ui, glyph: Glyph, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 16.0), egui::Sense::hover());
    paint_glyph(ui.painter(), rect.center(), glyph, color);
}

pub(super) fn stroke(painter: &egui::Painter, a: egui::Pos2, b: egui::Pos2, pen: egui::Stroke) {
    painter.line_segment([a, b], pen);
    painter.circle_filled(a, pen.width / 2.0 - 0.15, pen.color);
    painter.circle_filled(b, pen.width / 2.0 - 0.15, pen.color);
}

/// A path through `corners`, with each corner rounded by `radius`.
pub(super) fn rounded(corners: &[egui::Pos2], radius: f32, pen: egui::Stroke) -> egui::Shape {
    let n = corners.len();
    let mut points = Vec::new();
    for (i, corner) in corners.iter().enumerate() {
        let towards = |other: egui::Pos2| {
            let way = other - *corner;
            *corner + way.normalized() * radius.min(way.length() / 2.0)
        };
        let (from, to) = (towards(corners[(i + n - 1) % n]), towards(corners[(i + 1) % n]));
        for step in 0..=6 {
            let t = step as f32 / 6.0;
            points.push(from.lerp(*corner, t).lerp(corner.lerp(to, t), t));
        }
    }
    egui::Shape::closed_line(points, pen)
}

pub(super) fn paint_glyph(painter: &egui::Painter, c: egui::Pos2, glyph: Glyph, color: Color32) {
    let p = |dx: f32, dy: f32| egui::pos2(c.x + dx, c.y + dy);
    let pen = egui::Stroke::new(1.4, color);
    match glyph {
        Glyph::Search => {
            painter.circle_stroke(p(-1.0, -1.0), 4.5, pen);
            painter.line_segment([p(2.4, 2.4), p(6.0, 6.0)], pen);
        }
        // Three sliders.
        Glyph::Settings => {
            for (dy, knob) in [(-4.5, 2.5), (0.0, -2.5), (4.5, 1.0)] {
                painter.line_segment([p(-6.0, dy), p(6.0, dy)], pen);
                painter.circle_filled(p(knob, dy), 2.2, color);
            }
        }
        Glyph::Folder => {
            let edge = [(-8.0, -6.5), (-2.6, -6.5), (-0.4, -4.0), (8.0, -4.0), (8.0, 6.5), (-8.0, 6.5)];
            painter.add(rounded(&edge.map(|(x, y)| p(x, y)), 1.8, pen));
        }
        // A page with a plus and a minus.
        Glyph::Changes => {
            let page = [(-6.5, -8.0), (6.5, -8.0), (6.5, 8.0), (-6.5, 8.0)];
            painter.add(rounded(&page.map(|(x, y)| p(x, y)), 2.4, pen));
            stroke(painter, p(-2.8, -2.6), p(2.8, -2.6), pen);
            stroke(painter, p(0.0, -5.4), p(0.0, 0.2), pen);
            stroke(painter, p(-2.8, 4.2), p(2.8, 4.2), pen);
        }
        // The head across the end of the handle.
        Glyph::Hammer => {
            let head = [(-2.2, -5.6), (0.6, -8.4), (8.4, -0.6), (5.6, 2.2)];
            painter.add(rounded(&head.map(|(x, y)| p(x, y)), 1.4, pen));
            stroke(painter, p(1.4, -1.4), p(-7.2, 7.2), egui::Stroke::new(2.0, color));
        }
        Glyph::Results => {
            painter.circle_stroke(p(-1.4, -1.4), 5.6, pen);
            stroke(painter, p(2.8, 2.8), p(7.2, 7.2), pen);
        }
        // The Logcat cat.
        Glyph::Log => {
            // Pointed ears, then around the cheeks and chin.
            let mut face = vec![p(-5.6, -8.2), p(-1.9, -4.6), p(1.9, -4.6), p(5.6, -8.2)];
            face.extend((0..=12).map(|i| {
                let (y, x) = (i as f32 * std::f32::consts::PI / 12.0).sin_cos();
                p(x * 6.0, 0.8 + y * 5.8)
            }));
            painter.add(rounded(&face, 0.7, pen));
            for side in [-1.0, 1.0] {
                painter.circle_filled(p(side * 2.4, -0.4), 1.0, color);
                let whisker = egui::Stroke::new(1.1, color);
                stroke(painter, p(side * 4.2, 1.9), p(side * 9.0, 0.9), whisker);
                stroke(painter, p(side * 4.0, 3.7), p(side * 8.6, 4.7), whisker);
            }
            let nose = vec![p(-1.3, 1.9), p(1.3, 1.9), p(0.0, 3.5)];
            painter.add(egui::Shape::convex_polygon(nose, color, egui::Stroke::NONE));
        }
        Glyph::Play => {
            let corners = [(-4.5, -6.5), (6.5, 0.0), (-4.5, 6.5)].map(|(x, y)| p(x, y));
            painter.add(egui::Shape::convex_polygon(corners.to_vec(), color, egui::Stroke::new(1.0, color)));
        }
        Glyph::Stop => {
            painter.rect_filled(egui::Rect::from_center_size(c, egui::Vec2::splat(11.0)), 2.0, color);
        }
        Glyph::Phone => {
            let phone = egui::Rect::from_center_size(c, egui::vec2(9.0, 14.0));
            painter.rect_stroke(phone, 2.0, pen, egui::StrokeKind::Middle);
            stroke(painter, p(-1.2, 4.4), p(1.2, 4.4), pen);
        }
        // A trunk with a branch leaving it.
        Glyph::Branch => {
            painter.line_segment([p(-3.0, -3.5), p(-3.0, 3.5)], pen);
            painter.add(egui::Shape::line(vec![p(-3.0, 1.0), p(-1.0, -0.5), p(3.0, -1.0), p(3.0, -3.5)], pen));
            for (dx, dy) in [(-3.0, -5.0), (-3.0, 5.0), (3.0, -5.0)] {
                painter.circle_stroke(p(dx, dy), 1.6, pen);
            }
        }
    }
}

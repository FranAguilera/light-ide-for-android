//! Small UI helpers used in several places.

use super::*;

pub(super) const GAP: i8 = 6;

pub(super) fn text_width(ui: &egui::Ui, text: &str) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    ui.painter().layout_no_wrap(text.to_string(), font, theme().text).size().x.ceil()
}

/// `text` cut to fit `width` with an ellipsis. Empty when only a letter or two would be left.
pub(super) fn cut(ui: &egui::Ui, text: &str, width: f32) -> String {
    if text_width(ui, text) <= width + 0.5 {
        return text.to_string();
    }
    if width < 28.0 {
        return String::new();
    }
    let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let fits = ends.partition_point(|end| text_width(ui, &format!("{}…", text[..*end].trim_end())) <= width);
    format!("{}…", text[..ends[fits.saturating_sub(1)]].trim_end())
}

pub(super) fn chevron(painter: &egui::Painter, centre: egui::Pos2) {
    let line = [(-3.5, -1.5), (0.0, 2.0), (3.5, -1.5)].map(|(x, y)| centre + egui::vec2(x, y));
    painter.add(egui::Shape::line(line.to_vec(), egui::Stroke::new(1.3, theme().dim)));
}

/// A rounded panel in its own color, filling its area except for `outer`.
pub(super) fn surface(
    ui: &mut egui::Ui,
    fill: Color32,
    outer: egui::Margin,
    inner: egui::Margin,
    add: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::new().inner_margin(outer).show(ui, |ui| {
        egui::Frame::new().fill(fill).corner_radius(10).inner_margin(inner).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            add(ui);
        });
    });
}

pub(super) fn menu_item(ui: &mut egui::Ui, label: &str) -> bool {
    let clicked = ui.button(label).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

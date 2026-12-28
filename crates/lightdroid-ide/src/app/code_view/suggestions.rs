//! The code completion list.

use super::*;

/// Most rows shown before the list scrolls.
const MOST_ROWS: usize = 8;

/// Opens, updates or closes the list after this frame's typing. `asked` is true for ⌃Space, which
/// works for a word of any length.
pub(super) fn update(ui: &egui::Ui, buf: &mut Buffer, code: &CodeLayout, typed: TypedKeys, asked: bool) {
    let enabled = complete::ENABLED.load(std::sync::atomic::Ordering::Relaxed);
    let caret = code.caret().filter(|_| code.response().has_focus() && buf.jump.is_none() && enabled);
    let Some(caret) = caret else {
        // Clicking the list takes focus from the editor, so keep the list open in that case.
        let pointer = ui.ctx().pointer_latest_pos();
        let clicking = |list: &Suggestions| list.rect.zip(pointer).is_some_and(|(rect, at)| rect.contains(at));
        if !buf.complete.list.as_ref().is_some_and(clicking) {
            buf.complete.list = None;
        }
        return;
    };
    let open = buf.complete.list.is_some();
    if asked || (code.edited() && (typed.text || (typed.backspace && open))) {
        let end = edit::byte_of_char(&buf.text, caret);
        if !asked && complete::is_whole_keyword(&buf.text, buf.syntax, end) {
            (buf.complete.list, buf.complete.ask) = (None, None);
            return;
        }
        let least_letters = if buf.text[..end].ends_with('.') {
            // After a dot, list the members of the type.
            0
        } else if asked || open {
            1
        } else {
            complete::SHORTEST
        };
        suggest(&mut buf.complete, &buf.text, buf.syntax, caret, least_letters, false);
    } else if buf.complete.list.as_ref().is_some_and(|list| list.at != caret || list.hash != hash_of(&buf.text)) {
        buf.complete.list = None;
    }
}

pub(super) fn accept(buf: &mut Buffer, chosen: usize) {
    let Some(list) = buf.complete.list.take() else { return };
    if let Some((cursor, scroll)) = accept_suggestion(&list, chosen, &mut buf.text, buf.syntax, buf.view) {
        buf.move_cursor_after_edit(cursor);
        buf.scroll_to = scroll.or(buf.scroll_to);
    }
}

pub(super) fn show(ui: &egui::Ui, buf: &mut Buffer, code: &CodeLayout) {
    let Some(list) = buf.complete.list.as_mut().filter(|list| !list.items.is_empty()) else { return };
    let start = edit::char_of_byte(&buf.text, list.range.start);
    let size = list_size(list, code.font_size);
    let corner = list_corner(ui, code.text_rect(start, start), size.y);
    let area = egui::Area::new(buf.id.with("complete")).order(egui::Order::Foreground).fixed_pos(corner);
    let drawn = area.show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style())
            .inner_margin(egui::Margin::same(4))
            .show(ui, |ui| rows(ui, list, size, code))
            .inner
    });
    (list.moved, list.rect) = (false, Some(drawn.response.rect));
    if let Some(clicked) = drawn.inner {
        accept(buf, clicked);
    }
}

fn row_height(font_size: f32) -> f32 {
    (font_size * 1.6).round()
}

fn list_size(list: &Suggestions, font_size: f32) -> egui::Vec2 {
    let letters = |item: &complete::Item| item.name.chars().count() + detail(item).chars().count();
    let widest = list.items.iter().map(letters).max().unwrap_or(0);
    let width = ((widest + 4) as f32 * font_size * 0.6).clamp(240.0, 760.0);
    egui::vec2(width, list.items.len().min(MOST_ROWS) as f32 * row_height(font_size))
}

fn list_corner(ui: &egui::Ui, word: egui::Rect, height: f32) -> egui::Pos2 {
    let below = word.left_bottom() + egui::vec2(-12.0, 3.0);
    let fits = below.y + height + 12.0 <= ui.ctx().content_rect().bottom();
    if fits {
        below
    } else {
        word.left_top() + egui::vec2(-12.0, -height - 15.0)
    }
}

/// Draws the rows. Returns the one clicked.
fn rows(ui: &mut egui::Ui, list: &Suggestions, size: egui::Vec2, code: &CodeLayout) -> Option<usize> {
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut clicked = None;
    egui::ScrollArea::vertical().max_height(size.y).min_scrolled_height(size.y).show(ui, |ui| {
        for (i, item) in list.items.iter().enumerate() {
            let row_size = egui::vec2(size.x, row_height(code.font_size));
            let (rect, row) = ui.allocate_exact_size(row_size, Sense::click());
            if i == list.chosen {
                ui.painter().rect_filled(rect, 3.0, theme().selection);
                if list.moved {
                    row.scroll_to_me(None);
                }
            } else if row.hovered() {
                ui.painter().rect_filled(rect, 3.0, theme().row_hover);
            }
            paint_row(ui.painter(), rect.shrink2(egui::vec2(8.0, 0.0)), item, code.font_size);
            if row.clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}

fn paint_row(painter: &egui::Painter, rect: egui::Rect, item: &complete::Item, font_size: f32) {
    let name_font = FontId::monospace(font_size);
    painter.text(rect.left_center(), Align2::LEFT_CENTER, &item.name, name_font, theme().text);
    let detail_font = FontId::proportional(font_size * 0.85);
    painter.text(rect.right_center(), Align2::RIGHT_CENTER, detail(item), detail_font, theme().dim);
}

fn detail(item: &complete::Item) -> String {
    match item.from {
        complete::From::File => String::new(),
        complete::From::Keyword => "keyword".to_string(),
        complete::From::Project => format!("{}  {}", item.kind, item.package),
        complete::From::Library | complete::From::Member => {
            format!("{}  {}  {}", item.kind, item.package, item.note)
        }
    }
}

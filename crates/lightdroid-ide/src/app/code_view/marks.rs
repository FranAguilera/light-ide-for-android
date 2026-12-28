//! Highlights drawn under and over the text, underlines and indent guides.

use super::*;

/// Most uses of a name to highlight.
const MOST_PLACES: usize = 2000;

/// Shape slots reserved before the text is drawn, so whatever is painted into them later ends up
/// under the text.
pub(super) struct Layers {
    tinted_lines: egui::layers::ShapeIdx,
    current_line: egui::layers::ShapeIdx,
    same_name: egui::layers::ShapeIdx,
    find_match: egui::layers::ShapeIdx,
}

impl Layers {
    pub(super) fn reserve(ui: &egui::Ui) -> Layers {
        let reserve = || ui.painter().add(egui::Shape::Noop);
        Layers { tinted_lines: reserve(), current_line: reserve(), same_name: reserve(), find_match: reserve() }
    }
}

pub(super) fn paint_tinted_lines(ui: &egui::Ui, buf: &mut Buffer, code: &CodeLayout, layers: &Layers) {
    let tinted = std::mem::take(&mut buf.tinted_lines);
    if tinted.is_empty() {
        return;
    }
    let shapes = tinted
        .iter()
        .map(|(lines, tint)| {
            let (top, bottom) = (code.row_top(lines.start), code.row_top(lines.end));
            // Lines missing on this side: a thin mark where they would be.
            let (top, bottom) = if lines.is_empty() { (top - 1.0, top + 1.0) } else { (top, bottom) };
            egui::Shape::rect_filled(egui::Rect::from_x_y_ranges(code.clip.x_range(), top..=bottom), 0.0, *tint)
        })
        .collect();
    ui.painter().set(layers.tinted_lines, egui::Shape::Vec(shapes));
}

pub(super) fn paint_current_line(ui: &egui::Ui, buf: &Buffer, code: &CodeLayout, layers: &Layers) {
    if !code.response().has_focus() && code.output.cursor_range.is_none() {
        return;
    }
    let top = code.row_top(buf.cursor.line.saturating_sub(1) as usize);
    let band = egui::Rect::from_x_y_ranges(code.clip.x_range(), top..=top + code.row_height);
    ui.painter().set(layers.current_line, egui::Shape::rect_filled(band, 0.0, theme().bg_current_line));
}

pub(super) fn paint_find_match(ui: &egui::Ui, buf: &Buffer, code: &CodeLayout, layers: &Layers) {
    if let Some((start, end)) = buf.find_match {
        let shape = egui::Shape::rect_filled(code.text_rect(start, end), 2.0, theme().bg_match);
        ui.painter().set(layers.find_match, shape);
    }
}

/// Tracks a name being typed after a dot, so it isn't colored as a property until the cursor leaves
/// it.
pub(super) fn update_half_typed(ui: &egui::Ui, buf: &mut Buffer, code: &CodeLayout, typed: TypedKeys) {
    let before = buf.half_typed;
    buf.half_typed = match code.caret() {
        Some(caret) if code.edited() && (typed.text || typed.backspace) => {
            complete::typed(&buf.text, buf.syntax, edit::byte_of_char(&buf.text, caret))
                .filter(|word| word.after_dot && !word.range.is_empty())
                .map(|word| HalfTyped { start_byte: word.range.start, caret })
        }
        Some(caret) => before.filter(|name| name.caret == caret),
        None => None,
    };
    if buf.half_typed != before {
        ui.ctx().request_repaint();
    }
}

pub(super) fn paint_same_name(ui: &egui::Ui, buf: &mut Buffer, code: &CodeLayout, layers: &Layers) {
    let Some(caret) = code.caret().filter(|_| !code.edited()) else {
        buf.same_name = None;
        return;
    };
    let known = buf.same_name.take().filter(|same| (same.text_hash, same.caret) == (code.text_hash, caret));
    let same = known.unwrap_or_else(|| SameName::find(buf, code.text_hash, caret));

    let tint = theme().selection.gamma_multiply(0.55);
    let shown = if same.places.len() > 1 { MOST_PLACES } else { 0 };
    let names = same.places.iter().take(shown).map(|&(start, end)| {
        let rect = code.text_rect(start, end);
        (rect, rect.expand2(egui::vec2(1.0, 0.0)), tint)
    });
    let brackets = same.brackets.into_iter().flat_map(|(open, close)| [open, close]).map(|at| {
        let rect = code.text_rect(at, at + 1);
        (rect, rect, theme().selection)
    });
    let shapes = names
        .chain(brackets)
        .filter(|(rect, ..)| code.clip.intersects(*rect))
        .map(|(_, band, color)| egui::Shape::rect_filled(band, 2.0, color))
        .collect();
    ui.painter().set(layers.same_name, egui::Shape::Vec(shapes));
    buf.same_name = Some(same);
}

pub(super) fn refresh_problems(ui: &egui::Ui, buf: &mut Buffer, code: &CodeLayout) {
    let Buffer { problems, text, syntax, base, .. } = buf;
    let hash = code.text_hash;
    let now = ui.input(|i| i.time);
    if problems.seen_hash != hash {
        // No wait for a file that was just opened.
        problems.changed_at = if problems.seen_hash == 0 { now - SYNTAX_PAUSE } else { now };
        problems.seen_hash = hash;
    }
    if problems.built.as_ref().is_none_or(|(known, _)| *known != hash) {
        problems.built = Some((hash, underlines(text, problems::build_marks(text, &problems.build))));
    }
    let rested = now - problems.changed_at;
    if problems.syntax.as_ref().is_none_or(|(known, _)| *known != hash) {
        if rested >= SYNTAX_PAUSE {
            let trusted = problems.parser_trusted == Some(true);
            let base = base.as_deref().filter(|_| trusted);
            problems.syntax = Some((hash, underlines(text, problems::syntax_marks(text, *syntax, trusted, base))));
        } else {
            problems.syntax = None;
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(SYNTAX_PAUSE - rested + 0.02));
        }
    }
    problems.rested = (rested >= SYNTAX_PAUSE).then_some(hash);
}

pub(super) fn paint_indent_guides(ui: &egui::Ui, buf: &Buffer, code: &CodeLayout) {
    let rows = code.visible_rows();
    let font = highlight::code_font(code.font_size);
    let step = ui.painter().layout_no_wrap("    ".to_string(), font, theme().text).size().x;
    let pen = egui::Stroke::new(1.0, theme().indent_guide);
    for (row, level) in rows.clone().zip(indent_levels(&buf.text, rows)) {
        let top = code.row_top(row);
        for guide in 1..level {
            let x = (code.output.galley_pos.x + guide as f32 * step).round() + 0.5;
            ui.painter().line_segment([egui::pos2(x, top), egui::pos2(x, top + code.row_height)], pen);
        }
    }
}

/// Indent level of each row. A blank row takes the level of the next non-blank row.
fn indent_levels(text: &str, rows: std::ops::Range<usize>) -> Vec<usize> {
    let columns = |c: char| if c == '\t' { 4 } else { 1 };
    let level = |line: &str| {
        let width: usize = line.chars().take_while(|c| matches!(c, ' ' | '\t')).map(columns).sum();
        (!line.trim().is_empty()).then_some(width / 4)
    };
    let mut levels: Vec<Option<usize>> = text.lines().skip(rows.start).take(rows.len()).map(level).collect();
    let mut below = 0;
    for level in levels.iter_mut().rev() {
        below = *level.get_or_insert(below);
    }
    levels.into_iter().flatten().collect()
}

/// A wavy underline along the bottom of `rect`.
pub(super) fn squiggle(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    const STEP: f32 = 2.0;
    let y = rect.bottom() - 1.5;
    let width = rect.width().max(STEP * 2.0);
    let points: Vec<egui::Pos2> = (0..=(width / STEP).ceil() as usize)
        .map(|i| egui::pos2(rect.left() + i as f32 * STEP, if i % 2 == 0 { y + 1.2 } else { y - 1.2 }))
        .collect();
    painter.add(egui::Shape::line(points, egui::Stroke::new(1.0, color)));
}

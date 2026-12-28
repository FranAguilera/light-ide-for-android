//! Popups under a word: problems, hover cards and notes.

use super::*;
use std::time::Duration;

/// Seconds the mouse has to rest on a name before its card is looked up.
const HOVER_REST: f32 = 0.45;
const NOTE_TIME: f64 = 6.0;

/// A popup under `word` that doesn't take clicks.
fn popup_under(ui: &egui::Ui, id: egui::Id, word: egui::Rect, contents: impl FnOnce(&mut egui::Ui)) {
    egui::Area::new(id)
        .order(egui::Order::Tooltip)
        .fixed_pos(word.left_bottom() + egui::vec2(0.0, 4.0))
        .interactable(false)
        .show(ui.ctx(), |ui| egui::Frame::popup(ui.style()).show(ui, contents));
}

/// Draws the red underlines and the message for the one under the mouse. Returns true if the mouse
/// is on one.
pub(super) fn show_problems(ui: &egui::Ui, buf: &Buffer, code: &CodeLayout) -> bool {
    let (pointer, pressed) = ui.input(|i| (i.pointer.hover_pos(), i.pointer.any_down()));
    let mut pointed = None;
    for mark in buf.problems.underlines(code.text_hash) {
        let rect = code.text_rect(mark.range.0, mark.range.1);
        if !code.clip.intersects(rect) {
            continue;
        }
        marks::squiggle(ui.painter(), rect, theme().red);
        if pointed.is_none() && !pressed && pointer.is_some_and(|p| rect.expand(2.0).contains(p)) {
            pointed = Some((rect, &mark.message));
        }
    }
    let Some((rect, message)) = pointed.filter(|_| code.response().hovered()) else { return false };
    popup_under(ui, buf.id.with("problem"), rect, |ui| {
        ui.set_max_width(520.0);
        ui.label(RichText::new(message).color(theme().red).size(code.font_size * 0.9));
    });
    true
}

pub(super) fn show_hover_card(ui: &egui::Ui, buf: &mut Buffer, code: &CodeLayout, on_problem: bool) {
    let pointed = if on_problem { None } else { pointed_word(ui, buf, code) };
    let hover = &mut buf.hover;
    let outdated = |card: &HoverCard| card.hash != code.text_hash || (!card.pinned && Some(card.range) != pointed);
    if code.edited() || hover.card.as_ref().is_some_and(outdated) {
        hover.card = None;
    }
    match pointed {
        Some(word) if hover.card.is_none() && hover.none != Some(word) => {
            let still = ui.input(|i| i.pointer.time_since_last_movement());
            if still >= HOVER_REST {
                hover.ask = Some(word);
            } else {
                ui.ctx().request_repaint_after(Duration::from_secs_f32(HOVER_REST - still + 0.02));
            }
        }
        None => hover.none = None,
        _ => {}
    }
    if let Some(card) = &hover.card {
        let word = code.text_rect(card.range.0, card.range.1);
        popup_under(ui, buf.id.with("hover"), word, |ui| hover_card_contents(ui, card, code.font_size));
    }
}

fn pointed_word(ui: &egui::Ui, buf: &Buffer, code: &CodeLayout) -> Option<CharRange> {
    let (pointer, pressed) = ui.input(|i| (i.pointer.hover_pos(), i.pointer.any_down()));
    let pointer = pointer.filter(|p| code.clip.contains(*p))?;
    if !code.response().hovered() || pressed || code.edited() {
        return None;
    }
    let at = usize::from(code.output.galley.cursor_from_pos(pointer - code.output.galley_pos).index);
    let (start, end) = word_range(&buf.text, at)?;
    code.text_rect(start, end).expand(1.0).contains(pointer).then_some((start, end))
}

fn hover_card_contents(ui: &mut egui::Ui, card: &HoverCard, font_size: f32) {
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
    if let Some(picture) = &card.image {
        let texture = card.texture.get_or_init(|| texture_of(ui.ctx(), "hover drawable", picture));
        show_picture(ui, texture, 96.0);
    }
    for (line, syntax) in &card.code {
        let mut job = egui::text::LayoutJob::default();
        append_code(&mut job, line, *syntax, &highlight::code_font(font_size), "", 0.0);
        ui.label(job);
    }
    if card.code.is_empty() && !card.notes.is_empty() {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        ui.set_max_width(460.0);
    }
    for note in &card.notes {
        ui.label(RichText::new(note).color(theme().dim).size(font_size * 0.9));
    }
}

/// Shows a note under the cursor until it times out or the cursor moves.
pub(super) fn show_note(ui: &egui::Ui, buf: &mut Buffer, code: &CodeLayout) {
    let now = ui.input(|i| i.time);
    let Some(note) = buf.note.as_mut() else { return };
    let until = *note.until.get_or_insert(now + NOTE_TIME);
    // Keep it while the cursor is still moving to the note's position.
    let left = code.edited() || note.cursor != buf.cursor.index;
    if buf.jump.is_none() && (left || now >= until) {
        buf.note = None;
        return;
    }
    popup_under(ui, buf.id.with("note"), code.text_rect(note.cursor, note.cursor), |ui| {
        ui.set_max_width(460.0);
        ui.label(RichText::new(&note.text).color(theme().dim).size(code.font_size * 0.9));
    });
    ui.ctx().request_repaint_after(Duration::from_secs_f64((until - now).max(0.0) + 0.05));
}

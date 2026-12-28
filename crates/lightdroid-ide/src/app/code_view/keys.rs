//! Keys the editor handles before the text field gets them.

use super::*;

#[derive(Clone, Copy)]
pub(super) struct TypedKeys {
    pub(super) text: bool,
    pub(super) backspace: bool,
}

impl TypedKeys {
    pub(super) fn read(ui: &egui::Ui) -> TypedKeys {
        ui.input(|i| TypedKeys {
            text: i.events.iter().any(|event| matches!(event, egui::Event::Text(_))),
            backspace: i.key_pressed(Key::Backspace),
        })
    }
}

/// Handles keys before the text field does. Returns true if ⌃Space asked for suggestions.
pub(super) fn handle(ui: &egui::Ui, buf: &mut Buffer) -> bool {
    let asked = ui.memory(|m| m.has_focus(buf.id)) && suggestion_keys(ui, buf);
    enter(ui, buf);
    tab(ui, buf);
    type_pairs(ui, buf.id, &mut buf.text, &mut buf.jump, &mut buf.recenter);
    asked
}

fn pressed(ui: &egui::Ui, modifiers: Modifiers, key: Key) -> bool {
    ui.input_mut(|i| i.consume_key(modifiers, key))
}

fn selection(ui: &egui::Ui, buf: &Buffer) -> Option<CharRange> {
    if !ui.memory(|m| m.has_focus(buf.id)) {
        return None;
    }
    egui::TextEdit::load_state(ui.ctx(), buf.id)?.cursor.char_range().map(selected_chars)
}

/// Arrow keys, Tab, Enter and Escape for the open suggestion list, or ⌃Space to open it. Returns
/// true for ⌃Space.
fn suggestion_keys(ui: &egui::Ui, buf: &mut Buffer) -> bool {
    let Some(list) = buf.complete.list.as_mut().filter(|list| !list.items.is_empty()) else {
        return pressed(ui, Modifiers::CTRL, Key::Space);
    };
    let count = list.items.len();
    if pressed(ui, Modifiers::NONE, Key::ArrowDown) {
        (list.chosen, list.moved) = ((list.chosen + 1) % count, true);
    } else if pressed(ui, Modifiers::NONE, Key::ArrowUp) {
        (list.chosen, list.moved) = ((list.chosen + count - 1) % count, true);
    } else if pressed(ui, Modifiers::NONE, Key::Escape) {
        buf.complete.list = None;
    } else if pressed(ui, Modifiers::NONE, Key::Tab) || pressed(ui, Modifiers::NONE, Key::Enter) {
        let chosen = list.chosen;
        suggestions::accept(buf, chosen);
    }
    false
}

fn enter(ui: &egui::Ui, buf: &mut Buffer) {
    if !ui.memory(|m| m.has_focus(buf.id)) || !pressed(ui, Modifiers::NONE, Key::Enter) {
        return;
    }
    let Some((start, end)) = selection(ui, buf) else { return };
    let (start_byte, end_byte) = (edit::byte_of_char(&buf.text, start), edit::byte_of_char(&buf.text, end));
    let (before_cursor, after_cursor, end_byte) = enter_edit(&buf.text, buf.syntax, start_byte, end_byte);
    buf.text.replace_range(start_byte..end_byte, &format!("{before_cursor}{after_cursor}"));
    buf.move_cursor_after_edit(line_col(&buf.text, start + before_cursor.chars().count()));
}

fn tab(ui: &egui::Ui, buf: &mut Buffer) {
    if !ui.memory(|m| m.has_focus(buf.id)) {
        return;
    }
    let back = pressed(ui, Modifiers::SHIFT, Key::Tab);
    if !back && !pressed(ui, Modifiers::NONE, Key::Tab) {
        return;
    }
    let Some(selected) = selection(ui, buf) else { return };
    let step = format::indent_step(&buf.text, buf.syntax);
    let Some((text, (start, end))) = edit::tab(&buf.text, selected, back, &step) else { return };
    buf.text = text;
    if start < end {
        buf.select = Some((start, end));
        buf.recenter = false;
        buf.find_match = None;
    } else {
        buf.move_cursor_after_edit(line_col(&buf.text, start));
    }
}

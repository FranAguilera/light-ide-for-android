//! The code editor for one file: line numbers, text, underlines and popups.
//!
//! [`show_buffer`] runs the steps of one frame in order. Each step lives in `code_view/`.

mod gutter;
mod keys;
mod marks;
mod popups;
mod suggestions;
mod text_menu;

use super::*;
use keys::TypedKeys;

/// Draws the editor for `buf` and handles its input. Returns a navigation the user asked for.
pub(super) fn show_buffer(ui: &mut egui::Ui, buf: &mut Buffer, font_size: f32) -> Option<Nav> {
    let line_count = buf.text.bytes().filter(|b| *b == b'\n').count() + 1;
    let gutter_width = gutter::width(buf, line_count, font_size);
    let typed = TypedKeys::read(ui);
    let asked = keys::handle(ui, buf);
    let text_hash = hash_of(&buf.text);
    buf.refresh_changes(text_hash);

    keep_line_on_zoom(buf, font_size, ui.available_height());

    let mut nav = None;
    let mut area = egui::ScrollArea::both().id_salt(buf.id).auto_shrink(false);
    if let Some(offset) = buf.scroll_to.take() {
        area = area.vertical_scroll_offset(offset);
    }
    let scrolled = area.show(ui, |ui| {
        // Fill the height so a short file still takes clicks below its last line.
        let min_height = ui.available_height().floor() - 1.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (gutter, _) = ui.allocate_exact_size(egui::vec2(gutter_width, 1.0), Sense::hover());
            let layers = marks::Layers::reserve(ui);
            let output = show_text(ui, buf, font_size, min_height);
            let code = CodeLayout::new(ui, output, gutter, line_count, text_hash, font_size);

            follow_caret(buf, &code);
            marks::paint_tinted_lines(ui, buf, &code, &layers);
            marks::paint_current_line(ui, buf, &code, &layers);
            marks::paint_find_match(ui, buf, &code, &layers);
            marks::update_half_typed(ui, buf, &code, typed);
            marks::paint_same_name(ui, buf, &code, &layers);

            marks::refresh_problems(ui, buf, &code);
            let on_problem = popups::show_problems(ui, buf, &code);
            popups::show_hover_card(ui, buf, &code, on_problem);
            suggestions::update(ui, buf, &code, typed, asked);
            suggestions::show(ui, buf, &code);
            popups::show_note(ui, buf, &code);

            gutter::show(ui, buf, &code, &mut nav);
            marks::paint_indent_guides(ui, buf, &code);

            jump(ui, buf, &code);
            select(ui, buf, &code);
            keep_selection(ui, buf, &code);
            if code.response().clicked() && ui.input(|i| i.modifiers.command) {
                nav = word_at(&buf.text, buf.cursor.index).map(Nav::Definition);
            }
            text_menu::show(buf, &code, &mut nav);
        });
    });
    buf.view.scrolled = scrolled.state.clamped_offset().y;
    nav
}

/// After a zoom, scrolls so the cursor's line stays where it was on screen, or
/// the top line when the cursor is out of view.
fn keep_line_on_zoom(buf: &mut Buffer, font_size: f32, viewport_height: f32) {
    let old_size = std::mem::replace(&mut buf.drawn_font_size, font_size);
    if old_size <= 0.0 || old_size == font_size || buf.view.row_height <= 0.0 {
        return;
    }
    let scrolled = buf.scroll_to.unwrap_or(buf.view.scrolled);
    let caret_top = buf.cursor.line.saturating_sub(1) as f32 * buf.view.row_height;
    buf.scroll_to = Some(zoomed_scroll(scrolled, caret_top, viewport_height, font_size / old_size));
}

/// The scroll offset after scaling the text by `ratio`, keeping `anchor` (the
/// top of a line, in content coordinates) at the same height on screen when it
/// was visible.
pub(super) fn zoomed_scroll(scrolled: f32, anchor: f32, viewport_height: f32, ratio: f32) -> f32 {
    let on_screen = anchor - scrolled;
    let scrolled =
        if (0.0..viewport_height).contains(&on_screen) { anchor * ratio - on_screen } else { scrolled * ratio };
    scrolled.max(0.0)
}

struct CodeLayout {
    output: egui::text_edit::TextEditOutput,
    clip: egui::Rect,
    /// The line number column. Only its x range is used.
    gutter: egui::Rect,
    row_height: f32,
    line_count: usize,
    font_size: f32,
    /// Hash of the text before this frame's typing.
    text_hash: u64,
}

impl CodeLayout {
    fn new(
        ui: &egui::Ui,
        output: egui::text_edit::TextEditOutput,
        gutter: egui::Rect,
        line_count: usize,
        text_hash: u64,
        font_size: f32,
    ) -> CodeLayout {
        let rows = output.galley.rows.len().max(1);
        let row_height = output.galley.size().y / rows as f32;
        CodeLayout { clip: ui.clip_rect(), output, gutter, row_height, line_count, font_size, text_hash }
    }

    fn response(&self) -> &egui::Response {
        &self.output.response.response
    }

    fn edited(&self) -> bool {
        self.response().changed()
    }

    fn top(&self) -> f32 {
        self.output.galley_pos.y
    }

    fn row_top(&self, row: usize) -> f32 {
        self.top() + row as f32 * self.row_height
    }

    fn row_at(&self, y: f32) -> usize {
        ((y - self.top()) / self.row_height).floor().max(0.0) as usize
    }

    /// A small rect at the start of a line (counted from 1) to scroll to.
    fn line_start(&self, line: u32) -> egui::Rect {
        let corner = egui::pos2(self.output.galley_pos.x, self.row_top(line.saturating_sub(1) as usize));
        egui::Rect::from_min_size(corner, egui::vec2(8.0, self.row_height))
    }

    fn visible_rows(&self) -> std::ops::Range<usize> {
        let end = ((self.clip.bottom() - self.top()) / self.row_height).ceil().max(0.0) as usize;
        self.row_at(self.clip.top())..end.min(self.line_count)
    }

    /// Screen rect of chars `start..end`, which must be on one line.
    fn text_rect(&self, start: usize, end: usize) -> egui::Rect {
        let galley = &self.output.galley;
        let from = galley.pos_from_cursor(CCursor::new(start));
        let to = galley.pos_from_cursor(CCursor::new(end));
        egui::Rect::from_min_max(
            self.output.galley_pos + from.min.to_vec2(),
            self.output.galley_pos + egui::vec2(to.min.x, from.max.y),
        )
    }

    /// The cursor's char index, or `None` if there's a selection.
    fn caret(&self) -> Option<usize> {
        self.output
            .cursor_range
            .filter(|range| range.primary.index == range.secondary.index)
            .map(|range| usize::from(range.primary.index))
    }

    fn set_selection(&self, ctx: &egui::Context, (start, end): CharRange) {
        let mut state = self.output.state.clone();
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(start), CCursor::new(end))));
        state.store(ctx, self.response().id);
    }
}

fn show_text(ui: &mut egui::Ui, buf: &mut Buffer, font_size: f32, min_height: f32) -> egui::text_edit::TextEditOutput {
    let font = highlight::code_font(font_size);
    let Buffer { text, galley, syntax, half_typed, id, .. } = buf;
    let half_typed_start = half_typed.map(|name| name.start_byte);
    let mut layouter = |ui: &egui::Ui, text: &dyn TextBuffer, _wrap: f32| {
        let hash = look_hash(text.as_str(), font_size, half_typed_start);
        if let Some((_, galley)) = galley.as_ref().filter(|(known, _)| *known == hash) {
            return galley.clone();
        }
        let mut job = highlight::highlight(text.as_str(), *syntax, &font);
        if let Some(start) = half_typed_start {
            highlight::unfinished(&mut job, start);
        }
        job.wrap.max_width = f32::INFINITY;
        let new = ui.fonts_mut(|fonts| fonts.layout_job(job));
        *galley = Some((hash, new.clone()));
        new
    };
    // One point short of the full width. Rounding up would make the text a hair too wide and show a
    // scroll bar with nothing to scroll.
    let width = ui.available_width().floor() - 1.0;
    egui::TextEdit::multiline(text)
        .id(*id)
        .code_editor()
        .frame(egui::Frame::NONE)
        .desired_width(width)
        .desired_rows(1)
        .min_size(egui::vec2(0.0, min_height))
        .lock_focus(true)
        .layouter(&mut layouter)
        .show(ui)
}

fn look_hash(text: &str, font_size: f32, half_typed_start: Option<usize>) -> u64 {
    let half_typed = half_typed_start.map_or(0, |start| (start as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    hash_of(text) ^ u64::from(font_size.to_bits()) ^ (theme::generation() << 40) ^ hash_of(theme().key) ^ half_typed
}

fn follow_caret(buf: &mut Buffer, code: &CodeLayout) {
    (buf.view.top, buf.view.row_height) = (code.top(), code.row_height);
    if code.edited() {
        // The match offsets are stale after an edit.
        buf.find_match = None;
    }
    if let Some(range) = code.output.cursor_range {
        let index = usize::from(range.primary.index);
        if index != buf.cursor.index || buf.cursor.line == 0 {
            buf.cursor = Cursor::at(&buf.text, index);
        }
    }
}

/// Moves the cursor to `buf.jump` and scrolls to it.
fn jump(ui: &mut egui::Ui, buf: &mut Buffer, code: &CodeLayout) {
    let Some((line, column)) = buf.jump.take() else { return };
    let index = char_index(&buf.text, line, column);
    code.set_selection(ui.ctx(), (index, index));
    let recenter = std::mem::replace(&mut buf.recenter, true);
    if std::mem::take(&mut buf.to_top) {
        // Show one line above it, so it isn't on the edge.
        ui.scroll_to_rect(code.line_start(line.saturating_sub(1).max(1)), Some(Align::Min));
    } else {
        ui.scroll_to_rect(code.line_start(line), recenter.then_some(Align::Center));
    }
    code.response().request_focus();
    buf.cursor = Cursor::at(&buf.text, index);
}

/// Selects `buf.select` and scrolls to it, without taking focus (it stays in the find field).
fn select(ui: &mut egui::Ui, buf: &mut Buffer, code: &CodeLayout) {
    let Some((start, end)) = buf.select.take() else { return };
    code.set_selection(ui.ctx(), (start, end));
    buf.cursor = Cursor::at(&buf.text, end);
    // After an edit, the user is already looking there.
    if std::mem::replace(&mut buf.recenter, true) {
        ui.scroll_to_rect(code.line_start(buf.cursor.line), Some(Align::Center));
    }
}

/// Keeps the selection on a right-click inside it, so the menu can act on it.
fn keep_selection(ui: &egui::Ui, buf: &mut Buffer, code: &CodeLayout) {
    let (pressed, down) = ui.input(|i| {
        let button = egui::PointerButton::Secondary;
        (i.pointer.button_pressed(button), i.pointer.button_down(button))
    });
    let (start, end) = buf.selection;
    if pressed && code.response().hovered() {
        if start < end && (start..=end).contains(&buf.cursor.index) {
            code.set_selection(ui.ctx(), (start, end));
        } else {
            buf.selection = (0, 0);
        }
    } else if !down && !code.response().context_menu_opened() {
        buf.selection = code.output.cursor_range.map_or((0, 0), selected_chars);
    }
}

fn selected_chars(range: CCursorRange) -> CharRange {
    let (primary, secondary) = (usize::from(range.primary.index), usize::from(range.secondary.index));
    (primary.min(secondary), primary.max(secondary))
}

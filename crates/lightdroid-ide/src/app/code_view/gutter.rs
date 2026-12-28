//! The gutter: line numbers, blame and change bars.

use super::*;

/// Offsets from the gutter's right edge.
const CHANGE_BAR: std::ops::Range<f32> = 6.0..9.0;
const RULE: f32 = 14.0;
const NUMBERS: f32 = 32.0;
/// Offset from the gutter's left edge.
const BLAME: f32 = 8.0;
const AUTHOR_LETTERS: usize = 12;

/// Width of a digit, as a share of the font size.
const DIGIT: f32 = 0.62;

fn blame_width(blame: &BlameView, font_size: f32) -> f32 {
    if blame.on {
        font_size * DIGIT * 24.0
    } else {
        0.0
    }
}

pub(super) fn width(buf: &Buffer, line_count: usize, font_size: f32) -> f32 {
    let digits = line_count.to_string().len().max(3) as f32;
    digits * font_size * DIGIT + 50.0 + blame_width(&buf.blame, font_size)
}

pub(super) fn show(ui: &egui::Ui, buf: &mut Buffer, code: &CodeLayout, nav: &mut Option<Nav>) {
    // A faint line between the numbers and the code.
    let rule = code.gutter.right() - RULE;
    ui.painter().vline(rule, code.clip.y_range(), egui::Stroke::new(1.0, theme().indent_guide));
    paint_line_numbers(ui.painter(), buf, code);
    if buf.blame.on {
        paint_blame(ui.painter(), &buf.blame, code);
    }
    paint_changes(ui.painter(), buf, code);

    let rows = code.top()..=code.row_top(code.line_count);
    let area = egui::Rect::from_x_y_ranges(code.gutter.left()..=rule - 1.0, rows);
    let gutter = ui.interact(area, buf.id.with("gutter"), Sense::click());
    if buf.blame.on {
        point_at_blame(ui, &buf.blame, code, &gutter, nav);
    }
    blame_menu(ui, buf, code, &gutter, nav);
}

/// Top of the text in a row. The text is shorter than the row, so it's centered.
fn text_top(code: &CodeLayout, row: usize) -> f32 {
    code.row_top(row) + (code.row_height - code.font_size * 1.2).max(0.0) / 2.0
}

fn paint_line_numbers(painter: &egui::Painter, buf: &Buffer, code: &CodeLayout) {
    let with_problems: Vec<usize> = buf.problems.underlines(code.text_hash).map(|mark| mark.line).collect();
    for row in code.visible_rows() {
        let color = if with_problems.contains(&row) {
            theme().red
        } else if row as u32 + 1 == buf.cursor.line {
            theme().text
        } else {
            theme().line_number
        };
        let at = egui::pos2(code.gutter.right() - NUMBERS, text_top(code, row));
        let font = highlight::code_font(code.font_size * 0.92);
        painter.text(at, Align2::RIGHT_TOP, (row + 1).to_string(), font, color);
    }
}

/// Draws who last changed each line. Shown once per run of lines from the same commit, and always
/// on the top visible row.
fn paint_blame(painter: &egui::Painter, blame: &BlameView, code: &CodeLayout) {
    let rows = code.visible_rows();
    let paint = |row: usize, text: String| {
        let at = egui::pos2(code.gutter.left() + BLAME, text_top(code, row));
        painter.text(at, Align2::LEFT_TOP, text, highlight::code_font(code.font_size * 0.85), theme().dim);
    };
    let Some(shown) = &blame.shown else {
        if !rows.is_empty() {
            paint(rows.start, if blame.trouble.is_some() { "No history" } else { "Blaming…" }.to_string());
        }
        return;
    };
    let commit_of = |row: usize| shown.lines.get(row).copied().flatten();
    for row in rows.clone() {
        let Some(commit) = commit_of(row) else { continue };
        if row == rows.start || commit_of(row - 1) != Some(commit) {
            let commit = &shown.commits[commit];
            paint(row, format!("{}  {}", commit.date(), short_author(&commit.author)));
        }
    }
}

fn short_author(author: &str) -> String {
    if author.chars().count() > AUTHOR_LETTERS {
        author.chars().take(AUTHOR_LETTERS - 1).chain(['…']).collect()
    } else {
        author.to_string()
    }
}

fn paint_changes(painter: &egui::Painter, buf: &Buffer, code: &CodeLayout) {
    let Some((_, changes)) = &buf.changes else { return };
    let (left, right) = (code.gutter.right() - CHANGE_BAR.end, code.gutter.right() - CHANGE_BAR.start);
    let rows = code.visible_rows();
    for (start, end, kind) in change_runs(changes, rows.start, rows.end) {
        let (top, bottom) = (code.row_top(start), code.row_top(end));
        let (top, bottom, color) = match kind {
            edit::Change::Added => (top, bottom, theme().added),
            edit::Change::Modified => (top, bottom, theme().modified),
            _ => (top - 3.0, top + 4.0, theme().modified),
        };
        painter.rect_filled(egui::Rect::from_x_y_ranges(left..=right, top..=bottom), 1.5, color);
    }
}

fn point_at_blame(ui: &egui::Ui, blame: &BlameView, code: &CodeLayout, gutter: &egui::Response, nav: &mut Option<Nav>) {
    let right = code.gutter.left() + blame_width(blame, code.font_size);
    let Some(pointer) = gutter.hover_pos().filter(|p| p.x < right) else { return };
    if let Some(commit) = blamed(blame, code.row_at(pointer.y)) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if gutter.clicked() {
            *nav = Some(Nav::ShowCommit(commit.id.clone()));
        }
        gutter.clone().on_hover_ui_at_pointer(|ui| commit_card(ui, &commit, code.font_size));
    } else if let Some(trouble) = &blame.trouble {
        gutter.clone().on_hover_text_at_pointer(format!("git has no history for this file: {trouble}"));
    } else if blame.shown.is_some() {
        gutter.clone().on_hover_text_at_pointer("Not committed yet");
    }
}

fn commit_card(ui: &mut egui::Ui, commit: &git::Blamed, font_size: f32) {
    ui.set_max_width(460.0);
    let heading = format!("{}   {}   {}", commit.short(), commit.author, commit.date());
    ui.label(RichText::new(heading).color(theme().dim));
    ui.label(RichText::new(&commit.summary).color(theme().text));
    let hint = "Click to show the commit. Right-click to copy its hash.";
    ui.label(RichText::new(hint).color(theme().dim).size(font_size * 0.8));
}

fn blame_menu(ui: &egui::Ui, buf: &mut Buffer, code: &CodeLayout, gutter: &egui::Response, nav: &mut Option<Nav>) {
    let clicked_row = buf.id.with("gutter_row");
    if let Some(pointer) = gutter.interact_pointer_pos().filter(|_| gutter.secondary_clicked()) {
        ui.ctx().data_mut(|data| data.insert_temp(clicked_row, code.row_at(pointer.y)));
    }
    let blame = &mut buf.blame;
    gutter.context_menu(|ui| {
        if !blame.on {
            blame.on = menu_item(ui, "Show blame");
            return;
        }
        let row = ui.ctx().data(|data| data.get_temp::<usize>(clicked_row)).unwrap_or(0);
        if let Some(commit) = blamed(blame, row) {
            if menu_item(ui, &format!("Copy commit hash   {}", commit.short())) {
                ui.ctx().copy_text(commit.id.clone());
            }
            if menu_item(ui, "Show commit") {
                *nav = Some(Nav::ShowCommit(commit.id));
            }
            ui.separator();
        }
        if menu_item(ui, "Hide blame") {
            blame.on = false;
        }
    });
}

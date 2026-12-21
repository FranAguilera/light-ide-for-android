//! Lines of output to read, select and copy: the Build and Logcat panels.
//! Only the lines on screen are laid out, so a selection is kept as places
//! in the output and not as widgets: it can start on a line that has since
//! scrolled out of view.

use crate::theme::theme;
use eframe::egui::{self, Color32, Key, Modifiers, Pos2, Rect, Sense, Vec2};
use std::ops::Range;

/// A place in the output: the line's number, counted from the first line
/// there ever was, and the character in it. Dropping old lines or filtering
/// some out does not change the numbers of the rest.
type Place = (u64, usize);

#[derive(Default)]
pub struct Selection {
    /// Where it was started, and where it was taken to.
    span: Option<(Place, Place)>,
    /// The line last right-clicked, by its number.
    menu: Option<u64>,
}

impl Selection {
    pub fn between(from: Place, to: Place) -> Self {
        Selection { span: Some((from, to)), menu: None }
    }

    fn ordered(&self) -> Option<(Place, Place)> {
        self.span.map(|(a, b)| (a.min(b), a.max(b))).filter(|(a, b)| a != b)
    }

    pub fn is_empty(&self) -> bool {
        self.ordered().is_none()
    }

    /// The characters selected of the line with this number and length.
    fn within(&self, number: u64, len: usize) -> Option<Range<usize>> {
        let (from, to) = self.ordered()?;
        if number < from.0 || number > to.0 {
            return None;
        }
        let start = if number == from.0 { from.1.min(len) } else { 0 };
        let end = if number == to.0 { to.1.min(len) } else { len };
        Some(start..end)
    }

    pub fn select_all(&mut self, lines: &Lines) {
        self.span = lines
            .count
            .checked_sub(1)
            .map(|last| (((lines.number)(0), 0), ((lines.number)(last), (lines.line)(last).text.chars().count())));
    }

    /// The text selected, a line for each line of it.
    pub fn text(&self, lines: &Lines) -> Option<String> {
        let (from, to) = self.ordered()?;
        let mut out = Vec::new();
        for row in lines.row_of(from.0)..lines.count {
            let number = (lines.number)(row);
            if number > to.0 {
                break;
            }
            let text = (lines.line)(row).text;
            if let Some(range) = self.within(number, text.chars().count()) {
                out.push(text.chars().skip(range.start).take(range.len()).collect::<String>());
            }
        }
        Some(out.join("\n")).filter(|text| !text.is_empty())
    }

    /// The row last right-clicked, if it is still there.
    pub fn menu_row(&self, lines: &Lines) -> Option<usize> {
        let number = self.menu?;
        Some(lines.row_of(number)).filter(|&row| row < lines.count && (lines.number)(row) == number)
    }
}

pub struct Line {
    pub text: String,
    pub color: Color32,
    /// Clicking it goes somewhere.
    pub link: bool,
}

/// The output to show, asked for a line at a time.
pub struct Lines<'a> {
    pub count: usize,
    /// The number of the line in a row: each more than the one before.
    pub number: &'a dyn Fn(usize) -> u64,
    pub line: &'a dyn Fn(usize) -> Line,
}

impl Lines<'_> {
    /// The first row whose line has this number or a later one.
    fn row_of(&self, number: u64) -> usize {
        let (mut low, mut high) = (0, self.count);
        while low < high {
            let middle = (low + high) / 2;
            if (self.number)(middle) < number {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        low
    }
}

/// The word around a character, or the run of anything else that is there.
fn word_around(text: &str, at: usize) -> Range<usize> {
    let kind = |c: char| if c.is_alphanumeric() || c == '_' { 0 } else { 1 + usize::from(c.is_whitespace()) };
    let chars: Vec<usize> = text.chars().map(kind).collect();
    let Some(&here) = chars.get(at.min(chars.len().saturating_sub(1))) else { return 0..0 };
    let at = at.min(chars.len() - 1);
    let start = chars[..at].iter().rposition(|&k| k != here).map_or(0, |i| i + 1);
    let end = chars[at..].iter().position(|&k| k != here).map_or(chars.len(), |i| at + i);
    start..end
}

/// Shows the lines, scrolled to the last one until something is selected.
/// Gives the whole area, for a menu, and the row of a link that was clicked.
pub fn show(
    ui: &mut egui::Ui,
    name: &str,
    lines: &Lines,
    selection: &mut Selection,
) -> (egui::Response, Option<usize>) {
    // What was selected is no longer kept, or was cleared.
    if lines.count == 0 || selection.span.is_some_and(|(a, b)| a.max(b).0 < (lines.number)(0)) {
        selection.span = None;
    }
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + 3.0;
    ui.spacing_mut().item_spacing.y = 0.0;
    let area = egui::ScrollArea::both().id_salt(name).auto_shrink(false).stick_to_bottom(selection.is_empty());
    area.show_rows(ui, row_h, lines.count, |ui, range| {
        let view = ui.clip_rect();
        let origin = ui.max_rect().min;
        let response = ui.interact(view, egui::Id::unique((name, "lines")), Sense::click_and_drag());
        let rows: Vec<_> = range
            .clone()
            .map(|row| {
                let line = (lines.line)(row);
                let mut format = egui::TextFormat::simple(font.clone(), line.color);
                if line.link {
                    format.underline = egui::Stroke::new(1.0, line.color);
                }
                let mut job = egui::text::LayoutJob::single_section(line.text.clone(), format);
                job.wrap.max_width = f32::INFINITY;
                job.break_on_newline = false;
                (row, line, ui.painter().layout_job(job))
            })
            .collect();
        // The row at a point and the character there; past the last line,
        // the end of it.
        let place = |pos: Pos2| -> Option<(usize, usize)> {
            let down = ((pos.y - origin.y) / row_h).floor();
            let (row, line, galley) = rows.get((down.max(0.0) as usize).min(rows.len().checked_sub(1)?))?;
            let at = if down >= rows.len() as f32 {
                line.text.chars().count()
            } else {
                galley.cursor_from_pos(Vec2::new(pos.x - origin.x, row_h / 2.0)).index.into()
            };
            Some((*row, at))
        };
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let under = pointer.and_then(place);
        let link = pointer.filter(|p| view.contains(*p)).and_then(|p| {
            let (row, line, galley) = rows.get(((p.y - origin.y) / row_h).floor().max(0.0) as usize)?;
            (line.link && p.x - origin.x <= galley.size().x).then_some(*row)
        });

        if let Some((row, at)) = under {
            let here = ((lines.number)(row), at);
            let (pressed, shift) = ui.input(|i| (i.pointer.primary_pressed(), i.modifiers.shift));
            if pressed && response.is_pointer_button_down_on() {
                response.request_focus();
                let from = selection.span.filter(|_| shift).map_or(here, |(from, _)| from);
                selection.span = Some((from, here));
            } else if response.dragged_by(egui::PointerButton::Primary) {
                if let Some(span) = &mut selection.span {
                    span.1 = here;
                }
            }
            if response.triple_clicked() {
                selection.span = Some(((here.0, 0), (here.0, (lines.line)(row).text.chars().count())));
            } else if response.double_clicked() {
                let word = word_around(&(lines.line)(row).text, at);
                selection.span = Some(((here.0, word.start), (here.0, word.end)));
            }
            if response.secondary_clicked() {
                response.request_focus();
                selection.menu = Some(here.0);
            }
        }
        // Dragged past an edge: scroll that way, and go on selecting.
        if let Some(p) = pointer.filter(|_| response.dragged_by(egui::PointerButton::Primary)) {
            let past = |p: f32, low: f32, high: f32| (low - p).max(0.0) - (p - high).max(0.0);
            let by = Vec2::new(past(p.x, view.left(), view.right()), past(p.y, view.top(), view.bottom()));
            if by != Vec2::ZERO {
                let by = by.clamp(Vec2::splat(-60.0), Vec2::splat(60.0));
                ui.scroll_with_delta_animation(by, egui::style::ScrollAnimation::none());
                ui.ctx().request_repaint();
            }
        }
        if response.has_focus() {
            if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
                selection.select_all(lines);
            }
            if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
                if let Some(text) = selection.text(lines) {
                    ui.ctx().copy_text(text);
                }
            }
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                selection.span = None;
            }
        }

        let mut width: f32 = 0.0;
        for (n, (row, line, galley)) in rows.iter().enumerate() {
            let top = origin + Vec2::new(0.0, n as f32 * row_h);
            let len = line.text.chars().count();
            if let Some(range) = selection.within((lines.number)(*row), len) {
                let x = |at: usize| galley.pos_from_cursor(egui::text::CCursor::new(at)).left();
                // A line selected to its end and on shows its line break too.
                let more = selection.within((lines.number)(*row) + 1, 0).is_some();
                let end = x(range.end) + if more { font.size * 0.5 } else { 0.0 };
                let marked = Rect::from_min_max(top + Vec2::new(x(range.start), 0.0), top + Vec2::new(end, row_h));
                ui.painter().rect_filled(marked, 0.0, theme().selection);
            }
            let inset = Vec2::new(0.0, (row_h - galley.size().y) / 2.0);
            ui.painter().galley(top + inset, galley.clone(), line.color);
            width = width.max(galley.size().x);
        }
        ui.allocate_space(Vec2::new(width + font.size, rows.len() as f32 * row_h));
        let cursor = if link.is_some() { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Text };
        let response = response.on_hover_cursor(cursor);
        let followed = link.filter(|_| response.clicked() && selection.is_empty());
        (response, followed)
    })
    .inner
}

#[cfg(test)]
#[path = "./console_test.rs"]
mod console_test;

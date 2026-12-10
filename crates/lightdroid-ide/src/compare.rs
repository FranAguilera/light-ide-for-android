//! A file next to the version of it on another branch. The local file is on
//! the right in the editor itself, so it can be worked on; the branch's is on
//! the left, read-only. The two scroll together, and a band joins each
//! difference across the middle.

use crate::highlight::{self, Syntax};
use crate::theme::theme;
use eframe::egui::text::{ByteIndex, LayoutJob, LayoutSection};
use eframe::egui::{self, Align2, Color32, FontId, Key, RichText, Sense};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::path::PathBuf;

/// One difference: lines on the branch and the local lines in their place.
/// Either can be empty: lines only one side has.
#[derive(Clone, PartialEq, Debug)]
pub struct Diff {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

/// The differences between `base` and `new`, by line, in order.
pub fn diffs(base: &str, new: &str) -> Vec<Diff> {
    use similar::DiffOp;
    let diff = similar::TextDiff::configure().timeout(std::time::Duration::from_millis(500)).diff_lines(base, new);
    diff.ops()
        .iter()
        .filter_map(|op| match *op {
            DiffOp::Equal { .. } => None,
            DiffOp::Delete { old_index, old_len, new_index } => {
                Some(Diff { old: old_index..old_index + old_len, new: new_index..new_index })
            }
            DiffOp::Insert { old_index, new_index, new_len } => {
                Some(Diff { old: old_index..old_index, new: new_index..new_index + new_len })
            }
            DiffOp::Replace { old_index, old_len, new_index, new_len } => {
                Some(Diff { old: old_index..old_index + old_len, new: new_index..new_index + new_len })
            }
        })
        .collect()
}

/// The line of the branch's file that goes with a place in the local one,
/// both counted in lines from the top with fractions. Unchanged lines map one
/// to one; inside a difference the two sides are stretched onto each other.
/// This is what keeps the two sides level while they scroll.
pub fn left_line(diffs: &[Diff], right: f32) -> f32 {
    let (mut old_end, mut new_end) = (0usize, 0usize);
    for d in diffs {
        if right < d.new.start as f32 {
            break;
        }
        if right < d.new.end as f32 {
            let through = (right - d.new.start as f32) / d.new.len() as f32;
            return d.old.start as f32 + through * d.old.len() as f32;
        }
        (old_end, new_end) = (d.old.end, d.new.end);
    }
    old_end as f32 + (right - new_end as f32)
}

/// Where each line of `text` starts, and where the text ends.
fn bounds(text: &str) -> Vec<usize> {
    let mut at = 0;
    let mut out = vec![0];
    for line in text.split_inclusive('\n') {
        at += line.len();
        out.push(at);
    }
    out
}

/// `local` with one difference taken from `base`: the local lines of the
/// difference give way to the branch's.
pub fn take(base: &str, local: &str, diff: &Diff) -> String {
    let (from, to) = (bounds(base), bounds(local));
    let at = |b: &[usize], line: usize| b[line.min(b.len() - 1)];
    let mut lines = base[at(&from, diff.old.start)..at(&from, diff.old.end)].to_string();
    let (start, end) = (at(&to, diff.new.start), at(&to, diff.new.end));
    // The last line of a file may have no line break; in the middle of
    // another file it needs one.
    if !lines.is_empty() && !lines.ends_with('\n') && end < local.len() {
        lines.push('\n');
    }
    // And lines put after such a last line need one in front.
    let gap = if !lines.is_empty() && start == local.len() && !local.is_empty() && !local.ends_with('\n') {
        "\n"
    } else {
        ""
    };
    format!("{}{gap}{lines}{}", &local[..start], &local[end..])
}

fn hash_of(text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// A text cut into lines, with its colours worked out once. One side of a
/// comparison, or a file being previewed.
pub struct Side {
    text: String,
    /// The bytes of each line, without its line break.
    lines: Vec<Range<usize>>,
    /// The whole text highlighted, for this font size.
    job: Option<(f32, LayoutJob)>,
}

impl Side {
    pub fn new(text: String) -> Self {
        let mut lines = Vec::new();
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            lines.push(at..at + line.trim_end_matches(['\n', '\r']).len());
            at += line.len();
        }
        Side { text, lines, job: None }
    }

    /// Line `i` laid out in the colours it has in the whole file, so that a
    /// line inside a comment is a comment.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn line(&mut self, ui: &egui::Ui, i: usize, syntax: Syntax, size: f32) -> std::sync::Arc<egui::Galley> {
        if self.job.as_ref().is_none_or(|(s, _)| *s != size) {
            self.job = Some((size, highlight::highlight(&self.text, syntax, &FontId::monospace(size))));
        }
        let (whole, range) = (&self.job.as_ref().unwrap().1, self.lines[i].clone());
        let first = whole.sections.partition_point(|s| s.byte_range.end.0 <= range.start);
        let sections = whole.sections[first..]
            .iter()
            .take_while(|s| s.byte_range.start.0 < range.end)
            .map(|s| {
                let from = s.byte_range.start.0.max(range.start) - range.start;
                let to = s.byte_range.end.0.min(range.end) - range.start;
                LayoutSection { leading_space: 0.0, byte_range: ByteIndex(from)..ByteIndex(to), ..s.clone() }
            })
            .collect();
        let mut job = LayoutJob { text: self.text[range].to_string(), sections, ..Default::default() };
        job.wrap.max_width = f32::INFINITY;
        ui.fonts_mut(|f| f.layout_job(job))
    }
}

/// The width of the strip between the two sides.
const MIDDLE: f32 = 40.0;

/// What the view asks of the editor.
pub enum Action {
    None,
    Close,
    /// The local file is to have this text: a difference was taken from the
    /// branch, or that was undone.
    Edited(String),
    /// Go to the next file that differs from the branch (true), or the one before.
    File(bool),
}

pub struct Compare {
    /// The local file.
    pub path: PathBuf,
    syntax: Syntax,
    /// What the left side is, and the right.
    left_title: String,
    right_title: String,
    left: Side,
    diffs: Vec<Diff>,
    /// The local text the differences were worked out for.
    local: u64,
    /// The difference last gone to.
    at: Option<usize>,
    /// A difference to bring into view.
    reveal: Option<usize>,
    /// How far the left side is scrolled sideways, and how far it can be.
    across: f32,
    widest: f32,
    /// Each difference taken from the branch: the local text before, and
    /// what it was after, so that undoing never drops later typing.
    undo: Vec<(String, u64)>,
    /// Where the left side and the middle strip are, from `layout`.
    panes: (egui::Rect, egui::Rect),
    /// How far the wheel was turned over the left side: the editor on the
    /// right is what scrolls, and the left follows it.
    pub wheel: f32,
    /// When the whole project is compared: which of its changed files this
    /// is, from 0, and how many there are.
    pub file_of: Option<(usize, usize)>,
    /// Until when to say that the left side cannot be edited.
    note_until: f64,
}

impl Compare {
    /// `base` is the file on the branch; `None` when the branch has no such file.
    pub fn new(path: PathBuf, syntax: Syntax, branch: &str, here: &str, base: Option<String>, local: &str) -> Self {
        let left_title = match base {
            Some(_) => branch.to_string(),
            None => format!("{branch}  (the file is not on this branch)"),
        };
        let base = base.unwrap_or_default();
        let diffs = diffs(&base, local);
        Compare {
            path,
            syntax,
            left_title,
            right_title: if here.is_empty() { "Local".to_string() } else { format!("{here} (Local)") },
            left: Side::new(base),
            local: hash_of(local),
            at: None,
            reveal: (!diffs.is_empty()).then_some(0),
            diffs,
            across: 0.0,
            widest: 0.0,
            undo: Vec::new(),
            panes: (egui::Rect::NOTHING, egui::Rect::NOTHING),
            wheel: 0.0,
            file_of: None,
            note_until: 0.0,
        }
    }

    /// What is being compared, in a line.
    pub fn title(&self) -> String {
        format!("Compared with {}", self.left_title)
    }

    /// Works the differences out again if the local text changed.
    pub fn sync(&mut self, local: &str) {
        let hash = hash_of(local);
        if hash != self.local {
            self.local = hash;
            self.diffs = diffs(&self.left.text, local);
            self.at = self.at.filter(|_| !self.diffs.is_empty()).map(|i| i.min(self.diffs.len() - 1));
        }
    }

    /// Moves to the next or previous difference, stopping at the ends.
    fn step(&mut self, forward: bool) {
        if self.diffs.is_empty() {
            return;
        }
        let next = match (self.at, forward) {
            (None, _) => 0,
            (Some(i), true) => (i + 1).min(self.diffs.len() - 1),
            (Some(i), false) => i.saturating_sub(1),
        };
        self.at = Some(next);
        self.reveal = Some(next);
    }

    /// The local line (from 0) to bring into view, if a difference was asked for.
    pub fn take_reveal(&mut self) -> Option<usize> {
        self.reveal.take().and_then(|i| self.diffs.get(i)).map(|d| d.new.start)
    }

    /// The tint of a difference: lines only the local file has, lines only
    /// the branch has, or lines that differ.
    fn tint(diff: &Diff) -> Color32 {
        if diff.old.is_empty() {
            theme().added.gamma_multiply(0.22)
        } else if diff.new.is_empty() {
            theme().red.gamma_multiply(0.20)
        } else {
            theme().accent.gamma_multiply(0.18)
        }
    }

    /// What the editor draws behind the local lines of each difference.
    pub fn bands(&self) -> Vec<(Range<usize>, Color32)> {
        self.diffs.iter().map(|d| (d.new.clone(), Self::tint(d))).collect()
    }

    /// The bar above the two sides. `keys` is false while a dialog has the
    /// keyboard.
    pub fn header(&mut self, ui: &mut egui::Ui, keys: bool) -> Action {
        let mut action = Action::None;
        let (esc, f7, shift) = ui.input(|i| (i.key_pressed(Key::Escape), i.key_pressed(Key::F7), i.modifiers.shift));
        if keys && esc {
            action = Action::Close;
        }
        if keys && f7 {
            self.step(!shift);
        }
        // Undo only what is still the last change: typing since makes the
        // text saved for it stale.
        if self.undo.last().is_some_and(|(_, after)| *after != self.local) {
            self.undo.clear();
        }
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let some = !self.diffs.is_empty();
            if ui.add_enabled(some, egui::Button::new("↑")).on_hover_text("Previous difference   ⇧F7").clicked() {
                self.step(false);
            }
            if ui.add_enabled(some, egui::Button::new("↓")).on_hover_text("Next difference   F7").clicked() {
                self.step(true);
            }
            let count = match (self.diffs.len(), self.at) {
                (0, _) => "No differences".to_string(),
                (1, _) => "1 difference".to_string(),
                (n, Some(i)) => format!("{} of {n} differences", i + 1),
                (n, None) => format!("{n} differences"),
            };
            ui.label(RichText::new(self.title()).color(theme().strong));
            ui.label(RichText::new(count).color(theme().dim));
            if let Some((i, n)) = self.file_of {
                ui.separator();
                if ui.add_enabled(i > 0, egui::Button::new("Previous File")).clicked() {
                    action = Action::File(false);
                }
                if ui.add_enabled(i + 1 < n, egui::Button::new("Next File")).clicked() {
                    action = Action::File(true);
                }
                ui.label(RichText::new(format!("file {} of {n}", i + 1)).color(theme().dim));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                if ui.button("Close").on_hover_text("Back to the editor   Esc").clicked() {
                    action = Action::Close;
                }
                if ui
                    .add_enabled(!self.undo.is_empty(), egui::Button::new("Undo »"))
                    .on_hover_text("Put back the last difference taken from the branch")
                    .clicked()
                {
                    if let Some((before, _)) = self.undo.pop() {
                        action = Action::Edited(before);
                    }
                }
                // Said only where there is room for it beside the buttons.
                let hint = "» takes a difference from the branch. The right side is your file.";
                if ui.available_width() > 460.0 {
                    ui.label(RichText::new(hint).color(theme().dim).small());
                }
            });
        });
        action
    }

    /// Names the two sides and divides the space left between them. Returns
    /// where the editor goes: the right side.
    pub fn layout(&mut self, ui: &mut egui::Ui, size: f32) -> egui::Rect {
        let row_h = (size * highlight::LINE_HEIGHT).round();
        let full = ui.available_rect_before_wrap();
        let centre = full.center().x.round();
        let titles = ui.allocate_exact_size(egui::vec2(full.width(), row_h), Sense::hover()).0;
        for (from, to, title) in
            [(full.left(), centre, &self.left_title), (centre + MIDDLE / 2.0, full.right(), &self.right_title)]
        {
            ui.painter().with_clip_rect(titles.with_min_x(from).with_max_x(to)).text(
                egui::pos2(from + 10.0, titles.center().y),
                Align2::LEFT_CENTER,
                title,
                FontId::proportional(size * 0.92),
                theme().dim,
            );
        }
        ui.painter().hline(full.x_range(), titles.bottom(), (1.0, theme().line));
        let body = ui.available_rect_before_wrap();
        ui.allocate_rect(body, Sense::hover());
        let left = body.with_max_x(centre - MIDDLE / 2.0);
        let middle = body.with_min_x(left.right()).with_max_x(centre + MIDDLE / 2.0);
        self.panes = (left, middle);
        body.with_min_x(middle.right())
    }

    /// Draws the branch's side and the strip in the middle, level with the
    /// editor: `top` is where the editor's first line is on screen and
    /// `row_h` the height of its lines.
    pub fn show_left(&mut self, ui: &mut egui::Ui, size: f32, top: f32, row_h: f32, local: &str) -> Action {
        let mut action = Action::None;
        let (left, middle) = self.panes;
        if row_h <= 0.0 || !left.is_positive() {
            return action;
        }
        // The line a third of the way down is the one kept level.
        let level = left.top() + left.height() / 3.0;
        let left_top = level - left_line(&self.diffs, (level - top) / row_h) * row_h;

        // The wheel over this side turns the editor; sideways is its own.
        self.wheel = 0.0;
        if ui.rect_contains_pointer(left.union(middle)) {
            let turned = ui.input(|i| i.smooth_scroll_delta);
            self.wheel = turned.y;
            self.across -= turned.x;
        }
        let digits = self.left.len().to_string().len().max(3);
        let gutter = digits as f32 * size * 0.62 + 22.0;
        self.across = self.across.clamp(0.0, (self.widest - (left.width() - gutter) + 24.0).max(0.0));

        let painter = ui.painter().with_clip_rect(left.intersect(ui.clip_rect()));
        let strip = ui.painter().with_clip_rect(middle.intersect(ui.clip_rect()));
        strip.rect_filled(middle, 0.0, theme().bg_panel);
        let mut taken = None;
        for (n, d) in self.diffs.iter().enumerate() {
            let tint = Self::tint(d);
            let (l0, l1) = (left_top + d.old.start as f32 * row_h, left_top + d.old.end as f32 * row_h);
            let (r0, r1) = (top + d.new.start as f32 * row_h, top + d.new.end as f32 * row_h);
            if l1 < left.top() - row_h && r1 < left.top() - row_h {
                continue;
            }
            if l0 > left.bottom() + row_h && r0 > left.bottom() + row_h {
                break;
            }
            // Lines one side lacks are a thin mark where they would be.
            let thin = |a: f32, b: f32| if b - a < 1.0 { (a - 1.0, a + 1.0) } else { (a, b) };
            let ((l0, l1), (r0, r1)) = (thin(l0, l1), thin(r0, r1));
            painter.rect_filled(
                egui::Rect::from_min_max(egui::pos2(left.left(), l0), egui::pos2(left.right(), l1)),
                0.0,
                tint,
            );
            strip.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(middle.left(), l0),
                    egui::pos2(middle.right(), r0),
                    egui::pos2(middle.right(), r1),
                    egui::pos2(middle.left(), l1),
                ],
                tint,
                egui::Stroke::NONE,
            ));
            // The arrow that takes this difference, level with its first line.
            let spot =
                egui::Rect::from_min_size(egui::pos2(middle.left() + 2.0, l0.max(left.top())), egui::vec2(20.0, row_h));
            if spot.bottom() <= left.bottom() && l1 > left.top() {
                let arrow = egui::Button::new(RichText::new("»").color(theme().accent).strong()).frame(false);
                if ui.put(spot, arrow).on_hover_text(format!("Take this from {}", self.left_title)).clicked() {
                    taken = Some(n);
                }
            }
        }

        // The branch's lines that are on screen.
        let first = ((left.top() - left_top) / row_h).floor().max(0.0) as usize;
        let last = (((left.bottom() - left_top) / row_h).ceil().max(0.0) as usize).min(self.left.len());
        let code = left.with_min_x(left.left() + gutter).intersect(ui.clip_rect());
        for i in first..last {
            let y = left_top + i as f32 * row_h;
            painter.text(
                egui::pos2(left.left() + gutter - 12.0, y + row_h / 2.0),
                Align2::RIGHT_CENTER,
                (i + 1).to_string(),
                FontId::monospace(size * 0.92),
                theme().line_number,
            );
            let galley = self.left.line(ui, i, self.syntax, size);
            self.widest = self.widest.max(galley.size().x);
            let at = egui::pos2(left.left() + gutter - self.across, y + (row_h - galley.size().y) / 2.0);
            ui.painter().with_clip_rect(code).galley(at, galley, theme().text);
        }
        ui.painter().vline(middle.left(), middle.y_range(), (1.0, theme().line));
        ui.painter().vline(middle.right(), middle.y_range(), (1.0, theme().line));

        // A click or a key over this side: say why nothing happens.
        let now = ui.input(|i| i.time);
        let poked = ui.interact(left, ui.scope_id().with("branch side"), Sense::click()).clicked()
            || (ui.rect_contains_pointer(left)
                && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_)))));
        if poked {
            self.note_until = now + 2.5;
        }
        if now < self.note_until {
            let at = egui::pos2(left.center().x, left.top() + 26.0);
            let text = format!("This side is read-only: the file on {}", self.left_title);
            let galley = ui.painter().layout_no_wrap(text, FontId::proportional(size), theme().strong);
            let frame = egui::Rect::from_center_size(at, galley.size() + egui::vec2(24.0, 14.0));
            ui.painter().rect_filled(frame, 6.0, theme().widget);
            ui.painter().galley(frame.center() - galley.size() / 2.0, galley, theme().strong);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
        }

        if let Some(d) = taken {
            let text = take(&self.left.text, local, &self.diffs[d]);
            self.undo.push((local.to_string(), hash_of(&text)));
            action = Action::Edited(text);
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differences_by_line() {
        let base = "a\nb\nc\nd\n";
        assert_eq!(diffs(base, "a\nB\nc\nnew\nd\n"), [Diff { old: 1..2, new: 1..2 }, Diff { old: 3..3, new: 3..4 }]);
        assert_eq!(diffs(base, "a\nd\n"), [Diff { old: 1..3, new: 1..1 }], "a run of removed lines is one difference");
        assert_eq!(diffs("same\n", "same\n"), []);
        assert_eq!(diffs("", "new\n"), [Diff { old: 0..0, new: 0..1 }]);
    }

    #[test]
    fn the_sides_stay_level() {
        // Two lines added locally after line 2, one edited at old line 5.
        let d = [Diff { old: 2..2, new: 2..4 }, Diff { old: 5..6, new: 7..8 }];
        assert_eq!(left_line(&d, 1.0), 1.0, "before any difference");
        assert_eq!(left_line(&d, 2.0), 2.0);
        assert_eq!(left_line(&d, 3.0), 2.0, "added lines have no line on the branch");
        assert_eq!(left_line(&d, 4.0), 2.0);
        assert_eq!(left_line(&d, 6.0), 4.0, "after them the branch is two lines behind");
        assert_eq!(left_line(&d, 7.5), 5.5, "half way through an edited line");
        assert_eq!(left_line(&d, 10.0), 8.0);
        assert_eq!(left_line(&[], 3.5), 3.5);
        // Lines removed locally: the branch jumps over them.
        let d = [Diff { old: 1..4, new: 1..1 }];
        assert_eq!(left_line(&d, 0.5), 0.5);
        assert_eq!(left_line(&d, 1.0), 4.0);
    }

    #[test]
    fn a_difference_is_taken_from_the_branch() {
        let (base, local) = ("a\nb\nc\nd\n", "a\nB\nc\nnew\nd\n");
        let d = diffs(base, local);
        assert_eq!(take(base, local, &d[0]), "a\nb\nc\nnew\nd\n", "an edited line goes back");
        assert_eq!(take(base, local, &d[1]), "a\nB\nc\nd\n", "an added line goes");

        let d = diffs(base, "a\nd\n");
        assert_eq!(take(base, "a\nd\n", &d[0]), base, "removed lines come back");

        // Taking every difference, last first, gives the branch's file.
        let local = "x\na\nc\nd\ny";
        let all = diffs(base, local).iter().rev().fold(local.to_string(), |text, d| take(base, &text, d));
        assert_eq!(all, base);

        // A branch file with no final line break, taken into the middle.
        let d = diffs("a\nb", "a\nX\nc\n");
        assert!(take("a\nb", "a\nX\nc\n", &d[0]).lines().all(|l| l.len() == 1));
    }

    #[test]
    fn sides_know_their_lines() {
        let side = Side::new("one\r\ntwo\n\nlast".to_string());
        let lines: Vec<&str> = side.lines.iter().map(|r| &side.text[r.clone()]).collect();
        assert_eq!(lines, ["one", "two", "", "last"]);
    }
}

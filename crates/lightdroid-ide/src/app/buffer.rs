//! An open file: its text, cursor, problems and blame.

use super::*;

#[derive(Default)]
pub(super) struct Problems {
    /// Whether to trust the parser for this file. If it already reports errors in the committed
    /// version, which compiles, its errors here would be false alarms. Unmatched brackets are
    /// marked either way. `None` until git returns the committed version.
    pub(super) parser_trusted: Option<bool>,
    pub(super) seen_hash: u64,
    pub(super) changed_at: f64,
    pub(super) syntax: Option<(u64, Vec<Underline>)>,
    pub(super) build: Vec<problems::BuildError>,
    pub(super) built: Option<(u64, Vec<Underline>)>,
    pub(super) missing: Option<(u64, Vec<Underline>)>,
    /// Hash of the text once it has been left alone for `SYNTAX_PAUSE`.
    pub(super) rested: Option<u64>,
    /// The text hash and project state `missing` was last computed for.
    pub(super) asked: (u64, u64),
}

impl Problems {
    pub(super) fn underlines(&self, text_hash: u64) -> impl Iterator<Item = &Underline> {
        // Skip results computed for an older version of the text.
        let missing = self.missing.as_ref().filter(|(hash, _)| *hash == text_hash);
        let missing = missing.map(|(_, marks)| marks.as_slice()).unwrap_or_default();
        marks_of(&self.built).iter().chain(marks_of(&self.syntax)).chain(missing)
    }
}

pub(super) struct Underline {
    pub(super) range: CharRange,
    pub(super) line: usize,
    pub(super) message: String,
}

/// Seconds to wait after typing before marking syntax errors, so half-typed code isn't flagged.
pub(super) const SYNTAX_PAUSE: f64 = 0.8;

/// A range of chars: start, and one past the end.
pub(super) type CharRange = (usize, usize);

/// The cursor position as a char index, and as a line and column counted from 1.
#[derive(Clone, Copy)]
pub(super) struct Cursor {
    pub(super) index: usize,
    pub(super) line: u32,
    pub(super) column: u32,
}

impl Cursor {
    pub(super) fn at(text: &str, index: usize) -> Cursor {
        let (line, column) = line_col(text, index);
        Cursor { index, line, column }
    }

    pub(super) fn at_line(text: &str, (line, column): (u32, u32)) -> Cursor {
        Cursor { index: char_index(text, line, column), line, column }
    }

    pub(super) fn position(&self) -> (u32, u32) {
        (self.line.max(1), self.column.max(1))
    }
}

/// Where the text was last drawn, so views beside the editor can scroll with it.
#[derive(Clone, Copy, Default)]
pub(super) struct TextView {
    pub(super) top: f32,
    pub(super) row_height: f32,
    pub(super) scrolled: f32,
}

pub(super) struct Note {
    pub(super) text: String,
    /// The cursor position when it was shown. Moving away hides it.
    pub(super) cursor: usize,
    /// When it hides. Set the first time it's drawn.
    pub(super) until: Option<f64>,
}

/// A name being typed after a dot.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct HalfTyped {
    pub(super) start_byte: usize,
    pub(super) caret: usize,
}

pub(super) struct SameName {
    /// The text and cursor position these were found for.
    pub(super) text_hash: u64,
    pub(super) caret: usize,
    pub(super) places: Vec<CharRange>,
    pub(super) brackets: Option<(usize, usize)>,
}

impl SameName {
    pub(super) fn find(buf: &Buffer, text_hash: u64, caret: usize) -> SameName {
        let text = &buf.text;
        let byte = edit::byte_of_char(text, caret);
        let (places, _) = highlight::same_name(text, buf.syntax, byte);
        let brackets = highlight::bracket_pair(text, buf.syntax, byte)
            .map(|(open, close)| (edit::char_of_byte(text, open), edit::char_of_byte(text, close)));
        SameName { text_hash, caret, places: char_ranges(text, &places), brackets }
    }
}

pub(super) struct Buffer {
    pub(super) path: PathBuf,
    pub(super) second: bool,
    pub(super) rel: String,
    pub(super) name: String,
    pub(super) icon: crate::tree::Icon,
    pub(super) text: String,
    pub(super) syntax: Syntax,
    pub(super) saved_hash: u64,
    pub(super) galley: Option<(u64, Arc<Galley>)>,
    /// Line and column (from 1) to move the cursor to on the next frame.
    pub(super) jump: Option<(u32, u32)>,
    /// Whether that jump centers the line (navigation) or scrolls only as far as needed (editing).
    pub(super) recenter: bool,
    /// Whether that jump puts the line at the top instead, for a file that was just opened.
    pub(super) to_top: bool,
    pub(super) select: Option<CharRange>,
    pub(super) find_match: Option<CharRange>,
    pub(super) cursor: Cursor,
    pub(super) id: egui::Id,
    /// The committed version, which the change bars compare with. `None` for files git doesn't
    /// track.
    pub(super) base: Option<String>,
    pub(super) changes: Option<(u64, Vec<edit::Change>)>,
    pub(super) blame: BlameView,
    pub(super) preview: bool,
    pub(super) rendered: Option<(u64, Vec<markdown::Block>)>,
    /// A vector drawable preview and its size label, with the text hash it's for. The inner `None`
    /// means the file can't be drawn.
    pub(super) drawable: Option<(u64, Option<(egui::TextureHandle, String)>)>,
    pub(super) is_picture: bool,
    /// The image, until it's uploaded as a texture.
    pub(super) bitmap: Option<preview::Picture>,
    /// Lines (from 0) to tint for one frame, to show the differences in a comparison.
    pub(super) tinted_lines: Vec<(std::ops::Range<usize>, Color32)>,
    /// Not colored as a property until the cursor leaves it.
    pub(super) half_typed: Option<HalfTyped>,
    pub(super) view: TextView,
    pub(super) scroll_to: Option<f32>,
    /// The font size the text was last drawn at, to keep the view in place on zoom.
    pub(super) drawn_font_size: f32,
    pub(super) same_name: Option<SameName>,
    pub(super) hover: Hover,
    pub(super) complete: Completion,
    pub(super) problems: Problems,
    pub(super) note: Option<Note>,
    /// The selection, kept from before a right-click, which would otherwise clear it.
    pub(super) selection: CharRange,
}

pub(super) const LARGEST_OPEN: u64 = 8 * 1024 * 1024;

impl Buffer {
    pub(super) fn new(path: &Path, rel: String, text: String) -> Buffer {
        Buffer {
            second: false,
            name: path.file_name().unwrap_or_default().to_string_lossy().to_string(),
            id: egui::Id::unique(("buffer", path)),
            path: path.to_path_buf(),
            rel,
            syntax: Syntax::from_path(path),
            saved_hash: hash_of(&text),
            text,
            galley: None,
            jump: None,
            recenter: true,
            to_top: false,
            select: None,
            find_match: None,
            cursor: Cursor { index: 0, line: 1, column: 1 },
            base: None,
            changes: None,
            blame: BlameView::default(),
            preview: is_markdown(path),
            drawable: None,
            is_picture: false,
            bitmap: None,
            rendered: None,
            tinted_lines: Vec::new(),
            half_typed: None,
            view: TextView::default(),
            scroll_to: None,
            drawn_font_size: 0.0,
            same_name: None,
            hover: Hover::default(),
            icon: crate::tree::file_icon(path),
            complete: Completion::default(),
            problems: Problems::default(),
            note: None,
            selection: (0, 0),
        }
    }

    pub(super) fn refresh_changes(&mut self, text_hash: u64) {
        if self.changes.as_ref().is_none_or(|(known, _)| *known != text_hash) {
            let changes = self.base.as_deref().map(|base| edit::line_changes(base, &self.text)).unwrap_or_default();
            self.changes = Some((text_hash, changes));
        }
    }

    /// Moves the cursor on the next frame after an edit, scrolling only as far as needed.
    pub(super) fn move_cursor_after_edit(&mut self, to: (u32, u32)) {
        self.jump = Some(to);
        self.recenter = false;
        self.find_match = None;
    }

    pub(super) fn say(&mut self, text: impl Into<String>) {
        self.note = Some(Note { text: text.into(), cursor: self.cursor.index, until: None });
    }

    pub(super) fn dirty(&self) -> bool {
        !self.is_picture && hash_of(&self.text) != self.saved_hash
    }

    pub(super) fn save(&mut self) -> std::io::Result<bool> {
        if !self.dirty() {
            return Ok(false);
        }
        std::fs::write(&self.path, &self.text)?;
        self.saved_hash = hash_of(&self.text);
        Ok(true)
    }
}

/// The blame column, filled by `git blame` on a background thread.
#[derive(Default)]
pub(super) struct BlameView {
    pub(super) on: bool,
    pub(super) shown: Option<git::Blame>,
    /// Hash of the text `shown` is for, and whether a read is running.
    pub(super) hash: Option<u64>,
    pub(super) busy: bool,
    /// HEAD moved during the read, so its result is out of date.
    pub(super) again: bool,
    /// Hash of unblamed text and when it last changed. Blame runs once typing stops.
    pub(super) seen: Option<(u64, f64)>,
    /// Why git couldn't blame the file.
    pub(super) trouble: Option<String>,
}

pub(super) fn hash_of(text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

pub(super) fn marks_of(list: &Option<(u64, Vec<Underline>)>) -> &[Underline] {
    list.as_ref().map(|(_, marks)| marks.as_slice()).unwrap_or_default()
}

pub(super) fn underlines(text: &str, marks: Vec<problems::Mark>) -> Vec<Underline> {
    let ranges: Vec<_> = marks.iter().map(|m| m.range.clone()).collect();
    let chars = char_ranges(text, &ranges);
    let (mut line, mut at) = (0, 0);
    marks
        .into_iter()
        .zip(chars)
        .map(|(mark, range)| {
            line += text.as_bytes()[at..mark.range.start].iter().filter(|b| **b == b'\n').count();
            at = mark.range.start;
            Underline { range, line, message: mark.message }
        })
        .collect()
}

/// The change bars for rows `first..last`, as `(from, to, kind)`. Runs of added or modified rows
/// are merged into one bar. Each removal is its own mark.
pub(super) fn change_runs(marks: &[edit::Change], first: usize, last: usize) -> Vec<(usize, usize, edit::Change)> {
    let mut runs: Vec<(usize, usize, edit::Change)> = Vec::new();
    for (i, kind) in marks.iter().enumerate().take(last).skip(first) {
        match kind {
            edit::Change::Added | edit::Change::Modified => match runs.last_mut() {
                Some((_, to, k)) if *to == i && k == kind => *to = i + 1,
                _ => runs.push((i, i + 1, *kind)),
            },
            edit::Change::RemovedAbove => runs.push((i, i, *kind)),
            _ => {}
        }
    }
    runs
}

/// The commit that last changed `row` (from 0).
pub(super) fn blamed(blame: &BlameView, row: usize) -> Option<git::Blamed> {
    let shown = blame.shown.as_ref()?;
    shown.lines.get(row).copied().flatten().map(|c| shown.commits[c].clone())
}

pub(super) fn fill_blame(tx: &Sender<Msg>, buf: &mut Buffer, ctx: &egui::Context) {
    let blame = &mut buf.blame;
    if !blame.on || blame.busy || buf.is_picture {
        return;
    }
    let hash = hash_of(&buf.text);
    if blame.hash == Some(hash) {
        return;
    }
    if blame.shown.is_some() || blame.trouble.is_some() {
        let now = ctx.input(|i| i.time);
        let since = match blame.seen {
            Some((h, t)) if h == hash => now - t,
            _ => {
                blame.seen = Some((hash, now));
                0.0
            }
        };
        if since < 0.8 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(0.85 - since));
            return;
        }
    }
    blame.busy = true;
    let (tx, ctx, path, text) = (tx.clone(), ctx.clone(), buf.path.clone(), buf.text.clone());
    std::thread::spawn(move || {
        let found = match (path.parent(), path.file_name().and_then(|n| n.to_str())) {
            (Some(dir), Some(name)) => {
                git::Repo { top: dir.to_path_buf(), extra: Vec::new(), bin: None }.blame(name, &text)
            }
            _ => Err("This file is not in a folder".to_string()),
        };
        let _ = tx.send(Msg::Blame(path, hash, found));
        ctx.request_repaint();
    });
}

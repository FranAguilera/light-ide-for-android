use crate::android::{self, Device, DeviceWatch, Msg, RunHandle, RunRequest, Sdk};
use crate::badge;
use crate::bazel;
use crate::catalog;
use crate::compare::{self, Compare};
use crate::complete;
use crate::console;
use crate::edit;
use crate::fileops;
use crate::format;
use crate::git;
use crate::gitwin::{self, GitWindow};
use crate::highlight::{self, Syntax};
use crate::library;
use crate::markdown;
use crate::preview;
use crate::problems;
use crate::projects::{self, Project};
use crate::scope;
use crate::shared;
use crate::theme::{self, theme};
use crate::tree::{self, NewKind, Tree, TreeAction};
use crate::uses;
use crate::versions;
use crate::{testnav, testrun};
use eframe::egui::{
    self, text::CCursor, text_selection::CCursorRange, Align, Align2, Color32, FontId, Galley, Key, Modifiers,
    RichText, Sense, TextBuffer,
};
use lightdroid_core::checkout::{common_dir, git_dir, inner_worktrees};
use lightdroid_core::extract::RefKind;
use lightdroid_core::index::{self, DEFAULT_DB};
use lightdroid_core::query::{Index, SymbolHit};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

pub const APP_NAME: &str = "Light IDE for Android";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const DEFAULT_CODE_SIZE: f32 = 13.0;
const MAX_LOG_LINES: usize = 20_000;
/// How many hits Find in Files lists while its window is open.
const LIVE_HITS: usize = 300;
/// What Install runs in a project where nothing else was chosen.
const DEFAULT_INSTALL: &str = ":app:installDebug";

fn hash_of(text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// The red underlines of a file, and what they are worked out from.
#[derive(Default)]
struct Problems {
    /// Whether the parser can be believed on this file. Known once git has
    /// said what the committed version is: when the parser already faults
    /// that one, which compiles, its marks here would be false alarms.
    /// Unpaired brackets are marked whatever this says.
    believed: Option<bool>,
    /// The hash of the text last seen, and when it changed.
    seen: (u64, f64),
    /// The syntax marks for the text with this hash.
    syntax: Option<(u64, Vec<Underline>)>,
    /// What the last build said about this file.
    build: Vec<problems::BuildError>,
    /// Where those are in the text with this hash.
    built: Option<(u64, Vec<Underline>)>,
}

/// One underline: a char range, the line it is on (from 0), what to say.
struct Underline {
    range: (usize, usize),
    line: usize,
    message: String,
}

fn marks_of(list: &Option<(u64, Vec<Underline>)>) -> &[Underline] {
    list.as_ref().map(|(_, marks)| marks.as_slice()).unwrap_or_default()
}

fn underlines(text: &str, marks: Vec<problems::Mark>) -> Vec<Underline> {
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

/// How long the text has to be left alone before its syntax is marked:
/// half a statement is not a mistake while it is being typed.
const SYNTAX_PAUSE: f64 = 0.8;

/// No more build errors than this are kept.
const MOST_BUILD_ERRORS: usize = 500;

struct Buffer {
    path: PathBuf,
    /// With the editor split: its tab is on the right (or bottom) side.
    second: bool,
    rel: String,
    name: String,
    /// What the tab's icon shows.
    icon: crate::tree::Icon,
    text: String,
    syntax: Syntax,
    saved_hash: u64,
    galley: Option<(u64, Arc<Galley>)>,
    /// Line and column (1-based) to move the cursor to on the next frame.
    jump: Option<(u32, u32)>,
    /// Whether that jump centres the line (navigation) or scrolls only as
    /// far as needed (line edits).
    recenter: bool,
    /// Whether that jump puts the line at the top instead: a file just
    /// opened, shown from its first declaration.
    to_top: bool,
    /// Char range to select on the next frame: a find match.
    select: Option<(usize, usize)>,
    /// Char range of the current find match, highlighted while the bar is open.
    mark: Option<(usize, usize)>,
    cursor: (usize, u32, u32),
    id: egui::Id,
    /// What the gutter's change markers compare with: the committed version.
    /// A file git does not track yet has none, so it shows no markers.
    base: Option<String>,
    changes: Option<(u64, Vec<edit::Change>)>,
    /// Who last changed each line, beside the line numbers.
    blame: BlameView,
    /// Markdown files open rendered; this switches to the source.
    preview: bool,
    /// The parsed document, for the text with this hash.
    rendered: Option<(u64, Vec<markdown::Block>)>,
    /// A vector drawable drawn, with its size in words, for the text with
    /// this hash; nothing when the text is not one that can be drawn.
    drawable: Option<(u64, Option<(egui::TextureHandle, String)>)>,
    /// A PNG file: the tab shows the picture and has no text to edit.
    is_picture: bool,
    /// That picture, until it is handed to the graphics card.
    bitmap: Option<preview::Picture>,
    /// Lines (from 0) to tint behind the text for one frame: the differences
    /// of a comparison.
    bands: Vec<(std::ops::Range<usize>, Color32)>,
    /// A name being typed after a dot: the byte it starts at and the char
    /// the cursor is at. It is not coloured as a property until it is left.
    typing: Option<(usize, usize)>,
    /// Where the first line was last drawn on screen, the height of a line,
    /// and how far down the editor is scrolled: what a view beside the
    /// editor needs to stay level with it.
    view: (f32, f32, f32),
    /// How far down to scroll on the next frame.
    scroll_to: Option<f32>,
    /// The other places that mean the name the cursor is on, as char ranges:
    /// for the text with this hash and the cursor at this char.
    same: Option<SameName>,
    hover: Hover,
    complete: Completion,
    problems: Problems,
    /// Something to say at the cursor: the text, the cursor's char when it
    /// was said, and when it goes (0 until it has been shown).
    note: Option<(String, usize, f64)>,
    /// The selection as it was before a right-click, which would drop it.
    kept: (usize, usize),
}

/// The text's hash, the cursor's char, the places found, and the pair of
/// brackets the cursor is at.
type SameName = (u64, usize, Vec<(usize, usize)>, Option<(usize, usize)>);

/// The names suggested for the word being typed.
#[derive(Default)]
struct Completion {
    list: Option<Suggestions>,
    /// The letters the index has yet to be asked about.
    ask: Option<String>,
    /// What the index last said: the letters asked, what it found, and
    /// whether that was all there is.
    hits: Option<(String, Vec<SymbolHit>, bool)>,
}

/// The list under the word being typed.
struct Suggestions {
    /// The text and the cursor's char it was made for.
    hash: u64,
    at: usize,
    /// The bytes of the word.
    range: std::ops::Range<usize>,
    items: Vec<complete::Item>,
    chosen: usize,
    /// The choice moved, so the list scrolls to it.
    moved: bool,
    /// Where the list was last drawn.
    rect: Option<egui::Rect>,
}

/// Makes the list for the word that ends at char `at`, of `least` letters
/// or more, from the file and from what the index last said, and notes what
/// to ask the index. `keep` leaves the choice on the name it was on.
fn suggest(complete: &mut Completion, text: &str, syntax: Syntax, at: usize, least: usize, keep: bool) {
    let typed = complete::typed(text, syntax, edit::byte_of_char(text, at)).filter(|t| t.range.len() >= least);
    let Some(typed) = typed else {
        (complete.list, complete.ask) = (None, None);
        return;
    };
    let prefix = &text[typed.range.clone()];
    let known = complete.hits.as_ref().filter(|(asked, ..)| complete::answers(asked, prefix));
    if !typed.after_dot && !prefix.is_empty() && !known.is_some_and(|(asked, _, all)| *all || asked == prefix) {
        complete.ask = Some(prefix.to_string());
    }
    let items = complete::items(text, syntax, &typed, known.map_or(&[][..], |(_, hits, _)| hits));
    // A dot with nothing known about what is before it lists nothing.
    if items.is_empty() && least == 0 {
        (complete.list, complete.ask) = (None, None);
        return;
    }
    let was = complete.list.as_ref().filter(|_| keep).and_then(|l| l.items.get(l.chosen));
    let chosen = was.and_then(|was| items.iter().position(|i| i == was)).unwrap_or(0);
    let rect = complete.list.as_ref().and_then(|l| l.rect);
    complete.list = Some(Suggestions { hash: hash_of(text), at, range: typed.range, items, chosen, moved: true, rect });
}

/// Puts suggestion `i` in the text. Returns the line and column the cursor
/// goes to and, when an import was added above what is on screen, how far
/// down to scroll so that the text stays where it is.
fn accept_suggestion(
    list: &Suggestions,
    i: usize,
    text: &mut String,
    syntax: Syntax,
    view: (f32, f32, f32),
) -> Option<((u32, u32), Option<f32>)> {
    let item = list.items.get(i).filter(|_| hash_of(text) == list.hash)?;
    let lines = |text: &str| text.matches('\n').count();
    let before = lines(text);
    let (cursor, added) = complete::accept(text, syntax, list.range.clone(), item);
    let scroll = added
        .filter(|at| lines(&text[..*at]) as f32 * view.1 < view.2)
        .map(|_| view.2 + (lines(text) - before) as f32 * view.1);
    Some((line_col(text, edit::char_of_byte(text, cursor)), scroll))
}

struct CompleteJobs {
    tx: Sender<CompleteReply>,
    rx: Receiver<CompleteReply>,
    /// One lookup at a time.
    busy: bool,
}

/// The editor, the letters asked about, and the declarations that start
/// with them.
type CompleteReply = (egui::Id, String, Vec<SymbolHit>);

/// Asks the index for the declarations the editor's list still lacks.
fn fill_completion(jobs: &mut CompleteJobs, db: Option<&PathBuf>, buf: &mut Buffer, ctx: &egui::Context) {
    if jobs.busy || buf.complete.ask.is_none() {
        // Asked on a later frame, once the lookup under way has answered.
        return;
    }
    let (Some(prefix), Some(db)) = (buf.complete.ask.take(), db.cloned()) else { return };
    let extensions = complete::extensions(buf.syntax);
    jobs.busy = true;
    let (id, tx, ctx) = (buf.id, jobs.tx.clone(), ctx.clone());
    std::thread::spawn(move || {
        let found = Index::open(&db).and_then(|index| index.names_starting(&prefix, extensions, complete::ASKED));
        let _ = tx.send((id, prefix, found.unwrap_or_default()));
        ctx.request_repaint();
    });
}

/// The card shown when the pointer rests on a name.
#[derive(Default)]
struct Hover {
    /// The word (a char range) the editor wants a card for.
    ask: Option<(usize, usize)>,
    /// A word there is nothing to say about.
    none: Option<(usize, usize)>,
    card: Option<HoverCard>,
}

struct HoverCard {
    range: (usize, usize),
    /// The text it was made for.
    hash: u64,
    /// Stays without the pointer on it (scripted screenshots).
    pinned: bool,
    code: Vec<(String, Syntax)>,
    notes: Vec<String>,
    /// The drawable a resource name stands for.
    image: Option<preview::Picture>,
    /// That picture, once it has been handed to the graphics card.
    texture: std::cell::OnceCell<egui::TextureHandle>,
}

/// A comparison in a window of its own, with an editor of its own for the
/// local side.
struct CompareWindow {
    view: Compare,
    buf: Buffer,
    /// Where it opens.
    start: Option<egui::Rect>,
    /// Scripted run: where to save a picture of it.
    shot: Option<PathBuf>,
}

/// The largest file the editor opens, in bytes.
const LARGEST_OPEN: u64 = 8 * 1024 * 1024;

/// Where the Changes and History window and the comparison window were.
const PLACES: [&str; 2] = ["git_window", "compare_window"];

/// The settings file as it is now, other windows' changes included.
fn settings_on_disk() -> HashMap<String, String> {
    eframe::storage_dir("lightdroid-ide").and_then(|dir| shared::read(&dir.join("app.ron"))).unwrap_or_default()
}

/// Where a window was, as saved: left, top, width and height.
fn window_place(saved: &str) -> Option<egui::Rect> {
    let n: Vec<f32> = saved.split_whitespace().filter_map(|n| n.parse().ok()).collect();
    let ok = n.len() == 4 && n[2] >= 400.0 && n[3] >= 300.0 && n.iter().all(|v| v.is_finite());
    ok.then(|| egui::Rect::from_min_size(egui::pos2(n[0], n[1]), egui::vec2(n[2], n[3])))
}

fn compare_window_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("comparison")
}

/// Draws the bar and the two sides of a comparison, the local one being the
/// editor itself. `fill` answers what that editor asks. Gives what is to be
/// done, and what was asked for in the editor.
fn compare_sides(
    ui: &mut egui::Ui,
    view: &mut Compare,
    buf: &mut Buffer,
    size: f32,
    keys: bool,
    colours: &mut String,
    fill: impl FnOnce(&mut Buffer, &egui::Context),
) -> (compare::Action, Option<Nav>) {
    view.sync(&buf.text);
    // Esc closes the suggestions first, and the comparison after that.
    let mut action = view.header(ui, keys && buf.complete.list.is_none(), colours);
    let right = view.layout(ui, size);
    buf.bands = view.bands();
    let row_h = if buf.view.1 > 0.0 { buf.view.1 } else { size * highlight::line_height() };
    if let Some(line) = view.take_reveal() {
        buf.scroll_to = Some((line as f32 * row_h - right.height() / 3.0).max(0.0));
    }
    // The local file is the editor itself, so it can be worked on.
    let nav = ui
        .scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
            ui.set_clip_rect(right.intersect(ui.clip_rect()));
            show_buffer(ui, buf, size)
        })
        .inner;
    fill(buf, ui.ctx());
    let (top, row_h, down) = buf.view;
    if let compare::Action::Edited(text) = view.show_left(ui, size, top, row_h, &buf.text) {
        action = compare::Action::Edited(text);
    }
    if view.wheel != 0.0 {
        buf.scroll_to = Some((down - view.wheel).max(0.0));
        ui.ctx().request_repaint();
    }
    (action, nav)
}

impl Buffer {
    fn new(path: &Path, rel: String, text: String) -> Buffer {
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
            mark: None,
            cursor: (0, 1, 1),
            base: None,
            changes: None,
            blame: BlameView::default(),
            preview: is_markdown(path),
            drawable: None,
            is_picture: false,
            bitmap: None,
            rendered: None,
            bands: Vec::new(),
            typing: None,
            view: (0.0, 0.0, 0.0),
            scroll_to: None,
            same: None,
            hover: Hover::default(),
            icon: crate::tree::file_icon(path),
            complete: Completion::default(),
            problems: Problems::default(),
            note: None,
            kept: (0, 0),
        }
    }

    fn dirty(&self) -> bool {
        !self.is_picture && hash_of(&self.text) != self.saved_hash
    }

    fn save(&mut self) -> std::io::Result<bool> {
        if !self.dirty() {
            return Ok(false);
        }
        std::fs::write(&self.path, &self.text)?;
        self.saved_hash = hash_of(&self.text);
        Ok(true)
    }
}

/// The blame column of a file: `git blame`, read off the UI thread.
#[derive(Default)]
struct BlameView {
    on: bool,
    shown: Option<git::Blame>,
    /// The text `shown` was read for, and whether a read is under way.
    hash: Option<u64>,
    busy: bool,
    /// HEAD moved while a read was under way: what it brings is old.
    again: bool,
    /// Text not blamed yet, and since when it has been as it is: read once
    /// typing pauses.
    seen: Option<(u64, f64)>,
    /// Why git could not say.
    trouble: Option<String>,
}

/// The gutter's change bars for rows `first..last`: each run of rows added
/// or edited alike as one bar, `(from, to, kind)`, and each place lines
/// were removed as a mark of its own.
fn change_runs(marks: &[edit::Change], first: usize, last: usize) -> Vec<(usize, usize, edit::Change)> {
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
fn blamed(blame: &BlameView, row: usize) -> Option<git::Blamed> {
    let shown = blame.shown.as_ref()?;
    shown.lines.get(row).copied().flatten().map(|c| shown.commits[c].clone())
}

/// Reads the blame again when the column is on and the text has changed,
/// once typing pauses.
fn fill_blame(tx: &Sender<Msg>, buf: &mut Buffer, ctx: &egui::Context) {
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

enum Nav {
    Definition(String),
    Usages(String),
    Implementations(String),
    /// Not a lookup: compare the file with a branch.
    CompareBranch,
    /// Every place a name would change if it were renamed.
    Rename(String),
    /// Not a lookup: a commit, in the Changes and History window.
    ShowCommit(String),
}

impl Nav {
    fn name(&self) -> &str {
        match self {
            Nav::Definition(n) | Nav::Usages(n) | Nav::Implementations(n) | Nav::Rename(n) => n,
            Nav::CompareBranch | Nav::ShowCommit(_) => "",
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
enum BottomTab {
    Build,
    Find,
    Logcat,
}

/// The device log: `adb logcat` for the selected device, read only while its
/// tab is on screen.
#[derive(Default)]
struct LogcatView {
    stream: Option<android::Logcat>,
    /// The device the lines came from.
    serial: Option<String>,
    lines: Vec<LogLine>,
    /// How many lines were let go before the first of `lines`.
    dropped: u64,
    /// What is selected of the lines shown.
    selection: console::Selection,
    /// The lines that pass the filter, as indices into `lines`.
    shown: Vec<usize>,
    filter: String,
    /// The least severe level to show, as an index into [`LOG_LEVELS`].
    level: usize,
    /// Show every app's lines, not only the project's.
    all_apps: bool,
    /// The filter, level and `all_apps` that `shown` was built for.
    applied: (String, usize, bool),
    paused: bool,
    /// Why nothing is streaming, when that needs saying.
    note: Option<String>,
    /// The project's application id, when its build file says.
    app: Option<String>,
    /// Process names by id; empty for one that had gone before it was asked
    /// about.
    procs: HashMap<u32, String>,
    /// Process ids seen in the log and not yet asked about, and those being
    /// asked about now.
    unknown: Vec<u32>,
    asking: Vec<u32>,
    asked: Option<Instant>,
}

struct LogLine {
    /// `' '` for a line that has none.
    level: char,
    /// 0 for a line that names no process.
    pid: u32,
    text: String,
}

const LOG_LEVELS: [(&str, &str); 5] =
    [("Verbose", "V"), ("Debug", "D"), ("Info", "I"), ("Warn", "W"), ("Error", "EFA")];

/// One word of the log filter.
#[derive(Debug, PartialEq, Eq)]
enum LogTerm {
    /// Anywhere in the app name, tag or message.
    Text(String),
    Tag(String),
    Package(String),
    Message(String),
    Crash,
}

/// The filter as typed: words that must all match, `-word` to leave lines
/// out, and `tag:`, `package:`, `message:` and `is:crash` as in Android
/// Studio. Each term comes with whether it is one to leave out.
fn log_terms(filter: &str) -> Vec<(bool, LogTerm)> {
    filter
        .split_whitespace()
        .filter_map(|word| {
            let (not, word) = word.strip_prefix('-').map_or((false, word), |w| (true, w));
            let low = word.to_lowercase();
            let term = match low.split_once(':') {
                Some(("is", "crash")) => LogTerm::Crash,
                Some(("tag", v)) if !v.is_empty() => LogTerm::Tag(v.to_string()),
                Some(("package", v)) if !v.is_empty() => LogTerm::Package(v.to_string()),
                Some(("message", v)) if !v.is_empty() => LogTerm::Message(v.to_string()),
                // Still being typed.
                Some(("is" | "tag" | "package" | "message", _)) => return None,
                _ if low.is_empty() => return None,
                _ => LogTerm::Text(low),
            };
            Some((not, term))
        })
        .collect()
}

/// Whether a process belongs to the app: its own name, a suffixed build
/// (`.debug`) or one of its other processes (`:sync`).
fn is_app(process: &str, app: &str) -> bool {
    process.strip_prefix(app).is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', ':']))
}

impl LogcatView {
    fn process(&self, pid: u32) -> &str {
        self.procs.get(&pid).map_or("", String::as_str)
    }

    fn passes(&self, line: &LogLine, terms: &[(bool, LogTerm)]) -> bool {
        let severe = LOG_LEVELS[self.level..].iter().any(|(_, letters)| letters.contains(line.level));
        if !(severe || (self.level == 0 && line.level == ' ')) {
            return false;
        }
        let process = self.process(line.pid);
        // Naming a package in the filter says which apps to show.
        let named = terms.iter().any(|(_, t)| matches!(t, LogTerm::Package(_)));
        if !self.all_apps && !named && self.app.as_ref().is_some_and(|app| !is_app(process, app)) {
            return false;
        }
        if terms.is_empty() {
            return true;
        }
        let parts = android::log_parts(&line.text);
        let (tag, message) = parts.as_ref().map_or(("", line.text.as_str()), |p| (p.tag, p.message));
        let (process, tag, message) = (process.to_lowercase(), tag.to_lowercase(), message.to_lowercase());
        terms.iter().all(|(not, term)| {
            let hit = match term {
                LogTerm::Text(t) => process.contains(t) || tag.contains(t) || message.contains(t),
                LogTerm::Tag(t) => tag.contains(t),
                // By the name as the device spells it: an id can have capitals.
                LogTerm::Package(t) if t == "mine" => {
                    self.app.as_ref().is_some_and(|app| is_app(self.process(line.pid), app))
                }
                LogTerm::Package(t) => process.contains(t),
                LogTerm::Message(t) => message.contains(t),
                LogTerm::Crash => android::is_crash(line.level, parts.as_ref().map_or("", |p| p.tag)),
            };
            hit != *not
        })
    }

    fn refilter(&mut self) {
        let terms = log_terms(&self.filter);
        self.shown = (0..self.lines.len()).filter(|&i| self.passes(&self.lines[i], &terms)).collect();
        self.applied = (self.filter.clone(), self.level, self.all_apps);
    }

    fn push(&mut self, new: Vec<String>) {
        let terms = log_terms(&self.filter);
        for (n, text) in new.into_iter().enumerate() {
            // Carrying on from a time stamp repeats the line it was taken from.
            if n == 0 && self.lines.last().is_some_and(|last| last.text == text) {
                continue;
            }
            let parts = android::log_parts(&text);
            let (level, pid) = parts.as_ref().map_or((' ', 0), |p| (p.level, p.pid));
            if let Some((started, name)) = parts.as_ref().and_then(|p| android::started_process(p.message)) {
                self.procs.insert(started, name.to_string());
            }
            if pid != 0 && !self.procs.contains_key(&pid) && !self.unknown.contains(&pid) && !self.asking.contains(&pid)
            {
                self.unknown.push(pid);
            }
            let line = LogLine { level, pid, text };
            if self.passes(&line, &terms) {
                self.shown.push(self.lines.len());
            }
            self.lines.push(line);
        }
        if self.lines.len() > MAX_LOG_LINES {
            self.lines.drain(..MAX_LOG_LINES / 10);
            self.dropped += (MAX_LOG_LINES / 10) as u64;
            self.refilter();
        }
    }

    /// What the device said is running, in answer to the last question.
    fn name_processes(&mut self, found: Vec<(u32, String)>) {
        self.procs.extend(found);
        // One that is not running any more keeps its number.
        for pid in std::mem::take(&mut self.asking) {
            self.procs.entry(pid).or_default();
        }
        self.refilter();
    }

    fn clear(&mut self) {
        self.dropped += self.lines.len() as u64;
        self.lines.clear();
        self.shown.clear();
    }

    fn forget_device(&mut self) {
        self.clear();
        self.procs.clear();
        self.unknown.clear();
        self.asking.clear();
    }

    fn text(&self) -> String {
        self.shown.iter().map(|&i| self.lines[i].text.as_str()).collect::<Vec<_>>().join("\n")
    }
}

struct FindRow {
    rel: String,
    line: u32,
    col: u32,
    tag: String,
    text: String,
}

#[derive(Clone)]
struct PaletteItem {
    /// How well the name fits what was typed, 0 being best.
    rank: u8,
    icon: tree::Icon,
    title: String,
    /// Where it is, shown dimmed after the title.
    detail: String,
    rel: String,
    pos: Option<(u32, u32)>,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum PaletteMode {
    /// Classes, functions and properties from the index (⌘O).
    #[default]
    Symbols,
    /// Any file in the project, by name (⌘⇧O).
    Files,
    /// Files and symbols together (double Shift).
    All,
    /// Recently opened files (⌘E).
    Recent,
    /// Go to line (⌘L).
    Line,
    /// Declarations in the current file (⌘F12).
    Structure,
    /// The tests of the open file, or what the open test is for, when there
    /// is more than one (⌘⇧T).
    Tests,
}

enum LineOp {
    Comment,
    Duplicate,
    Delete,
}

#[derive(Default)]
struct FindBar {
    query: String,
    focus: bool,
    opts: edit::Opts,
    /// The replacement text, when the bar was opened to replace (⌘R).
    replace: Option<String>,
    /// Match count for (query, text hash), so it is not recounted each frame.
    count: Option<(String, u64, usize)>,
}

/// Find in Files and Replace in Files: what to look for, and where.
#[derive(Default, Clone)]
struct FilesSearch {
    query: String,
    /// The replacement text, for Replace in Files.
    replace: Option<String>,
    opts: edit::Opts,
    /// A folder to stay inside, relative to the project.
    dir: String,
    in_dir: bool,
    /// File names to look at: `*.kt, *.xml`. Empty for all.
    mask: String,
    focus: bool,
}

/// Find in Files while its window is open: the hits for what has been typed
/// so far, and the file around the selected one.
#[derive(Default)]
struct LiveSearch {
    hits: Vec<edit::TextHit>,
    /// There are more hits than the list holds.
    capped: bool,
    selected: usize,
    /// What the hits were, or are being, looked up for.
    wanted: Option<(String, edit::Opts, String, String)>,
    /// When to start looking: a moment after the last change.
    due: Option<Instant>,
    /// Counts searches, so that an overtaken one is ignored when it answers.
    seq: u64,
    stop: Arc<std::sync::atomic::AtomicBool>,
    busy: bool,
    /// The file of the selected hit, and the hit the preview was last moved to.
    preview: Option<(String, compare::Side)>,
    previewed: Option<(String, u32)>,
    /// Where to scroll the list so that the selection is in view.
    list_to: Option<f32>,
}

/// Renaming a name: first the new name, then every place that would change,
/// to tick or leave, and only then the change.
struct Rename {
    old: String,
    new: String,
    focus: bool,
    /// The places found, and whether each is to change. `None` until looked up.
    rows: Option<Vec<(FindRow, bool)>>,
    /// What to know about the places found.
    note: String,
    finding: bool,
}

/// The files of the project that differ from a branch.
struct ChangeSet {
    branch: String,
    /// `A` new here, `D` deleted here, `M` different; and the path.
    files: Vec<(char, String)>,
    busy: bool,
    error: Option<String>,
    /// A file to open once the list is in: for scripted screenshots.
    then_open: Option<usize>,
}

/// Choosing the branch to compare a file with.
struct BranchPicker {
    /// The file to compare, or the project folder.
    path: PathBuf,
    /// Every file of the project is compared, not one.
    whole: bool,
    query: String,
    /// Every branch, local ones first; true for a remote one.
    branches: Vec<(String, bool)>,
    /// The commits git has listed so far: for a file, those that changed it.
    commits: Vec<Commit>,
    /// What was typed and is no branch, commit or revision.
    unknown: Option<String>,
    selected: usize,
    focus: bool,
}

/// A commit to compare with: its short id, how long ago it was made, and
/// the first line of its message.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Commit {
    id: String,
    when: String,
    subject: String,
}

/// A row of the list to compare with.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Branch(String, bool),
    Commit(Commit),
    /// What was typed, when nothing in the list matches: a revision as git
    /// writes them (a commit id, a tag, `HEAD~2`).
    Typed(String),
}

/// The rows for what is typed: the branches and commits that contain it,
/// and the text itself as a revision when none does.
fn targets(branches: &[(String, bool)], commits: &[Commit], query: &str) -> Vec<Target> {
    let needle = query.trim().to_lowercase();
    let has = |text: &str| needle.is_empty() || text.to_lowercase().contains(&needle);
    let mut rows: Vec<Target> =
        branches.iter().filter(|(b, _)| has(b)).map(|(b, remote)| Target::Branch(b.clone(), *remote)).collect();
    rows.extend(commits.iter().filter(|c| has(&c.id) || has(&c.subject)).cloned().map(Target::Commit));
    if rows.is_empty() && !needle.is_empty() {
        rows.push(Target::Typed(query.trim().to_string()));
    }
    rows
}

/// A question that needs an answer before anything else happens.
enum Dialog {
    New {
        kind: NewKind,
        dir: PathBuf,
        name: String,
        focus: bool,
        error: String,
    },
    Rename {
        path: PathBuf,
        name: String,
        class: Option<String>,
        refs: bool,
        focus: bool,
        error: String,
    },
    Delete {
        path: PathBuf,
    },
    ReplaceAll {
        spec: FilesSearch,
        lines: usize,
    },
    /// A test for a class that has none, in one of `places`.
    NewTest {
        test: NewTest,
        focus: bool,
        error: String,
    },
}

struct NewTest {
    class: String,
    name: String,
    package: String,
    java: bool,
    places: Vec<testnav::Place>,
    at: usize,
}

/// A place to come back to: file, then line and column.
type Loc = (PathBuf, (u32, u32));

#[derive(Default)]
struct Palette {
    mode: PaletteMode,
    query: String,
    searched: Option<String>,
    items: Vec<PaletteItem>,
    selected: usize,
    focus: bool,
    /// Symbol matches are still being looked up, since then.
    pending: Option<Instant>,
    /// `items` are still those of the query before, so that the list does not
    /// blink at each key; the files that match this one wait here.
    stale: bool,
    waiting: Vec<PaletteItem>,
    /// Enter was pressed before the results were in.
    open_first: bool,
    /// All there is to pick from, where that is known when it opens.
    choices: Vec<PaletteItem>,
    /// What the files on screen declare, by path, read as they are shown.
    icons: HashMap<String, tree::Icon>,
}

impl Palette {
    /// A lookup taking longer than this shows what there is, and says so.
    const SLOW: std::time::Duration = std::time::Duration::from_millis(300);

    fn show_waiting(&mut self) {
        if std::mem::take(&mut self.stale) {
            self.items = std::mem::take(&mut self.waiting);
            self.selected = 0;
        }
    }

    /// The symbols that match the query are in.
    fn arrived(&mut self, symbols: Vec<PaletteItem>) {
        self.show_waiting();
        // What the arrow keys had reached among the files stays selected.
        let kept = (self.selected > 0).then(|| self.items.get(self.selected).map(|i| i.rel.clone())).flatten();
        // A class stands for the file named after it.
        self.items.retain(|file| {
            let stem = file.title.rsplit_once('.').map_or(file.title.as_str(), |(stem, _)| stem);
            !symbols.iter().any(|s| s.rel == file.rel && s.title == stem && !s.is_member())
        });
        self.items.extend(symbols);
        self.items.sort_by_key(PaletteItem::order);
        let still = |rel: String| self.items.iter().position(|i| !i.is_member() && i.rel == rel);
        self.selected = kept.and_then(still).unwrap_or(0);
        self.pending = None;
    }
}

/// The editor in two halves, each with tabs of its own ([`Buffer::second`]).
/// The active file shows in its half, and `other` in the opposite one.
struct Split {
    other: PathBuf,
    down: bool,
}

/// The tab to show on side `second` in place of one that was at `i`: the
/// nearest before it, else the nearest after. `None` when that side is empty.
fn nearest_tab(sides: &[bool], i: usize, second: bool) -> Option<usize> {
    let before = (0..i.min(sides.len())).rev().find(|n| sides[*n] == second);
    before.or_else(|| (i.min(sides.len())..sides.len()).find(|n| sides[*n] == second))
}

/// The tab `step` after `active`, round among those of the same side.
fn next_tab(sides: &[bool], active: usize, step: isize) -> Option<usize> {
    let side = *sides.get(active)?;
    let same: Vec<usize> = (0..sides.len()).filter(|n| sides[*n] == side).collect();
    let at = same.iter().position(|n| *n == active)? as isize;
    Some(same[(at + step).rem_euclid(same.len() as isize) as usize])
}

/// What was clicked in the tabs.
#[derive(Default)]
struct TabClicks {
    cmd: Option<TabCmd>,
    /// A tab to show, and whether it is that of the file's comparison.
    front: Option<(usize, bool)>,
    close_compare: bool,
}

enum TabCmd {
    Close(usize),
    CloseOthers(usize),
    CloseAll,
    CloseLeft(usize),
    CloseRight(usize),
    Split(usize, bool),
    /// To the other side of a split editor.
    Move(usize),
    Unsplit,
    Tree(TreeAction),
}

pub struct App {
    root: Option<PathBuf>,
    tree: Option<Tree>,
    branch: String,
    /// The project's own name for itself, or its folder's.
    project_name: String,
    tabs: Vec<Buffer>,
    active: usize,

    index: Option<Index>,
    db_path: Option<PathBuf>,
    indexing: bool,
    index_status: String,

    bottom: BottomTab,
    log: Vec<String>,
    /// How many lines were let go before the first of `log`.
    log_dropped: u64,
    /// What is selected of `log`.
    log_selection: console::Selection,
    /// The errors the last build printed about source files.
    build_errors: Vec<problems::BuildError>,
    find_title: String,
    /// What the Find rows were looked up for, lit up in each row.
    find_needle: String,
    find_rows: Vec<FindRow>,

    sdk: Option<Sdk>,
    devices: Vec<Device>,
    avds: Vec<String>,
    serial: Option<String>,
    /// What Install runs in the open project.
    gradle_args: String,
    /// What Install runs in each project that has been opened: project
    /// folder, command. A project not listed uses [`DEFAULT_INSTALL`].
    install_tasks: Vec<(String, String)>,
    /// Those opened lately, the last one first.
    projects: Vec<Project>,
    /// The one the arrow keys are at in the project menu.
    project_at: Option<usize>,
    /// What the last build's ambiguous task name could have meant: the name
    /// as asked, then the tasks to offer instead.
    task_choices: Option<(String, Vec<String>)>,
    /// The tab each side of the split last scrolled to, and how many there
    /// were, so it scrolls again only when they change.
    tab_revealed: [(usize, usize); 2],
    /// Choices made from those offers for commands built from a template (the
    /// Test button): project folder, task as asked, task to run instead.
    task_aliases: Vec<(String, String, String)>,
    run: Option<RunHandle>,
    last_run_ok: Option<bool>,
    /// How keenly the device list is wanted, for the thread that checks it.
    device_watch: DeviceWatch,
    device_menu_open: bool,
    /// When an emulator was started from the device menu.
    emulator_started: Option<Instant>,
    /// Install found no device and is looking again, since this time.
    run_waiting: Option<Instant>,
    /// The device list has just been looked at again for Install.
    devices_checked: bool,
    logcat: LogcatView,
    /// A picture being looked at.
    /// How much of a pane the code takes when a picture is drawn beside it.
    code_share: f32,

    palette: Option<Palette>,
    /// Every file in the project, for ⌘⇧O.
    files: Vec<String>,
    /// The file the project tree last scrolled to.
    revealed: Option<PathBuf>,
    recent: Vec<String>,
    back: Vec<Loc>,
    forward: Vec<Loc>,
    find: Option<FindBar>,
    files_search: Option<FilesSearch>,
    /// What the Find panel's results came from.
    last_search: Option<FilesSearch>,
    dialog: Option<Dialog>,
    live: LiveSearch,
    branch_picker: Option<BranchPicker>,
    rename: Option<Rename>,
    /// The files a rename changed, as they were, and what it was.
    rename_undo: Option<(String, Vec<(PathBuf, String)>)>,
    /// A file shown against a branch, in place of the editor.
    compare: Option<Compare>,
    /// The comparison that is in a window of its own.
    compare_window: Option<CompareWindow>,
    /// Where that window was last.
    compare_place: Option<egui::Rect>,
    /// Comparisons open in that window: the last one was moved there, and
    /// not back to a tab.
    compare_windowed: bool,
    /// Why a colour scheme could not be imported.
    theme_note: String,
    /// The comparison's own tab is the one in front, not its file's.
    comparing: bool,
    /// The files that differ from a branch, listed in the Project panel.
    changes: Option<ChangeSet>,
    show_project: bool,
    show_bottom: bool,
    show_about: bool,
    show_settings: bool,
    /// The settings page shown: general, or completion.
    settings_completion: bool,
    /// The library versions the open project's Gradle files name.
    library_found: Vec<(&'static str, String)>,
    /// Whether to read those, and the minSdk, from the project at all.
    library_detect: bool,
    /// The library versions chosen in the settings, by family, over those.
    library_set: Vec<(String, String)>,
    /// The run-tests button, and the commands behind it.
    tests_enabled: bool,
    test_cmd: String,
    android_test_cmd: String,
    /// The size of the code, and of the lines of the bottom panel.
    code_size: f32,
    shift_was_down: bool,
    last_shift_tap: Option<Instant>,
    menu: Option<crate::menu::AppMenu>,
    /// The Changes and History window, while it is open; and where it was
    /// last, to open there again.
    git: Option<GitWindow>,
    git_place: Option<egui::Rect>,
    /// The key of the theme for reviews, there and when comparing files;
    /// empty for the editor's.
    review_theme: String,
    /// The review theme whose font is loaded.
    review_font: String,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,

    started: Instant,
    /// Screenshot run: nothing is remembered for next time.
    scripted: bool,
    shot: Option<PathBuf>,
    /// A folder to keep a picture of the window in, several times a second,
    /// named by the milliseconds since the start: for a demo recording.
    record: Option<PathBuf>,
    record_next: f32,
    /// The scripted steps go on from this time.
    demo_from: f32,
    demo: Option<String>,
    /// Scripted run: press Enter in the editor at this time.
    demo_enter: Option<f32>,
    /// Whether the window had the keyboard on the last frame.
    was_focused: bool,
    /// The second editor pane, when the editor is split.
    split: Option<Split>,
    /// The file that was active on the previous frame.
    shown: Option<PathBuf>,
    /// What HEAD pointed at when the committed versions were last read.
    head: String,
    ctx: egui::Context,
    /// Reports changes other programs make to the project's files.
    watcher: Option<notify::RecommendedWatcher>,
    /// Lookups run on other threads; only the answer to the latest one counts.
    nav_tx: Sender<(u64, NavOutcome)>,
    hover_jobs: HoverJobs,
    complete_jobs: CompleteJobs,
    /// Keys and text to hand the editor at these times (scripted screenshots).
    demo_keys: Vec<(f32, egui::Event)>,
    nav_rx: Receiver<(u64, NavOutcome)>,
    nav_seq: u64,
    /// Shown in the status bar while a lookup is running.
    nav_busy: Option<String>,
    pal_tx: Sender<(u64, String, Vec<PaletteItem>)>,
    pal_rx: Receiver<(u64, String, Vec<PaletteItem>)>,
    pal_seq: u64,
    /// Set by the watcher until its report has been dealt with.
    fs_pending: Arc<std::sync::atomic::AtomicBool>,
    /// When the first unhandled change was reported.
    fs_changed_at: Option<Instant>,
    /// Files changed while the index was being built: build it again after.
    index_again: bool,
    /// Projects closed while they were being indexed, which still goes on.
    indexing_left: Vec<PathBuf>,
    /// The settings as they were last read from or written to their file:
    /// what differs now was changed in this window.
    settled: HashMap<&'static str, String>,
    /// Write the settings within a second, not at the next regular time, so
    /// that other windows can know.
    save_soon: bool,
    /// Show the branch on the Dock icon and in colour, for telling the windows
    /// of several clones or worktrees apart.
    mark_branch: bool,
    /// The window's title and the branch on the Dock icon, as last set.
    title: (String, Option<String>),
}

impl PaletteItem {
    /// A function or a property, not a class or a file.
    fn is_member(&self) -> bool {
        use tree::Icon::{Function, Method, Property};
        self.pos.is_some() && matches!(self.icon, Function | Method | Property)
    }

    /// By how well the name fits; then classes and files, the shortest name
    /// first, before functions and properties, which are in order already.
    fn order(&self) -> (u8, bool, usize) {
        let member = self.is_member();
        (self.rank, member, if member { 0 } else { self.title.len() })
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, project: Option<PathBuf>, open: Option<String>) -> App {
        setup_style(&cc.egui_ctx, cc.storage.and_then(|s| s.get_string("theme")));
        let (tx, rx) = channel();
        let (nav_tx, nav_rx) = channel();
        let (hover_tx, hover_rx) = channel();
        let (complete_tx, complete_rx) = channel();
        let (pal_tx, pal_rx) = channel();
        let stored = |key: &str| cc.storage.and_then(|s| s.get_string(key));
        if stored("complete").as_deref() == Some("false") {
            complete::ENABLED.store(false, std::sync::atomic::Ordering::Relaxed);
        }
        if stored("show_ignored").as_deref() == Some("true") {
            crate::tree::SHOW_HIDDEN.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let mut app = App {
            root: None,
            tree: None,
            branch: String::new(),
            project_name: String::new(),
            tabs: Vec::new(),
            active: 0,
            index: None,
            db_path: None,
            indexing: false,
            index_status: String::new(),
            bottom: BottomTab::Build,
            log: Vec::new(),
            log_dropped: 0,
            log_selection: console::Selection::default(),
            build_errors: Vec::new(),
            find_title: String::new(),
            find_needle: String::new(),
            find_rows: Vec::new(),
            sdk: None,
            devices: Vec::new(),
            avds: Vec::new(),
            serial: None,
            gradle_args: DEFAULT_INSTALL.to_string(),
            projects: projects::from_text(&stored("projects").unwrap_or_default()),
            project_at: None,
            install_tasks: stored("install_tasks")
                .map(|v| v.lines().filter_map(|l| l.split_once('\t')).map(|(p, t)| (p.into(), t.into())).collect())
                .unwrap_or_default(),
            task_choices: None,
            tab_revealed: [(usize::MAX, 0); 2],
            task_aliases: stored("task_aliases")
                .map(|v| {
                    v.lines()
                        .filter_map(|l| {
                            let mut p = l.split('\t').map(str::to_string);
                            Some((p.next()?, p.next()?, p.next()?))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            run: None,
            last_run_ok: None,
            device_watch: DeviceWatch::default(),
            device_menu_open: false,
            emulator_started: None,
            run_waiting: None,
            devices_checked: false,
            logcat: LogcatView::default(),
            code_share: stored("code_share")
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| (0.1..=0.9).contains(v))
                .unwrap_or(0.5),
            palette: None,
            files: Vec::new(),
            revealed: None,
            recent: Vec::new(),
            back: Vec::new(),
            forward: Vec::new(),
            find: None,
            files_search: None,
            last_search: None,
            dialog: None,
            live: LiveSearch::default(),
            branch_picker: None,
            rename: None,
            rename_undo: None,
            compare: None,
            compare_window: None,
            compare_place: stored("compare_window").and_then(|v| window_place(&v)),
            compare_windowed: stored("compare_windowed").as_deref() == Some("true"),
            theme_note: String::new(),
            comparing: false,
            changes: None,
            demo_enter: None,
            was_focused: true,
            split: None,
            shown: None,
            head: String::new(),
            ctx: cc.egui_ctx.clone(),
            watcher: None,
            nav_tx,
            nav_rx,
            hover_jobs: HoverJobs { tx: hover_tx, rx: hover_rx, busy: false },
            complete_jobs: CompleteJobs { tx: complete_tx, rx: complete_rx, busy: false },
            demo_keys: Vec::new(),
            nav_seq: 0,
            nav_busy: None,
            pal_tx,
            pal_rx,
            pal_seq: 0,
            fs_pending: Arc::default(),
            fs_changed_at: None,
            index_again: false,
            indexing_left: Vec::new(),
            settled: HashMap::new(),
            save_soon: false,
            mark_branch: stored("mark_branch").as_deref() == Some("true"),
            title: Default::default(),
            show_project: true,
            show_bottom: true,
            show_about: false,
            show_settings: false,
            settings_completion: false,
            library_found: Vec::new(),
            library_detect: stored("library_detect").as_deref() != Some("false"),
            library_set: stored("library_versions")
                .unwrap_or_default()
                .lines()
                .filter_map(|l| l.split_once('\t'))
                .map(|(f, v)| (f.to_string(), v.to_string()))
                .collect(),
            tests_enabled: stored("tests_enabled").is_none_or(|v| v != "false"),
            test_cmd: stored("test_cmd").unwrap_or_else(|| testrun::UNIT.to_string()),
            android_test_cmd: stored("android_test_cmd").unwrap_or_else(|| testrun::INSTRUMENTED.to_string()),
            code_size: stored("code_size")
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| (8.0..=40.0).contains(v))
                .unwrap_or(DEFAULT_CODE_SIZE),
            shift_was_down: false,
            last_shift_tap: None,
            menu: crate::menu::AppMenu::install(&cc.egui_ctx, APP_NAME),
            git: None,
            review_theme: stored("review_theme").unwrap_or_default(),
            review_font: String::new(),
            git_place: stored("git_window").and_then(|v| window_place(&v)),
            tx,
            rx,
            started: Instant::now(),
            scripted: std::env::var_os("LIGHTDROID_SHOT").is_some() || std::env::var_os("LIGHTDROID_RECORD").is_some(),
            record: std::env::var_os("LIGHTDROID_RECORD").map(PathBuf::from),
            record_next: 0.0,
            demo_from: 2.0,
            shot: std::env::var_os("LIGHTDROID_SHOT").map(PathBuf::from),
            demo: std::env::var("LIGHTDROID_DEMO").ok(),
        };
        app.settled = app.settings().into_iter().collect();
        if app.scripted {
            // A picture shows what the script opened, not what the user has.
            app.projects.clear();
        } else if stored("projects").is_none() {
            // From before they were kept: those with an Install task of their own.
            let known: Vec<PathBuf> = app.install_tasks.iter().map(|(path, _)| path.into()).collect();
            app.projects = known.iter().map(|path| Project::read(path)).filter(|p| !p.missing).collect();
        }
        let project = project.or_else(|| stored("root").map(PathBuf::from)).filter(|p| p.is_dir());
        if let Some(p) = project {
            app.open_project(&p, &cc.egui_ctx);
        }
        if let Some(spec) = open {
            let (file, line) = match spec.rsplit_once(':') {
                Some((f, l)) if l.parse::<u32>().is_ok() => (f.to_string(), l.parse().ok()),
                _ => (spec, None),
            };
            let path = app.root.as_ref().map_or_else(|| PathBuf::from(&file), |r| r.join(&file));
            app.open_file_raw(&path, line.map(|l| (l, 1)));
        }
        app
    }

    /// Notes what Install runs in the open project, so it comes back with it.
    fn remember_install_task(&mut self) {
        let Some(here) = self.root.as_ref().map(|r| r.to_string_lossy().to_string()) else { return };
        self.install_tasks.retain(|(project, _)| *project != here);
        if self.gradle_args.trim() != DEFAULT_INSTALL {
            self.install_tasks.push((here, self.gradle_args.trim().to_string()));
        }
    }

    fn open_project(&mut self, path: &Path, ctx: &egui::Context) {
        let Ok(root) = path.canonicalize() else { return };
        // The Install command belongs to the project: one with flavours or
        // another build tool should not hand its command to the next.
        self.remember_install_task();
        let here = root.to_string_lossy();
        self.gradle_args = self
            .install_tasks
            .iter()
            .find(|(project, _)| *project == here)
            .map_or_else(|| DEFAULT_INSTALL.to_string(), |(_, task)| task.clone());
        for buf in &mut self.tabs {
            let _ = buf.save();
        }
        self.tabs.clear();
        self.active = 0;
        self.index = None;
        // What was found, listed or could be undone in the project before.
        self.clear_found();
        self.last_search = None;
        self.rename_undo = None;
        self.changes = None;
        self.split = None;
        self.nav_busy = None;
        if self.root.as_ref() != Some(&root) {
            // Its changes and commits are the other project's.
            self.git = None;
        }
        self.nav_seq += 1;
        self.clear_log();
        self.task_choices = None;
        self.files.clear();
        self.recent.clear();
        self.back.clear();
        self.forward.clear();
        self.find = None;
        self.revealed = None;
        self.tree = Some(Tree::new(&root));
        self.branch = read_branch(&root);
        self.project_name = project_name(&root);
        self.db_path = Some(std::env::var_os("LIGHTDROID_DB").map_or_else(|| root.join(DEFAULT_DB), PathBuf::from));
        // The index of last time answers while it is brought up to date.
        self.index = self.db_path.as_deref().and_then(|p| Index::open(p).ok()).filter(|i| i.is_current(&root));
        let known = Project {
            path: root.clone(),
            name: self.project_name.clone(),
            branch: self.branch.clone(),
            missing: false,
        };
        projects::opened(&mut self.projects, known);
        self.save_soon = true;
        if let Some(left) = self.root.take().filter(|left| self.indexing && *left != root) {
            // It finishes on its own; this one does not wait for it.
            self.indexing_left.push(left);
            self.indexing = false;
            self.index_again = false;
        }
        if self.sdk.is_none() {
            self.sdk = Sdk::find(&root);
            if let Some(sdk) = self.sdk.clone() {
                android::watch_devices(sdk, self.device_watch.clone(), self.tx.clone(), ctx.clone());
            }
        }
        self.watcher = watch(&root, self.fs_pending.clone(), self.tx.clone(), ctx.clone());
        self.root = Some(root.clone());
        self.detect_library_versions();
        self.start_index(ctx);
    }

    /// Reads the open project's library versions and minSdk, unless that
    /// is turned off in the settings, and offers names by them.
    /// The build files are read on another thread: a large repository's
    /// lock files can take a moment.
    fn detect_library_versions(&mut self) {
        self.library_found.clear();
        self.apply_library_versions();
        let Some(root) = self.root.clone().filter(|_| self.library_detect) else { return };
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let files = versions::build_files(&root);
            let found = versions::detect(&files.iter().map(String::as_str).collect::<Vec<_>>(), library::pack());
            let _ = tx.send(Msg::Versions(root, found));
            ctx.request_repaint();
        });
    }

    /// Offers each library family's names at the version chosen in the
    /// settings, or else the one the project names, or else the newest;
    /// none of them when library names are turned off.
    fn apply_library_versions(&self) {
        let pack = library::pack();
        for family in pack.families() {
            let set = self.library_set.iter().find(|(f, _)| f == family.id).map(|(_, v)| v.as_str());
            let found = self.library_found.iter().find(|(f, _)| *f == family.id).map(|(_, v)| v.as_str());
            // Turned off: no library's names at all.
            let chosen = if self.library_detect { set.or(found) } else { Some(library::NONE) };
            pack.choose(family.id, chosen);
        }
        let min_sdk = self.library_found.iter().find(|(f, _)| *f == versions::MIN_SDK).map(|(_, v)| v.as_str());
        pack.set_floor("android", min_sdk);
    }

    fn start_index(&mut self, ctx: &egui::Context) {
        let (Some(root), Some(db)) = (self.root.clone(), self.db_path.clone()) else { return };
        if self.indexing {
            self.index_again = true;
            return;
        }
        self.indexing = true;
        self.index_status = "Indexing…".to_string();
        if let Some(i) = self.indexing_left.iter().position(|left| *left == root) {
            // Back before that was done: once it is, what changed since.
            self.indexing_left.remove(i);
            self.index_again = true;
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let files = list_files(&root);
                let _ = tx.send(Msg::Files(root, files));
                ctx.request_repaint();
            });
            return;
        }
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Files(root.clone(), list_files(&root)));
            ctx.request_repaint();
            let progress_tx = tx.clone();
            let progress_ctx = ctx.clone();
            let of = root.clone();
            let result = index::index(&root, &db, move |done, total| {
                let _ = progress_tx.send(Msg::IndexProgress(of.clone(), done, total));
                progress_ctx.request_repaint();
            });
            let msg = match result {
                Ok(s) => Ok(format!("{} files · {} modules", s.files_seen, s.modules)),
                Err(e) => Err(format!("{e:#}")),
            };
            let _ = tx.send(Msg::IndexFinished(root, msg));
            ctx.request_repaint();
        });
    }

    fn rel(&self, path: &Path) -> String {
        self.root.as_ref().and_then(|r| path.strip_prefix(r).ok()).unwrap_or(path).to_string_lossy().to_string()
    }

    /// Opens a file as a navigation step: ⌘[ comes back to where you were.
    fn open_file(&mut self, path: &Path, pos: Option<(u32, u32)>) {
        self.record();
        self.open_file_raw(path, pos);
    }

    fn open_file_raw(&mut self, path: &Path, pos: Option<(u32, u32)>) {
        if let Some(i) = self.tabs.iter().position(|b| b.path == path) {
            self.active = i;
            if pos.is_some() {
                self.tabs[i].jump = pos;
            }
            return;
        }
        if self.root.as_deref().is_some_and(|root| leads_outside(root, path)) {
            self.push_log(format!("{} is a link that leads outside the project: not opened", path.display()));
            return;
        }
        // Asked before reading: a recording can be of gigabytes.
        let picture = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
        if !picture && std::fs::metadata(path).is_ok_and(|m| m.len() > LARGEST_OPEN) {
            self.push_log(format!("{} is too large to open", path.display()));
            return;
        }
        // A PNG has a tab like any file, with the picture where the text would be.
        let mut bitmap = None;
        if picture {
            let small = std::fs::metadata(path).is_ok_and(|m| m.len() <= 30 * 1024 * 1024);
            bitmap = small.then(|| std::fs::read(path).ok()).flatten().and_then(|bytes| preview::png(&bytes));
            if bitmap.is_none() {
                self.push_log(format!("{} cannot be shown", path.display()));
                return;
            }
        }
        let is_picture = bitmap.is_some();
        let text = match std::fs::read(path) {
            Ok(_) if is_picture => String::new(),
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(t) => t,
                Err(_) => {
                    self.push_log(format!("{} is not a text file", path.display()));
                    return;
                }
            },
            Err(e) => {
                self.push_log(format!("cannot open {}: {e}", path.display()));
                return;
            }
        };
        let rel = self.rel(path);
        // Git can be slow in a big repository, so it is asked in the background.
        let base = None;
        // Opened with no place in mind, a source file is shown from where it
        // starts saying something: past the licence and the imports.
        let start = Some(edit::first_declaration_line(&text))
            .filter(|line| *line > 1 && matches!(Syntax::from_path(path), Syntax::Kotlin | Syntax::Java))
            .map(|line| (line, 1));
        let mut problems = Problems {
            build: self.build_errors.iter().filter(|e| e.path == path).cloned().collect(),
            ..Default::default()
        };
        for error in &mut problems.build {
            error.text = problems::line_text(&text, error.line);
        }
        if !is_picture {
            self.fetch_base(path);
        }
        let second = self.split.is_some() && self.tabs.get(self.active).is_some_and(|b| b.second);
        self.tabs.push(Buffer {
            second,
            jump: pos.or(start),
            to_top: pos.is_none() && start.is_some(),
            base,
            is_picture,
            bitmap,
            problems,
            ..Buffer::new(path, rel, text)
        });
        self.active = self.tabs.len() - 1;
    }

    fn open_rel(&mut self, rel: &str, pos: Option<(u32, u32)>) {
        if let Some(root) = self.root.as_ref().filter(|_| in_project(rel)) {
            let path = root.join(rel);
            self.open_file(&path, pos);
        }
    }

    /// `path` or `path@line`, for scripted screenshots.
    fn open_at(&mut self, spec: &str) {
        match spec.rsplit_once('@').and_then(|(rel, line)| Some((rel, line.parse::<u32>().ok()?))) {
            Some((rel, line)) => self.open_rel(rel, Some((line, 1))),
            None => self.open_rel(spec, None),
        }
    }

    /// A line of build output: shown, and read for what the editor can act on.
    fn on_log(&mut self, line: String) {
        if let Some(choices) = android::ambiguous_task(&line) {
            self.task_choices = Some(choices);
        }
        if let Some(mut error) = problems::build_error(&line).filter(|_| self.build_errors.len() < MOST_BUILD_ERRORS) {
            self.build_errors.push(error.clone());
            if let Some(buf) = self.tabs.iter_mut().find(|b| b.path == error.path) {
                error.text = problems::line_text(&buf.text, error.line);
                buf.problems.build.push(error);
                buf.problems.built = None;
            }
        }
        self.push_log(line);
    }

    /// A new build starts: what the last one said no longer holds.
    fn forget_build_errors(&mut self) {
        self.build_errors.clear();
        for buf in &mut self.tabs {
            buf.problems.build.clear();
            buf.problems.built = None;
        }
    }

    fn push_log(&mut self, line: String) {
        if self.log.len() >= MAX_LOG_LINES {
            self.log.drain(..MAX_LOG_LINES / 10);
            self.log_dropped += (MAX_LOG_LINES / 10) as u64;
        }
        self.log.push(line);
    }

    fn clear_log(&mut self) {
        self.log_dropped += self.log.len() as u64;
        self.log.clear();
    }

    fn save_active(&mut self, ctx: &egui::Context) {
        self.save_tab(self.active, ctx);
    }

    fn save_tab(&mut self, i: usize, ctx: &egui::Context) {
        let Some(buf) = self.tabs.get_mut(i) else { return };
        match buf.save() {
            Ok(true) => self.start_index(ctx),
            Ok(false) => {}
            Err(e) => {
                let line = format!("cannot save {}: {e}", buf.path.display());
                self.push_log(line);
                self.show_tool(BottomTab::Build);
            }
        }
    }

    fn close_tab(&mut self, i: usize, ctx: &egui::Context) {
        if i >= self.tabs.len() {
            return;
        }
        // Like IntelliJ, closing a tab keeps the edits.
        if matches!(self.tabs[i].save(), Ok(true)) {
            self.start_index(ctx);
        }
        let second = self.tabs.remove(i).second;
        if self.active == i {
            self.active = self.beside(i, second);
        } else if self.active > i {
            self.active -= 1;
        }
    }

    fn sides(&self) -> Vec<bool> {
        self.tabs.iter().map(|b| b.second).collect()
    }

    /// The tab to go to when the one that was at `i` is gone: one of its side
    /// of the split while there is any.
    fn beside(&self, i: usize, second: bool) -> usize {
        let same = nearest_tab(&self.sides(), i, second);
        same.unwrap_or(i.saturating_sub(1).min(self.tabs.len().saturating_sub(1)))
    }

    /// Makes `was` (its path, place and side) the active tab again after some
    /// were closed, or the nearest one if it was among them.
    fn settle(&mut self, was: Option<(PathBuf, bool)>) {
        let (at, second) = (self.active, was.as_ref().is_some_and(|(_, second)| *second));
        let still = was.and_then(|(path, _)| self.tabs.iter().position(|b| b.path == path));
        self.active = still.unwrap_or_else(|| self.beside(at, second));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((id, asked, hits)) = self.complete_jobs.rx.try_recv() {
            self.complete_jobs.busy = false;
            let window = self.compare_window.as_mut().map(|w| &mut w.buf);
            if let Some(buf) = self.tabs.iter_mut().chain(window).find(|b| b.id == id) {
                // Fewer than were asked for is all of them, whichever
                // letters are typed next.
                let all = hits.len() < complete::ASKED;
                buf.complete.hits = Some((asked, hits, all));
                // Shown if the list is still for this text and cursor.
                if let Some(at) = buf.complete.list.as_ref().filter(|l| l.hash == hash_of(&buf.text)).map(|l| l.at) {
                    suggest(&mut buf.complete, &buf.text, buf.syntax, at, 1, true);
                }
            }
        }
        while let Ok((id, range, card)) = self.hover_jobs.rx.try_recv() {
            self.hover_jobs.busy = false;
            let window = self.compare_window.as_mut().map(|w| &mut w.buf);
            if let Some(buf) = self.tabs.iter_mut().chain(window).find(|b| b.id == id) {
                // Shown only if the text is still the one it was made for;
                // the editor drops it if the pointer has moved on.
                match card.filter(|c| c.hash == hash_of(&buf.text)) {
                    Some(card) => buf.hover.card = Some(card),
                    None => buf.hover.none = Some(range),
                }
            }
        }
        while let Ok((seq, outcome)) = self.nav_rx.try_recv() {
            if seq == self.nav_seq {
                self.nav_busy = None;
                self.apply_nav(outcome);
            }
        }
        while let Ok((seq, query, items)) = self.pal_rx.try_recv() {
            if let Some(p) = self.palette.as_mut().filter(|p| seq == self.pal_seq && p.query.trim() == query) {
                p.arrived(items);
            }
        }
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Log(line) => self.on_log(line),
                Msg::RunFinished(ok) => {
                    self.run = None;
                    self.last_run_ok = Some(ok);
                }
                Msg::Devices(devices, avds) => {
                    self.devices = devices;
                    self.avds = avds;
                    let still_there = self.serial.as_ref().is_some_and(|s| self.devices.iter().any(|d| &d.serial == s));
                    if !still_there {
                        self.serial = self.devices.iter().find(|d| d.state == "device").map(|d| d.serial.clone());
                    }
                    if self.run_waiting.take().is_some() {
                        self.devices_checked = true;
                    }
                }
                Msg::LiveResults(seq, hits, capped) => {
                    if seq == self.live.seq {
                        self.live.hits = hits;
                        self.live.capped = capped;
                        self.live.selected = 0;
                        self.live.busy = false;
                        self.live.list_to = Some(0.0);
                    }
                }
                Msg::Compared(path, branch, base) => {
                    // Against the text in the editor, saved or not.
                    if let Some(buf) = self.tabs.iter().find(|b| b.path == path) {
                        let mut view = Compare::new(path.clone(), buf.syntax, &branch, &self.branch, base, &buf.text);
                        // One of the files of a whole comparison: it can step to the others.
                        if let Some(set) = self.changes.as_ref().filter(|set| set.branch == branch) {
                            let files: Vec<&String> =
                                set.files.iter().filter(|(status, _)| *status != 'D').map(|(_, rel)| rel).collect();
                            view.file_of = files.iter().position(|rel| **rel == buf.rel).map(|i| (i, files.len()));
                        }
                        if self.compare_windowed {
                            self.show_in_window(view);
                            continue;
                        }
                        self.compare = Some(view);
                        // In a tab of its own, beside the file's.
                        if let Some(i) = self.tabs.iter().position(|b| b.path == path) {
                            self.active = i;
                        }
                        self.comparing = true;
                    }
                }
                Msg::Commits(path, found) => {
                    if let Some(p) = self.branch_picker.as_mut().filter(|p| p.path == path) {
                        p.commits = found.into_iter().map(|(id, when, subject)| Commit { id, when, subject }).collect();
                    }
                }
                Msg::Changes(branch, found) => {
                    if let Some(set) = self.changes.as_mut().filter(|set| set.branch == branch) {
                        set.busy = false;
                        match found {
                            Ok(files) => set.files = files,
                            Err(error) => set.error = Some(error),
                        }
                        if let Some(i) = set.then_open.take() {
                            self.open_change(i);
                        }
                    }
                }
                Msg::Logcat(serial, lines) => {
                    if self.logcat.stream.as_ref().is_some_and(|s| s.serial == serial) {
                        self.logcat.push(lines);
                    }
                }
                Msg::Processes(serial, found) => {
                    if self.logcat.serial.as_ref() == Some(&serial) {
                        self.logcat.name_processes(found);
                    }
                }
                Msg::LogcatEnded(serial) => {
                    if self.logcat.stream.as_ref().is_some_and(|s| s.serial == serial) {
                        self.logcat.stream = None;
                        self.logcat.paused = true;
                        self.logcat.note = Some("The log stopped. Resume once the device is back.".to_string());
                    }
                }
                Msg::Versions(root, found) => {
                    // Unless the project or the setting changed meanwhile.
                    if self.root.as_ref() == Some(&root) && self.library_detect {
                        self.library_found = found;
                        self.apply_library_versions();
                    }
                }
                Msg::Blame(path, hash, found) => {
                    // The file can be in a tab and in the comparison's window:
                    // the answer is for the one that asked.
                    let window = self.compare_window.as_mut().map(|w| &mut w.buf);
                    if let Some(buf) = self.tabs.iter_mut().chain(window).find(|b| b.path == path && b.blame.busy) {
                        let blame = &mut buf.blame;
                        (blame.busy, blame.hash) = (false, (!blame.again).then_some(hash));
                        blame.again = false;
                        match found {
                            Ok(shown) => (blame.shown, blame.trouble) = (Some(shown), None),
                            Err(e) => (blame.shown, blame.trouble) = (None, Some(e)),
                        }
                    }
                }
                Msg::Base(path, base) => {
                    if let Some(buf) = self.tabs.iter_mut().find(|b| b.path == path) {
                        buf.problems.believed = Some(base.as_deref().is_none_or(|b| !problems::faulted(b, buf.syntax)));
                        buf.problems.syntax = None;
                        buf.base = base;
                        buf.changes = None;
                    }
                }
                // Of a project that was closed since.
                Msg::Files(root, _) | Msg::IndexProgress(root, ..) if self.root.as_ref() != Some(&root) => {}
                Msg::IndexFinished(root, _) if self.root.as_ref() != Some(&root) => {
                    self.indexing_left.retain(|left| *left != root);
                }
                Msg::Projects(found) => projects::refreshed(&mut self.projects, found),
                Msg::Files(_, files) => {
                    self.files = files;
                    if let Some(p) = &mut self.palette {
                        p.searched = None;
                    }
                }
                // Not those of a search in a project that was closed since.
                Msg::TextResults(query, ..) if self.last_search.as_ref().is_none_or(|s| s.query != query) => {}
                // Closed before the search was done.
                Msg::TextResults(..) if !self.has_found() => {}
                Msg::TextResults(query, hits, capped) => {
                    let more = if capped { " (first 5000)" } else { "" };
                    self.find_title = format!("“{query}” in files — {} found{more}", hits.len());
                    self.find_needle = query;
                    self.find_rows = hits
                        .into_iter()
                        .map(|h| FindRow { rel: h.rel, line: h.line, col: h.col, tag: String::new(), text: h.text })
                        .collect();
                    self.show_tool(BottomTab::Find);
                }
                Msg::IndexProgress(_, done, total) => self.index_status = format!("Indexing {done}/{total}"),
                Msg::FsChanged => {
                    self.fs_changed_at.get_or_insert_with(Instant::now);
                }
                Msg::IndexFinished(_, result) => {
                    self.indexing = false;
                    if std::mem::take(&mut self.index_again) {
                        self.start_index(ctx);
                    }
                    match result {
                        Ok(summary) => {
                            self.index_status = summary;
                            self.index = self.db_path.as_deref().and_then(|p| Index::open(p).ok());
                        }
                        Err(e) => {
                            self.index_status = "Index failed".to_string();
                            self.push_log(format!("index: {e}"));
                        }
                    }
                }
            }
        }
        let _ = ctx;
    }

    /// The command that runs the tests of the active file, if it is a test
    /// file and the button is switched on.
    fn test_command(&self) -> Option<String> {
        let (root, buf) = (self.root.as_ref()?, self.tabs.get(self.active)?);
        if !self.tests_enabled {
            return None;
        }
        let template = match testrun::kind(&buf.rel)? {
            testrun::Kind::Unit => &self.test_cmd,
            testrun::Kind::Instrumented => &self.android_test_cmd,
        };
        if template.trim().is_empty() {
            return None;
        }
        Some(self.with_known_tasks(testrun::command(template, root, &buf.path, &buf.text)))
    }

    /// The command with the task names this project's build was found to
    /// use in place of the ones asked for.
    fn with_known_tasks(&self, mut line: String) -> String {
        let here = self.root.as_ref().map(|root| root.to_string_lossy().to_string()).unwrap_or_default();
        for (_, asked, task) in self.task_aliases.iter().filter(|(project, ..)| *project == here) {
            line = line.replace(asked.as_str(), task);
        }
        line
    }

    /// Runs the tests of a file of the tree, or every test under a folder.
    fn start_tests_in(&mut self, path: &Path, ctx: &egui::Context) {
        let Some(root) = self.root.clone().filter(|_| self.tests_enabled) else { return };
        let template = |kind| match kind {
            testrun::Kind::Unit => self.test_cmd.clone(),
            testrun::Kind::Instrumented => self.android_test_cmd.clone(),
        };
        let found = if path.is_dir() {
            testrun::folder(path).and_then(|(kind, _)| testrun::folder_command(&template(kind), &root, path))
        } else {
            let text = std::fs::read_to_string(path).unwrap_or_default();
            testrun::kind(&self.rel(path))
                .map(template)
                .filter(|template| !template.trim().is_empty())
                .map(|template| (testrun::command(&template, &root, path, &text), testrun::class_name(path, &text)))
        };
        match found {
            Some((line, tests)) => {
                let line = self.with_known_tasks(line);
                self.run_tests(line, path, tests, ctx);
            }
            None => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.push_log(format!(
                    "Cannot run the tests in {name}: the test command under Settings names no {{class}} to narrow it to"
                ));
                self.show_tool(BottomTab::Build);
            }
        }
    }

    fn start_tests(&mut self, ctx: &egui::Context) {
        let (Some(line), Some(buf)) = (self.test_command(), self.tabs.get(self.active)) else { return };
        let (path, class) = (buf.path.clone(), testrun::class_name(&buf.path, &buf.text));
        self.run_tests(line, &path, class, ctx);
    }

    /// Runs a test command for the file or folder at `at`; `tests` is the
    /// class, or the classes (`package.*`), whose results are listed after.
    fn run_tests(&mut self, line: String, at: &Path, tests: String, ctx: &egui::Context) {
        let Some(project) = self.root.clone() else { return };
        if self.run.is_some() {
            return;
        }
        self.save_all();
        self.clear_log();
        self.forget_build_errors();
        self.task_choices = None;
        self.show_tool(BottomTab::Build);
        self.last_run_ok = None;
        let handle = RunHandle::default();
        self.run = Some(handle.clone());
        // The per-test results come from the reports the build writes.
        let module = project.join(testrun::module_dir(&project, at));
        let since = std::time::SystemTime::now();
        // `./gradlew` and friends run from the file's Gradle build, which is
        // not always the project folder; other commands from the project.
        let run_in = if line.starts_with("./") { testrun::gradle_root(&project, at) } else { project.clone() };
        android::run_command(
            RunRequest { project: run_in, sdk: self.sdk.clone(), serial: self.serial.clone(), gradle_args: line },
            ("Tests passed", "Tests failed"),
            move || testrun::report(&module, &tests, since),
            handle,
            self.tx.clone(),
            ctx.clone(),
        );
    }

    fn settings_ui(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let modal = dialog_box("settings").show(ctx, |ui| {
            ui.set_width(640.0);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            ui.label(RichText::new("Settings").size(18.0).strong());
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.settings_completion, false, "General");
                ui.selectable_value(&mut self.settings_completion, true, "Completion");
            });
            let help = |ui: &mut egui::Ui, text: &str| {
                ui.add_space(2.0);
                ui.label(RichText::new(text).color(theme().dim).small());
            };
            // The title and the buttons stay; what is between scrolls when
            // the window is too short for it.
            let tall = (ui.ctx().content_rect().height() - 200.0).max(200.0);
            ui.add_space(4.0);
            egui::ScrollArea::vertical().id_salt("settings").max_height(tall).auto_shrink([false, true]).show(
                ui,
                |ui| {
                    ui.set_width(ui.available_width() - 14.0);
                    if !self.settings_completion {
                        section(ui, "Theme");
                        ui.horizontal(|ui| {
                            for t in theme::ALL {
                                if ui.selectable_label(theme::key() == t.key, t.name).clicked() {
                                    theme::select(t.key, ctx);
                                    setup_fonts(ctx, &self.review_theme);
                                }
                            }
                        });
                        // The colour schemes imported from a JetBrains-style IDE.
                        let themes = themes_dir();
                        for t in theme::custom() {
                            ui.horizontal(|ui| {
                                if ui.selectable_label(theme::key() == t.key, t.name).clicked() {
                                    theme::select(t.key, ctx);
                                    setup_fonts(ctx, &self.review_theme);
                                }
                                if ui
                                    .small_button("Remove")
                                    .on_hover_text("Forget this imported colour scheme")
                                    .clicked()
                                {
                                    theme::remove(&themes, t.key, ctx);
                                    setup_fonts(ctx, &self.review_theme);
                                }
                            });
                        }
                        let mut import = None;
                        ui.horizontal(|ui| {
                            ui.menu_button("Import Colour Scheme…", |ui| {
                                for (name, file) in theme::schemes_in_ides() {
                                    if ui.button(name).on_hover_text(file.to_string_lossy()).clicked() {
                                        import = Some(file);
                                        ui.close();
                                    }
                                }
                                ui.separator();
                                if ui.button("From a File…").clicked() {
                                    import = rfd::FileDialog::new().add_filter("Colour scheme", &["icls"]).pick_file();
                                    ui.close();
                                }
                            });
                            ui.label(RichText::new(&self.theme_note).color(theme().red).small());
                        });
                        if let Some(file) = import {
                            match theme::import(&themes, &file) {
                                Ok(key) => {
                                    theme::select(key, ctx);
                                    setup_fonts(ctx, &self.review_theme);
                                    self.theme_note.clear();
                                }
                                Err(why) => self.theme_note = why,
                            }
                        }
                        help(
                ui,
                "An .icls editor colour scheme from Android Studio or IntelliJ IDEA: its colours, font and line \
                 spacing for the code. What is around the code stays IDE Dark or IDE Light.",
            );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label("Reviews");
                            theme::picker(ui, "Same as Editor", &mut self.review_theme);
                        });
                        help(ui, "The theme of the Changes and History window, and of comparing a file with a branch.");
                        section(ui, "Install");
                        ui.add(setting_field(&mut self.gradle_args).hint_text(":app:installDebug"));
                        help(
                            ui,
                            "Gradle tasks are run with the project's ./gradlew and the app is started afterwards. \
                 Anything else is run as a whole command, for example:  bazel mobile-install //app:app --start_app",
                        );
                        section(ui, "Windows");
                        ui.checkbox(&mut self.mark_branch, "Show the branch on the Dock icon");
                        help(
                            ui,
                            "A colour and a short name for the branch, on the icon and in the toolbar. It tells the \
                 windows apart when several clones or worktrees of a project are open.",
                        );
                        section(ui, "Tests");
                        ui.checkbox(&mut self.tests_enabled, "Show the Test button when a test file is open");
                        ui.add_space(8.0);
                        ui.add_enabled_ui(self.tests_enabled, |ui| {
                            for (label, value) in [
                                ("Unit tests", &mut self.test_cmd),
                                ("Tests on a device (androidTest)", &mut self.android_test_cmd),
                            ] {
                                ui.label(RichText::new(label).color(theme().dim).small());
                                ui.add(setting_field(value));
                                ui.add_space(8.0);
                            }
                        });
                        help(
                ui,
                "{module} is the Gradle path of the file's module (:feature:login), {test} its unit test task, \
                 {class} the test class with its package, {dir} the module folder and {file} the file. \
                 For Bazel, something like:  bazel test //{dir}:all",
            );
                    } else {
                        section(ui, "Suggestions (experimental)");
                        let mut suggests = complete::ENABLED.load(std::sync::atomic::Ordering::Relaxed);
                        if ui.checkbox(&mut suggests, "Suggest names while typing").changed() {
                            complete::ENABLED.store(suggests, std::sync::atomic::Ordering::Relaxed);
                        }
                        help(
                        ui,
                        "Names from the file, keywords and the project's classes and top-level functions, with their \
                 import, then those of common libraries in Kotlin. There is no compiler behind it: after a dot \
                 it offers a library type's members when the file shows the type, and otherwise the names \
                 this file already uses after a dot.",
                    );
                        if ui.checkbox(&mut self.library_detect, "Library names").changed() {
                            self.detect_library_versions();
                        }
                        help(
                ui,
                "The names of the libraries below and the Android SDK, at the versions the Gradle or Bazel \
                 files name, and a mark on a name newer than the minSdk with the API level it needs (API 26+). \
                 The versions are a guess from the files, not the build; pick one below when it is wrong, or \
                 None for a library you don't want.",
            );
                        section(ui, "Library versions");
                        let mut changed = false;
                        ui.add_enabled_ui(self.library_detect, |ui| {
                            egui::Grid::new("library_versions").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                                for family in library::pack().families() {
                                    let found = self
                                        .library_found
                                        .iter()
                                        .find(|(f, _)| *f == family.id)
                                        .map(|(_, v)| v.clone());
                                    let at = self.library_set.iter().position(|(f, _)| f == family.id);
                                    let mut choice = at.map(|i| self.library_set[i].1.clone());
                                    let min_sdk = self.library_found.iter().find(|(f, _)| *f == versions::MIN_SDK);
                                    let found = match (found, min_sdk) {
                                        (Some(v), Some((_, min))) if family.id == "android" => {
                                            Some(format!("{v}, minSdk {min}"))
                                        }
                                        (found, _) => found,
                                    };
                                    let project = match &found {
                                        Some(v) => format!("From the project ({v})"),
                                        None if self.library_detect => {
                                            "From the project (not found: newest)".to_string()
                                        }
                                        None => "None (library names are off)".to_string(),
                                    };
                                    ui.add(egui::Label::new(family.shown).wrap_mode(egui::TextWrapMode::Extend));
                                    let shown = match &choice {
                                        Some(v) if v == library::NONE => "None".to_string(),
                                        Some(v) => v.clone(),
                                        None => project.clone(),
                                    };
                                    egui::ComboBox::from_id_salt(family.id).selected_text(shown).width(300.0).show_ui(
                                        ui,
                                        |ui| {
                                            changed |= ui.selectable_value(&mut choice, None, project).changed();
                                            for v in family.versions.iter().rev() {
                                                changed |=
                                                    ui.selectable_value(&mut choice, Some(v.to_string()), *v).changed();
                                            }
                                            ui.separator();
                                            let none = Some(library::NONE.to_string());
                                            changed |= ui
                                                .selectable_value(&mut choice, none, "None: offer no names")
                                                .changed();
                                        },
                                    );
                                    ui.end_row();
                                    match (at, choice) {
                                        (Some(i), Some(v)) => self.library_set[i].1 = v,
                                        (Some(i), None) => {
                                            self.library_set.remove(i);
                                        }
                                        (None, Some(v)) => self.library_set.push((family.id.to_string(), v)),
                                        (None, None) => {}
                                    }
                                }
                            });
                        });
                        if changed {
                            self.apply_library_versions();
                        }
                        help(
                            ui,
                            "Which version's names Kotlin completion offers. From the project reads the versions in \
                 gradle/*.versions.toml and the build scripts at the top and one folder down, a Compose BOM \
                 included, or for Bazel MODULE.bazel, WORKSPACE, .bzl files and maven_install.json, when the \
                 folder is opened; for the Android SDK, the compileSdk or api_level. A version between two of \
                 these counts as the older one.",
                        );
                    }
                },
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if !self.settings_completion && ui.button("Gradle defaults").clicked() {
                    self.gradle_args = DEFAULT_INSTALL.to_string();
                    self.test_cmd = testrun::UNIT.to_string();
                    self.android_test_cmd = testrun::INSTRUMENTED.to_string();
                }
                ui.button("Close").clicked()
            })
            .inner
        });
        if modal.inner || modal.should_close() {
            self.show_settings = false;
        }
    }

    fn start_run(&mut self, ctx: &egui::Context) {
        let Some(project) = self.root.clone() else { return };
        if self.run.is_some() {
            return;
        }
        for buf in &mut self.tabs {
            let _ = buf.save();
        }
        self.clear_log();
        self.forget_build_errors();
        self.task_choices = None;
        self.show_tool(BottomTab::Build);
        self.last_run_ok = None;
        let installs = self.gradle_args.contains("install");
        if installs && !self.devices.iter().any(|d| d.state == "device") {
            // The list can be half a minute old: look again before saying so.
            if self.sdk.is_some() && !std::mem::take(&mut self.devices_checked) {
                if self.run_waiting.is_none() {
                    self.run_waiting = Some(Instant::now());
                    self.device_watch.ask();
                }
                self.push_log("Looking for devices…".to_string());
                return;
            }
            let why = if self.sdk.is_some() {
                "No device connected. Start an emulator from the device menu, or plug in a phone."
            } else {
                // Without it there is nothing to install with, nor emulators to start.
                "Android SDK not found. Install Android Studio, or set sdk.dir in the project's \
                 local.properties or ANDROID_HOME, then open the project again."
            };
            self.push_log(why.to_string());
            self.last_run_ok = Some(false);
            return;
        }
        // Gradle tasks run from the project's Gradle build, which is not
        // always its top folder.
        let mut gradle_dir = project.clone();
        if let Some(tasks) = android::gradle_args_of(&self.gradle_args) {
            let open = self.tabs.get(self.active).map(|buf| buf.path.clone());
            match testrun::gradle_build_for(&project, open.as_deref(), &tasks) {
                Ok(dir) => {
                    if dir != project {
                        self.push_log(format!("Using the Gradle build in {}", self.rel(&dir)));
                    }
                    gradle_dir = dir;
                }
                Err(builds) if !builds.is_empty() => {
                    let names: Vec<String> = builds.iter().map(|b| self.rel(b)).collect();
                    self.push_log(format!(
                        "This project has no gradlew at the top, and several Gradle builds: {}.",
                        names.join(", ")
                    ));
                    self.push_log(
                        "Open a file from the one you mean, or name one of its modules beside Install.".to_string(),
                    );
                    self.last_run_ok = Some(false);
                    return;
                }
                // None at all: the run reports the missing gradlew.
                Err(_) => {}
            }
        }
        let handle = RunHandle::default();
        self.run = Some(handle.clone());
        let request = |gradle_args: String| RunRequest {
            project: gradle_dir.clone(),
            sdk: self.sdk.clone(),
            serial: self.serial.clone(),
            gradle_args,
        };
        match android::gradle_args_of(&self.gradle_args) {
            // Gradle tasks: build, install, then start the app that was installed.
            Some(args) => android::run(request(args), handle, self.tx.clone(), ctx.clone()),
            // Another build tool: its command is run as it is written.
            None => android::run_command(
                request(self.gradle_args.trim().to_string()),
                ("Finished", "Failed"),
                Vec::new,
                handle,
                self.tx.clone(),
                ctx.clone(),
            ),
        }
    }

    // ------------------------------------------------------------ navigation

    /// Go to declaration, find usages or find implementations of the name
    /// under the cursor. The lookup runs on another thread, so a name used
    /// all over a huge project never stalls the window.
    fn navigate(&mut self, nav: Nav) {
        let (Some(db), true) = (self.db_path.clone(), self.index.is_some()) else {
            self.index_status = "No index yet".to_string();
            return;
        };
        if self.open_without_index(&nav) {
            return;
        }
        let (root, here, texts) = self.nav_context(&nav);
        let name = nav.name().to_string();
        self.nav_seq += 1;
        let seq = self.nav_seq;
        match &nav {
            Nav::Definition(_) => self.nav_busy = Some(format!("Finding {name}…")),
            Nav::Usages(_) | Nav::Implementations(_) => {
                let what = if matches!(nav, Nav::Usages(_)) { "usages" } else { "implementations" };
                self.nav_busy = Some(format!("Finding {what} of {name}…"));
                self.find_title = format!("Finding {what} of {name}…");
                self.find_needle = name.clone();
                self.find_rows.clear();
                self.show_tool(BottomTab::Find);
            }
            Nav::CompareBranch => {
                self.pick_branch();
                return;
            }
            Nav::ShowCommit(id) => {
                self.show_commit(id);
                return;
            }
            Nav::Rename(_) => self.nav_busy = Some(format!("Finding every {name}…")),
        }
        let (tx, ctx) = (self.nav_tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let outcome = match Index::open(&db) {
                Ok(index) => resolve_nav(&index, &root, &nav, here, texts),
                Err(e) => NavOutcome::List { title: format!("Index unavailable: {e:#}"), rows: Vec::new() },
            };
            let _ = tx.send((seq, outcome));
            ctx.request_repaint();
        });
    }

    /// Open what is found from the files alone: an Android resource, or the
    /// line of a version catalog. Whether there was one.
    fn open_without_index(&mut self, nav: &Nav) -> bool {
        let (Nav::Definition(name), Some(buf)) = (nav, self.tabs.get(self.active)) else { return false };
        // `R.drawable.icon` and the like: the resource itself, from the
        // module the code is in.
        let resource = android::resource_at(&buf.text, buf.cursor.0)
            .filter(|(_, named)| named == name)
            .and_then(|(kind, named)| android::find_resource(&buf.path, &kind, &named));
        // `libs.androidx.core` in a build script: its line in the catalog.
        let in_catalog = || {
            let on_name = word_at(&buf.text, buf.cursor.0).as_deref() == Some(name.as_str());
            let (path, line) = catalog::find(self.root.as_deref()?, &self.files, &buf.path, &buf.text, buf.cursor.0)
                .filter(|_| on_name)?;
            Some((path, Some(line)))
        };
        let Some((path, line)) = resource.or_else(in_catalog) else { return false };
        self.open_file(&path, line.map(|line| (line, 1)));
        true
    }

    /// The same lookup, waited for. Only the scripted checks use it.
    fn navigate_now(&mut self, nav: Nav) {
        if self.open_without_index(&nav) {
            return;
        }
        let (root, here, texts) = self.nav_context(&nav);
        if let Some(index) = &self.index {
            let outcome = resolve_nav(index, &root, &nav, here, texts);
            self.apply_nav(outcome);
        }
    }

    /// What a lookup needs from the editor: where it was asked, and the open
    /// files as they are now (they may have unsaved edits).
    #[allow(clippy::type_complexity)]
    fn nav_context(&self, nav: &Nav) -> (PathBuf, Option<(String, u32, u32)>, HashMap<String, String>) {
        let name = nav.name();
        let here = self
            .tabs
            .get(self.active)
            .filter(|b| word_at(&b.text, b.cursor.0).as_deref() == Some(name))
            .map(|b| (b.rel.clone(), b.cursor.1, b.cursor.2));
        let texts = self.tabs.iter().map(|b| (b.rel.clone(), b.text.clone())).collect();
        (self.root.clone().unwrap_or_default(), here, texts)
    }

    fn apply_nav(&mut self, outcome: NavOutcome) {
        match outcome {
            NavOutcome::Jump(rel, pos) => self.open_rel(&rel, Some(pos)),
            NavOutcome::List { title, rows } => {
                self.find_title = title;
                self.find_rows = rows;
                self.show_tool(BottomTab::Find);
            }
            NavOutcome::Note(mut text) => {
                if self.indexing {
                    text.push_str(" The index is still being built, so this may change.");
                }
                if let Some(buf) = self.tabs.get_mut(self.active) {
                    buf.note = Some((text, buf.cursor.0, 0.0));
                }
            }
            NavOutcome::Rename { rows, note } => {
                if let Some(r) = &mut self.rename {
                    r.rows = Some(rows);
                    r.note = note;
                    r.finding = false;
                }
            }
        }
    }

    fn search_palette(&mut self) {
        let Some(p) = self.palette.as_mut() else { return };
        if p.searched.as_deref() == Some(p.query.as_str()) {
            return;
        }
        let first_search = p.searched.is_none();
        p.searched = Some(p.query.clone());
        let shown = std::mem::take(&mut p.items);
        p.selected = 0;
        p.pending = None;
        p.stale = false;
        p.open_first = false;
        let q = p.query.trim().to_string();
        let fits = |name: &str| q.is_empty() || uses::name_rank(&q, name).is_some();
        let file_item = |(rank, rel): (u8, &String)| PaletteItem {
            rank,
            icon: tree::quick_file_icon(rel),
            title: rel.rsplit('/').next().unwrap_or(rel).to_string(),
            detail: rel.rsplit_once('/').map_or(String::new(), |(dir, _)| dir.to_string()),
            rel: rel.clone(),
            pos: None,
        };
        match p.mode {
            PaletteMode::Line => {}
            PaletteMode::Files => p.items.extend(match_files(&self.files, &q, 60).into_iter().map(file_item)),
            PaletteMode::Recent => {
                p.items.extend(
                    self.recent
                        .iter()
                        .filter(|r| fits(r.rsplit('/').next().unwrap_or(r)))
                        .map(|rel| file_item((0, rel))),
                );
                // Like Android Studio: Enter goes straight to the previous file.
                if first_search && p.items.len() > 1 {
                    p.selected = 1;
                }
            }
            PaletteMode::Tests => {
                p.items.extend(p.choices.iter().filter(|i| fits(&i.title)).cloned());
            }
            PaletteMode::Structure => {
                if let (Some(index), Some(buf)) = (&self.index, self.tabs.get(self.active)) {
                    for h in index.outline(&buf.rel).unwrap_or_default() {
                        if !fits(&h.name) {
                            continue;
                        }
                        let depth = if h.container.is_empty() { 0 } else { h.container.split('.').count() };
                        p.items.push(PaletteItem {
                            rank: 0,
                            icon: tree::symbol_icon(&h.kind, depth > 0),
                            title: format!("{}{}", "    ".repeat(depth), shown_name(&h)),
                            detail: format!("line {}", h.line),
                            rel: h.path,
                            pos: Some((h.line, h.col)),
                        });
                    }
                }
            }
            PaletteMode::Symbols | PaletteMode::All => {
                if p.mode == PaletteMode::All {
                    p.items.extend(match_files(&self.files, q.trim_end_matches('.'), 10).into_iter().map(file_item));
                }
                let (Some(db), true) = (self.db_path.clone(), self.index.is_some()) else { return };
                if q.chars().count() < 2 {
                    return;
                }
                // Matching names across a huge index takes a moment, on another
                // thread. The files wait for them, to be shown together.
                p.pending = Some(Instant::now());
                p.waiting = std::mem::replace(&mut p.items, shown);
                p.stale = true;
                self.pal_seq += 1;
                let (seq, tx, ctx) = (self.pal_seq, self.pal_tx.clone(), self.ctx.clone());
                std::thread::spawn(move || {
                    let hits = Index::open(&db).map(|index| match_symbols(&index, &q, 40)).unwrap_or_default();
                    let items = hits
                        .into_iter()
                        .map(|(rank, h)| PaletteItem {
                            rank,
                            icon: tree::symbol_icon(&h.kind, !h.container.is_empty()),
                            title: shown_name(&h),
                            detail: match h.container.as_str() {
                                "" => format!("{}:{}", h.path, h.line),
                                class => format!("in {class}    {}:{}", h.path, h.line),
                            },
                            rel: h.path,
                            pos: Some((h.line, h.col)),
                        })
                        .collect();
                    let _ = tx.send((seq, q, items));
                    ctx.request_repaint();
                });
            }
        }
    }

    fn open_palette(&mut self, mode: PaletteMode) {
        self.palette = Some(Palette { mode, focus: true, ..Default::default() });
    }

    // ---------------------------------------------------------------- history

    fn location(&self) -> Option<Loc> {
        self.tabs.get(self.active).map(|b| (b.path.clone(), (b.cursor.1.max(1), b.cursor.2.max(1))))
    }

    /// Remembers where the cursor is, so ⌘[ can come back.
    fn record(&mut self) {
        if let Some(loc) = self.location() {
            if self.back.last() != Some(&loc) {
                self.back.push(loc);
                if self.back.len() > 200 {
                    self.back.remove(0);
                }
            }
            self.forward.clear();
        }
    }

    fn go_back(&mut self) {
        let Some(loc) = self.back.pop() else { return };
        if let Some(here) = self.location() {
            self.forward.push(here);
        }
        self.open_file_raw(&loc.0, Some(loc.1));
    }

    fn go_forward(&mut self) {
        let Some(loc) = self.forward.pop() else { return };
        if let Some(here) = self.location() {
            self.back.push(here);
        }
        self.open_file_raw(&loc.0, Some(loc.1));
    }

    fn switch_tab(&mut self, step: isize) {
        if let Some(next) = next_tab(&self.sides(), self.active, step) {
            self.active = next;
        }
    }

    /// Keeps `adb logcat` running for the selected device while the Logcat
    /// tab is on screen, and stops it otherwise: a chatty device would keep
    /// the window repainting for a log nobody is reading.
    fn sync_logcat(&mut self, ctx: &egui::Context) {
        let wanted = self.show_bottom && self.bottom == BottomTab::Logcat && !self.logcat.paused;
        let serial = self.serial.clone().filter(|_| wanted);
        if self.logcat.stream.as_ref().map(|s| &s.serial) == serial.as_ref() {
            self.ask_processes(ctx);
            return;
        }
        self.logcat.stream = None;
        let (Some(serial), Some(sdk)) = (serial, &self.sdk) else { return };
        if self.logcat.serial.as_ref() != Some(&serial) {
            self.logcat.forget_device();
            self.logcat.serial = Some(serial.clone());
        }
        let app = self.root.as_ref().and_then(|root| android::app_id(root, &self.gradle_args));
        if app != self.logcat.app {
            self.logcat.app = app;
            self.logcat.refilter();
        }
        self.logcat.asking.clear();
        // Carry on from the last line shown, so a hidden tab misses nothing.
        let since = self.logcat.lines.iter().rev().find_map(|l| android::log_stamp(&l.text)).map(str::to_string);
        match sdk.logcat(&serial, since.as_deref(), self.tx.clone(), ctx.clone()) {
            Ok(stream) => {
                self.logcat.stream = Some(stream);
                self.logcat.note = None;
            }
            Err(e) => {
                self.logcat.paused = true;
                self.logcat.note = Some(format!("could not start adb logcat: {e}"));
            }
        }
    }

    /// Has the device list checked often only while it is shown or needed:
    /// each check starts `adb`. Install goes on once the list is fresh.
    fn watch_devices_keenly(&mut self, ctx: &egui::Context) {
        let booting = self.emulator_started.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(180));
        let watched = self.device_menu_open
            || booting
            || self.run.is_some()
            || self.run_waiting.is_some()
            || (self.show_bottom && self.bottom == BottomTab::Logcat);
        self.device_watch.set_watched(watched);
        if let Some(at) = self.run_waiting {
            // adb that does not answer must not leave Install waiting.
            let wait = std::time::Duration::from_secs(3);
            if at.elapsed() >= wait {
                self.run_waiting = None;
                self.devices_checked = true;
            } else {
                ctx.request_repaint_after(wait - at.elapsed());
            }
        }
        if self.devices_checked && self.run.is_none() {
            self.start_run(ctx);
            self.devices_checked = false;
        }
    }

    /// Finds out the names of processes the log has mentioned by number: one
    /// question at a time, and not more than one a second.
    fn ask_processes(&mut self, ctx: &egui::Context) {
        let log = &mut self.logcat;
        if log.stream.is_none() || log.unknown.is_empty() || !log.asking.is_empty() {
            return;
        }
        if let Some(wait) = log.asked.and_then(|at| std::time::Duration::from_secs(1).checked_sub(at.elapsed())) {
            ctx.request_repaint_after(wait);
            return;
        }
        let (Some(serial), Some(sdk)) = (&log.serial, &self.sdk) else { return };
        log.asking = std::mem::take(&mut log.unknown);
        log.asked = Some(Instant::now());
        sdk.processes(serial, self.tx.clone(), ctx.clone());
    }

    fn show_tool(&mut self, tab: BottomTab) {
        self.bottom = tab;
        self.show_bottom = true;
    }

    /// Whether the Find panel has something to show: a search made or under
    /// way, or what a rename or replace did. Without it there is no Find tab.
    fn has_found(&self) -> bool {
        !self.find_title.is_empty()
    }

    /// Shows or hides the Find panel; with nothing in it yet, asks what to find.
    fn toggle_find(&mut self, ctx: &egui::Context) {
        if self.has_found() {
            self.toggle_tool(BottomTab::Find);
        } else if self.root.is_some() {
            self.open_files_search(ctx, false, None);
        }
    }

    /// Empties the Find panel, which hides it.
    fn clear_found(&mut self) {
        self.find_rows.clear();
        self.find_title.clear();
        self.find_needle.clear();
    }

    fn toggle_tool(&mut self, tab: BottomTab) {
        if self.show_bottom && self.bottom == tab {
            self.show_bottom = false;
        } else {
            self.show_tool(tab);
        }
    }

    // ---------------------------------------------------------------- editing

    /// Changes the cursor's line, or every line the selection touches.
    fn edit_line(&mut self, op: LineOp) {
        let Some(buf) = self.tabs.get_mut(self.active) else { return };
        let (line, col) = (buf.cursor.1.max(1), buf.cursor.2.max(1));
        let lines = match buf.kept {
            (from, to) if from < to => edit::lines_of_range(&buf.text, from, to),
            _ => (line, line),
        };
        // Several lines stay selected, to be changed again.
        let count = if lines.0 < lines.1 { lines.1 - lines.0 + 1 } else { 0 };
        let mut then = None;
        let target = match op {
            LineOp::Comment => {
                let mark = match buf.syntax {
                    Syntax::Kotlin
                    | Syntax::Java
                    | Syntax::Groovy
                    | Syntax::Rust
                    | Syntax::Swift
                    | Syntax::ObjC
                    | Syntax::Cpp
                    | Syntax::Script
                    | Syntax::Dart => "//",
                    Syntax::Shell | Syntax::Starlark | Syntax::Toml | Syntax::Yaml => "#",
                    Syntax::Xml | Syntax::Html | Syntax::Json | Syntax::Plain => return,
                };
                then = Some(lines);
                edit::toggle_comments(&mut buf.text, lines, mark).then_some((line + 1, col))
            }
            LineOp::Duplicate => {
                then = Some((lines.0 + count, lines.1 + count));
                edit::duplicate_lines(&mut buf.text, lines).then_some((line + 1, col))
            }
            LineOp::Delete => edit::delete_lines(&mut buf.text, lines).then_some((lines.0, 1)),
        };
        if let Some(target) = target {
            match then.filter(|_| count > 0).and_then(|lines| edit::range_of_lines(&buf.text, lines)) {
                Some(range) => {
                    buf.select = Some(range);
                    // Another press before the next frame acts on these too.
                    buf.kept = range;
                }
                None => {
                    buf.jump = Some(target);
                    buf.kept = (0, 0);
                }
            }
            buf.recenter = false;
            buf.mark = None;
        }
    }

    /// Lays out the whitespace of the selected lines, or of the whole file
    /// without a selection (see `format`), keeping the cursor on its line.
    fn reformat_code(&mut self) {
        let Some(buf) = self.tabs.get_mut(self.active) else { return };
        let (line, col) = (buf.cursor.1.max(1), buf.cursor.2.max(1));
        let note = if !format::supports(buf.syntax) {
            "Reformat Code lays out Kotlin, Java, Gradle, Swift, Objective-C, Dart and JSON files."
        } else {
            let lines = match buf.kept {
                (from, to) if from < to => Some(edit::lines_of_range(&buf.text, from, to)),
                _ => None,
            };
            let mut selected = None;
            let laid = match lines {
                Some(lines) => format::reformat_lines(&buf.text, buf.syntax, lines).map(|(text, last)| {
                    selected = (lines.0 < lines.1).then_some((lines.0, last));
                    text
                }),
                None => format::reformat(&buf.text, buf.syntax),
            };
            match laid {
                None => "Nothing to reformat.",
                Some(text) => {
                    let indent = |text: &str| {
                        let row = text.lines().nth(line as usize - 1).unwrap_or("");
                        (row.chars().take_while(|c| *c == ' ' || *c == '\t').count(), row.chars().count())
                    };
                    let (was, _) = indent(&buf.text);
                    buf.text = text;
                    if let Some(range) = selected.and_then(|lines| edit::range_of_lines(&buf.text, lines)) {
                        // They stay selected, to be changed again.
                        buf.select = Some(range);
                        buf.kept = range;
                        buf.mark = None;
                        return;
                    }
                    buf.kept = (0, 0);
                    let (now, len) = indent(&buf.text);
                    let col = (col as usize + now).saturating_sub(was).clamp(now + 1, len + 1);
                    buf.jump = Some((line, col as u32));
                    buf.recenter = false;
                    buf.mark = None;
                    return;
                }
            }
        };
        buf.note = Some((note.to_string(), buf.cursor.0, 0.0));
    }

    /// Moves to the next or previous match of the find bar's text.
    fn find_step(&mut self, forward: bool) {
        let (Some(bar), Some(buf)) = (&self.find, self.tabs.get_mut(self.active)) else { return };
        if bar.query.is_empty() {
            buf.mark = None;
            return;
        }
        let from_char = match buf.mark {
            Some((a, b)) => {
                if forward {
                    b
                } else {
                    a
                }
            }
            None => buf.cursor.0,
        };
        let from = edit::byte_of_char(&buf.text, from_char);
        buf.mark = edit::find(&buf.text, &bar.query, from, forward, bar.opts)
            .map(|(s, e)| (edit::char_of_byte(&buf.text, s), edit::char_of_byte(&buf.text, e)));
        buf.select = buf.mark;
    }

    fn close_find(&mut self) {
        self.find = None;
        for buf in &mut self.tabs {
            buf.mark = None;
        }
        if let Some(buf) = self.tabs.get_mut(self.active) {
            // Hand the keyboard back to the editor where it is.
            buf.jump = Some((buf.cursor.1.max(1), buf.cursor.2.max(1)));
            buf.recenter = false;
        }
    }

    // ------------------------------------------------ files, search, replace

    fn save_all(&mut self) {
        for buf in &mut self.tabs {
            let _ = buf.save();
        }
    }

    /// Re-reads open files that changed on disk. Unsaved edits are kept.
    fn reload_buffers(&mut self) {
        for buf in &mut self.tabs {
            if buf.dirty() {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(&buf.path) {
                if hash_of(&text) != buf.saved_hash {
                    buf.saved_hash = hash_of(&text);
                    buf.text = text;
                    buf.galley = None;
                    buf.mark = None;
                }
            }
        }
    }

    /// Brings the window in line with the disk: tabs of files that are gone
    /// close, changed files reload, and the tree and index follow.
    fn sync_with_disk(&mut self, ctx: &egui::Context) {
        let active = self.tabs.get(self.active).map(|b| (b.path.clone(), b.second));
        // A deleted file with unsaved edits stays open, so nothing is lost.
        self.tabs.retain(|b| b.path.exists() || b.dirty());
        self.settle(active);
        self.branch = self.root.as_deref().map(read_branch).unwrap_or_default();
        // The committed versions only change when HEAD moves.
        let head = self.root.as_deref().map(head_id).unwrap_or_default();
        if head != self.head {
            self.head = head;
            for path in self.tabs.iter().map(|b| b.path.clone()).collect::<Vec<_>>() {
                self.fetch_base(&path);
            }
            for buf in &mut self.tabs {
                buf.blame.hash = None;
                buf.blame.again = buf.blame.busy;
            }
        }
        self.files_changed(ctx);
        if let Some(git) = &mut self.git {
            git.refresh();
        }
    }

    /// Reads the committed version of a file on another thread; the gutter
    /// markers appear when it arrives.
    fn fetch_base(&self, path: &Path) {
        let (tx, ctx, path) = (self.tx.clone(), self.ctx.clone(), path.to_path_buf());
        std::thread::spawn(move || {
            let base = committed(&path);
            let _ = tx.send(Msg::Base(path, base));
            ctx.request_repaint();
        });
    }

    /// Closes every tab `close` picks, saving them first.
    fn close_where(&mut self, close: impl Fn(usize) -> bool, ctx: &egui::Context) {
        let active = self.tabs.get(self.active).map(|b| (b.path.clone(), b.second));
        let (mut n, mut saved) = (0, false);
        self.tabs.retain_mut(|b| {
            let gone = close(n);
            n += 1;
            if gone {
                saved |= matches!(b.save(), Ok(true));
            }
            !gone
        });
        self.settle(active);
        if saved {
            self.start_index(ctx);
        }
    }

    /// Splits the editor and moves tab `i` to the right (or the bottom), with
    /// another open file on the side it leaves.
    fn split_tab(&mut self, i: usize, down: bool) {
        if self.tabs.len() < 2 || i >= self.tabs.len() {
            return;
        }
        let partner = if i != self.active {
            self.active
        } else if i == 0 {
            1
        } else {
            i - 1
        };
        for (n, buf) in self.tabs.iter_mut().enumerate() {
            buf.second = n == i;
        }
        self.split = Some(Split { other: self.tabs[partner].path.clone(), down });
        self.active = i;
        self.shown = Some(self.tabs[i].path.clone());
    }

    /// Moves tab `i` to the other side, which gets the keyboard. The side it
    /// leaves shows its neighbour.
    fn move_tab(&mut self, i: usize) {
        let (Some(buf), Some(split)) = (self.tabs.get(i), &self.split) else { return };
        let side = buf.second;
        let mut sides = self.sides();
        sides[i] = !side;
        let Some(left) = nearest_tab(&sides, i, side) else { return };
        // What the side it leaves goes on showing: the same file, unless it
        // was this one.
        let showing = [Some(self.active), self.tabs.iter().position(|b| b.path == split.other)];
        let stays = showing.into_iter().flatten().find(|n| *n != i && sides[*n] == side).unwrap_or(left);
        let other = self.tabs[stays].path.clone();
        self.tabs[i].second = !side;
        self.active = i;
        self.shown = Some(self.tabs[i].path.clone());
        if let Some(split) = &mut self.split {
            split.other = other;
        }
    }

    /// Keeps the two halves in step with the active tab: the half with the
    /// keyboard is the active one, and activating a tab of the other half
    /// moves there. A half without tabs is gone.
    fn sync_split(&mut self, ctx: &egui::Context) {
        if let Some(split) = &mut self.split {
            let at = |path: &Path| self.tabs.iter().position(|b| b.path == path);
            let jumping = self.tabs.get(self.active).is_some_and(|b| b.jump.is_some());
            // Clicked into: the keyboard is there already.
            let focused = at(&split.other).filter(|o| !jumping && ctx.memory(|m| m.has_focus(self.tabs[*o].id)));
            if let Some(o) = focused.filter(|o| self.tabs[*o].second != self.tabs[self.active].second) {
                self.active = o;
            }
            let second = self.tabs.get(self.active).is_some_and(|b| b.second);
            let opposite = |i: &usize| self.tabs[*i].second != second;
            let sides: Vec<bool> = self.tabs.iter().map(|b| b.second).collect();
            let still = at(&split.other).filter(opposite);
            // The active tab changed sides: what was active is the other now.
            let was = self.shown.as_deref().and_then(at).filter(opposite);
            match still.or(was).or_else(|| nearest_tab(&sides, self.active, !second)) {
                Some(o) => {
                    if still.is_none() && focused.is_none() && ctx.memory(|m| m.has_focus(self.tabs[o].id)) {
                        ctx.memory_mut(|m| m.request_focus(self.tabs[self.active].id));
                    }
                    split.other = self.tabs[o].path.clone();
                }
                None => self.split = None,
            }
        }
        if self.split.is_none() {
            self.tabs.iter_mut().for_each(|b| b.second = false);
        }
        self.shown = self.tabs.get(self.active).map(|b| b.path.clone());
    }

    fn tab_cmd(&mut self, cmd: TabCmd, ctx: &egui::Context) {
        match cmd {
            TabCmd::Close(i) => self.close_tab(i, ctx),
            // Of a split editor, only the tabs of the same side.
            TabCmd::CloseOthers(i) => {
                let sides = self.sides();
                self.close_where(|n| n != i && sides[n] == sides[i], ctx);
            }
            TabCmd::CloseAll => self.close_where(|_| true, ctx),
            TabCmd::CloseLeft(i) => {
                let sides = self.sides();
                self.close_where(|n| n < i && sides[n] == sides[i], ctx);
            }
            TabCmd::CloseRight(i) => {
                let sides = self.sides();
                self.close_where(|n| n > i && sides[n] == sides[i], ctx);
            }
            TabCmd::Move(i) => self.move_tab(i),
            TabCmd::Split(i, down) => self.split_tab(i, down),
            TabCmd::Unsplit => self.split = None,
            TabCmd::Tree(action) => self.tree_action(action, ctx),
        }
    }

    /// The row of tabs: every open file, or those of one side of a split.
    /// What was clicked is left in `did`, for when nothing is being drawn.
    fn tab_strip(&mut self, ui: &mut egui::Ui, side: Option<bool>, did: &mut TabClicks) {
        let TabClicks { cmd, front, close_compare } = did;
        let in_front = self.comparing;
        let split = self.split.is_some();
        let own: Vec<usize> = (0..self.tabs.len()).filter(|i| side.is_none_or(|s| self.tabs[*i].second == s)).collect();
        let count = own.len();
        // The file this side shows, which has the keyboard or not.
        let shows = match &self.split {
            Some(split) if own.iter().all(|i| *i != self.active) => {
                self.tabs.iter().position(|b| b.path == split.other).unwrap_or(self.active)
            }
            _ => self.active,
        };
        let slot = usize::from(side == Some(true));
        // No scroll bar: it would cover the tabs. The bar scrolls with the
        // trackpad or wheel, and follows the active tab.
        let reveal = self.tab_revealed[slot] != (shows, count);
        self.tab_revealed[slot] = (shows, count);
        let hidden = egui::scroll_area::ScrollBarVisibility::AlwaysHidden;
        egui::ScrollArea::horizontal().id_salt(("tabs", slot)).scroll_bar_visibility(hidden).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                ui.spacing_mut().item_spacing.x = 0.0;
                let font = egui::TextStyle::Body.resolve(ui.style());
                for (nth, &i) in own.iter().enumerate() {
                    let buf = &self.tabs[i];
                    // A comparison has a tab of its own, after its file's.
                    let compared = self.compare.as_ref().filter(|c| c.path == buf.path).map(|c| c.title());
                    for of_compare in [false, true] {
                        if of_compare && compared.is_none() {
                            continue;
                        }
                        let mut title = if buf.dirty() { format!("{} ●", buf.name) } else { buf.name.clone() };
                        if of_compare {
                            title = format!("⇄ {title}");
                        }
                        let hover = match &compared {
                            Some(with) if of_compare => format!("{}\n{with}", buf.rel),
                            _ => buf.rel.clone(),
                        };
                        // The open file's tab is brighter. The others stay back until
                        // pointed at.
                        let active = i == shows && of_compare == (in_front && compared.is_some());
                        let ink = if active { theme().strong } else { theme().dim };
                        let text = ui.painter().layout_no_wrap(title, font.clone(), ink);
                        let (lead, icon, close, height) = (10.0, 24.0, 28.0, 34.0);
                        let width = lead + icon + text.size().x + close;
                        let (rect, tab) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
                        let resp = tab.on_hover_text(hover);
                        let pointed = ui.rect_contains_pointer(rect);
                        // A rounded tab: tinted where the keyboard is, grey on the
                        // other side of a split.
                        let pill = rect.shrink2(egui::vec2(2.0, 3.0));
                        if active && i == self.active {
                            let accent = theme().accent;
                            let edge = egui::Stroke::new(1.0, accent.gamma_multiply(0.55));
                            ui.painter().rect(pill, 6.0, accent.gamma_multiply(0.22), edge, egui::StrokeKind::Inside);
                        } else if active || pointed {
                            ui.painter().rect_filled(pill, 6.0, theme().row_hover);
                        }
                        let mid = rect.center().y;
                        let at = egui::pos2(rect.left() + lead + 8.0, mid);
                        crate::tree::paint_icon(ui.painter(), at, buf.icon, crate::tree::file_color(&buf.name));
                        let text_at = egui::pos2(rect.left() + lead + icon, mid - text.size().y / 2.0);
                        ui.painter().galley(text_at, text, ink);
                        // The cross shows on the open tab and the one pointed at.
                        let cross =
                            egui::Rect::from_center_size(egui::pos2(rect.right() - 14.0, mid), egui::vec2(18.0, 18.0));
                        let closing = ui.interact(cross, resp.id.with("close"), Sense::click());
                        if active || pointed {
                            if closing.hovered() {
                                ui.painter().rect_filled(cross, 4.0, theme().widget_hover);
                            }
                            let ink = if closing.hovered() { theme().strong } else { theme().dim };
                            ui.painter().text(cross.center(), Align2::CENTER_CENTER, "×", font.clone(), ink);
                        }
                        if of_compare && (closing.clicked() || resp.middle_clicked()) {
                            *close_compare = true;
                        } else if closing.clicked() || resp.middle_clicked() {
                            *cmd = Some(TabCmd::Close(i));
                        } else if resp.clicked() {
                            *front = Some((i, of_compare));
                        }
                        if reveal && active {
                            resp.scroll_to_me(None);
                        }
                        if of_compare {
                            continue;
                        }
                        resp.context_menu(|ui| {
                            let mut item = |ui: &mut egui::Ui, on: bool, label: &str, c: TabCmd| {
                                if ui.add_enabled(on, egui::Button::new(label)).clicked() {
                                    *cmd = Some(c);
                                    ui.close();
                                }
                            };
                            item(ui, true, "Close   ⌘W", TabCmd::Close(i));
                            item(ui, count > 1, "Close Other Tabs", TabCmd::CloseOthers(i));
                            item(ui, true, "Close All Tabs", TabCmd::CloseAll);
                            item(ui, nth > 0, "Close Tabs to the Left", TabCmd::CloseLeft(i));
                            item(ui, nth + 1 < count, "Close Tabs to the Right", TabCmd::CloseRight(i));
                            ui.separator();
                            if split {
                                item(ui, count > 1, "Move to the Other Side", TabCmd::Move(i));
                                item(ui, true, "Unsplit", TabCmd::Unsplit);
                            } else {
                                item(ui, count > 1, "Split Right", TabCmd::Split(i, false));
                                item(ui, count > 1, "Split Down", TabCmd::Split(i, true));
                            }
                            ui.separator();
                            item(ui, true, "Copy Path", TabCmd::Tree(TreeAction::CopyPath(buf.path.clone(), true)));
                            item(
                                ui,
                                true,
                                "Copy Path From Project",
                                TabCmd::Tree(TreeAction::CopyPath(buf.path.clone(), false)),
                            );
                            item(
                                ui,
                                true,
                                "Reveal in Finder",
                                TabCmd::Tree(TreeAction::RevealInFinder(buf.path.clone())),
                            );
                            item(ui, true, "Rename File…", TabCmd::Tree(TreeAction::Rename(buf.path.clone())));
                        });
                    }
                }
            });
        });
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), (1.0, theme().line));
        ui.add_space(2.0);
    }

    fn after_tabs(&mut self, did: TabClicks, ctx: &egui::Context) {
        if let Some((i, of_compare)) = did.front {
            (self.active, self.comparing) = (i, of_compare);
        }
        if did.close_compare {
            (self.compare, self.comparing) = (None, false);
        }
        if let Some(cmd) = did.cmd {
            self.tab_cmd(cmd, ctx);
        }
    }

    /// One editor pane: the code of tab `i`, or its rendered Markdown.
    fn pane(&mut self, ui: &mut egui::Ui, i: usize, size: f32) {
        let (mut link, mut nav) = (None, None);
        if let Some(buf) = self.tabs.get_mut(i) {
            // Markdown: read it rendered, or edit the source.
            if is_markdown(&buf.path) {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.selectable_value(&mut buf.preview, true, "Read");
                    ui.selectable_value(&mut buf.preview, false, "Edit");
                });
                ui.add_space(2.0);
            }
            if buf.preview && is_markdown(&buf.path) {
                let hash = hash_of(&buf.text);
                if buf.rendered.as_ref().is_none_or(|(h, _)| *h != hash) {
                    buf.rendered = Some((hash, markdown::parse(&buf.text)));
                }
                let blocks = &buf.rendered.as_ref().unwrap().1;
                egui::ScrollArea::vertical().id_salt(("md", buf.id)).auto_shrink(false).show(ui, |ui| {
                    egui::Frame::new().inner_margin(egui::Margin::symmetric(28, 16)).show(ui, |ui| {
                        link = markdown::show(ui, blocks, size + 1.0);
                    });
                });
            } else if buf.is_picture {
                if let Some(picture) = buf.bitmap.take() {
                    let size = format!("{} × {} px", picture.width, picture.height);
                    buf.drawable = Some((0, Some((texture_of(ui.ctx(), "picture", &picture), size))));
                }
                let area = ui.available_rect_before_wrap();
                picture_side(ui, buf, area, false);
                ui.allocate_rect(area, Sense::hover());
            } else if draw_file(ui.ctx(), buf) {
                // The code and what it draws side by side, with a divider to drag.
                let area = ui.available_rect_before_wrap();
                let x = (area.left() + area.width() * self.code_share).round();
                let (left, right) = (area.with_max_x(x - 3.0), area.with_min_x(x + 3.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
                    ui.set_clip_rect(left.intersect(ui.clip_rect()));
                    nav = show_buffer(ui, buf, size);
                });
                let handle = egui::Rect::from_x_y_ranges((x - 4.0)..=(x + 4.0), area.y_range());
                let drag = ui.interact(handle, buf.id.with("divider"), Sense::drag());
                if drag.hovered() || drag.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                }
                if let Some(pointer) = drag.interact_pointer_pos().filter(|_| drag.dragged()) {
                    self.code_share = ((pointer.x - area.left()) / area.width().max(1.0)).clamp(0.15, 0.85);
                }
                let line = if drag.hovered() || drag.dragged() { theme().dim } else { theme().line };
                ui.painter().vline(x, area.y_range(), egui::Stroke::new(1.0, line));
                picture_side(ui, buf, right, true);
                ui.allocate_rect(area, Sense::hover());
                fill_hover(&mut self.hover_jobs, self.db_path.as_ref(), self.root.as_deref(), buf, ui.ctx());
                fill_blame(&self.tx, buf, ui.ctx());
                fill_completion(&mut self.complete_jobs, self.db_path.as_ref(), buf, ui.ctx());
            } else {
                nav = show_buffer(ui, buf, size);
                fill_hover(&mut self.hover_jobs, self.db_path.as_ref(), self.root.as_deref(), buf, ui.ctx());
                fill_blame(&self.tx, buf, ui.ctx());
                fill_completion(&mut self.complete_jobs, self.db_path.as_ref(), buf, ui.ctx());
            }
        }
        if link.is_some() || nav.is_some() {
            self.active = i;
        }
        if let Some(url) = link {
            self.follow_link(&url, ui.ctx());
        }
        match nav {
            Some(Nav::CompareBranch) => self.pick_branch(),
            Some(Nav::ShowCommit(id)) => self.show_commit(&id),
            Some(Nav::Rename(name)) => self.ask_rename(name),
            Some(nav) => self.navigate(nav),
            None => {}
        }
    }

    /// Asks what to rename `old` to.
    fn ask_rename(&mut self, old: String) {
        self.rename =
            Some(Rename { new: old.clone(), old, focus: true, rows: None, note: String::new(), finding: false });
    }

    fn rename_ui(&mut self, ctx: &egui::Context) {
        let Some(mut r) = self.rename.take() else { return };
        let (enter, esc) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        let valid = r.new != r.old
            && r.new.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
            && r.new.chars().all(|c| c.is_alphanumeric() || c == '_');
        let (mut find, mut apply, mut close) = (false, false, esc);
        let modal = dialog_box("rename").show(ctx, |ui| {
            ui.set_width(820.0);
            let font = egui::TextStyle::Monospace.resolve(ui.style());
            ui.label(RichText::new(format!("Rename {}", r.old)).strong());
            ui.add_space(4.0);
            let field = ui.add(
                egui::TextEdit::singleline(&mut r.new)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("New name"),
            );
            if r.focus && focus_selected(ui, &field, &r.new) {
                r.focus = false;
            }
            ui.add_space(4.0);
            let Some(rows) = r.rows.as_mut() else {
                ui.horizontal(|ui| {
                    if ui.add_enabled(valid && !r.finding, egui::Button::new("Find what would change")).clicked() {
                        find = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                    let note = if r.finding { "Looking…" } else { "Nothing changes until you have seen every place" };
                    ui.label(RichText::new(note).color(theme().dim).small());
                });
                return;
            };
            if !r.note.is_empty() {
                ui.label(RichText::new(&r.note).color(theme().modified));
            }
            ui.horizontal(|ui| {
                let ticked = rows.iter().filter(|(_, on)| *on).count();
                ui.label(RichText::new(format!("{ticked} of {} places ticked", rows.len())).color(theme().dim));
                if ui.small_button("All").clicked() {
                    rows.iter_mut().for_each(|(_, on)| *on = true);
                }
                if ui.small_button("None").clicked() {
                    rows.iter_mut().for_each(|(_, on)| *on = false);
                }
            });
            ui.separator();
            let digits = rows.iter().map(|(f, _)| f.line).max().unwrap_or(0).to_string().len();
            egui::ScrollArea::both().id_salt("rename places").max_height(380.0).auto_shrink([false, true]).show(
                ui,
                |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                    for i in 0..rows.len() {
                        if i == 0 || rows[i - 1].0.rel != rows[i].0.rel {
                            let hits = rows[i..].iter().take_while(|(f, _)| f.rel == rows[i].0.rel).count();
                            ui.label(find_heading(&rows[i].0.rel, hits, &font));
                        }
                        let (found, on) = &mut rows[i];
                        ui.horizontal(|ui| {
                            ui.add_space(10.0);
                            ui.checkbox(on, "");
                            ui.label(find_line(found, digits, &r.old, &font));
                        });
                    }
                },
            );
            ui.separator();
            ui.horizontal(|ui| {
                let ticked = rows.iter().filter(|(_, on)| *on).count();
                let label = format!("Rename {ticked} place{} to {}", if ticked == 1 { "" } else { "s" }, r.new);
                if ui.add_enabled(valid && ticked > 0, egui::Button::new(label)).clicked() {
                    apply = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
                if !valid {
                    ui.label(RichText::new("Type a new name: letters, digits and _").color(theme().dim).small());
                }
            });
        });
        if enter && valid && r.rows.is_none() && !r.finding {
            find = true;
        }
        if find {
            r.finding = true;
            let old = r.old.clone();
            self.rename = Some(r);
            self.navigate(Nav::Rename(old));
        } else if apply {
            self.apply_rename(&r, ctx);
        } else if !(close || modal.should_close()) {
            self.rename = Some(r);
        }
    }

    /// Changes the name at the ticked places and nowhere else. The files as
    /// they were are kept, so the rename can be undone.
    fn apply_rename(&mut self, r: &Rename, ctx: &egui::Context) {
        let Some(root) = self.root.clone() else { return };
        // Places are by line and column of what is on screen: have the
        // files match it.
        self.save_all();
        let mut by_file: Vec<(&str, Vec<(u32, u32)>)> = Vec::new();
        for (found, _) in r.rows.iter().flatten().filter(|(_, on)| *on) {
            match by_file.last_mut() {
                Some((rel, spots)) if *rel == found.rel => spots.push((found.line, found.col)),
                _ => by_file.push((&found.rel, vec![(found.line, found.col)])),
            }
        }
        let (mut places, mut failed, mut before) = (0, Vec::new(), Vec::new());
        for (rel, spots) in &by_file {
            // Paths come from the index, which is a file in the project: one
            // that points outside the project is not written to.
            if !in_project(rel) {
                failed.push(rel.to_string());
                continue;
            }
            let path = root.join(rel);
            let Ok(text) = std::fs::read_to_string(&path) else {
                failed.push(rel.to_string());
                continue;
            };
            let (renamed, n) = edit::rename_at(&text, spots, &r.old, &r.new);
            if n == 0 {
                continue;
            }
            match std::fs::write(&path, renamed) {
                Ok(()) => {
                    places += n;
                    before.push((path, text));
                }
                Err(_) => failed.push(rel.to_string()),
            }
        }
        let files = before.len();
        self.find_rows.clear();
        self.find_title = format!(
            "Renamed {} to {} in {places} place{} in {files} file{}",
            r.old,
            r.new,
            if places == 1 { "" } else { "s" },
            if files == 1 { "" } else { "s" }
        );
        if !failed.is_empty() {
            self.find_title.push_str(&format!(" — could not change {}", failed.join(", ")));
        }
        self.rename_undo = (!before.is_empty()).then(|| (format!("{} → {}", r.old, r.new), before));
        self.show_tool(BottomTab::Find);
        self.files_changed(ctx);
    }

    /// Puts the files of the last rename back as they were.
    fn undo_rename(&mut self, ctx: &egui::Context) {
        let Some((what, files)) = self.rename_undo.take() else { return };
        self.save_all();
        let failed = files.iter().filter(|(path, text)| std::fs::write(path, text).is_err()).count();
        self.find_title = if failed == 0 {
            format!("Undid the rename {what} in {} file{}", files.len(), if files.len() == 1 { "" } else { "s" })
        } else {
            format!("Undid the rename {what}, but {failed} file(s) could not be written")
        };
        self.files_changed(ctx);
    }

    /// Asks which branch to compare the active file with.
    fn pick_branch(&mut self) {
        let Some(buf) = self.tabs.get(self.active) else { return };
        let dir = buf.path.parent().unwrap_or(Path::new("."));
        self.branch_picker = Some(BranchPicker {
            path: buf.path.clone(),
            whole: false,
            query: String::new(),
            branches: branches(dir),
            commits: Vec::new(),
            unknown: None,
            selected: 0,
            focus: true,
        });
        self.list_commits();
    }

    /// Asks which branch to compare the whole project with.
    /// Opens the Changes and History window, or brings it forward.
    fn open_git(&mut self, ctx: &egui::Context) {
        match (&mut self.git, &self.root) {
            (Some(git), _) => {
                git.show_list();
                ctx.send_viewport_cmd_to(gitwin::id(), egui::ViewportCommand::Focus);
            }
            (None, Some(root)) => self.git = Some(GitWindow::new(root, self.git_place, ctx)),
            (None, None) => {}
        }
    }

    /// Opens the Changes and History window on a commit.
    fn show_commit(&mut self, id: &str) {
        let ctx = self.ctx.clone();
        match (&mut self.git, &self.root) {
            (Some(_), _) => ctx.send_viewport_cmd_to(gitwin::id(), egui::ViewportCommand::Focus),
            (None, Some(root)) => self.git = Some(GitWindow::new(root, self.git_place, &ctx)),
            (None, None) => {}
        }
        if let Some(git) = &mut self.git {
            git.reveal(id);
        }
    }

    /// Draws the Changes and History window, in a window of its own.
    fn git_ui(&mut self, ctx: &egui::Context) {
        let Some(git) = self.git.as_mut() else { return };
        let mut size = self.code_size;
        let builder = git.builder();
        let own = self.review_theme.clone();
        git.theme.clone_from(&own);
        let action = theme::within(&own, ctx, || {
            ctx.show_viewport_immediate(gitwin::id(), builder, |ui, _| git.ui(ui, &mut size))
        });
        if size != self.code_size {
            self.code_size = size;
            ctx.request_repaint();
        }
        if git.theme != self.review_theme {
            self.review_theme = git.theme.clone();
            ctx.request_repaint();
        }
        self.git_place = git.place.or(self.git_place);
        match action {
            gitwin::Action::None => {}
            gitwin::Action::Close => self.git = None,
            gitwin::Action::Open(path, line) => {
                self.open_file(&path, Some((line.max(1), 1)));
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
            }
        }
    }

    /// Does what was asked for in the editor of a comparison.
    fn go(&mut self, nav: Nav) {
        match nav {
            Nav::CompareBranch => self.pick_branch(),
            Nav::ShowCommit(id) => self.show_commit(&id),
            Nav::Rename(name) => self.ask_rename(name),
            nav => self.navigate(nav),
        }
    }

    /// Puts a comparison in the window of its own, in place of the one there.
    fn show_in_window(&mut self, mut view: Compare) {
        let Some(tab) = self.tabs.iter().find(|b| b.path == view.path) else { return };
        view.windowed = true;
        self.compare_windowed = true;
        let mut buf = Buffer::new(&tab.path, tab.rel.clone(), tab.text.clone());
        // Its own cursor and scrolling, beside the tab's.
        buf.id = egui::Id::unique(("compare window", &tab.path));
        buf.preview = false;
        buf.scroll_to = Some(tab.view.2);
        buf.base.clone_from(&tab.base);
        let start = self.compare_window.as_ref().map_or(self.compare_place, |w| w.start);
        self.compare_window = Some(CompareWindow { view, buf, start, shot: None });
        self.ctx.send_viewport_cmd_to(compare_window_id(), egui::ViewportCommand::Focus);
    }

    /// Draws the comparison that has a window of its own. What is typed there
    /// is typed in the file's tab, and the other way round.
    fn compare_window_ui(&mut self, ctx: &egui::Context) {
        let Some(mut win) = self.compare_window.take() else { return };
        // It goes with its file.
        let Some(tab) = self.tabs.iter().position(|b| b.path == win.view.path) else { return };
        if win.buf.text != self.tabs[tab].text {
            win.buf.text.clone_from(&self.tabs[tab].text);
        }
        if win.buf.base != self.tabs[tab].base {
            win.buf.base.clone_from(&self.tabs[tab].base);
        }
        let mut builder = egui::ViewportBuilder::default()
            .with_title(format!("{} — {}", win.buf.name, win.view.title()))
            .with_inner_size(win.start.map_or(egui::vec2(1180.0, 780.0), |r| r.size()))
            .with_min_inner_size([760.0, 420.0]);
        if let Some(start) = win.start {
            builder = builder.with_position(start.min);
        }
        let (mut size, mut colours) = (self.code_size, self.review_theme.clone());
        let own = colours.clone();
        let (mut save, mut nav) = (false, None);
        let action = theme::within(&own, ctx, || {
            ctx.show_viewport_immediate(compare_window_id(), builder, |ui, _| {
                let ctx = ui.ctx().clone();
                text_keys(&ctx, &mut size);
                pinch_text(ui, ui.max_rect(), &mut size);
                let (close, outer, inner) = ui.input(|i| {
                    let v = i.viewport();
                    (v.close_requested(), v.outer_rect, v.inner_rect)
                });
                if let (Some(outer), Some(inner)) = (outer, inner) {
                    self.compare_place = Some(egui::Rect::from_min_size(outer.min, inner.size()));
                }
                save = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S));
                if close || ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::W)) {
                    return compare::Action::Close;
                }
                ui.painter().rect_filled(ui.max_rect(), 0.0, theme().bg_editor);
                ui.spacing_mut().scroll.fade.strength = 0.0;
                ui.add_space(8.0);
                let size = (size * 2.0).round() / 2.0;
                let (action, asked) =
                    compare_sides(ui, &mut win.view, &mut win.buf, size, true, &mut colours, |buf, ctx| {
                        fill_hover(&mut self.hover_jobs, self.db_path.as_ref(), self.root.as_deref(), buf, ctx);
                        fill_blame(&self.tx, buf, ctx);
                        fill_completion(&mut self.complete_jobs, self.db_path.as_ref(), buf, ctx);
                    });
                nav = asked;
                if let Some(path) = win.shot.take() {
                    ctx.request_screenshot(move |image| {
                        let (w, h) = (image.width() as u32, image.height() as u32);
                        let _ = image::save_buffer(&path, image.as_raw(), w, h, image::ColorType::Rgba8);
                    });
                }
                action
            })
        });
        if size != self.code_size || colours != self.review_theme {
            (self.code_size, self.review_theme) = (size, colours);
            ctx.request_repaint();
        }
        if let compare::Action::Edited(text) = &action {
            win.buf.text.clone_from(text);
        }
        if win.buf.text != self.tabs[tab].text {
            self.tabs[tab].text.clone_from(&win.buf.text);
            ctx.request_repaint();
        }
        if save {
            self.save_tab(tab, ctx);
        }
        match action {
            compare::Action::Close => {}
            compare::Action::Move => {
                win.view.windowed = false;
                self.compare_windowed = false;
                self.compare = Some(win.view);
                (self.active, self.comparing) = (tab, true);
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
            }
            compare::Action::File(forward) => {
                self.compare_window = Some(win);
                self.active = tab;
                self.step_change(forward);
            }
            compare::Action::None | compare::Action::Edited(_) => self.compare_window = Some(win),
        }
        if let Some(nav) = nav {
            // The answer shows in the main window.
            self.active = tab;
            self.go(nav);
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        }
    }

    fn pick_project_branch(&mut self) {
        let Some(root) = self.root.clone() else { return };
        self.branch_picker = Some(BranchPicker {
            branches: branches(&root),
            path: root,
            whole: true,
            query: String::new(),
            commits: Vec::new(),
            unknown: None,
            selected: 0,
            focus: true,
        });
        self.list_commits();
    }

    /// Asks git, off the UI thread, for the commits the picker offers.
    fn list_commits(&self) {
        let Some(p) = &self.branch_picker else { return };
        let (tx, ctx, path, whole) = (self.tx.clone(), self.ctx.clone(), p.path.clone(), p.whole);
        std::thread::spawn(move || {
            let found = commits(&path, whole);
            let _ = tx.send(Msg::Commits(path, found));
            ctx.request_repaint();
        });
    }

    /// Finds, off the UI thread, the files that differ from `branch`; the
    /// Project panel lists them when they arrive.
    fn list_changes(&mut self, branch: &str) {
        let Some(root) = self.root.clone() else { return };
        self.changes =
            Some(ChangeSet { branch: branch.to_string(), files: Vec::new(), busy: true, error: None, then_open: None });
        self.show_project = true;
        let (tx, ctx, branch) = (self.tx.clone(), self.ctx.clone(), branch.to_string());
        std::thread::spawn(move || {
            let found = changed_files(&root, &branch);
            let _ = tx.send(Msg::Changes(branch, found));
            ctx.request_repaint();
        });
    }

    /// Opens a changed file beside what it is on the branch.
    fn open_change(&mut self, i: usize) {
        let (Some(set), Some(root)) = (&self.changes, &self.root) else { return };
        let Some((status, rel)) = set.files.get(i).cloned() else { return };
        let (path, branch) = (root.join(&rel), set.branch.clone());
        if status == 'D' || !in_project(&rel) {
            self.push_log(format!("{rel} is on {branch} and not here: there is nothing to open"));
            return;
        }
        self.open_file(&path, None);
        if self.tabs.get(self.active).is_some_and(|b| b.path == path && !b.is_picture) {
            self.compare_with(&path, &branch);
        }
    }

    /// The changed file after the open one, or before it.
    fn step_change(&mut self, forward: bool) {
        let Some(set) = &self.changes else { return };
        let here = self.tabs.get(self.active).and_then(|b| set.files.iter().position(|(_, rel)| *rel == b.rel));
        let there = |i: &usize| set.files[*i].0 != 'D';
        let next = match (here, forward) {
            (Some(at), true) => (at + 1..set.files.len()).find(there),
            (Some(at), false) => (0..at).rev().find(there),
            (None, _) => (0..set.files.len()).find(there),
        };
        if let Some(i) = next {
            self.open_change(i);
        }
    }

    /// The files that differ from a branch, in the Project panel.
    fn changes_ui(&mut self, ui: &mut egui::Ui) {
        let Some(set) = &self.changes else { return };
        let open = self.tabs.get(self.active).map(|b| b.rel.clone());
        let (mut close, mut step, mut chosen) = (false, None, None);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            let some = set.files.iter().any(|(status, _)| *status != 'D');
            if ui.add_enabled(some, egui::Button::new("↑")).on_hover_text("Previous changed file").clicked() {
                step = Some(false);
            }
            if ui.add_enabled(some, egui::Button::new("↓")).on_hover_text("Next changed file").clicked() {
                step = Some(true);
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(4.0);
                close = ui.button("Close").on_hover_text("Back to the project's files").clicked();
            });
        });
        ui.add_space(2.0);
        egui::ScrollArea::both().id_salt("changes").auto_shrink(false).show(ui, |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            ui.spacing_mut().item_spacing.y = 2.0;
            let dim = |text: String| RichText::new(text).color(theme().dim);
            let count = match set.files.len() {
                1 => "1 file differs".to_string(),
                n => format!("{n} files differ"),
            };
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("Compared with {}", set.branch)).strong());
                    match (&set.error, set.busy) {
                        (Some(error), _) => ui.label(dim(error.clone())),
                        (_, true) => ui.label(dim("Looking for differences…".to_string())),
                        _ => ui.label(dim(format!("{count}, with what is not committed yet"))),
                    };
                });
            });
            let mut folder = None;
            for (i, (status, rel)) in set.files.iter().enumerate() {
                let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel));
                if folder != Some(dir) {
                    folder = Some(dir);
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.label(
                            dim(if dir.is_empty() { "(project folder)".to_string() } else { dir.to_string() }).small(),
                        );
                    });
                }
                let (color, what) = match status {
                    'A' => (theme().added, "Not on the branch: new here"),
                    'D' => (theme().dim, "On the branch, deleted here"),
                    _ => (theme().modified, "Differs from the branch"),
                };
                let mut text = RichText::new(name).color(color);
                if *status == 'D' {
                    text = text.strikethrough();
                }
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    if ui.selectable_label(open.as_deref() == Some(rel), text).on_hover_text(what).clicked() {
                        chosen = Some(i);
                    }
                });
            }
        });
        if close {
            self.changes = None;
        } else if let Some(i) = chosen {
            self.open_change(i);
        } else if let Some(forward) = step {
            self.step_change(forward);
        }
    }

    /// Reads the file from `branch` off the UI thread; the comparison opens
    /// when it arrives.
    fn compare_with(&self, path: &Path, branch: &str) {
        let (tx, ctx, path, branch) = (self.tx.clone(), self.ctx.clone(), path.to_path_buf(), branch.to_string());
        std::thread::spawn(move || {
            let base = file_at(&path, &branch);
            let _ = tx.send(Msg::Compared(path, branch, base));
            ctx.request_repaint();
        });
    }

    fn branch_picker_ui(&mut self, ctx: &egui::Context) {
        let Some(p) = self.branch_picker.as_mut() else { return };
        let (enter, esc, up, down) = ctx.input(|i| {
            (
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
            )
        });
        let shown = targets(&p.branches, &p.commits, &p.query);
        if down {
            p.selected += 1;
        }
        if up {
            p.selected = p.selected.saturating_sub(1);
        }
        p.selected = p.selected.min(shown.len().saturating_sub(1));
        let mut chosen = enter.then(|| shown.get(p.selected).cloned()).flatten();
        let here = self.branch.clone();
        let modal = dialog_box("branches").show(ctx, |ui| {
            ui.set_width(560.0);
            let name = p.path.file_name().unwrap_or_default().to_string_lossy();
            let (title, about) = if p.whole {
                ("Compare Project with Branch or Commit", "Every file that differs from it".to_string())
            } else {
                ("Compare File with Branch or Commit", format!("{name}, as it is there"))
            };
            ui.label(RichText::new(title).strong());
            ui.label(RichText::new(about).color(theme().dim).small());
            ui.add_space(4.0);
            let hint = "Search branches and commits, or type a revision: a commit id, a tag, HEAD~2";
            let field = ui.add(egui::TextEdit::singleline(&mut p.query).desired_width(f32::INFINITY).hint_text(hint));
            if std::mem::take(&mut p.focus) {
                field.request_focus();
            }
            if field.changed() {
                (p.selected, p.unknown) = (0, None);
            }
            ui.add_space(4.0);
            if p.branches.is_empty() && p.commits.is_empty() {
                ui.label(RichText::new("No branches: this file is not in a git repository.").color(theme().dim));
            }
            if let Some(unknown) = &p.unknown {
                let said = format!("git knows no branch, commit or revision called {unknown}");
                ui.label(RichText::new(said).color(theme().dim));
            }
            // The commits arrive after the list was first laid out: it may grow.
            let list = egui::ScrollArea::vertical().max_height(360.0).min_scrolled_height(360.0);
            list.auto_shrink([false, true]).show(ui, |ui| {
                let mut group = "";
                for (i, target) in shown.iter().enumerate() {
                    let (heading, label) = match target {
                        Target::Branch(branch, remote) => {
                            let current = if *branch == here { "   (current: your uncommitted changes)" } else { "" };
                            (if *remote { "Remote branches" } else { "Branches" }, format!("{branch}{current}"))
                        }
                        Target::Commit(c) => {
                            let subject: String = c.subject.chars().take(64).collect();
                            let heading = if p.whole { "Commits" } else { "Commits that changed this file" };
                            (heading, format!("{}  {subject}   ·  {}", c.id, c.when))
                        }
                        Target::Typed(revision) => ("Revision", format!("Compare with {revision}")),
                    };
                    if group != heading {
                        group = heading;
                        ui.label(RichText::new(heading).color(theme().dim).small());
                    }
                    let row = ui.selectable_label(i == p.selected, label);
                    if (up || down) && i == p.selected {
                        row.scroll_to_me(None);
                    }
                    if row.clicked() {
                        chosen = Some(target.clone());
                    }
                }
            });
        });
        // What was typed has to be something git can find, as this Mac has it.
        let dir = if p.whole { p.path.clone() } else { p.path.parent().unwrap_or(Path::new(".")).to_path_buf() };
        let revision = match chosen {
            Some(Target::Branch(branch, _)) => Some(branch),
            Some(Target::Commit(commit)) => Some(commit.id),
            Some(Target::Typed(typed)) => {
                let found = resolve_revision(&dir, &typed);
                p.unknown = found.is_none().then_some(typed);
                found
            }
            None => None,
        };
        if let Some(branch) = revision {
            let (path, whole) = (p.path.clone(), p.whole);
            self.branch_picker = None;
            if whole {
                self.list_changes(&branch);
            } else {
                self.compare_with(&path, &branch);
            }
        } else if esc || modal.should_close() {
            self.branch_picker = None;
        }
    }

    /// After files were created, moved or removed: tree, file list and index.
    fn files_changed(&mut self, ctx: &egui::Context) {
        if let Some(tree) = &mut self.tree {
            tree.refresh();
        }
        self.reload_buffers();
        self.start_index(ctx);
    }

    fn open_files_search(&mut self, ctx: &egui::Context, replace: bool, dir: Option<&Path>) {
        let prev = self.last_search.clone().unwrap_or_default();
        let dir = dir.map(|d| self.rel(d)).filter(|d| !d.is_empty() && !Path::new(d).is_absolute());
        // Start from the selection, or the word under the cursor, as Android
        // Studio does.
        let word = self.tabs.get(self.active).and_then(|b| {
            let picked = egui::TextEdit::load_state(ctx, b.id)
                .and_then(|s| s.cursor.char_range())
                .map(|r| (usize::from(r.primary.index), usize::from(r.secondary.index)))
                .filter(|(p, q)| p != q)
                .map(|(p, q)| b.text.chars().skip(p.min(q)).take(p.abs_diff(q)).collect::<String>())
                .filter(|t| !t.contains('\n'));
            picked.or_else(|| word_at(&b.text, b.cursor.0))
        });
        // The search reads the files on disk: have them match the editor.
        self.save_all();
        self.live.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        self.live = LiveSearch::default();
        self.files_search = Some(FilesSearch {
            query: word.unwrap_or(prev.query),
            replace: replace.then(String::new),
            opts: prev.opts,
            in_dir: dir.is_some(),
            dir: dir.unwrap_or_default(),
            mask: prev.mask,
            focus: true,
        });
    }

    fn scoped_files(&self, spec: &FilesSearch) -> Vec<String> {
        let dir = if spec.in_dir { spec.dir.as_str() } else { "" };
        self.files.iter().filter(|f| edit::in_scope(f, dir, &spec.mask)).cloned().collect()
    }

    fn start_text_search(&mut self, spec: FilesSearch, ctx: &egui::Context) {
        let Some(root) = self.root.clone() else { return };
        // Search what is on screen, not what was last saved.
        self.save_all();
        self.find_rows.clear();
        self.find_title = format!("Searching for “{}”…", spec.query);
        self.show_tool(BottomTab::Find);
        let files = self.scoped_files(&spec);
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        let (query, opts) = (spec.query.clone(), spec.opts);
        self.last_search = Some(spec);
        std::thread::spawn(move || {
            let never = std::sync::atomic::AtomicBool::new(false);
            let (hits, capped) = edit::search_files(&root, &files, &query, opts, 5000, &never);
            let _ = tx.send(Msg::TextResults(query, hits, capped));
            ctx.request_repaint();
        });
    }

    fn replace_in_files(&mut self, spec: &FilesSearch, ctx: &egui::Context) {
        let (Some(root), Some(with)) = (self.root.clone(), spec.replace.clone()) else { return };
        self.save_all();
        let files = self.scoped_files(spec);
        let (changed, total, failed) = edit::replace_in_files(&root, &files, &spec.query, &with, spec.opts);
        self.find_rows.clear();
        self.last_search = None;
        self.find_title = format!(
            "Replaced {total} of “{}” with “{with}” in {changed} file{}",
            spec.query,
            if changed == 1 { "" } else { "s" }
        );
        for rel in failed {
            self.push_log(format!("cannot write {rel}"));
        }
        self.files_changed(ctx);
    }

    /// Replaces the current find match and moves to the next.
    fn replace_current(&mut self) {
        let (Some(bar), Some(buf)) = (self.find.as_mut(), self.tabs.get_mut(self.active)) else { return };
        let Some(with) = bar.replace.clone() else { return };
        if let Some((a, b)) = buf.mark.take() {
            let (s, e) = (edit::byte_of_char(&buf.text, a), edit::byte_of_char(&buf.text, b));
            buf.text.replace_range(s..e, &with);
            // Carry on after what was just put in.
            buf.cursor.0 = a + with.chars().count();
            bar.count = None;
        }
        self.find_step(true);
    }

    fn replace_all_in_file(&mut self) {
        let (Some(bar), Some(buf)) = (self.find.as_mut(), self.tabs.get_mut(self.active)) else { return };
        let Some(with) = bar.replace.clone() else { return };
        let (text, n) = edit::replace_all(&buf.text, &bar.query, &with, bar.opts);
        if n > 0 {
            buf.text = text;
            buf.mark = None;
            bar.count = None;
        }
    }

    fn tree_action(&mut self, action: TreeAction, ctx: &egui::Context) {
        let open_with = |args: &[&std::ffi::OsStr]| {
            let _ = std::process::Command::new("open").args(args).spawn();
        };
        match action {
            TreeAction::Open(path) => {
                self.open_file(&path, None);
                // Already in view where it was clicked; do not scroll.
                self.revealed = Some(path);
            }
            TreeAction::New(kind, dir) => {
                self.dialog = Some(Dialog::New { kind, dir, name: String::new(), focus: true, error: String::new() })
            }
            TreeAction::Rename(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                // A source file named after the class it declares.
                let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
                let code = matches!(path.extension().and_then(|e| e.to_str()), Some("kt" | "java"));
                let class = (code && std::fs::read_to_string(&path).is_ok_and(|text| scope::mentions(&text, &stem)))
                    .then_some(stem);
                self.dialog = Some(Dialog::Rename {
                    path,
                    name,
                    refs: class.is_some(),
                    class,
                    focus: true,
                    error: String::new(),
                });
            }
            TreeAction::Delete(path) => self.dialog = Some(Dialog::Delete { path }),
            TreeAction::CopyPath(path, absolute) => {
                ctx.copy_text(if absolute { path.to_string_lossy().to_string() } else { self.rel(&path) });
            }
            TreeAction::FindUsages(path) => {
                let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
                self.navigate(Nav::Usages(stem));
            }
            TreeAction::FindIn(dir) => self.open_files_search(ctx, false, Some(&dir)),
            TreeAction::ReplaceIn(dir) => self.open_files_search(ctx, true, Some(&dir)),
            TreeAction::RevealInFinder(path) => open_with(&["-R".as_ref(), path.as_os_str()]),
            TreeAction::OpenInTerminal(dir) => open_with(&["-a".as_ref(), "Terminal".as_ref(), dir.as_os_str()]),
            TreeAction::OpenInAndroidStudio(path) => {
                open_with(&["-a".as_ref(), "Android Studio".as_ref(), path.as_os_str()])
            }
            TreeAction::CompareBranch => self.pick_project_branch(),
            TreeAction::RunTests(path) => self.start_tests_in(&path, ctx),
            TreeAction::Reload => {
                if let Some(tree) = &mut self.tree {
                    tree.forget_ignored();
                }
                self.files_changed(ctx)
            }
        }
    }

    /// ⌘N: a new file beside the open one, of the same kind to begin with.
    fn ask_new(&mut self) {
        let Some(root) = self.root.clone() else { return };
        let open = self.tabs.get(self.active).map(|b| b.path.clone());
        let dir = open.as_ref().and_then(|p| p.parent()).map_or(root, Path::to_path_buf);
        let in_res = dir.components().any(|c| c.as_os_str() == "res");
        let kind = match open.as_ref().and_then(|p| p.extension()).and_then(|e| e.to_str()) {
            Some("kt") => NewKind::KotlinClass,
            Some("java") => NewKind::JavaClass,
            Some("xml") if in_res => NewKind::XmlResource,
            _ => NewKind::File,
        };
        self.dialog = Some(Dialog::New { kind, dir, name: String::new(), focus: true, error: String::new() });
    }

    /// ⌘⇧T: from a class to its test, or from a test to what it is for. With
    /// several it asks which, and a class without one is offered a new test.
    fn go_to_test(&mut self) {
        let (Some(root), Some(buf)) = (self.root.clone(), self.tabs.get(self.active)) else { return };
        let (rel, line) = (buf.rel.clone(), buf.cursor.1);
        let java = rel.ends_with(".java");
        if !java && !rel.ends_with(".kt") {
            return self.no_test_here(format!("{} is not a Kotlin or Java file: it has no test", testnav::stem(&rel)));
        }
        if self.files.is_empty() {
            return self.no_test_here("Still listing the project's files: try again in a moment".to_string());
        }
        let declared = |name: &str| {
            let hits = self.index.as_ref().and_then(|index| index.defs(name, None, None, 50).ok()).unwrap_or_default();
            let is_type = |h: &SymbolHit| h.container.is_empty() && !matches!(h.kind.as_str(), "fun" | "property");
            hits.into_iter().filter(is_type).map(|h| (h.path, (h.line, h.col))).collect::<Vec<_>>()
        };
        let mut found: Vec<(String, Option<(u32, u32)>)> = if testnav::is_test(&rel) {
            let found = testnav::classes_of(&self.files, &rel, declared);
            if found.is_empty() {
                return self.no_test_here(format!("No class found that {} is named after", testnav::stem(&rel)));
            }
            found
        } else {
            let names: Vec<String> = testnav::types(&buf.text).into_iter().map(|(_, name)| name).collect();
            let is_type = |name: &str| !declared(name).is_empty();
            testnav::tests_of(&self.files, &rel, &names, is_type).into_iter().map(|f| (f.clone(), None)).collect()
        };
        match found.len() {
            0 => {
                let class = testnav::class_at(&rel, &buf.text, line);
                let qualified = testrun::class_name(&buf.path, &buf.text);
                let test = NewTest {
                    name: format!("{class}Test"),
                    class,
                    package: qualified.rsplit_once('.').map_or(String::new(), |(package, _)| package.to_string()),
                    java,
                    places: testnav::places(&root, &rel),
                    at: 0,
                };
                self.dialog = Some(Dialog::NewTest { test, focus: true, error: String::new() });
            }
            1 => {
                let (rel, pos) = found.remove(0);
                self.open_rel(&rel, pos);
            }
            _ => {
                let item = |(rel, pos): (String, Option<(u32, u32)>)| PaletteItem {
                    rank: 0,
                    icon: tree::quick_file_icon(&rel),
                    title: rel.rsplit('/').next().unwrap_or(&rel).to_string(),
                    detail: rel.rsplit_once('/').map_or(String::new(), |(dir, _)| dir.to_string()),
                    rel,
                    pos,
                };
                let choices = found.into_iter().map(item).collect();
                self.palette = Some(Palette { mode: PaletteMode::Tests, focus: true, choices, ..Default::default() });
            }
        }
    }

    fn no_test_here(&mut self, why: String) {
        self.find_rows.clear();
        self.find_title = why;
        self.show_tool(BottomTab::Find);
    }

    fn create_test(&mut self, test: &NewTest, ctx: &egui::Context) -> Result<(), String> {
        let (Some(root), Some(place)) = (self.root.clone(), test.places.get(test.at)) else { return Ok(()) };
        let ext = if test.java { "java" } else { "kt" };
        let name = test.name.trim();
        let name = name.strip_suffix(&format!(".{ext}")).unwrap_or(name);
        fileops::identifier(name)?;
        let rel = format!("{}/{name}.{ext}", place.dir).trim_start_matches('/').to_string();
        let target = root.join(&rel);
        if target.exists() {
            return Err(format!("{name}.{ext} already exists there"));
        }
        if leads_outside(&root, &target) {
            return Err("That folder is a link that leads outside the project".to_string());
        }
        let annotation = testnav::annotation(&root, &self.files, &place.dir, test.java);
        let (text, at) = testnav::template(name, &test.package, annotation, place.on_device, test.java);
        std::fs::create_dir_all(root.join(&place.dir)).map_err(|e| e.to_string())?;
        std::fs::write(&target, text).map_err(|e| e.to_string())?;
        self.files_changed(ctx);
        // Known at once, for the way back and forth before the index is.
        if !self.files.contains(&rel) {
            self.files.push(rel);
        }
        self.open_file(&target, Some(at));
        Ok(())
    }

    fn create_new(&mut self, kind: NewKind, dir: &Path, name: &str, ctx: &egui::Context) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a name".to_string());
        }
        if kind == NewKind::Directory {
            // `a.b.c` under a source root is a package: nested folders.
            let target = dir.join(fileops::directory(name, fileops::package_of(dir).is_some())?);
            if target.exists() {
                return Err(format!("{} already exists", target.display()));
            }
            std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            if let Some(tree) = &mut self.tree {
                tree.pin(&target);
            }
            return Ok(());
        }
        let (file, content) = fileops::template(kind, name, dir)?;
        let target = dir.join(&file);
        if target.exists() {
            return Err(format!("{file} already exists"));
        }
        std::fs::write(&target, content).map_err(|e| e.to_string())?;
        self.files_changed(ctx);
        self.open_file(&target, None);
        Ok(())
    }

    fn rename_path(&mut self, path: &Path, name: &str, class: Option<&str>, ctx: &egui::Context) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.contains('/') {
            return Err("Enter a name without slashes".to_string());
        }
        let target = path.with_file_name(name);
        if target == path {
            return Ok(());
        }
        if target.exists() {
            return Err(format!("{name} already exists"));
        }
        self.save_all();
        std::fs::rename(path, &target).map_err(|e| e.to_string())?;
        let was_active = self.tabs.get(self.active).map(|b| b.path.clone());
        self.tabs.retain(|b| !b.path.starts_with(path));
        self.active = self.active.min(self.tabs.len().saturating_sub(1));

        let new_stem = target.file_stem().unwrap_or_default().to_string_lossy().to_string();
        if let (Some(old), Some(root)) = (class.filter(|old| *old != new_stem), self.root.clone()) {
            // By name, like everything else here: every whole-word use of the
            // old class name in source and resource files.
            let (old_rel, new_rel) = (self.rel(path), self.rel(&target));
            let files: Vec<String> = self
                .files
                .iter()
                .map(|f| if *f == old_rel { new_rel.clone() } else { f.clone() })
                .filter(|f| edit::in_scope(f, "", "*.kt *.kts *.java *.xml"))
                .collect();
            let opts = edit::Opts { case: true, words: true };
            let (changed, total, _) = edit::replace_in_files(&root, &files, old, &new_stem, opts);
            self.find_rows.clear();
            self.find_title = format!("Renamed {old} to {new_stem}: {total} uses in {changed} files");
            self.show_tool(BottomTab::Find);
        }
        self.files_changed(ctx);
        if was_active.as_deref() == Some(path) {
            self.open_file_raw(&target, None);
        }
        Ok(())
    }

    fn delete_path(&mut self, path: &Path, ctx: &egui::Context) {
        match trash::delete(path) {
            Ok(()) => {
                // Not `close_tab`: saving would write the file back.
                self.tabs.retain(|b| !b.path.starts_with(path));
                self.active = self.active.min(self.tabs.len().saturating_sub(1));
                self.files_changed(ctx);
            }
            Err(e) => {
                self.push_log(format!("cannot move {} to the Trash: {e}", path.display()));
                self.show_tool(BottomTab::Build);
            }
        }
    }

    /// Looks for what the Find in Files window holds, off the UI thread. A
    /// search still running for an earlier text is told to stop.
    fn start_live_search(&mut self, spec: &FilesSearch, ctx: &egui::Context) {
        use std::sync::atomic::{AtomicBool, Ordering};
        self.live.stop.store(true, Ordering::Relaxed);
        self.live.stop = Arc::new(AtomicBool::new(false));
        self.live.seq += 1;
        self.live.busy = false;
        let Some(root) = self.root.clone() else { return };
        if spec.query.chars().count() < 2 {
            // One letter matches nearly every line.
            self.live.hits.clear();
            self.live.capped = false;
            return;
        }
        self.live.busy = true;
        let files = self.scoped_files(spec);
        let (tx, ctx, seq, stop) = (self.tx.clone(), ctx.clone(), self.live.seq, self.live.stop.clone());
        let (query, opts) = (spec.query.clone(), spec.opts);
        std::thread::spawn(move || {
            let (hits, capped) = edit::search_files(&root, &files, &query, opts, LIVE_HITS, &stop);
            if !stop.load(Ordering::Relaxed) {
                let _ = tx.send(Msg::LiveResults(seq, hits, capped));
                ctx.request_repaint();
            }
        });
    }

    fn files_search_ui(&mut self, ctx: &egui::Context) {
        let Some(mut spec) = self.files_search.take() else { return };
        let (enter, esc, up, down, cmd) = ctx.input(|i| {
            (
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.modifiers.command,
            )
        });
        let have_files = !self.files.is_empty();
        let replacing = spec.replace.is_some();

        // Search a moment after the last change to what is being looked for.
        let wanted = (
            spec.query.clone(),
            spec.opts,
            spec.mask.clone(),
            if spec.in_dir { spec.dir.clone() } else { String::new() },
        );
        if self.live.wanted.as_ref() != Some(&wanted) {
            self.live.wanted = Some(wanted);
            self.live.due = Some(Instant::now() + std::time::Duration::from_millis(180));
        }
        if let Some(due) = self.live.due.filter(|_| have_files) {
            if Instant::now() >= due {
                self.live.due = None;
                self.start_live_search(&spec, ctx);
            } else {
                ctx.request_repaint_after(due - Instant::now());
            }
        }

        let live = &mut self.live;
        let moved = (up || down) && !live.hits.is_empty();
        if down {
            live.selected += 1;
        }
        if up {
            live.selected = live.selected.saturating_sub(1);
        }
        live.selected = live.selected.min(live.hits.len().saturating_sub(1));

        // The file around the selected hit: from its tab if it is open.
        let picked = live.hits.get(live.selected).map(|h| (h.rel.clone(), h.line));
        if let Some((rel, _)) = &picked {
            if live.preview.as_ref().is_none_or(|(r, _)| r != rel) {
                let text = self
                    .tabs
                    .iter()
                    .find(|b| b.rel == *rel)
                    .map(|b| b.text.clone())
                    .or_else(|| self.root.as_ref().and_then(|root| std::fs::read_to_string(root.join(rel)).ok()));
                live.preview = Some((rel.clone(), compare::Side::new(text.unwrap_or_default())));
            }
        } else {
            live.preview = None;
        }

        let size = (self.code_size * 2.0).round() / 2.0;
        let (mut open, mut to_panel, mut close) = (None, false, esc);
        let modal = egui::Modal::new(egui::Id::unique("files-search")).show(ctx, |ui| {
            ui.set_width(920.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(if replacing { "Replace in Files" } else { "Find in Files" }).strong());
                let files = live.hits.iter().zip(live.hits.iter().skip(1)).filter(|(a, b)| a.rel != b.rel).count() + 1;
                let plus = if live.capped { "+" } else { "" };
                let status = if !have_files {
                    "Still listing files".to_string()
                } else if live.busy || live.due.is_some() {
                    "Searching…".to_string()
                } else if spec.query.chars().count() < 2 {
                    "Type at least two characters".to_string()
                } else if live.hits.is_empty() {
                    "Nothing found".to_string()
                } else {
                    let s = |n: usize| if n == 1 { "" } else { "s" };
                    format!(
                        "{}{plus} match{} in {files}{plus} file{}",
                        live.hits.len(),
                        if live.hits.len() == 1 { "" } else { "es" },
                        s(files)
                    )
                };
                ui.label(RichText::new(status).color(theme().dim));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(egui::TextEdit::singleline(&mut spec.mask).desired_width(130.0).hint_text("*.kt, *.xml"));
                    ui.label(RichText::new("File mask").color(theme().dim));
                    ui.separator();
                    ui.toggle_value(&mut spec.opts.words, "W").on_hover_text("Whole words");
                    ui.toggle_value(&mut spec.opts.case, "Cc").on_hover_text("Match case");
                });
            });
            ui.add_space(4.0);
            let field = ui.add(
                egui::TextEdit::singleline(&mut spec.query)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("Text to find"),
            );
            if spec.focus && focus_selected(ui, &field, &spec.query) {
                spec.focus = false;
            }
            if let Some(with) = spec.replace.as_mut() {
                ui.add(
                    egui::TextEdit::singleline(with)
                        .desired_width(f32::INFINITY)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("Replace with"),
                );
            }
            ui.horizontal(|ui| {
                ui.radio_value(&mut spec.in_dir, false, "In project");
                if !spec.dir.is_empty() {
                    ui.radio_value(&mut spec.in_dir, true, format!("In folder  {}", spec.dir));
                }
            });
            ui.add_space(2.0);

            // The hits: the line on the left, where it is on the right.
            let font = egui::TextStyle::Monospace.resolve(ui.style());
            let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + 8.0;
            let width = ui.available_width();
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut list = egui::ScrollArea::vertical()
                .id_salt("live hits")
                .max_height(row_h * 8.0)
                .min_scrolled_height(row_h * 8.0);
            list = list.auto_shrink(false);
            if let Some(to) = live.list_to.take() {
                list = list.vertical_scroll_offset(to);
            }
            let selected = live.selected;
            let mut click = None;
            let out = list.show_rows(ui, row_h, live.hits.len(), |ui, range| {
                for i in range {
                    let hit = &live.hits[i];
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, row_h), Sense::click());
                    if i == selected {
                        ui.painter().rect_filled(rect, 4.0, theme().selection);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect, 4.0, theme().row_hover);
                    }
                    let name = hit.rel.rsplit('/').next().unwrap_or(&hit.rel);
                    let place = ui.painter().text(
                        egui::pos2(rect.right() - 10.0, rect.center().y),
                        Align2::RIGHT_CENTER,
                        format!("{name} {}", hit.line),
                        FontId::proportional(font.size),
                        if i == selected { theme().text } else { theme().dim },
                    );
                    let mut job = egui::text::LayoutJob::default();
                    append_code(&mut job, &hit.text, Syntax::from_path(Path::new(&hit.rel)), &font, &spec.query, 0.0);
                    job.wrap.max_width = f32::INFINITY;
                    let galley = ui.fonts_mut(|f| f.layout_job(job));
                    let code = rect.with_min_x(rect.left() + 10.0).with_max_x(place.left() - 16.0);
                    let at = egui::pos2(code.left(), rect.center().y - galley.size().y / 2.0);
                    ui.painter().with_clip_rect(code.intersect(ui.clip_rect())).galley(at, galley, theme().text);
                    if resp.clicked() {
                        click = Some(i);
                    }
                    if resp.double_clicked() {
                        open = Some(i);
                    }
                }
            });
            if let Some(i) = click {
                live.selected = i;
            }
            if moved {
                // Keep the selection in view.
                let (top, seen) = (live.selected as f32 * row_h, out.inner_rect.height());
                if top < out.state.clamped_offset().y {
                    live.list_to = Some(top);
                } else if top + row_h > out.state.clamped_offset().y + seen {
                    live.list_to = Some(top + row_h - seen);
                }
                ui.ctx().request_repaint();
            }

            // The file around the selected hit.
            ui.add_space(4.0);
            ui.separator();
            let code_h = (size * highlight::line_height()).round();
            let preview_h = code_h * 12.0;
            match (&picked, live.preview.as_mut()) {
                (Some((rel, line)), Some((_, side))) => {
                    let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel));
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.label(RichText::new(name).color(theme().strong));
                        ui.label(RichText::new(dir).color(theme().dim));
                    });
                    ui.add_space(2.0);
                    let syntax = Syntax::from_path(Path::new(rel));
                    let gutter = side.len().to_string().len().max(3) as f32 * size * 0.62 + 22.0;
                    let mut view = egui::ScrollArea::vertical().id_salt("live preview").max_height(preview_h);
                    view = view.min_scrolled_height(preview_h).auto_shrink(false);
                    if live.previewed.as_ref() != Some(&(rel.clone(), *line)) {
                        live.previewed = Some((rel.clone(), *line));
                        view = view.vertical_scroll_offset(
                            (line.saturating_sub(1) as f32 * code_h - preview_h / 3.0).max(0.0),
                        );
                    }
                    view.show_rows(ui, code_h, side.len(), |ui, range| {
                        for i in range {
                            let rect = ui.allocate_exact_size(egui::vec2(width, code_h), Sense::hover()).0;
                            if i as u32 + 1 == *line {
                                ui.painter().rect_filled(rect, 0.0, theme().bg_match);
                            }
                            ui.painter().text(
                                egui::pos2(rect.left() + gutter - 12.0, rect.center().y),
                                Align2::RIGHT_CENTER,
                                (i + 1).to_string(),
                                FontId::monospace(size * 0.92),
                                theme().line_number,
                            );
                            let galley = side.line(ui, i, syntax, size);
                            let code = rect.with_min_x(rect.left() + gutter);
                            let at = egui::pos2(code.left(), rect.center().y - galley.size().y / 2.0);
                            ui.painter().with_clip_rect(code.intersect(ui.clip_rect())).galley(
                                at,
                                galley,
                                theme().text,
                            );
                        }
                    });
                }
                _ => {
                    ui.allocate_exact_size(egui::vec2(width, preview_h + code_h), Sense::hover());
                }
            }
            ui.separator();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let note = if replacing {
                    "Nothing changes until you press Replace all in the Find panel"
                } else {
                    "↑ ↓ to choose    Enter to open    ⌘Enter to keep the list in the Find panel"
                };
                ui.label(RichText::new(note).color(theme().dim).small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if replacing { "Find, then review" } else { "Open in Find Panel" };
                    if ui.add_enabled(have_files && !spec.query.is_empty(), egui::Button::new(label)).clicked() {
                        to_panel = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });
        });
        if enter && have_files && !spec.query.is_empty() {
            if replacing || cmd {
                to_panel = true;
            } else if !self.live.hits.is_empty() {
                open = Some(self.live.selected);
            }
        }
        let hit = open.and_then(|i| self.live.hits.get(i)).map(|h| (h.rel.clone(), (h.line, h.col)));
        if to_panel || hit.is_some() || close || modal.should_close() {
            self.live.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            self.live = LiveSearch::default();
        }
        if to_panel {
            self.start_text_search(spec, ctx);
        } else if let Some((rel, pos)) = hit {
            // Remembered, so the next search starts from the same settings.
            self.last_search = Some(spec);
            self.open_rel(&rel, Some(pos));
        } else if !(close || modal.should_close()) {
            self.files_search = Some(spec);
        }
    }

    fn dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.dialog.as_mut() else { return };
        let (enter, esc) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        let (mut ok, mut close) = (false, esc);
        let root = self.root.clone().unwrap_or_default();
        let shown = |p: &Path| p.strip_prefix(&root).unwrap_or(p).display().to_string();
        let modal = dialog_box("dialog").show(ctx, |ui| {
            ui.set_width(460.0);
            let name_field = |ui: &mut egui::Ui, name: &mut String, focus: &mut bool, hint: &str| {
                let field = ui.add(
                    egui::TextEdit::singleline(name)
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::symmetric(8, 6))
                        .hint_text(hint),
                );
                if std::mem::take(focus) {
                    field.request_focus();
                }
            };
            let confirm = match dialog {
                Dialog::New { kind, dir, name, focus, error } => {
                    // ↑ and ↓ change the kind without leaving the name.
                    let step = ui.input_mut(|i| {
                        i.consume_key(Modifiers::NONE, Key::ArrowDown) as i32
                            - i.consume_key(Modifiers::NONE, Key::ArrowUp) as i32
                    });
                    if step != 0 {
                        let all = NewKind::ALL;
                        let at = all.iter().position(|k| k == kind).unwrap_or(0) as i32;
                        *kind = all[(at + step).rem_euclid(all.len() as i32) as usize];
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("New").strong());
                        egui::ComboBox::from_id_salt("new kind")
                            .width(190.0)
                            .height(400.0)
                            .selected_text(fileops::label(*kind))
                            .show_ui(ui, |ui| {
                                for k in NewKind::ALL {
                                    if ui.selectable_value(kind, k, fileops::label(k)).clicked() {
                                        *focus = true;
                                    }
                                }
                            });
                        ui.label(RichText::new("↑ ↓ to change").color(theme().dim).small());
                    });
                    ui.label(RichText::new(format!("in {}", shown(dir))).color(theme().dim).small());
                    ui.add_space(4.0);
                    name_field(ui, name, focus, fileops::hint(*kind));
                    if !error.is_empty() {
                        ui.label(RichText::new(error.as_str()).color(theme().red).small());
                    }
                    "Create"
                }
                Dialog::Rename { path, name, class, refs, focus, error } => {
                    ui.label(RichText::new(format!("Rename {}", shown(path))).strong());
                    ui.add_space(4.0);
                    name_field(ui, name, focus, "New name");
                    if let Some(class) = class {
                        ui.checkbox(refs, format!("Also rename {class} where it is used"))
                            .on_hover_text("Replaces the whole word in Kotlin, Java and XML files, matched by name");
                    }
                    if !error.is_empty() {
                        ui.label(RichText::new(error.as_str()).color(theme().red).small());
                    }
                    "Rename"
                }
                Dialog::NewTest { test, focus, error } => {
                    ui.label(RichText::new(format!("{} has no test yet. Create one?", test.class)).strong());
                    ui.add_space(4.0);
                    name_field(ui, &mut test.name, focus, "Name of the test class");
                    ui.add_space(4.0);
                    for (i, place) in test.places.iter().enumerate() {
                        let what = if place.on_device { "Runs on a device" } else { "Runs on this computer" };
                        if test.places.len() > 1 {
                            ui.radio_value(&mut test.at, i, what);
                        }
                        ui.label(RichText::new(format!("in {}", place.dir)).color(theme().dim).small());
                    }
                    if !error.is_empty() {
                        ui.label(RichText::new(error.as_str()).color(theme().red).small());
                    }
                    "Create Test"
                }
                Dialog::Delete { path } => {
                    ui.label(RichText::new(format!("Delete {}?", shown(path))).strong());
                    ui.label(RichText::new("It is moved to the Trash, so it can be put back.").color(theme().dim));
                    "Move to Trash"
                }
                Dialog::ReplaceAll { spec, lines } => {
                    let with = spec.replace.clone().unwrap_or_default();
                    ui.label(RichText::new(format!("Replace “{}” with “{with}”?", spec.query)).strong());
                    ui.label(
                        RichText::new(format!(
                            "{lines} matching line{} will change on disk. There is no undo for this \
                             apart from version control.",
                            if *lines == 1 { "" } else { "s" }
                        ))
                        .color(theme().dim),
                    );
                    "Replace all"
                }
            };
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(confirm).clicked() {
                    ok = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });
        });
        if enter {
            ok = true;
        }
        if ok {
            let dialog = self.dialog.take().unwrap();
            let result = match &dialog {
                Dialog::New { kind, dir, name, .. } => self.create_new(*kind, dir, name, ctx),
                Dialog::Rename { path, name, class, refs, .. } => {
                    self.rename_path(path, name, class.as_deref().filter(|_| *refs), ctx)
                }
                Dialog::NewTest { test, .. } => self.create_test(test, ctx),
                Dialog::Delete { path } => {
                    self.delete_path(path, ctx);
                    Ok(())
                }
                Dialog::ReplaceAll { spec, .. } => {
                    self.replace_in_files(spec, ctx);
                    Ok(())
                }
            };
            // Keep the dialog open to show what went wrong.
            if let Err(message) = result {
                self.dialog = Some(match dialog {
                    Dialog::New { kind, dir, name, .. } => Dialog::New { kind, dir, name, focus: true, error: message },
                    Dialog::Rename { path, name, class, refs, .. } => {
                        Dialog::Rename { path, name, class, refs, focus: true, error: message }
                    }
                    Dialog::NewTest { test, .. } => Dialog::NewTest { test, focus: true, error: message },
                    other => other,
                });
            }
        } else if close || modal.should_close() {
            self.dialog = None;
        }
    }

    // -------------------------------------------------------------------- ui

    /// What an item of the menu bar does: the same as its shortcut.
    fn menu_action(&mut self, id: &str, ctx: &egui::Context) {
        // A question on screen is answered first.
        if self.dialog.is_some() || self.rename.is_some() {
            return;
        }
        // Whatever search was open gives way.
        self.palette = None;
        if self.files_search.take().is_some() {
            self.live.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let word = self.tabs.get(self.active).and_then(|b| word_at(&b.text, b.cursor.0));
        let open_file = !self.tabs.is_empty();
        match id {
            "new" => self.ask_new(),
            "save_all" => {
                self.save_all();
                self.start_index(ctx);
            }
            "reload" => self.tree_action(TreeAction::Reload, ctx),
            "close_tab" => self.close_tab(self.active, ctx),
            "cut" => ctx.send_viewport_cmd(egui::ViewportCommand::RequestCut),
            "copy" => ctx.send_viewport_cmd(egui::ViewportCommand::RequestCopy),
            "paste" => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
            "find" | "replace" if open_file => {
                let old = self.find.take().unwrap_or_default();
                let replace = (id == "replace").then(|| old.replace.unwrap_or_default());
                self.find = Some(FindBar { query: old.query, opts: old.opts, replace, focus: true, count: None });
            }
            "find_in_files" => self.open_files_search(ctx, false, None),
            "replace_in_files" => self.open_files_search(ctx, true, None),
            "usages" => self.navigate_to(word.map(Nav::Usages)),
            "declaration" => self.navigate_to(word.map(Nav::Definition)),
            "implementations" => self.navigate_to(word.map(Nav::Implementations)),
            "test" => self.go_to_test(),
            "rename" => {
                if let Some(word) = word {
                    self.ask_rename(word);
                }
            }
            "tool_project" => self.show_project = !self.show_project,
            "tool_find" => self.toggle_find(ctx),
            "tool_build" => self.toggle_tool(BottomTab::Build),
            "tool_logcat" => self.toggle_tool(BottomTab::Logcat),
            "recent" => self.open_palette(PaletteMode::Recent),
            "structure" if open_file => self.open_palette(PaletteMode::Structure),
            "everywhere" => self.open_palette(PaletteMode::All),
            "class" => self.open_palette(PaletteMode::Symbols),
            "file" => self.open_palette(PaletteMode::Files),
            "line" if open_file => self.open_palette(PaletteMode::Line),
            "back" => self.go_back(),
            "forward" => self.go_forward(),
            "comment" => self.edit_line(LineOp::Comment),
            "reformat" => self.reformat_code(),
            "index" if !self.indexing && self.root.is_some() => self.start_index(ctx),
            "build" => {
                let tasks = android::gradle_args_of(&self.gradle_args)
                    .filter(|tasks| self.run.is_none() && self.root.is_some() && tasks.contains("install"))
                    .map(|_| self.gradle_args.replace("install", "assemble"));
                if let Some(tasks) = tasks {
                    // The field keeps what Install runs.
                    let install = std::mem::replace(&mut self.gradle_args, tasks);
                    self.start_run(ctx);
                    self.gradle_args = install;
                }
            }
            "run" if self.run.is_none() && self.root.is_some() => self.start_run(ctx),
            "tests" if self.run.is_none() => self.start_tests(ctx),
            "stop" => {
                if let Some(run) = &self.run {
                    run.stop();
                }
            }
            "compare" if open_file => self.pick_branch(),
            "compare_project" => self.pick_project_branch(),
            "git_window" | "tool_git" => self.open_git(ctx),
            _ => {}
        }
    }

    fn navigate_to(&mut self, nav: Option<Nav>) {
        if let Some(nav) = nav {
            self.navigate(nav);
        }
    }

    /// With one search open, the shortcut of another goes to that one: the
    /// first is not what was wanted after all.
    fn switch_search(&mut self, ctx: &egui::Context) {
        let hit = |mods: Modifiers, key: Key| ctx.input_mut(|i| i.consume_key(mods, key));
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let events = ctx.input(|i| i.events.clone());
        let everywhere = double_shift(&events, &mut self.shift_was_down, &mut self.last_shift_tap);
        // More specific combinations first: ⌘O also matches ⌘⇧O.
        let palette = if hit(cmd_shift, Key::O) {
            Some(PaletteMode::Files)
        } else if hit(cmd, Key::O) {
            Some(PaletteMode::Symbols)
        } else if hit(cmd, Key::E) {
            Some(PaletteMode::Recent)
        } else if everywhere {
            Some(PaletteMode::All)
        } else {
            None
        };
        let in_files = if hit(cmd_shift, Key::F) {
            Some(false)
        } else if hit(cmd_shift, Key::R) {
            Some(true)
        } else {
            None
        };
        if let Some(mode) = palette {
            if self.palette.as_ref().is_none_or(|p| p.mode != mode) {
                self.live.stop.store(true, std::sync::atomic::Ordering::Relaxed);
                self.files_search = None;
                self.open_palette(mode);
            }
        } else if let Some(replace) = in_files {
            if self.files_search.as_ref().is_none_or(|f| f.replace.is_some() != replace) {
                self.palette = None;
                self.open_files_search(ctx, replace, None);
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        // More specific combinations first: ⌘O also matches ⌘⇧O.
        let hit = |mods: Modifiers, key: Key| {
            ctx.input_mut(|i| {
                let hit = i.consume_key(mods, key);
                if hit && mods.alt {
                    // ⌥ plus a letter also types a symbol on macOS; drop it.
                    i.events.retain(|e| !matches!(e, egui::Event::Text(_)));
                }
                hit
            })
        };
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let cmd_alt = Modifiers::COMMAND | Modifiers::ALT;
        let word = self.tabs.get(self.active).and_then(|b| word_at(&b.text, b.cursor.0));

        // Navigation by name.
        if hit(cmd_alt, Key::B) {
            if let Some(w) = word {
                self.navigate(Nav::Implementations(w));
            }
        } else if hit(cmd, Key::B) {
            if let Some(w) = word {
                self.navigate(Nav::Definition(w));
            }
        } else if hit(Modifiers::SHIFT, Key::F6) {
            if let Some(word) = self.tabs.get(self.active).and_then(|b| word_at(&b.text, b.cursor.0)) {
                self.ask_rename(word);
            }
        } else if hit(Modifiers::ALT, Key::F7) {
            if let Some(w) = word {
                self.navigate(Nav::Usages(w));
            }
        }

        if hit(cmd_shift, Key::T) {
            self.go_to_test();
        }

        if hit(cmd, Key::N) {
            self.ask_new();
        }

        // Search.
        if hit(cmd_shift, Key::O) {
            self.open_palette(PaletteMode::Files);
        } else if hit(cmd, Key::O) {
            self.open_palette(PaletteMode::Symbols);
        }
        if hit(cmd_shift, Key::F) {
            self.open_files_search(ctx, false, None);
        } else if hit(cmd_shift, Key::R) {
            self.open_files_search(ctx, true, None);
        } else if hit(cmd, Key::F) || hit(cmd, Key::R) {
            // ⌘F finds, ⌘R finds and replaces: the same bar with one more row.
            let replacing = ctx.input(|i| i.key_down(Key::R));
            if !self.tabs.is_empty() {
                let old = self.find.take().unwrap_or_default();
                let replace = replacing.then(|| old.replace.unwrap_or_default());
                self.find = Some(FindBar { query: old.query, opts: old.opts, replace, focus: true, count: None });
            }
        }
        if hit(cmd, Key::E) {
            self.open_palette(PaletteMode::Recent);
        }
        // ⌘⌥L as in Android Studio, and ⌘⇧L; before ⌘L, which they also match.
        if hit(cmd_alt, Key::L) || hit(cmd_shift, Key::L) {
            self.reformat_code();
        }
        if hit(cmd, Key::L) && !self.tabs.is_empty() {
            self.open_palette(PaletteMode::Line);
        }
        if hit(cmd, Key::F12) && !self.tabs.is_empty() {
            self.open_palette(PaletteMode::Structure);
        }

        // Moving around.
        if hit(cmd_shift, Key::OpenBracket) || hit(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab) {
            self.switch_tab(-1);
        } else if hit(cmd_shift, Key::CloseBracket) || hit(Modifiers::CTRL, Key::Tab) {
            self.switch_tab(1);
        } else if hit(cmd, Key::OpenBracket) || hit(cmd_alt, Key::ArrowLeft) {
            self.go_back();
        } else if hit(cmd, Key::CloseBracket) || hit(cmd_alt, Key::ArrowRight) {
            self.go_forward();
        }

        // Tool windows.
        if hit(cmd, Key::Num1) {
            self.show_project = !self.show_project;
        }
        if hit(cmd, Key::Num3) {
            self.toggle_find(ctx);
        }
        if hit(cmd, Key::Num4) {
            self.toggle_tool(BottomTab::Build);
        }
        if hit(cmd, Key::Num6) {
            self.toggle_tool(BottomTab::Logcat);
        }
        text_keys(ctx, &mut self.code_size);
        if hit(cmd, Key::Num0) {
            if self.git.is_some() {
                self.git = None;
            } else {
                self.open_git(ctx);
            }
        }
        if hit(Modifiers::SHIFT, Key::Escape) {
            self.show_bottom = false;
        }

        // Run.
        if hit(Modifiers::CTRL | Modifiers::SHIFT, Key::R) {
            self.start_tests(ctx);
        } else if hit(Modifiers::CTRL, Key::R) || hit(Modifiers::SHIFT, Key::F10) {
            self.start_run(ctx);
        }
        if hit(cmd, Key::F2) {
            if let Some(run) = &self.run {
                run.stop();
            }
        }

        // Files and editing.
        if hit(cmd, Key::S) {
            self.save_active(ctx);
        }
        if hit(cmd, Key::W) {
            self.close_tab(self.active, ctx);
        }
        if hit(cmd, Key::Slash) {
            self.edit_line(LineOp::Comment);
        }
        if hit(cmd, Key::D) {
            self.edit_line(LineOp::Duplicate);
        }
        if hit(cmd, Key::Backspace) {
            self.edit_line(LineOp::Delete);
        }

        // Shift pressed twice, with nothing in between: search everywhere.
        let events = ctx.input(|i| i.events.clone());
        let open = double_shift(&events, &mut self.shift_was_down, &mut self.last_shift_tap);
        if open {
            self.open_palette(PaletteMode::All);
        }
    }

    /// The icons down the left edge: what each opens is open while it is lit,
    /// and another click closes it.
    fn strip(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.vertical_centered(|ui| {
            if strip_button(ui, Glyph::Folder, self.show_project, "Project (⌘1)").clicked() {
                self.show_project = !self.show_project;
            }
            let open = self.git.is_some();
            let changes = ui.add_enabled_ui(self.root.is_some(), |ui| {
                strip_button(ui, Glyph::Changes, open, "Changes and History (⌘0)").clicked()
            });
            if changes.inner {
                if open {
                    self.git = None;
                } else {
                    let ctx = ui.ctx().clone();
                    self.open_git(&ctx);
                }
            }
        });
        // The tools at the bottom of the window, and so their icons.
        ui.with_layout(egui::Layout::bottom_up(Align::Center), |ui| {
            for (tab, glyph, about) in [
                (BottomTab::Logcat, Glyph::Log, "Logcat (⌘6)"),
                (BottomTab::Find, Glyph::Results, "Find (⌘3)"),
                (BottomTab::Build, Glyph::Hammer, "Build (⌘4)"),
            ] {
                if tab == BottomTab::Find && !self.has_found() {
                    continue;
                }
                if strip_button(ui, glyph, self.show_bottom && self.bottom == tab, about).clicked() {
                    self.toggle_tool(tab);
                }
            }
        });
    }

    /// Names the window by its project and, when that is wanted, marks it and
    /// the Dock icon with the branch.
    fn name_window(&mut self, ctx: &egui::Context) {
        // The first frames set the plain icon.
        if self.root.is_none() {
            return;
        }
        if ctx.cumulative_frame_nr() < 3 {
            return ctx.request_repaint();
        }
        let marked = Some(&self.branch).filter(|branch| self.mark_branch && !branch.is_empty()).cloned();
        let project = match &marked {
            Some(branch) => format!("{} – {branch}", self.project_name),
            None => self.project_name.clone(),
        };
        let title = (format!("{project} — {APP_NAME}"), marked);
        if self.title == title {
            return;
        }
        if self.title.0 != title.0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.0.clone()));
        }
        if self.title.1 != title.1 {
            badge::show_on_dock(title.1.as_deref());
        }
        self.title = title;
    }

    /// The settings as text, by their names in the file.
    fn settings(&self) -> Vec<(&'static str, String)> {
        let tasks: Vec<String> = self.install_tasks.iter().map(|(p, t)| format!("{p}\t{t}")).collect();
        let aliases: Vec<String> = self.task_aliases.iter().map(|(p, a, t)| format!("{p}\t{a}\t{t}")).collect();
        let versions: Vec<String> = self.library_set.iter().map(|(f, v)| format!("{f}\t{v}")).collect();
        let on = |flag: &std::sync::atomic::AtomicBool| flag.load(std::sync::atomic::Ordering::Relaxed).to_string();
        let mut all = vec![
            ("install_tasks", tasks.join("\n")),
            ("projects", projects::to_text(&self.projects)),
            ("task_aliases", aliases.join("\n")),
            ("tests_enabled", self.tests_enabled.to_string()),
            ("test_cmd", self.test_cmd.clone()),
            ("android_test_cmd", self.android_test_cmd.clone()),
            ("code_size", self.code_size.to_string()),
            ("show_ignored", on(&crate::tree::SHOW_HIDDEN)),
            ("code_share", self.code_share.to_string()),
            ("library_detect", self.library_detect.to_string()),
            ("complete", on(&complete::ENABLED)),
            ("theme", theme::key().to_string()),
            ("review_theme", self.review_theme.clone()),
            ("library_versions", versions.join("\n")),
            ("compare_windowed", self.compare_windowed.to_string()),
            ("mark_branch", self.mark_branch.to_string()),
        ];
        for (key, place) in PLACES.into_iter().zip([self.git_place, self.compare_place]) {
            if let Some(r) = place {
                all.push((key, format!("{} {} {} {}", r.min.x, r.min.y, r.width(), r.height())));
            }
        }
        all
    }

    /// Takes over the recent projects other windows opened or removed since:
    /// `disk` is the list as it is in the settings file.
    fn take_projects(&mut self, disk: Option<&str>) {
        let Some(disk) = disk else { return };
        let last = self.settled.get("projects").map(String::as_str);
        let mut list = projects::from_text(&shared::lines(&projects::to_text(&self.projects), last, Some(disk), 1));
        for project in &mut list {
            project.missing = self.projects.iter().any(|p| p.path == project.path && p.missing);
        }
        self.projects = list;
        self.settled.insert("projects", disk.to_string());
    }

    /// Reads the recent projects' names and branches again, off the UI thread.
    fn refresh_projects(&self) {
        let paths: Vec<PathBuf> = self.projects.iter().map(|p| p.path.clone()).collect();
        for path in paths {
            // Each on its own: one on a sleeping disk does not hold up the rest.
            let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::Projects(vec![Project::read(&path)]));
                ctx.request_repaint();
            });
        }
    }

    /// The menu under the project's name: another folder, or a recent project.
    fn project_menu(&mut self, button: &egui::Response) {
        let ctx = button.ctx.clone();
        if button.clicked() {
            egui::Popup::toggle_id(&ctx, project_menu_id());
            self.project_at = None;
            if project_menu_open(&ctx) {
                if !self.scripted {
                    self.take_projects(settings_on_disk().get("projects").map(String::as_str));
                }
                self.refresh_projects();
            }
        }
        if !project_menu_open(&ctx) {
            return;
        }
        let home = std::env::var("HOME").unwrap_or_default();
        let listed: Vec<Project> = self.projects.iter().filter(|p| !p.missing).cloned().collect();
        // The first row opens a folder; the projects follow.
        let rows = listed.len() + 1;
        let take = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let (down, up, enter) = (take(Key::ArrowDown), take(Key::ArrowUp), take(Key::Enter));
        if down || up {
            self.project_at = Some(match self.project_at {
                None => usize::from(rows > 1),
                Some(at) if down => (at + 1) % rows,
                Some(at) => (at + rows - 1) % rows,
            });
        }
        let at = self.project_at;
        let mut chosen = at.filter(|_| enter);
        let mut forget = None;
        // Said outright: the menu would keep to the height it had with fewer.
        let height = (listed.len() as f32 * (PROJECT_ROW + 1.0)).min(ctx.content_rect().height() * 0.75);
        egui::Popup::menu(button)
            .id(project_menu_id())
            .open_memory(None)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .gap(6.0)
            .width(PROJECT_MENU)
            .show(|ui| {
                ui.set_width(PROJECT_MENU);
                ui.spacing_mut().item_spacing.y = 1.0;
                if open_folder_row(ui, at == Some(0)).clicked() {
                    chosen = Some(0);
                }
                if listed.is_empty() {
                    return;
                }
                ui.add_space(3.0);
                ui.separator();
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new("Recent Projects").small().color(theme().dim));
                });
                ui.add_space(2.0);
                let list = egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height);
                list.show(ui, |ui| {
                    for (i, project) in listed.iter().enumerate() {
                        let here = self.root.as_ref() == Some(&project.path);
                        let (row, remove) = project_row(ui, project, &home, at == Some(i + 1), here);
                        if at == Some(i + 1) && (down || up) {
                            row.scroll_to_me(None);
                        }
                        if remove {
                            forget = Some(project.path.clone());
                        } else if row.clicked() {
                            chosen = Some(i + 1);
                        }
                    }
                });
            });
        if let Some(path) = forget {
            self.projects.retain(|p| p.path != path);
            self.save_soon = true;
            self.project_at = None;
        }
        let Some(i) = chosen else { return };
        egui::Popup::close_id(&ctx, project_menu_id());
        match i.checked_sub(1).and_then(|i| listed.get(i)) {
            None => {
                if let Some(dir) = rfd::FileDialog::new().set_title("Open Project").pick_folder() {
                    self.open_project(&dir, &ctx);
                }
            }
            Some(project) if self.root.as_ref() == Some(&project.path) => {}
            Some(project) => self.open_project(&project.path, &ctx),
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        // The toolbar is the window's title bar: dragging it where there is no
        // button moves the window, a double click makes it fill the screen.
        let bar = ui.interact(ui.max_rect(), ui.scope_id().with("title bar"), Sense::click_and_drag());
        if bar.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        } else if bar.double_clicked() {
            let filled = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!filled));
        }
        ui.spacing_mut().interact_size.y = TOOLBAR_ITEM;
        ui.spacing_mut().button_padding.x = 8.0;
        // Nothing here has a box round it until the pointer is on it.
        let idle = &mut ui.visuals_mut().widgets.inactive;
        (idle.weak_bg_fill, idle.bg_stroke) = (Color32::TRANSPARENT, egui::Stroke::NONE);
        ui.horizontal_centered(|ui| {
            ui.add_space(window_buttons(ui.ctx()));
            let folder = self.root.as_ref().map(|r| r.display().to_string());
            let name = if folder.is_some() { self.project_name.as_str() } else { "Open project…" };
            let about = folder.map_or(String::new(), |folder| format!("{folder}\n")) + "Click to go to another project";
            let button = project_button(ui, name, self.root.is_some());
            self.project_menu(&button);
            if !project_menu_open(ui.ctx()) {
                button.on_hover_text(about);
            }
            if !self.branch.is_empty() {
                ui.add_space(TOOLBAR_GROUPS - 6.0);
                if self.mark_branch {
                    branch_mark(ui, &self.branch).on_hover_text(&self.branch);
                } else {
                    glyph(ui, Glyph::Branch, theme().dim);
                    ui.label(RichText::new(&self.branch).color(theme().dim));
                }
            }

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, Glyph::Settings).on_hover_text("Settings").clicked() {
                    self.show_settings = true;
                }
                if icon_button(ui, Glyph::Search).on_hover_text("Search everywhere (double ⇧)").clicked() {
                    self.open_palette(PaletteMode::All);
                }
                ui.add_space(TOOLBAR_GROUPS - 6.0);
                if let Some(run) = &self.run {
                    if action_button(ui, Glyph::Stop, theme().red, "Stop").on_hover_text("Stop").clicked() {
                        run.stop();
                    }
                    // Where the hammer was.
                    let (place, _) = ui.allocate_exact_size(egui::Vec2::splat(TOOLBAR_ITEM), Sense::hover());
                    egui::Spinner::new().color(theme().icon_grey).paint_at(ui, place.shrink(7.0));
                } else {
                    let install = ui.add_enabled_ui(self.root.is_some(), |ui| {
                        action_button(ui, Glyph::Play, theme().green, "Install")
                            .on_hover_text("Build, install and start the app (Control+R)")
                            .clicked()
                    });
                    if install.inner {
                        self.start_run(ui.ctx());
                    }
                }
                // Compiling without installing: the same task, assembling.
                let build = android::gradle_args_of(&self.gradle_args)
                    .filter(|tasks| self.run.is_none() && self.root.is_some() && tasks.contains("install"))
                    .map(|_| self.gradle_args.replace("install", "assemble"));
                if let Some(tasks) = build {
                    if action_button(ui, Glyph::Hammer, theme().icon_grey, "Build")
                        .on_hover_text(format!("Build without installing\n{}", tasks.trim()))
                        .clicked()
                    {
                        // The field keeps what Install runs.
                        let install = std::mem::replace(&mut self.gradle_args, tasks);
                        self.start_run(ui.ctx());
                        self.gradle_args = install;
                    }
                }
                self.task_field(ui);
                ui.add_space(TOOLBAR_GROUPS - 14.0);
                // The device belongs with Install: that is where the app goes.
                self.device_menu(ui);
                ui.add_space(-4.0);
                glyph(ui, Glyph::Phone, theme().icon_grey);
                // Only there while a test file is open, and named after it:
                // it has nothing to do with the task beside it.
                if self.run.is_none() {
                    if let Some(line) = self.test_command() {
                        let name = self.tabs.get(self.active).map(|b| b.name.clone()).unwrap_or_default();
                        let class = name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem);
                        let short: String = if class.chars().count() > 30 {
                            format!("{}…", class.chars().take(29).collect::<String>())
                        } else {
                            class.to_string()
                        };
                        ui.add_space(TOOLBAR_GROUPS - 6.0);
                        // Laid out from the right: the menu ends up after the button.
                        self.tests_menu(ui, class);
                        // The two are one control.
                        ui.add_space(2.0 - ui.spacing().item_spacing.x);
                        if ui
                            .button(RichText::new(format!("▶ Test {short}")).color(theme().green))
                            .on_hover_text(format!("Run the tests in {name} (Control+Shift+R)\n{line}"))
                            .clicked()
                        {
                            self.start_tests(ui.ctx());
                        }
                    }
                }
            });
        });
    }

    /// What Install runs: plain text in the toolbar, as wide as it needs to
    /// be, and a field to type in once the pointer or the keyboard is on it.
    fn task_field(&mut self, ui: &mut egui::Ui) {
        let font = egui::TextStyle::Body.resolve(ui.style());
        let text = ui.painter().layout_no_wrap(self.gradle_args.clone(), font.clone(), theme().text);
        let under = ui.painter().add(egui::Shape::Noop);
        let field = ui.add(
            egui::TextEdit::singleline(&mut self.gradle_args)
                .desired_width((text.size().x + 18.0).clamp(90.0, 300.0))
                .min_size(egui::vec2(0.0, TOOLBAR_ITEM))
                .align(Align2::LEFT_CENTER)
                .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 0)))
                .font(font)
                .hint_text(":app:installDebug"),
        );
        if field.hovered() || field.has_focus() {
            let edge = if field.has_focus() { theme().accent } else { Color32::TRANSPARENT };
            let shape = egui::epaint::RectShape::new(
                field.rect,
                6.0,
                theme().widget_hover,
                egui::Stroke::new(1.0, edge),
                egui::StrokeKind::Inside,
            );
            ui.painter().set(under, shape);
        }
        field.on_hover_text(
            "What Install runs: Gradle tasks for ./gradlew (:app:installDebug),\n\
             or a whole command for another build tool (bazel mobile-install //app:app).\n\
             Build runs the same with assemble in place of install.",
        );
    }

    /// The menu beside Test: more of the tests around the open file.
    fn tests_menu(&mut self, ui: &mut egui::Ui, class: &str) {
        let (Some(root), Some(path)) = (self.root.clone(), self.tabs.get(self.active).map(|b| b.path.clone())) else {
            return;
        };
        let mut run: Option<Option<PathBuf>> = None;
        ui.menu_button(RichText::new("⏷").color(theme().green), |ui| {
            if ui.add(egui::Button::new(format!("Tests in {class}")).shortcut_text("Control+Shift+R")).clicked() {
                run = Some(None);
                ui.close();
            }
            let template = match testrun::kind(&self.rel(&path)) {
                Some(testrun::Kind::Instrumented) => &self.android_test_cmd,
                _ => &self.test_cmd,
            };
            for (label, dir) in testrun::wider(&root, &path) {
                // A command that names no class runs what it runs.
                let Some((line, _)) = testrun::folder_command(template, &root, &dir) else { continue };
                if ui.button(label).on_hover_text(self.with_known_tasks(line)).clicked() {
                    run = Some(Some(dir));
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text("Run more tests: the package's, or all of the module's");
        match run {
            Some(None) => self.start_tests(ui.ctx()),
            Some(Some(dir)) => self.start_tests_in(&dir, ui.ctx()),
            None => {}
        }
    }

    fn device_menu(&mut self, ui: &mut egui::Ui) {
        let selected = self
            .serial
            .as_ref()
            .and_then(|s| self.devices.iter().find(|d| &d.serial == s))
            .map_or("No device".to_string(), Device::label);
        let mut start: Option<String> = None;
        let menu = egui::ComboBox::from_id_salt("device")
            .width(60.0)
            .wrap_mode(egui::TextWrapMode::Extend)
            .selected_text(selected);
        let shown = menu.icon(|ui, rect, _, _| chevron(ui.painter(), rect.center())).show_ui(ui, |ui| {
            if self.sdk.is_none() {
                ui.label("Android SDK not found");
                return;
            }
            if self.devices.is_empty() {
                ui.label(RichText::new("No connected devices").color(theme().dim));
            }
            for d in &self.devices {
                let label = format!("{}   {}", d.label(), d.serial);
                ui.selectable_value(&mut self.serial, Some(d.serial.clone()), label);
            }
            let stopped: Vec<&String> =
                self.avds.iter().filter(|a| !self.devices.iter().any(|d| d.avd.as_ref() == Some(a))).collect();
            ui.separator();
            ui.label(RichText::new("Start emulator").color(theme().dim).small());
            for avd in &stopped {
                if ui.button(format!("▶ {}", avd.replace('_', " "))).clicked() {
                    start = Some((*avd).clone());
                }
            }
            if stopped.is_empty() {
                // Say why the list is empty rather than hiding the section.
                let why = if self.avds.is_empty() {
                    "No emulators yet. Create one in Android Studio's Device Manager."
                } else {
                    "Every emulator is already running"
                };
                ui.label(RichText::new(why).color(theme().dim));
            }
        });
        let open = shown.inner.is_some();
        if open && !self.device_menu_open {
            // What is plugged in now, not up to half a minute ago.
            self.device_watch.ask();
        }
        self.device_menu_open = open;
        if let (Some(avd), Some(sdk)) = (start, &self.sdk) {
            let line = match sdk.start_avd(&avd) {
                Ok(()) => {
                    self.emulator_started = Some(Instant::now());
                    format!("Starting emulator {avd}… it appears in the device menu once it has booted.")
                }
                Err(e) => format!("could not start emulator {avd}: {e}"),
            };
            self.push_log(line);
            self.show_tool(BottomTab::Build);
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(6.0);
            if let Some(buf) = self.tabs.get(self.active) {
                ui.label(RichText::new(buf.rel.replace('/', "  ›  ")).color(theme().dim).small());
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(8.0);
                let about = ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("{APP_NAME} {APP_VERSION}")).color(theme().dim).small(),
                        )
                        .frame(false),
                    )
                    .on_hover_text("About");
                if about.clicked() {
                    self.show_about = true;
                }
                ui.separator();
                ui.label(RichText::new(&self.index_status).color(theme().dim).small());
                if let Some(busy) = &self.nav_busy {
                    ui.separator();
                    ui.label(RichText::new(busy).color(theme().dim).small());
                    ui.spinner();
                }
                if let Some(buf) = self.tabs.get(self.active) {
                    ui.separator();
                    ui.label(RichText::new(format!("{}:{}", buf.cursor.1, buf.cursor.2)).color(theme().dim).small());
                    ui.separator();
                    ui.label(
                        RichText::new(format!("{} pt", (self.code_size * 2.0).round() / 2.0))
                            .color(theme().dim)
                            .small(),
                    )
                    .on_hover_text("Code size: ⌘ + scroll wheel over the editor");
                }
            });
        });
    }

    fn project_panel(&mut self, ui: &mut egui::Ui) {
        let (mut reload, mut compare) = (false, false);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new("Project").strong());
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(2.0);
                let dots = egui::Button::new(RichText::new("•••").color(theme().icon_grey).small()).frame(false);
                egui::containers::menu::MenuButton::from_button(dots).ui(ui, |ui| {
                    ui.set_min_width(200.0);
                    let open = self.tabs.get(self.active).map(|b| b.path.clone());
                    if ui.add_enabled(open.is_some(), egui::Button::new("Select Open File")).clicked() {
                        if let (Some(path), Some(tree)) = (&open, &mut self.tree) {
                            tree.reveal(path);
                        }
                    }
                    if ui.button("Compare with Branch or Commit…").clicked() {
                        compare = true;
                    }
                    if ui.button("Collapse All").clicked() {
                        if let Some(tree) = &mut self.tree {
                            tree.collapse_all();
                        }
                    }
                    ui.separator();
                    let mut hidden = crate::tree::SHOW_HIDDEN.load(std::sync::atomic::Ordering::Relaxed);
                    let shows = "Also lists build output, IDE folders and whatever else git ignores";
                    if ui.checkbox(&mut hidden, "Show Ignored Files").on_hover_text(shows).changed() {
                        crate::tree::SHOW_HIDDEN.store(hidden, std::sync::atomic::Ordering::Relaxed);
                        reload = true;
                    }
                    // The tree follows the disk by itself; this is for when it has not.
                    if ui.button("Reload from Disk").clicked() {
                        reload = true;
                    }
                });
            });
        });
        if compare {
            self.pick_project_branch();
        }
        ui.add_space(2.0);
        if self.changes.is_some() {
            self.changes_ui(ui);
            return;
        }
        let selected = self.tabs.get(self.active).map(|b| b.path.clone());
        // Follow the editor: show the open file in the tree.
        if selected != self.revealed {
            if let (Some(path), Some(tree)) = (&selected, &mut self.tree) {
                tree.reveal(path);
            }
            self.revealed = selected.clone();
        }
        let mut clicked = None;
        egui::ScrollArea::both().id_salt("tree").auto_shrink(false).show(ui, |ui| match &mut self.tree {
            Some(tree) => clicked = tree.show(ui, selected.as_deref()),
            None => {
                ui.add_space(12.0);
                ui.label(RichText::new("  No project open").color(theme().dim));
            }
        });
        if reload {
            clicked = Some(TreeAction::Reload);
        }
        if let Some(action) = clicked {
            self.tree_action(action, ui.ctx());
        }
    }

    fn logcat_bar(&mut self, ui: &mut egui::Ui) {
        let log = &mut self.logcat;
        ui.add(
            egui::TextEdit::singleline(&mut log.filter).desired_width(240.0).hint_text("Filter: words, -not, is:crash"),
        )
        .on_hover_text(
            "Words must all match, in the app name, tag or message.\n\
             -word leaves lines out.\n\
             tag:Name   package:name   package:mine   message:text   is:crash",
        );
        if let Some(app) = log.app.clone() {
            let mut only = !log.all_apps;
            ui.checkbox(&mut only, "Only this app").on_hover_text(format!("Only lines from {app}"));
            log.all_apps = !only;
        }
        egui::ComboBox::from_id_salt("log level").width(80.0).selected_text(LOG_LEVELS[log.level].0).show_ui(
            ui,
            |ui| {
                for (i, (name, _)) in LOG_LEVELS.iter().enumerate() {
                    ui.selectable_value(&mut log.level, i, *name);
                }
            },
        );
        if log.applied != (log.filter.clone(), log.level, log.all_apps) {
            log.refilter();
        }
        if self.serial.is_some() && ui.button(if log.paused { "Resume" } else { "Pause" }).clicked() {
            log.paused = !log.paused;
            log.note = None;
        }
        let quiet = |text: &str| egui::Button::new(RichText::new(text).color(theme().dim)).frame(false);
        if ui.add(quiet("Clear")).clicked() {
            log.clear();
        }
        let count = if log.shown.len() == log.lines.len() {
            format!("{} lines", log.lines.len())
        } else {
            format!("{} of {} lines", log.shown.len(), log.lines.len())
        };
        ui.label(RichText::new(count).color(theme().dim));
    }

    fn logcat_rows(&mut self, ui: &mut egui::Ui) {
        let log = &self.logcat;
        let note = match (&log.note, &self.sdk, &self.serial) {
            (Some(note), _, _) => Some(note.as_str()),
            (_, None, _) => Some("Android SDK not found"),
            (_, _, None) => Some("No device. Connect one or start an emulator from the device menu."),
            _ => None,
        };
        if let Some(note) = note {
            ui.label(RichText::new(note).color(theme().dim));
        } else if let (true, false, false, Some(app)) =
            (log.shown.is_empty(), log.lines.is_empty(), log.all_apps, &log.app)
        {
            let why = format!("Nothing from {app} matches. Untick \"Only this app\" to see every app's lines.");
            ui.label(RichText::new(why).color(theme().dim));
        }
        let (mut copy, mut only) = (None, None);
        let mut selection = std::mem::take(&mut self.logcat.selection);
        let log = &self.logcat;
        let number = |row: usize| log.dropped + log.shown[row] as u64;
        let line = |row: usize| {
            let line = &log.lines[log.shown[row]];
            let color = match line.level {
                'E' | 'F' | 'A' => theme().red,
                'W' => theme().modified,
                'I' => theme().text,
                _ => theme().dim,
            };
            console::Line { text: log_row(&line.text, log.process(line.pid)), color, link: false }
        };
        let lines = console::Lines { count: log.shown.len(), number: &number, line: &line };
        let (area, _) = console::show(ui, "logcat", &lines, &mut selection);
        area.context_menu(|ui| {
            copy = selection_menu(ui, &mut selection, &lines);
            let clicked = selection.menu_row(&lines).map(|row| &log.lines[log.shown[row]]);
            if let Some(line) = clicked {
                if ui.button("Copy Line").clicked() {
                    copy = Some(line.text.clone());
                    ui.close();
                }
            }
            if ui.button("Copy Lines Shown").clicked() {
                copy = Some(log.text());
                ui.close();
            }
            let process = clicked.map_or("", |line| log.process(line.pid));
            if !process.is_empty() {
                ui.separator();
                if ui.button(format!("Show Only {process}")).clicked() {
                    only = Some(format!("package:{process}"));
                    ui.close();
                }
            }
        });
        self.logcat.selection = selection;
        if let Some(text) = copy {
            ui.ctx().copy_text(text);
        }
        if let Some(filter) = only {
            self.logcat.filter = filter;
        }
    }

    /// The lines of the Build panel.
    fn build_rows(&mut self, ui: &mut egui::Ui) {
        // An error about a file of the project opens it there.
        let place = |line: &str| {
            problems::build_error(line).filter(|e| self.root.as_ref().is_some_and(|root| e.path.starts_with(root)))
        };
        let mut copy = None;
        let mut selection = std::mem::take(&mut self.log_selection);
        let number = |row: usize| self.log_dropped + row as u64;
        let line = |row: usize| {
            let line = &self.log[row];
            let color = if line.starts_with("> ") {
                theme().accent
            } else if line.contains("FAILED")
                || line.starts_with("e: ")
                || line.contains("rror:")
                || line.starts_with("✗ ")
                || line.starts_with("Tests failed")
            {
                theme().red
            } else if line.starts_with("BUILD SUCCESSFUL")
                || line.starts_with("Started ")
                || line.starts_with("✓ ")
                || line.starts_with("Tests passed")
            {
                theme().green
            } else {
                theme().text
            };
            console::Line { text: line.clone(), color, link: place(line).is_some() }
        };
        let lines = console::Lines { count: self.log.len(), number: &number, line: &line };
        let (area, followed) = console::show(ui, "log", &lines, &mut selection);
        area.context_menu(|ui| {
            copy = selection_menu(ui, &mut selection, &lines);
            if let Some(row) = selection.menu_row(&lines) {
                if ui.button("Copy Line").clicked() {
                    copy = Some(self.log[row].clone());
                    ui.close();
                }
            }
            if ui.button("Copy All Output").clicked() {
                copy = Some(self.log.join("\n"));
                ui.close();
            }
        });
        let error = followed.and_then(|row| place(&self.log[row]));
        self.log_selection = selection;
        if let Some(text) = copy {
            ui.ctx().copy_text(text);
        }
        if let Some(error) = error {
            self.open_file(&error.path, Some((error.line, error.col.unwrap_or(1))));
        }
    }

    fn bottom_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            let build = match (self.run.is_some(), self.last_run_ok) {
                (true, _) => RichText::new("Build ●").color(theme().accent),
                (false, Some(false)) => RichText::new("Build ●").color(theme().red),
                (false, Some(true)) => RichText::new("Build ●").color(theme().green),
                _ => RichText::new("Build"),
            };
            ui.selectable_value(&mut self.bottom, BottomTab::Build, build);
            if self.has_found() {
                ui.selectable_value(&mut self.bottom, BottomTab::Find, "Find");
            }
            ui.selectable_value(&mut self.bottom, BottomTab::Logcat, "Logcat");
            if self.bottom == BottomTab::Logcat {
                self.logcat_bar(ui);
            }
            if self.bottom == BottomTab::Build && self.run.is_none() {
                let mut chosen = None;
                if let Some((asked, tasks)) = &self.task_choices {
                    ui.label(RichText::new("This project has several variants. Run:").color(theme().dim));
                    for task in tasks {
                        if ui.button(RichText::new(task).monospace()).clicked() {
                            chosen = Some((asked.clone(), task.clone()));
                        }
                    }
                }
                if let Some((asked, task)) = chosen {
                    let ctx = ui.ctx().clone();
                    if self.gradle_args.contains(&asked) {
                        // Install: the field shows what will run from now on.
                        self.gradle_args = self.gradle_args.replace(&asked, &task);
                        self.start_run(&ctx);
                    } else {
                        // Test: remembered for this project.
                        let here = self.root.as_ref().map(|r| r.to_string_lossy().to_string()).unwrap_or_default();
                        self.task_aliases.retain(|(project, was, _)| !(*project == here && *was == asked));
                        self.task_aliases.push((here, asked, task));
                        self.start_tests(&ctx);
                    }
                }
            }
            if self.bottom == BottomTab::Find {
                ui.label(RichText::new(&self.find_title).color(theme().dim));
                if let Some((what, _)) = &self.rename_undo {
                    if ui.button(format!("Undo rename {what}")).clicked() {
                        let ctx = ui.ctx().clone();
                        self.undo_rename(&ctx);
                    }
                }
                let pending = self.last_search.as_ref().filter(|s| s.replace.is_some() && !self.find_rows.is_empty());
                if let Some(spec) = pending {
                    let with = spec.replace.as_deref().unwrap_or_default();
                    if ui.button(format!("Replace all with “{with}”")).clicked() {
                        self.dialog = Some(Dialog::ReplaceAll { spec: spec.clone(), lines: self.find_rows.len() });
                    }
                }
                let close = egui::Button::new(RichText::new("×").color(theme().dim)).frame(false);
                if ui.add(close).on_hover_text("Close Find").clicked() {
                    self.clear_found();
                }
            }
        });
        ui.separator();
        // The panel's lines are set like the code, at the same size: ⌘ +
        // scroll wheel (or a pinch) over either changes both.
        let lines = ui.available_rect_before_wrap();
        pinch_text(ui, lines, &mut self.code_size);
        let size = (self.code_size * 2.0).round() / 2.0;
        ui.style_mut().text_styles.insert(egui::TextStyle::Monospace, highlight::code_font(size));
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace);
        match self.bottom {
            BottomTab::Build => self.build_rows(ui),
            BottomTab::Logcat => self.logcat_rows(ui),
            BottomTab::Find => {
                let mut open = None;
                // Hits under the file they are in: a heading for each file,
                // then its lines.
                let mut items: Vec<(usize, bool)> = Vec::with_capacity(self.find_rows.len() + 16);
                for (i, row) in self.find_rows.iter().enumerate() {
                    if i == 0 || self.find_rows[i - 1].rel != row.rel {
                        items.push((i, true));
                    }
                    items.push((i, false));
                }
                let digits = self.find_rows.iter().map(|r| r.line).max().unwrap_or(0).to_string().len();
                let font = egui::TextStyle::Monospace.resolve(ui.style());
                ui.spacing_mut().item_spacing.y = 0.0;
                let row_h = ui.spacing().interact_size.y.max(row_h + 4.0);
                egui::ScrollArea::both().id_salt("find").auto_shrink(false).show_rows(
                    ui,
                    row_h,
                    items.len(),
                    |ui, range| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        // Whether the file's heading is on screen, above its lines.
                        let mut headed = false;
                        for &(i, heading) in &items[range] {
                            headed |= heading;
                            let row = &self.find_rows[i];
                            let job = if heading {
                                let hits = self.find_rows[i..].iter().take_while(|r| r.rel == row.rel).count();
                                find_heading(&row.rel, hits, &font)
                            } else {
                                find_line(row, digits, &self.find_needle, &font)
                            };
                            let link = ui.selectable_label(false, job);
                            // What "maybe" is unsure of, for whoever wonders; and
                            // the file, when its heading is scrolled away.
                            let mut about = String::new();
                            if !headed {
                                about += &row.rel;
                            }
                            if !heading && row.tag == "maybe" {
                                about += if headed { "" } else { "\n" };
                                about += "Maybe: this file does not say what type the name is used on, \
                                          so it may belong to another class.";
                            }
                            let link = if about.is_empty() { link } else { link.on_hover_text(about) };
                            if link.clicked() {
                                open = Some((row.rel.clone(), (row.line, row.col)));
                            }
                        }
                    },
                );
                if let Some((rel, pos)) = open {
                    self.open_rel(&rel, Some(pos));
                }
            }
        }
    }

    fn editor_panel(&mut self, ui: &mut egui::Ui) {
        if self.tabs.is_empty() {
            if self.root.is_none() {
                ui.centered_and_justified(|ui| {
                    let hint = "Open a project with File → Open Project…, or the button at the top left";
                    ui.label(RichText::new(hint).color(theme().dim));
                });
                return;
            }
            // The shortcuts worth knowing, in two aligned columns: what it
            // does on the left, the keys on the right.
            const FIND: [(&str, &str); 6] = [
                ("Search everywhere", "⇧⇧"),
                ("Go to class", "⌘O"),
                ("Go to file", "⌘⇧O"),
                ("Recent files", "⌘E"),
                ("Find in files", "⌘⇧F"),
                ("Replace in files", "⌘⇧R"),
            ];
            const CODE: [(&str, &str); 6] = [
                ("Go to declaration", "⌘B"),
                ("Find usages", "⌥F7"),
                ("Find implementations", "⌘⌥B"),
                ("Rename", "⇧F6"),
                ("Back / Forward", "⌘[  ⌘]"),
                ("Install and run", "Control+R"),
            ];
            let (column, gap, row) = (250.0, 64.0, 26.0);
            let size = egui::vec2(column * 2.0 + gap, row * FIND.len() as f32);
            let area = egui::Rect::from_center_size(ui.available_rect_before_wrap().center(), size);
            let font = egui::TextStyle::Body.resolve(ui.style());
            let painter = ui.painter();
            for (c, list) in [FIND, CODE].iter().enumerate() {
                let left = area.left() + c as f32 * (column + gap);
                for (r, (what, keys)) in list.iter().enumerate() {
                    let y = area.top() + (r as f32 + 0.5) * row;
                    painter.text(egui::pos2(left, y), Align2::LEFT_CENTER, what, font.clone(), theme().dim);
                    painter.text(egui::pos2(left + column, y), Align2::RIGHT_CENTER, keys, font.clone(), theme().text);
                }
            }
            return;
        }
        self.sync_split(ui.ctx());
        let halves = self.split.as_ref().filter(|_| !self.comparing).and_then(|s| {
            let other = self.tabs.iter().position(|b| b.path == s.other)?;
            Some((other, s.down))
        });
        if let Some((other, down)) = halves {
            self.split_ui(ui, other, down);
            return;
        }
        // A comparison takes the whole width, split or not.
        let mut did = TabClicks::default();
        self.tab_strip(ui, None, &mut did);
        self.after_tabs(did, ui.ctx());
        pinch_text(ui, ui.available_rect_before_wrap(), &mut self.code_size);
        let size = (self.code_size * 2.0).round() / 2.0;
        // A comparison stays, in its own tab, until it or its file is closed.
        if self.compare.as_ref().is_some_and(|c| self.tabs.iter().all(|b| b.path != c.path)) {
            self.compare = None;
        }
        let on_its_file =
            self.compare.as_ref().is_some_and(|c| self.tabs.get(self.active).is_some_and(|b| b.path == c.path));
        self.comparing &= on_its_file;
        let shown = if self.comparing { self.compare.take() } else { None };
        if let Some(mut view) = shown {
            let keys = self.palette.is_none()
                && self.dialog.is_none()
                && self.files_search.is_none()
                && self.branch_picker.is_none();
            let active = self.active;
            let (mut nav, mut close, mut step, mut to_window) = (None, false, None, false);
            // In the colours for reviews, the file being edited included.
            let (ctx, mut colours) = (ui.ctx().clone(), self.review_theme.clone());
            let own = colours.clone();
            theme::within(&own, &ctx, || {
                ui.scope(|ui| {
                    ui.set_style(ctx.global_style());
                    // No fade where the editor scrolls on: it would be in the
                    // colour behind this view and over the differences, on
                    // one side only.
                    ui.spacing_mut().scroll.fade.strength = 0.0;
                    if theme::known(&own).is_some() {
                        // Over the editor's ground, down to its rounded corners.
                        let ground = ui.available_rect_before_wrap();
                        let ground = ground.with_min_y(ground.top() - 2.0).with_max_y(ground.bottom() + 6.0);
                        let round = egui::CornerRadius { nw: 0, ne: 0, sw: 10, se: 10 };
                        ui.painter().rect_filled(ground, round, theme().bg_editor);
                    }
                    if let Some(buf) = self.tabs.get_mut(active) {
                        let action;
                        (action, nav) = compare_sides(ui, &mut view, buf, size, keys, &mut colours, |buf, ctx| {
                            fill_hover(&mut self.hover_jobs, self.db_path.as_ref(), self.root.as_deref(), buf, ctx);
                            fill_blame(&self.tx, buf, ctx);
                            fill_completion(&mut self.complete_jobs, self.db_path.as_ref(), buf, ctx);
                        });
                        match action {
                            compare::Action::None => {}
                            compare::Action::Close => close = true,
                            compare::Action::Move => (close, to_window) = (true, true),
                            compare::Action::File(forward) => step = Some(forward),
                            // Unsaved, like any edit: the tab shows it and ⌘S keeps it.
                            compare::Action::Edited(text) => buf.text = text,
                        }
                    }
                })
            });
            if colours != self.review_theme {
                self.review_theme = colours;
                ctx.request_repaint();
            }
            if to_window {
                self.show_in_window(view);
            } else if !close {
                self.compare = Some(view);
            }
            self.comparing = !close;
            if let Some(forward) = step {
                self.step_change(forward);
            }
            if let Some(nav) = nav {
                self.go(nav);
            }
            return;
        }
        self.find_bar(ui);

        self.pane(ui, self.active, size);
    }

    /// The two halves of a split editor, each with its tabs and its file.
    fn split_ui(&mut self, ui: &mut egui::Ui, other: usize, down: bool) {
        let area = ui.available_rect_before_wrap();
        pinch_text(ui, area, &mut self.code_size);
        let size = (self.code_size * 2.0).round() / 2.0;
        let active = self.active;
        let (a, b) = if down {
            let (a, b) = area.split_top_bottom_at_fraction(0.5);
            (a.with_max_y(a.max.y - 1.0), b.with_min_y(b.min.y + 1.0))
        } else {
            let (a, b) = area.split_left_right_at_fraction(0.5);
            (a.with_max_x(a.max.x - 1.0), b.with_min_x(b.min.x + 1.0))
        };
        let mut did = TabClicks::default();
        let pressed = ui.input(|i| i.pointer.primary_pressed().then(|| i.pointer.interact_pos()).flatten());
        let mut to_other = false;
        for (rect, second) in [(a, false), (b, true)] {
            let i = if self.tabs[active].second == second { active } else { other };
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.set_clip_rect(rect.intersect(ui.clip_rect()));
                self.tab_strip(ui, Some(second), &mut did);
                // Below the tabs, which say themselves what a click does.
                let below = ui.available_rect_before_wrap();
                to_other |= i != active && pressed.is_some_and(|p| below.contains(p));
                if i == active {
                    self.find_bar(ui);
                }
                self.pane(ui, i, size);
            });
        }
        if down {
            ui.painter().hline(area.x_range(), a.max.y + 0.5, (1.0, theme().line));
        } else {
            ui.painter().vline(a.max.x + 0.5, area.y_range(), (1.0, theme().line));
        }
        if to_other && self.active == active {
            self.active = other;
        }
        self.after_tabs(did, ui.ctx());
    }

    /// A link clicked in a Markdown document: a web address opens in the
    /// browser, a path opens the file it names.
    fn follow_link(&mut self, url: &str, ctx: &egui::Context) {
        if url.contains("://") || url.starts_with("mailto:") {
            // A document does not get to start a browser or any other
            // program: the link is copied, to be opened by whoever wants to.
            ctx.copy_text(url.to_string());
            self.push_log(format!("Link copied, not opened: {url}"));
            return;
        }
        let file = url.split('#').next().unwrap_or(url);
        let Some(here) = self.tabs.get(self.active).and_then(|b| b.path.parent().map(Path::to_path_buf)) else {
            return;
        };
        // A document only gets to open files of its own project.
        let within = self.root.clone().unwrap_or_else(|| here.clone());
        match link_target(&within, &here, file) {
            Some(target) if target.is_file() => self.open_file(&target, None),
            Some(_) => {}
            None if file.is_empty() => {}
            None => self.push_log(format!("Link not followed, it leaves the project: {url}")),
        }
    }

    fn find_bar(&mut self, ui: &mut egui::Ui) {
        let Some(bar) = self.find.as_mut() else { return };
        let before = (bar.query.clone(), bar.opts);
        let (mut step, mut close, mut replace_one, mut replace_every) = (None, false, false, false);
        let total = match self.tabs.get(self.active) {
            Some(buf) => {
                let hash = hash_of(&buf.text);
                match &bar.count {
                    Some((q, h, n)) if *q == bar.query && *h == hash => *n,
                    _ => {
                        let n = edit::count(&buf.text, &bar.query, bar.opts);
                        bar.count = Some((bar.query.clone(), hash, n));
                        n
                    }
                }
            }
            None => 0,
        };
        let (enter, shift, esc) =
            ui.input(|i| (i.key_pressed(Key::Enter), i.modifiers.shift, i.key_pressed(Key::Escape)));
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let field = ui.add(
                egui::TextEdit::singleline(&mut bar.query)
                    .desired_width(320.0)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("Find in this file"),
            );
            if bar.focus && focus_selected(ui, &field, &bar.query) {
                bar.focus = false;
            }
            if field.lost_focus() && enter {
                step = Some(!shift);
                field.request_focus();
            }
            if esc && (field.has_focus() || field.lost_focus()) {
                close = true;
            }
            ui.toggle_value(&mut bar.opts.case, "Cc").on_hover_text("Match case");
            ui.toggle_value(&mut bar.opts.words, "W").on_hover_text("Whole words");
            let label = match (bar.query.is_empty(), total) {
                (true, _) => String::new(),
                (false, 0) => "no matches".to_string(),
                (false, 1) => "1 match".to_string(),
                (false, n) => format!("{n} matches"),
            };
            ui.label(RichText::new(label).color(theme().dim).small());
            if ui.small_button("↑").on_hover_text("Previous (⇧Enter)").clicked() {
                step = Some(false);
            }
            if ui.small_button("↓").on_hover_text("Next (Enter)").clicked() {
                step = Some(true);
            }
            if ui.add(egui::Button::new(RichText::new("×").color(theme().dim)).frame(false)).clicked() {
                close = true;
            }
        });
        if let Some(with) = bar.replace.as_mut() {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let field = ui.add(
                    egui::TextEdit::singleline(with)
                        .desired_width(320.0)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("Replace with"),
                );
                if field.lost_focus() && enter {
                    replace_one = true;
                    field.request_focus();
                }
                if esc && (field.has_focus() || field.lost_focus()) {
                    close = true;
                }
                if ui.add_enabled(total > 0, egui::Button::new("Replace")).on_hover_text("Enter").clicked() {
                    replace_one = true;
                }
                if ui.add_enabled(total > 0, egui::Button::new("Replace all")).clicked() {
                    replace_every = true;
                }
            });
        }
        ui.add_space(2.0);
        let changed = self.find.as_ref().is_some_and(|b| (b.query.clone(), b.opts) != before);
        if close {
            self.close_find();
        } else if changed {
            // Search as you type, starting from where the cursor is.
            if let Some(bar) = self.find.as_mut() {
                bar.count = None;
            }
            if let Some(buf) = self.tabs.get_mut(self.active) {
                buf.mark = None;
            }
            self.find_step(true);
        } else if replace_every {
            self.replace_all_in_file();
        } else if replace_one {
            self.replace_current();
        } else if let Some(forward) = step {
            self.find_step(forward);
        }
    }

    fn about_ui(&mut self, ctx: &egui::Context) {
        if !self.show_about {
            return;
        }
        let modal = dialog_box("about").show(ctx, |ui| {
            ui.set_width(560.0);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            ui.add_space(6.0);
            ui.label(RichText::new(APP_NAME).size(22.0).strong());
            ui.label(RichText::new(format!("Version {APP_VERSION}")).color(theme().dim));
            ui.add_space(10.0);
            ui.label(
                "A small, fast editor for Android projects: project tree, code \
                 navigation, search, and build, install and run on a device or emulator.",
            );
            ui.add_space(10.0);
            ui.label(RichText::new("Why use it").strong());
            ui.add_space(2.0);
            for point in [
                "It reads the source files directly, so there is no Gradle sync, no Bazel \
                 query and no build to wait for before you can navigate.",
                "Indexing takes seconds, even on thousands of files, and only changed \
                 files are read again.",
                "Go to declaration, find usages, find implementations and search work \
                 the same whatever builds the project: Gradle, Bazel, Buck or nothing.",
                "It stays light: one native window, no background daemons.",
            ] {
                ui.label(format!("•  {point}"));
                ui.add_space(2.0);
            }
            ui.add_space(2.0);
            ui.label(
                RichText::new(
                    "The trade-off: names are matched from the text, without type inference, \
                     and the Install button currently drives the Gradle wrapper.",
                )
                .color(theme().dim)
                .small(),
            );
            ui.add_space(10.0);
            ui.label(RichText::new("Private and local").strong());
            ui.add_space(2.0);
            for point in [
                "Everything stays on this computer. The app has no network code: no \
                 account, no telemetry, no update checks, and your code is never uploaded.",
                "It reads the project you open and writes only your edits, its index in \
                 the project's .lightdroid folder (hidden from git, safe to delete) and its \
                 window settings.",
                "The only other programs it starts are the project's Gradle wrapper or your \
                 test command when you press Install or Test, adb and the emulator from the \
                 Android SDK, and git to read the committed version of a file you open. \
                 Those use the network as they normally do.",
                "It also starts Finder, Terminal or Android Studio when you choose one \
                 under Open In. It never opens a browser: a web link clicked in a Markdown \
                 file is copied instead.",
            ] {
                ui.label(format!("•  {point}"));
                ui.add_space(2.0);
            }
            ui.add_space(8.0);
            egui::Grid::new("about-facts").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                let mut fact = |name: &str, value: String| {
                    ui.add(egui::Label::new(RichText::new(name).color(theme().dim)).extend());
                    ui.label(value);
                    ui.end_row();
                };
                fact("Built for", format!("{} {}", std::env::consts::OS, std::env::consts::ARCH));
                if let Some(jdk) = android::gradle_java_home() {
                    fact("Gradle JDK", jdk.display().to_string());
                }
                fact("Commands", "lightdroid-ide (this window), lightdroid (command line)".to_string());
                fact("Source", "Open source: every line can be read and built locally".to_string());
                fact("License", "Apache 2.0".to_string());
            });
            ui.add_space(8.0);
            ui.label(RichText::new("Copyright © 2026 Fran Aguilera").color(theme().dim).small());
            ui.label(
                RichText::new("Not affiliated with Google. Android is a trademark of Google LLC.")
                    .color(theme().dim)
                    .small(),
            );
            ui.add_space(10.0);
            ui.vertical_centered(|ui| ui.button("Close").clicked()).inner
        });
        if modal.inner || modal.should_close() {
            self.show_about = false;
        }
    }

    fn palette_ui(&mut self, ctx: &egui::Context) {
        if self.palette.is_none() {
            return;
        }
        self.search_palette();
        let mut chosen: Option<usize> = None;
        let mut close = false;
        let mut go_to_line: Option<(u32, u32)> = None;
        let p = self.palette.as_mut().unwrap();
        let mode = p.mode;
        let (down, up, enter, esc) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Escape),
            )
        });
        if down && p.selected + 1 < p.items.len() {
            p.selected += 1;
        }
        if up {
            p.selected = p.selected.saturating_sub(1);
        }
        if enter {
            match mode {
                PaletteMode::Line => {
                    let mut parts = p.query.trim().split(':');
                    let line = parts.next().and_then(|l| l.trim().parse::<u32>().ok());
                    let col = parts.next().and_then(|c| c.trim().parse::<u32>().ok()).unwrap_or(1);
                    go_to_line = line.map(|l| (l.max(1), col.max(1)));
                    close = true;
                }
                _ if p.stale => p.open_first = true,
                _ if !p.items.is_empty() => chosen = Some(p.selected),
                _ => {}
            }
        }
        if p.open_first && p.pending.is_none() {
            p.open_first = false;
            chosen = (!p.items.is_empty()).then_some(0);
        }
        let slow = p.pending.is_some_and(|since| since.elapsed() >= Palette::SLOW);
        if slow {
            p.show_waiting();
        } else if p.pending.is_some() {
            ctx.request_repaint_after(Palette::SLOW);
        }
        let have_index = self.index.is_some();
        let have_files = !self.files.is_empty();
        let (title, hint, min_chars) = match mode {
            PaletteMode::Symbols => ("Go to class or function", "Class, function or property name", 2),
            PaletteMode::Files => ("Go to file", "File name", 1),
            PaletteMode::All => ("Search everywhere", "File, class, function or property name", 2),
            PaletteMode::Recent => ("Recent files", "Filter by name", 1),
            PaletteMode::Line => ("Go to line", "line or line:column", usize::MAX),
            PaletteMode::Structure => ("File structure", "Filter by name", 1),
            PaletteMode::Tests => ("Go to test or tested class", "Filter by name", 1),
        };
        let needs_index = matches!(mode, PaletteMode::Symbols | PaletteMode::All | PaletteMode::Structure);
        let needs_files = matches!(mode, PaletteMode::Files | PaletteMode::All);
        // Held at the top and as tall whatever is found, so that nothing moves
        // under the eye while typing.
        let id = egui::Id::unique("palette");
        let screen = ctx.content_rect().height();
        let area = egui::Modal::default_area(id).anchor(egui::Align2::CENTER_TOP, [0.0, screen * 0.14]);
        let modal = egui::Modal::new(id).area(area).show(ctx, |ui| {
            ui.set_width(720.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).color(theme().dim).small());
                if slow {
                    ui.add(egui::Spinner::new().size(10.0));
                }
            });
            let edit = ui.add(egui::TextEdit::singleline(&mut p.query).desired_width(f32::INFINITY).hint_text(hint));
            if std::mem::take(&mut p.focus) {
                edit.request_focus();
            }
            ui.add_space(4.0);
            if needs_files && !have_files {
                ui.label(RichText::new("Still listing files").color(theme().dim));
            } else if needs_index && !have_index {
                ui.label(RichText::new("The index is still being built").color(theme().dim));
            }
            if mode == PaletteMode::Line || (p.items.is_empty() && p.query.trim().is_empty()) {
                return;
            }
            // The least height too: the window remembers how small it was with
            // nothing typed, and would keep the list to that.
            let mut height = (screen * 0.86 - 90.0).clamp(80.0, 640.0);
            if mode == PaletteMode::Tests {
                // A few to pick from, all known: no taller than they are.
                height = height.min(p.choices.len() as f32 * 28.0 + 8.0);
            }
            let list = egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height);
            list.auto_shrink(false).show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                let ready = p.pending.is_none() && (!needs_index || have_index) && (!needs_files || have_files);
                if ready && p.items.is_empty() && p.query.trim().chars().count() >= min_chars {
                    ui.label(RichText::new("Nothing found").color(theme().dim));
                }
                let started = Instant::now();
                ui.spacing_mut().item_spacing.y = 1.0;
                for (i, item) in p.items.iter().enumerate() {
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(ui.available_width(), 27.0), egui::Sense::click());
                    if ui.is_rect_visible(rect) {
                        let mut icon = item.icon;
                        if let (None, Some(root)) = (item.pos, &self.root) {
                            if let Some(known) = p.icons.get(&item.rel) {
                                icon = *known;
                            } else if started.elapsed().as_millis() < 6 {
                                icon = tree::file_icon(&root.join(&item.rel));
                                p.icons.insert(item.rel.clone(), icon);
                            } else {
                                // The rest at the next frame.
                                ui.ctx().request_repaint();
                            }
                        }
                        let fill = match () {
                            () if i == p.selected => theme().selection,
                            () if resp.hovered() => theme().row_hover,
                            () => Color32::TRANSPARENT,
                        };
                        ui.painter().rect_filled(rect, 6.0, fill);
                        palette_row(ui, rect, item, icon, &p.query);
                    }
                    resp.widget_info(|| {
                        let kind = egui::Role::ListBoxOption;
                        egui::WidgetInfo::selected(kind, true, i == p.selected, item.title.trim_start())
                    });
                    if resp.clicked() {
                        chosen = Some(i);
                    }
                    if i == p.selected && (down || up) {
                        resp.scroll_to_me(None);
                    }
                }
            });
        });
        if modal.should_close() || esc {
            close = true;
        }
        if let Some(i) = chosen {
            let item = &self.palette.as_ref().unwrap().items[i];
            let (rel, pos) = (item.rel.clone(), item.pos);
            self.open_rel(&rel, pos);
            close = true;
        }
        if let Some(pos) = go_to_line {
            self.record();
            if let Some(buf) = self.tabs.get_mut(self.active) {
                buf.jump = Some(pos);
            }
        }
        if close {
            self.palette = None;
        }
    }

    /// Scripted state for screenshots: `LIGHTDROID_DEMO=usages:Name`, `palette:text`.
    fn demo_hooks(&mut self, ctx: &egui::Context) {
        let elapsed = self.started.elapsed().as_secs_f32();
        if self.demo.is_some() && elapsed > self.demo_from && !self.indexing {
            // Steps separated by `;` run one per frame, in order.
            let mut demo = self.demo.take().unwrap();
            if let Some((first, rest)) = demo.clone().split_once(';') {
                demo = first.to_string();
                self.demo = Some(rest.to_string());
                ctx.request_repaint();
            }
            match demo.split_once(':') {
                Some(("usages", name)) => self.navigate(Nav::Usages(name.to_string())),
                Some(("split", rels)) => {
                    for rel in rels.split('|') {
                        self.open_at(rel);
                    }
                    self.split_tab(self.active, false);
                }
                Some(("impls", name)) => self.navigate(Nav::Implementations(name.to_string())),
                Some(("run", args)) => {
                    self.gradle_args = args.to_string();
                    self.start_run(ctx);
                }
                Some(("palette", q)) => {
                    self.palette = Some(Palette { query: q.to_string(), focus: true, ..Default::default() })
                }
                Some(("everywhere", q)) => {
                    self.palette = Some(Palette {
                        mode: PaletteMode::All,
                        query: q.to_string(),
                        focus: true,
                        ..Default::default()
                    })
                }
                Some(("closefind", _)) => self.clear_found(),
                Some(("files", q)) => {
                    self.palette = Some(Palette {
                        mode: PaletteMode::Files,
                        query: q.to_string(),
                        focus: true,
                        ..Default::default()
                    })
                }
                Some(("open", rel)) => self.open_at(rel),
                // `git:STEP` works the Changes and History window; `git:open`
                // opens it. A step waits until git has answered.
                Some(("git", "open")) => self.open_git(ctx),
                Some(("git", step)) => match &mut self.git {
                    Some(git) if !git.settled() => {
                        self.demo = Some(format!("git:{step};{}", self.demo.take().unwrap_or_default()));
                        self.demo_from = elapsed + 0.2;
                    }
                    Some(git) => match step.strip_prefix("shot:") {
                        Some(path) => git.shot = Some(PathBuf::from(path)),
                        None => git.demo(step),
                    },
                    None => {}
                },
                // `wait:SECONDS` before the next step.
                Some(("wait", seconds)) => self.demo_from = elapsed + seconds.parse().unwrap_or(1.0),
                // Imports a colour scheme file and switches to it.
                Some(("scheme", file)) => {
                    let imported = theme::import(&themes_dir(), Path::new(file));
                    eprintln!("scheme: {imported:?}");
                    if let Ok(key) = imported {
                        theme::select(key, ctx);
                        setup_fonts(ctx, &self.review_theme);
                    }
                }
                Some(("theme", key)) => {
                    theme::select(key, ctx);
                    setup_fonts(ctx, &self.review_theme);
                }
                // `rename:Old>New@LINE:COL` goes as far as the list of places,
                // and prints it. With the place, it starts from the name there.
                Some(("rename", spec)) => {
                    let (names, at) = spec.split_once('@').unwrap_or((spec, ""));
                    if let Some((old, new)) = names.split_once('>') {
                        let place = at.split_once(':').and_then(|(l, c)| Some((l.parse().ok()?, c.parse().ok()?)));
                        if let (Some((line, col)), Some(buf)) = (place, self.tabs.get_mut(self.active)) {
                            buf.jump = Some((line, col));
                            buf.cursor = (char_index(&buf.text, line, col), line, col);
                        }
                        self.ask_rename(old.to_string());
                        if let Some(r) = &mut self.rename {
                            r.new = new.to_string();
                        }
                        let clock = std::time::Instant::now();
                        self.navigate_now(Nav::Rename(old.to_string()));
                        eprintln!("timing | rename lookup {:.1?}", clock.elapsed());
                        if let Some(r) = &self.rename {
                            eprintln!("rename {} -> {} | {}", r.old, r.new, r.note);
                            for (f, on) in r.rows.iter().flatten() {
                                eprintln!(
                                    "  [{}] {}:{}:{} [{}] {}",
                                    if *on { "x" } else { " " },
                                    f.rel,
                                    f.line,
                                    f.col,
                                    f.tag,
                                    f.text
                                );
                            }
                        }
                    }
                }
                // `hover:LINE:COL` shows the card for the name there, and
                // puts the cursor on it.
                Some(("hover", place)) => {
                    let place = place.split_once(':').and_then(|(l, c)| Some((l.parse().ok()?, c.parse().ok()?)));
                    if let (Some((line, col)), Some(buf)) = (place, self.tabs.get_mut(self.active)) {
                        buf.jump = Some((line, col));
                        buf.cursor = (char_index(&buf.text, line, col), line, col);
                        buf.hover.ask = word_range(&buf.text, buf.cursor.0);
                        // How long each part of the editor's work on this
                        // file takes, for measuring on large projects.
                        let clock = std::time::Instant::now();
                        // Waited for here, and kept on screen.
                        if let Some((a, b)) = buf.hover.ask.take() {
                            let file = (buf.rel.as_str(), buf.text.as_str(), buf.syntax);
                            let card = hover_card(self.index.as_ref(), self.root.as_deref(), file, a, b);
                            buf.hover.card = card.map(|card| HoverCard { pinned: true, ..card });
                        }
                        let card = clock.elapsed();
                        let byte = edit::byte_of_char(&buf.text, buf.cursor.0);
                        let clock = std::time::Instant::now();
                        let same = highlight::same_name(&buf.text, buf.syntax, byte).0.len();
                        let (same_took, clock) = (clock.elapsed(), std::time::Instant::now());
                        let job = highlight::highlight(&buf.text, buf.syntax, &FontId::monospace(13.0));
                        eprintln!(
                            "timing | {} lines | card {card:.1?} | same name ({same} places) {same_took:.1?} | colouring ({} spans) {:.1?}",
                            buf.text.lines().count(),
                            job.sections.len(),
                            clock.elapsed()
                        );
                        if let Some(card) = &buf.hover.card {
                            for (line, _) in &card.code {
                                eprintln!("hover | {line}");
                            }
                            for note in &card.notes {
                                eprintln!("hover   {note}");
                            }
                            if let Some(p) = &card.image {
                                eprintln!("hover   picture {} x {}", p.width, p.height);
                            }
                        }
                    }
                }
                Some(("compare", branch)) => {
                    if let Some(buf) = self.tabs.get(self.active) {
                        self.compare_with(&buf.path.clone(), branch);
                    }
                }
                // `comparewindow:PATH` moves it to its window and pictures that.
                Some(("comparewindow", path)) => {
                    if let Some(view) = self.compare.take() {
                        self.comparing = false;
                        self.show_in_window(view);
                    } else if let Some(win) = &mut self.compare_window {
                        win.shot = Some(PathBuf::from(path));
                    }
                }
                Some(("changes", branch)) => self.list_changes(branch),
                Some(("change", i)) => {
                    if let Some(set) = &mut self.changes {
                        set.then_open = i.parse().ok();
                    }
                }
                Some(("branches", q)) => {
                    self.pick_branch();
                    if let Some(p) = &mut self.branch_picker {
                        p.query = q.to_string();
                    }
                }
                Some(("logcat", filter)) => {
                    self.logcat.filter = filter.to_string();
                    self.show_tool(BottomTab::Logcat);
                }
                Some(("log", line)) => {
                    self.show_tool(BottomTab::Build);
                    self.on_log(line.to_string());
                }
                Some(("zoom", v)) => self.code_size = v.parse().unwrap_or(DEFAULT_CODE_SIZE),
                Some(("text", q)) => {
                    self.start_text_search(FilesSearch { query: q.to_string(), ..Default::default() }, ctx)
                }
                // `replace:FIND:WITH` runs Replace in Files as far as the review step.
                Some(("replace", spec)) => {
                    let (find, with) = spec.split_once(':').unwrap_or((spec, ""));
                    let spec =
                        FilesSearch { query: find.to_string(), replace: Some(with.to_string()), ..Default::default() };
                    self.start_text_search(spec, ctx);
                }
                Some(("live", q)) => {
                    self.open_files_search(ctx, false, None);
                    if let Some(f) = &mut self.files_search {
                        f.query = q.to_string();
                    }
                }
                Some(("findfiles", q)) => {
                    self.open_files_search(ctx, true, None);
                    if let Some(f) = &mut self.files_search {
                        f.query = q.to_string();
                    }
                }
                Some(("new", name)) => {
                    let dir = self.tabs.get(self.active).and_then(|b| b.path.parent().map(Path::to_path_buf));
                    if let Some(dir) = dir {
                        self.dialog = Some(Dialog::New {
                            kind: NewKind::KotlinDataClass,
                            dir,
                            name: name.to_string(),
                            focus: true,
                            error: String::new(),
                        });
                    }
                }
                Some(("replacebar", q)) => {
                    self.find = Some(FindBar {
                        query: q.to_string(),
                        replace: Some(String::new()),
                        focus: true,
                        ..Default::default()
                    });
                    self.find_step(true);
                }
                Some(("find", q)) => {
                    self.find = Some(FindBar { query: q.to_string(), focus: true, ..Default::default() });
                    self.find_step(true);
                }
                Some(("structure", _)) => self.open_palette(PaletteMode::Structure),
                Some(("gotest", _)) => self.go_to_test(),
                Some(("createtest", _)) => {
                    if let Some(Dialog::NewTest { test, .. }) = self.dialog.take() {
                        eprintln!("create test: {:?}", self.create_test(&test, ctx));
                    }
                }
                Some(("move", _)) => self.move_tab(self.active),
                Some(("projects", _)) => {
                    egui::Popup::open_id(ctx, project_menu_id());
                    self.refresh_projects();
                }
                Some(("project", dir)) => self.open_project(Path::new(dir), ctx),
                Some(("about", _)) => self.show_about = true,
                Some(("settings", rel)) => {
                    self.open_rel(rel, None);
                    self.show_settings = true;
                }
                Some(("test", rel)) => {
                    self.open_rel(rel, None);
                    eprintln!("test command: {:?}", self.test_command());
                    self.start_tests(ctx);
                }
                Some(("reviewtheme", key)) => self.review_theme = key.to_string(),
                // Lines `A-B` selected and changed: comment, duplicate or delete.
                Some(("lines", what)) => {
                    let (op, range) = what.split_once('@').unwrap_or((what, ""));
                    let range = range.split_once('-').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
                    if let (Some(range), Some(buf)) = (range, self.tabs.get_mut(self.active)) {
                        buf.kept = edit::range_of_lines(&buf.text, range).unwrap_or_default();
                    }
                    self.edit_line(match op {
                        "duplicate" => LineOp::Duplicate,
                        "delete" => LineOp::Delete,
                        _ => LineOp::Comment,
                    });
                }
                // Part of the build output, selected.
                Some(("selectlog", _)) => {
                    let first = self.log_dropped;
                    self.log_selection = console::Selection::between((first, 4), (first + 2, 9));
                }
                // As the tree's menu does, for a file or a folder of tests.
                Some(("testsin", rel)) => {
                    if let Some(path) = self.root.as_ref().map(|root| root.join(rel)) {
                        self.start_tests_in(&path, ctx);
                    }
                }
                // The file operations themselves, without their dialogs.
                Some(("do", what)) => {
                    let active = self.tabs.get(self.active).map(|b| b.path.clone());
                    let dir = active.as_ref().and_then(|p| p.parent().map(Path::to_path_buf));
                    let result = match (what.split_once(':'), active, dir) {
                        (Some(("new", name)), _, Some(dir)) => {
                            self.create_new(NewKind::KotlinDataClass, &dir, name, ctx)
                        }
                        (Some(("package", name)), _, Some(dir)) => self.create_new(NewKind::Directory, &dir, name, ctx),
                        (Some(("rename", name)), Some(path), _) => {
                            let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
                            self.rename_path(&path, name, Some(&stem), ctx)
                        }
                        (Some(("replace", spec)), ..) => {
                            let (find, with) = spec.split_once(':').unwrap_or((spec, ""));
                            let spec = FilesSearch {
                                query: find.to_string(),
                                replace: Some(with.to_string()),
                                opts: edit::Opts { case: true, words: true },
                                ..Default::default()
                            };
                            self.replace_in_files(&spec, ctx);
                            Ok(())
                        }
                        _ => Err("unknown".to_string()),
                    };
                    eprintln!("{what}: {result:?} | {}", self.find_title);
                }
                // `enter:theme().line:COL` puts the cursor there and presses Enter.
                Some(("enter", at)) => {
                    let (line, col) = at.split_once(':').unwrap_or((at, "1"));
                    if let Some(buf) = self.tabs.get_mut(self.active) {
                        buf.jump = Some((line.parse().unwrap_or(1), col.parse().unwrap_or(1)));
                        self.demo_enter = Some(elapsed + 0.6);
                    }
                }
                // `type:LINE:COL:text` puts the cursor there and types the text;
                // `press:Down|Up|Tab|Enter|Escape` presses that key after it.
                Some(("type", spec)) => {
                    let mut parts = spec.splitn(3, ':');
                    let line = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
                    let col = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
                    if let Some(buf) = self.tabs.get_mut(self.active) {
                        buf.jump = Some((line, col));
                        let text = parts.next().unwrap_or("").to_string();
                        self.demo_keys.push((elapsed + 0.6, egui::Event::Text(text)));
                    }
                }
                Some(("press", name)) => {
                    let last = self.demo_keys.last().map_or(elapsed, |(at, _)| *at);
                    if let Some(key) = Key::from_name(name) {
                        let (physical_key, pressed, repeat, modifiers) = (None, true, false, Modifiers::NONE);
                        let event = egui::Event::Key { key, physical_key, pressed, repeat, modifiers };
                        self.demo_keys.push((last + 0.5, event));
                    }
                }
                // `at:theme().line:COL:decl|usages` acts on the open file as the keys
                // would, and prints what the Find panel then lists.
                Some(("at", spec)) => {
                    let mut parts = spec.split(':');
                    let line = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
                    let col = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
                    let usages = parts.next() == Some("usages");
                    if let Some(buf) = self.tabs.get_mut(self.active) {
                        buf.jump = Some((line, col));
                        buf.cursor = (char_index(&buf.text, line, col), line, col);
                        if let Some(word) = word_at(&buf.text, buf.cursor.0) {
                            self.find_title.clear();
                            self.navigate_now(if usages { Nav::Usages(word) } else { Nav::Definition(word) });
                            let at = self.tabs.get(self.active).map(|b| (b.rel.clone(), b.jump));
                            let said = self.tabs.get(self.active).and_then(|b| b.note.as_ref()).map(|n| n.0.as_str());
                            eprintln!("{} | now at {at:?} | note {said:?}", self.find_title);
                            for r in &self.find_rows {
                                eprintln!("  {}:{} [{}] {}", r.rel, r.line, r.tag, r.text);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(dir) = self.record.clone() {
            ctx.request_repaint();
            let until = std::env::var("LIGHTDROID_SHOT_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(10.0);
            if elapsed > until {
                self.record = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if elapsed >= self.record_next {
                self.record_next = elapsed + 1.0 / 15.0;
                let path = dir.join(format!("{:06}.png", (elapsed * 1000.0) as u32));
                ctx.request_screenshot(move |image| {
                    let (raw, width, height) = (image.as_raw().to_vec(), image.width(), image.height());
                    // Encoded off the UI thread, so the recording does not slow what it shows.
                    std::thread::spawn(move || {
                        let _ = image::save_buffer(&path, &raw, width as u32, height as u32, image::ColorType::Rgba8);
                    });
                });
            }
        }
        if self.shot.is_some() {
            ctx.request_repaint();
            let at = std::env::var("LIGHTDROID_SHOT_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(4.0);
            if elapsed > at {
                let path = self.shot.take().unwrap();
                let ctx2 = ctx.clone();
                ctx.request_screenshot(move |image| {
                    let _ = image::save_buffer(
                        &path,
                        image.as_raw(),
                        image.width() as u32,
                        image.height() as u32,
                        image::ColorType::Rgba8,
                    );
                    ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
                });
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.name_window(&ctx);
        if self.demo_enter.is_some_and(|at| self.started.elapsed().as_secs_f32() > at) {
            self.demo_enter = None;
            ctx.input_mut(|i| {
                i.events.push(egui::Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
            });
        }
        let now = self.started.elapsed().as_secs_f32();
        // One a frame, as from a keyboard.
        if self.demo_keys.first().is_some_and(|(at, _)| now > *at) {
            let (_, event) = self.demo_keys.remove(0);
            ctx.input_mut(|i| i.events.push(event));
            ctx.request_repaint();
        }
        if self.review_font != self.review_theme {
            self.review_font = self.review_theme.clone();
            setup_fonts(&ctx, &self.review_font);
            theme::fonts_changed();
        }
        testrun::ENABLED.store(self.tests_enabled, std::sync::atomic::Ordering::Relaxed);
        self.poll(&ctx);
        self.watch_devices_keenly(&ctx);
        // Changes made by other programs, once they have settled for a moment.
        if let Some(at) = self.fs_changed_at {
            let wait = std::time::Duration::from_millis(400).saturating_sub(at.elapsed());
            if wait.is_zero() {
                self.fs_changed_at = None;
                self.fs_pending.store(false, std::sync::atomic::Ordering::Relaxed);
                self.sync_with_disk(&ctx);
            } else {
                ctx.request_repaint_after(wait);
            }
        }
        // Like IntelliJ: save when you switch away, and pick up what other
        // tools did (a revert, a checkout, a deleted file) when you come back.
        let focused = ctx.input(|i| i.focused);
        if focused != self.was_focused && !self.scripted {
            self.was_focused = focused;
            if focused {
                self.sync_with_disk(&ctx);
            } else {
                let mut saved = false;
                for buf in &mut self.tabs {
                    saved |= matches!(buf.save(), Ok(true));
                }
                if saved {
                    self.start_index(&ctx);
                }
            }
        }
        while let Some(id) = self.menu.as_ref().and_then(|m| m.poll()) {
            match id.as_str() {
                crate::menu::ABOUT => self.show_about = true,
                crate::menu::SETTINGS => self.show_settings = true,
                crate::menu::OPEN => {
                    if let Some(dir) = rfd::FileDialog::new().set_title("Open Project").pick_folder() {
                        self.open_project(&dir, &ctx);
                    }
                }
                crate::menu::QUIT => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                other => self.menu_action(other, &ctx),
            }
        }
        if self.palette.is_none() && self.files_search.is_none() && self.dialog.is_none() {
            self.shortcuts(&ctx);
        } else if self.dialog.is_none() {
            self.switch_search(&ctx);
        }
        // Most recently used files, newest first, for ⌘E.
        if let Some(rel) = self.tabs.get(self.active).map(|b| b.rel.clone()) {
            if self.recent.first() != Some(&rel) {
                self.recent.retain(|r| r != &rel);
                self.recent.insert(0, rel);
                self.recent.truncate(50);
            }
        }
        // The toolbar and status bar sit on the window itself; the project,
        // the editor and the tools are separate rounded surfaces on it.
        let margin = |left, right, top, bottom| egui::Margin { left, right, top, bottom };
        let back = egui::Frame::new().fill(theme().bg_window);
        let bar = back.inner_margin(egui::Margin::symmetric(6, 5));
        // macOS puts its buttons back whenever it lays the window out: every
        // frame says again that they are in the middle of the toolbar.
        frame.set_traffic_lights_position(&ctx, egui::Rangef::new(0.0, TOOLBAR), 14.0);
        egui::Panel::top("toolbar")
            .frame(back.inner_margin(margin(GAP, GAP, 0, 0)))
            .exact_size(TOOLBAR)
            .show_separator_line(false)
            .show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status").frame(bar).show_separator_line(false).show(ui, |ui| self.status_bar(ui));
        if self.bottom == BottomTab::Find && !self.has_found() {
            self.bottom = BottomTab::Build;
        }
        egui::Panel::left("strip")
            .frame(back)
            .show_separator_line(false)
            .resizable(false)
            .exact_size(STRIP)
            .show(ui, |ui| self.strip(ui));
        // The strip may just have opened or closed one of them.
        let (project, tools) = (self.show_project, self.show_bottom);
        if project {
            egui::Panel::left("project")
                .frame(back)
                .show_separator_line(false)
                .resizable(true)
                .default_size(300.0)
                .min_size(140.0)
                .show(ui, |ui| {
                    surface(ui, theme().bg_panel, margin(0, GAP / 2, 0, 0), margin(4, 4, 8, 6), |ui| {
                        self.project_panel(ui)
                    })
                });
        }
        self.sync_logcat(ui.ctx());
        let left = if project { GAP / 2 } else { 0 };
        if tools {
            egui::Panel::bottom("tools")
                .frame(back)
                .show_separator_line(false)
                .resizable(true)
                .default_size(230.0)
                .min_size(60.0)
                .show(ui, |ui| {
                    surface(ui, theme().bg_panel, margin(left, GAP, GAP / 2, 0), margin(4, 4, 6, 4), |ui| {
                        self.bottom_panel(ui)
                    })
                });
        }
        egui::CentralPanel::default().frame(back).show(ui, |ui| {
            let below = if tools { GAP / 2 } else { 0 };
            surface(ui, theme().bg_editor, margin(left, GAP, 0, below), margin(0, 0, 6, 6), |ui| self.editor_panel(ui))
        });
        self.palette_ui(&ctx);
        self.about_ui(&ctx);
        self.settings_ui(&ctx);
        self.files_search_ui(&ctx);
        self.dialog_ui(&ctx);
        self.branch_picker_ui(&ctx);
        self.rename_ui(&ctx);
        self.git_ui(&ctx);
        self.compare_window_ui(&ctx);
        self.demo_hooks(&ctx);
    }

    fn auto_save_interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(if self.save_soon && !self.scripted { 1 } else { 30 })
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.scripted {
            return;
        }
        self.save_soon = false;
        // The project to open next time is that of the last window to save.
        if let Some(root) = &self.root {
            storage.set_string("root", root.to_string_lossy().to_string());
        }
        self.remember_install_task();
        let disk = settings_on_disk();
        self.take_projects(disk.get("projects").map(String::as_str));
        let mut ours = self.settings();
        for (key, now) in &disk {
            // A window's place, say, that only another one has set.
            if let Some(key) = PLACES.iter().find(|k| *k == key && !ours.iter().any(|(o, _)| o == *k)) {
                ours.push((key, now.clone()));
            }
        }
        for (key, value) in ours {
            let (last, now) = (self.settled.get(key).map(String::as_str), disk.get(key).map(String::as_str));
            let written = match key {
                "projects" => value.clone(),
                "install_tasks" | "library_versions" => shared::lines(&value, last, now, 1),
                "task_aliases" => shared::lines(&value, last, now, 2),
                _ => shared::value(&value, last, now),
            };
            storage.set_string(key, written);
            self.settled.insert(key, value);
        }
        // Edits are kept on quit, as in IntelliJ.
        for buf in &mut self.tabs {
            let _ = buf.save();
        }
    }
}

/// The heading of a file's hits in the Find panel: its name, where it is, and
/// how many lines matched.
fn find_heading(rel: &str, hits: usize, font: &FontId) -> egui::text::LayoutJob {
    let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    let plain = FontId::proportional(font.size);
    let mut job = egui::text::LayoutJob::default();
    job.append(name, 4.0, egui::TextFormat::simple(plain.clone(), theme().strong));
    job.append(dir, 10.0, egui::TextFormat::simple(plain.clone(), theme().dim));
    let count = if hits == 1 { "1 result".to_string() } else { format!("{hits} results") };
    job.append(&count, 10.0, egui::TextFormat::simple(plain, theme().dim));
    job
}

/// One hit in the Find panel: its line number, what kind of use it is where
/// that says something, and the line in the editor's colours with what was
/// looked for lit up.
fn find_line(row: &FindRow, digits: usize, needle: &str, font: &FontId) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.append(&format!("{:>digits$}", row.line), 22.0, egui::TextFormat::simple(font.clone(), theme().line_number));
    // "name" is every plain use, and "import" is there to read in the line.
    if !row.tag.is_empty() && row.tag != "name" && !row.text.trim_start().starts_with(&row.tag) {
        job.append(&row.tag, 14.0, egui::TextFormat::simple(font.clone(), theme().dim));
    }
    append_code(&mut job, &row.text, Syntax::from_path(Path::new(&row.rel)), font, needle, 14.0);
    job
}

/// Adds a line of code to `job` in the colours it has in the editor, with
/// every `needle` in it lit up. `lead` is the gap before it.
fn append_code(job: &mut egui::text::LayoutJob, text: &str, syntax: Syntax, font: &FontId, needle: &str, lead: f32) {
    use egui::text::{ByteIndex, LayoutSection};
    // ASCII lower case keeps every byte where it was.
    let (hay, needle) = (text.to_ascii_lowercase(), needle.to_ascii_lowercase());
    let (mut marks, mut at) = (Vec::new(), 0);
    while !needle.is_empty() {
        let Some(found) = hay[at..].find(&needle).map(|p| p + at) else { break };
        marks.push(found..found + needle.len());
        at = found + needle.len();
    }
    let coloured = highlight::highlight(text, syntax, font);
    let base = job.text.len();
    job.text.push_str(text);
    let mut lead = lead;
    for section in &coloured.sections {
        let (mut from, end) = (section.byte_range.start.0, section.byte_range.end.0);
        while from < end {
            // Cut the section where a match starts or ends inside it.
            let (to, lit) = match marks.iter().find(|m| m.end > from) {
                Some(m) if m.start <= from => (m.end.min(end), true),
                Some(m) if m.start < end => (m.start, false),
                _ => (end, false),
            };
            let mut format = section.format.clone();
            format.line_height = None;
            if lit {
                format.background = theme().bg_match;
                format.color = theme().strong;
            }
            job.sections.push(LayoutSection {
                leading_space: std::mem::take(&mut lead),
                byte_range: ByteIndex(base + from)..ByteIndex(base + to),
                format,
                ..section.clone()
            });
            from = to;
        }
    }
}

/// Puts the keyboard in a search field with what it holds selected, so that
/// typing or pasting replaces the suggestion instead of adding to it.
///
/// Returns true once done: the field first has to take the keyboard, which
/// places the cursor, and only then can the selection be set.
fn focus_selected(ui: &egui::Ui, field: &egui::Response, text: &str) -> bool {
    // A window in the background gives no field the keyboard: wait for it
    // there without redrawing.
    if ui.input(|i| i.focused) {
        ui.ctx().request_repaint();
    }
    if !field.has_focus() {
        field.request_focus();
        return false;
    }
    let mut state = egui::TextEdit::load_state(ui.ctx(), field.id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()))));
    state.store(ui.ctx(), field.id);
    true
}

/// Brackets and quotes typed in the editor come with their closing half, a
/// closing one typed in front of itself steps over it, and Backspace takes an
/// empty pair away together. Only with nothing selected: typing over a
/// selection is left to the editor.
fn type_pairs(ui: &egui::Ui, id: egui::Id, text: &mut String, jump: &mut Option<(u32, u32)>, recenter: &mut bool) {
    if !ui.memory(|m| m.has_focus(id)) {
        return;
    }
    let Some(range) = egui::TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range()) else { return };
    if range.primary.index != range.secondary.index {
        return;
    }
    let at_char = usize::from(range.primary.index);
    let at = edit::byte_of_char(text, at_char);
    // One key a frame; pasted or dictated text is longer and goes straight in.
    let typed = ui.input(|i| {
        let mut keys =
            i.events.iter().filter(|e| matches!(e, egui::Event::Text(_) | egui::Event::Key { pressed: true, .. }));
        match (keys.next(), keys.next()) {
            (Some(egui::Event::Text(t)), None) if t.chars().count() == 1 => t.chars().next(),
            _ => None,
        }
    });
    if let Some((insert, step)) = typed.and_then(|ch| edit::auto_pair(text, at, ch)) {
        ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
        text.insert_str(at, insert);
        *jump = Some(line_col(text, at_char + step));
        *recenter = false;
    } else if edit::empty_pair(text, at) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace)) {
        let open = text[..at].chars().next_back().map_or(0, char::len_utf8);
        let close = text[at..].chars().next().map_or(0, char::len_utf8);
        text.replace_range(at - open..at + close, "");
        *jump = Some(line_col(text, at_char - 1));
        *recenter = false;
    }
}

fn show_buffer(ui: &mut egui::Ui, buf: &mut Buffer, size: f32) -> Option<Nav> {
    let font = highlight::code_font(size);
    let line_count = buf.text.bytes().filter(|b| *b == b'\n').count() + 1;
    let blame_w = if buf.blame.on { size * 0.62 * 24.0 } else { 0.0 };
    let gutter_w = line_count.to_string().len().max(3) as f32 * size * 0.62 + 50.0 + blame_w;
    let mut nav = None;
    let Buffer {
        text,
        galley,
        syntax,
        jump,
        select,
        mark,
        recenter,
        to_top,
        cursor,
        id,
        base,
        changes,
        blame,
        bands,
        typing,
        view,
        scroll_to,
        same,
        hover,
        complete,
        problems,
        note,
        kept,
        ..
    } = buf;
    let bands = std::mem::take(bands);
    let (id, syntax) = (*id, *syntax);

    // The keys that belong to the list of suggestions while it is open.
    let typed_now = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_))));
    let erased = ui.input(|i| i.key_pressed(Key::Backspace));
    let mut ask_now = false;
    if ui.memory(|m| m.has_focus(id)) {
        let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        match complete.list.as_mut().filter(|l| !l.items.is_empty()) {
            Some(list) => {
                let rows = list.items.len();
                if pressed(Key::ArrowDown) {
                    (list.chosen, list.moved) = ((list.chosen + 1) % rows, true);
                } else if pressed(Key::ArrowUp) {
                    (list.chosen, list.moved) = ((list.chosen + rows - 1) % rows, true);
                } else if pressed(Key::Escape) {
                    complete.list = None;
                } else if pressed(Key::Tab) || pressed(Key::Enter) {
                    let list = complete.list.take().unwrap();
                    if let Some((to, scroll)) = accept_suggestion(&list, list.chosen, text, syntax, *view) {
                        (*jump, *recenter, *mark) = (Some(to), false, None);
                        *scroll_to = scroll.or(*scroll_to);
                    }
                }
            }
            None => ask_now = ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Space)),
        }
    }

    // Enter keeps the indentation of the line it leaves.
    if ui.memory(|m| m.has_focus(id)) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
        let state = egui::TextEdit::load_state(ui.ctx(), id);
        if let Some(range) = state.and_then(|s| s.cursor.char_range()) {
            let (p, q) = (usize::from(range.primary.index), usize::from(range.secondary.index));
            let (a, b) = (p.min(q), p.max(q));
            let (s, e) = (edit::byte_of_char(text, a), edit::byte_of_char(text, b));
            let (insert, closing, e) = enter_edit(text, syntax, s, e);
            text.replace_range(s..e, &format!("{insert}{closing}"));
            // The cursor goes after the indentation, scrolled into view.
            *jump = Some(line_col(text, a + insert.chars().count()));
            *recenter = false;
            *mark = None;
        }
    }
    // Tab and ⇧Tab go by the file's own step.
    if ui.memory(|m| m.has_focus(id)) {
        let (back, tab) = ui.input_mut(|i| {
            let back = i.consume_key(Modifiers::SHIFT, Key::Tab);
            (back, back || i.consume_key(Modifiers::NONE, Key::Tab))
        });
        let range = egui::TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range());
        if let Some(range) = range.filter(|_| tab) {
            let (p, q) = (usize::from(range.primary.index), usize::from(range.secondary.index));
            let step = format::indent_step(text, syntax);
            if let Some((new, (from, to))) = edit::tab(text, (p.min(q), p.max(q)), back, &step) {
                *text = new;
                if from < to {
                    *select = Some((from, to));
                } else {
                    *jump = Some(line_col(text, from));
                }
                *recenter = false;
                *mark = None;
            }
        }
    }
    type_pairs(ui, id, text, jump, recenter);

    let text_hash = hash_of(text);
    if changes.as_ref().is_none_or(|(h, _)| *h != text_hash) {
        let marks = base.as_deref().map(|b| edit::line_changes(b, text)).unwrap_or_default();
        *changes = Some((text_hash, marks));
    }

    let mut area = egui::ScrollArea::both().id_salt(id).auto_shrink(false);
    if let Some(to) = scroll_to.take() {
        area = area.vertical_scroll_offset(to);
    }
    let scrolled = area.show(ui, |ui| {
        // A short file still takes clicks all the way down.
        let tall = ui.available_height().floor() - 1.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (gutter, _) = ui.allocate_exact_size(egui::vec2(gutter_w, 1.0), Sense::hover());
            // Reserved now so these are drawn under the text.
            let under = ui.painter().add(egui::Shape::Noop);
            let line_band = ui.painter().add(egui::Shape::Noop);
            let same_band = ui.painter().add(egui::Shape::Noop);
            let match_band = ui.painter().add(egui::Shape::Noop);
            let typing_now = *typing;
            let mut layouter = |ui: &egui::Ui, text: &dyn TextBuffer, _wrap: f32| {
                let unfinished =
                    typing_now.map_or(0, |(start, _)| (start as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
                let hash = hash_of(text.as_str())
                    ^ u64::from(size.to_bits())
                    ^ (theme::generation() << 40)
                    ^ hash_of(theme().key)
                    ^ unfinished;
                if let Some((h, g)) = galley.as_ref() {
                    if *h == hash {
                        return g.clone();
                    }
                }
                let mut job = highlight::highlight(text.as_str(), syntax, &font);
                if let Some((start, _)) = typing_now {
                    highlight::unfinished(&mut job, start);
                }
                job.wrap.max_width = f32::INFINITY;
                let g = ui.fonts_mut(|f| f.layout_job(job));
                *galley = Some((hash, g.clone()));
                g
            };
            // Just short of the edge: rounded up to it, the text would be a
            // hair too wide and bring up a scroll bar with nothing to scroll.
            // Lines longer than this still take the width they need.
            let across = ui.available_width().floor() - 1.0;
            let out = egui::TextEdit::multiline(text)
                .id(id)
                .code_editor()
                .frame(egui::Frame::NONE)
                .desired_width(across)
                .desired_rows(1)
                .min_size(egui::vec2(0.0, tall))
                .lock_focus(true)
                .layouter(&mut layouter)
                .show(ui);

            let rows = out.galley.rows.len().max(1);
            let row_h = out.galley.size().y / rows as f32;
            let top = out.galley_pos.y;
            (view.0, view.1) = (top, row_h);
            if !bands.is_empty() {
                let across = ui.clip_rect().x_range();
                let shapes = bands
                    .iter()
                    .map(|(lines, tint)| {
                        let (from, to) = (top + lines.start as f32 * row_h, top + lines.end as f32 * row_h);
                        // Lines this side lacks: a thin mark where they would be.
                        let (from, to) = if lines.is_empty() { (from - 1.0, from + 1.0) } else { (from, to) };
                        egui::Shape::rect_filled(egui::Rect::from_x_y_ranges(across, from..=to), 0.0, *tint)
                    })
                    .collect();
                ui.painter().set(under, egui::Shape::Vec(shapes));
            }
            if out.response.response.changed() {
                // Offsets of the find match no longer line up.
                *mark = None;
            }

            if let Some(range) = out.cursor_range {
                let index = usize::from(range.primary.index);
                if index != cursor.0 || cursor.1 == 0 {
                    let (line, col) = line_col(text, index);
                    *cursor = (index, line, col);
                }
            }

            let clip = ui.clip_rect();
            if out.response.response.has_focus() || out.cursor_range.is_some() {
                let y = top + cursor.1.saturating_sub(1) as f32 * row_h;
                let band = egui::Rect::from_min_max(egui::pos2(clip.left(), y), egui::pos2(clip.right(), y + row_h));
                ui.painter().set(line_band, egui::Shape::rect_filled(band, 0.0, theme().bg_current_line));
            }
            if let Some((a, b)) = *mark {
                let from = out.galley.pos_from_cursor(CCursor::new(a));
                let to = out.galley.pos_from_cursor(CCursor::new(b));
                let rect = egui::Rect::from_min_max(
                    out.galley_pos + from.min.to_vec2(),
                    out.galley_pos + egui::vec2(to.min.x, from.max.y),
                );
                ui.painter().set(match_band, egui::Shape::rect_filled(rect, 2.0, theme().bg_match));
            }

            let edited = out.response.response.changed();
            // A name half typed after a dot is no property yet.
            let caret = out.cursor_range.filter(|r| r.primary.index == r.secondary.index).map(|r| r.primary.index.0);
            let was = *typing;
            *typing = match caret {
                Some(at) if edited && (typed_now || erased) => {
                    complete::typed(text, syntax, edit::byte_of_char(text, at))
                        .filter(|t| t.after_dot && !t.range.is_empty())
                        .map(|t| (t.range.start, at))
                }
                Some(at) => typing.filter(|(_, c)| *c == at),
                None => None,
            };
            if *typing != was {
                ui.ctx().request_repaint();
            }
            let word_rect = |a: usize, b: usize| {
                let from = out.galley.pos_from_cursor(CCursor::new(a));
                let to = out.galley.pos_from_cursor(CCursor::new(b));
                egui::Rect::from_min_max(
                    out.galley_pos + from.min.to_vec2(),
                    out.galley_pos + egui::vec2(to.min.x, from.max.y),
                )
            };
            // The other places that mean the name the cursor is on.
            let caret = out
                .cursor_range
                .filter(|r| r.primary.index == r.secondary.index && !edited)
                .map(|r| usize::from(r.primary.index));
            match caret {
                Some(at) => {
                    if same.as_ref().is_none_or(|(h, c, ..)| (*h, *c) != (text_hash, at)) {
                        let byte = edit::byte_of_char(text, at);
                        let (found, _) = highlight::same_name(text, syntax, byte);
                        let pair = highlight::bracket_pair(text, syntax, byte).map(|(a, b)| {
                            let a_char = text[..a].chars().count();
                            (a_char, a_char + text[a..b].chars().count())
                        });
                        *same = Some((text_hash, at, char_ranges(text, &found), pair));
                    }
                    let (places, pair) = same.as_ref().map(|(_, _, p, b)| (p.as_slice(), *b)).unwrap_or_default();
                    let tint = theme().selection.gamma_multiply(0.55);
                    let mut shapes: Vec<egui::Shape> = places
                        .iter()
                        .take(if places.len() > 1 { 2000 } else { 0 })
                        .map(|&(a, b)| word_rect(a, b))
                        .filter(|r| clip.intersects(*r))
                        .map(|r| egui::Shape::rect_filled(r.expand2(egui::vec2(1.0, 0.0)), 2.0, tint))
                        .collect();
                    // The bracket at the cursor and the one it closes or opens.
                    for at in pair.into_iter().flat_map(|(a, b)| [a, b]) {
                        let r = word_rect(at, at + 1);
                        if clip.intersects(r) {
                            shapes.push(egui::Shape::rect_filled(r, 2.0, theme().selection));
                        }
                    }
                    ui.painter().set(same_band, egui::Shape::Vec(shapes));
                }
                None => *same = None,
            }

            // A card for the name the pointer rests on.
            let (pointer, pressed, still) =
                ui.input(|i| (i.pointer.hover_pos(), i.pointer.any_down(), i.pointer.time_since_last_movement()));

            // Red underlines: what the last build said, and where the text
            // is not valid syntax once it has been left alone for a moment.
            let now = ui.input(|i| i.time);
            if problems.seen.0 != text_hash {
                // A file just opened has not been typed in: no wait.
                let since = if problems.seen.0 == 0 { now - SYNTAX_PAUSE } else { now };
                problems.seen = (text_hash, since);
            }
            if problems.built.as_ref().is_none_or(|(h, _)| *h != text_hash) {
                problems.built = Some((text_hash, underlines(text, problems::build_marks(text, &problems.build))));
            }
            let rested = now - problems.seen.1;
            if problems.syntax.as_ref().is_none_or(|(h, _)| *h != text_hash) {
                if rested >= SYNTAX_PAUSE {
                    let believed = problems.believed == Some(true);
                    // The committed version, once it is known to be sound.
                    let base = base.as_deref().filter(|_| believed);
                    let marks = problems::syntax_marks(text, syntax, believed, base);
                    problems.syntax = Some((text_hash, underlines(text, marks)));
                } else {
                    problems.syntax = None;
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(SYNTAX_PAUSE - rested + 0.02));
                }
            }
            let marked = || marks_of(&problems.built).iter().chain(marks_of(&problems.syntax));
            let mut said: Option<(egui::Rect, &str)> = None;
            for mark in marked() {
                let rect = word_rect(mark.range.0, mark.range.1);
                if !clip.intersects(rect) {
                    continue;
                }
                squiggle(ui.painter(), rect, theme().red);
                if said.is_none() && pointer.is_some_and(|p| rect.expand(2.0).contains(p)) && !pressed {
                    said = Some((rect, &mark.message));
                }
            }
            if let Some((rect, message)) = said.filter(|_| out.response.response.hovered()) {
                egui::Area::new(id.with("problem"))
                    .order(egui::Order::Tooltip)
                    .fixed_pos(rect.left_bottom() + egui::vec2(0.0, 4.0))
                    .interactable(false)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.set_max_width(520.0);
                            ui.label(RichText::new(message).color(theme().red).size(size * 0.9));
                        });
                    });
            }
            let on_problem = said.is_some();
            let marked_lines: Vec<usize> = marked().map(|m| m.line).collect();

            let over = pointer
                .filter(|p| out.response.response.hovered() && !pressed && !edited && !on_problem && clip.contains(*p))
                .and_then(|p| {
                    let at = usize::from(out.galley.cursor_from_pos(p - out.galley_pos).index);
                    let (a, b) = word_range(text, at)?;
                    word_rect(a, b).expand(1.0).contains(p).then_some((a, b))
                });
            if edited
                || hover.card.as_ref().is_some_and(|c| c.hash != text_hash || (!c.pinned && Some(c.range) != over))
            {
                hover.card = None;
            }
            match over {
                Some(word) if hover.card.is_none() && hover.none != Some(word) => {
                    const REST: f32 = 0.45;
                    if still >= REST {
                        hover.ask = Some(word);
                    } else {
                        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32(REST - still + 0.02));
                    }
                }
                None => hover.none = None,
                _ => {}
            }
            if let Some(card) = &hover.card {
                let under = word_rect(card.range.0, card.range.1).left_bottom() + egui::vec2(0.0, 4.0);
                egui::Area::new(id.with("hover"))
                    .order(egui::Order::Tooltip)
                    .fixed_pos(under)
                    .interactable(false)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                            if let Some(picture) = &card.image {
                                let texture =
                                    card.texture.get_or_init(|| texture_of(ui.ctx(), "hover drawable", picture));
                                show_picture(ui, texture, 96.0);
                            }
                            for (line, syntax) in &card.code {
                                let mut job = egui::text::LayoutJob::default();
                                append_code(&mut job, line, *syntax, &font, "", 0.0);
                                ui.label(job);
                            }
                            for note in &card.notes {
                                if card.code.is_empty() {
                                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                                    ui.set_max_width(460.0);
                                }
                                ui.label(RichText::new(note).color(theme().dim).size(size * 0.9));
                            }
                        });
                    });
            }

            // The names the word being typed could be the start of.
            let at_now = out
                .cursor_range
                .filter(|r| r.primary.index == r.secondary.index && out.response.response.has_focus())
                .filter(|_| jump.is_none() && complete::ENABLED.load(std::sync::atomic::Ordering::Relaxed))
                .map(|r| usize::from(r.primary.index));
            match at_now {
                Some(at) => {
                    let open = complete.list.is_some();
                    if ask_now || (edited && (typed_now || (erased && open))) {
                        // Right after a dot, a type known lists its members.
                        let end = edit::byte_of_char(text, at);
                        let dot = text[..end].ends_with('.');
                        let least = if dot {
                            0
                        } else if ask_now || open {
                            1
                        } else {
                            complete::SHORTEST
                        };
                        if !ask_now && complete::is_whole_keyword(text, syntax, end) {
                            (complete.list, complete.ask) = (None, None);
                        } else {
                            suggest(complete, text, syntax, at, least, false);
                        }
                    } else if complete.list.as_ref().is_some_and(|l| l.at != at || l.hash != hash_of(text)) {
                        complete.list = None;
                    }
                }
                None => {
                    // A click on the list takes the focus from the editor first.
                    let on_list = |l: &Suggestions| {
                        l.rect.zip(ui.ctx().pointer_latest_pos()).is_some_and(|(rect, pointer)| rect.contains(pointer))
                    };
                    if !complete.list.as_ref().is_some_and(on_list) {
                        complete.list = None;
                    }
                }
            }
            if let Some(list) = complete.list.as_mut().filter(|l| !l.items.is_empty()) {
                let detail = |item: &complete::Item| match item.from {
                    complete::From::File => String::new(),
                    complete::From::Keyword => "keyword".to_string(),
                    complete::From::Project => format!("{}  {}", item.kind, item.package),
                    complete::From::Library | complete::From::Member => {
                        format!("{}  {}  {}", item.kind, item.package, item.note)
                    }
                };
                let start = edit::char_of_byte(text, list.range.start);
                let word = word_rect(start, start);
                let row_height = (size * 1.6).round();
                let shown = list.items.len().min(8) as f32 * row_height;
                let widest = list.items.iter().map(|i| i.name.chars().count() + detail(i).chars().count()).max();
                let width = ((widest.unwrap_or(0) + 4) as f32 * size * 0.6).clamp(240.0, 760.0);
                // Under the word, or over it when there is no room below.
                let below = word.left_bottom() + egui::vec2(-12.0, 3.0);
                let fits = below.y + shown + 12.0 <= ui.ctx().content_rect().bottom();
                let corner = if fits { below } else { word.left_top() + egui::vec2(-12.0, -shown - 15.0) };
                let mut picked = None;
                let drawn = egui::Area::new(id.with("complete")).order(egui::Order::Foreground).fixed_pos(corner).show(
                    ui.ctx(),
                    |ui| {
                        egui::Frame::popup(ui.style()).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let list_area = egui::ScrollArea::vertical().max_height(shown).min_scrolled_height(shown);
                            list_area.show(ui, |ui| {
                                for (i, item) in list.items.iter().enumerate() {
                                    let (rect, row) =
                                        ui.allocate_exact_size(egui::vec2(width, row_height), Sense::click());
                                    if i == list.chosen {
                                        ui.painter().rect_filled(rect, 3.0, theme().selection);
                                        if list.moved {
                                            row.scroll_to_me(None);
                                        }
                                    } else if row.hovered() {
                                        ui.painter().rect_filled(rect, 3.0, theme().row_hover);
                                    }
                                    let (left, right) = (rect.left_center(), rect.right_center());
                                    ui.painter().text(
                                        left + egui::vec2(8.0, 0.0),
                                        Align2::LEFT_CENTER,
                                        &item.name,
                                        FontId::monospace(size),
                                        theme().text,
                                    );
                                    ui.painter().text(
                                        right - egui::vec2(8.0, 0.0),
                                        Align2::RIGHT_CENTER,
                                        detail(item),
                                        FontId::proportional(size * 0.85),
                                        theme().dim,
                                    );
                                    if row.clicked() {
                                        picked = Some(i);
                                    }
                                }
                            });
                        });
                    },
                );
                (list.moved, list.rect) = (false, Some(drawn.response.rect));
                if let Some(i) = picked {
                    let list = complete.list.take().unwrap();
                    if let Some((to, scroll)) = accept_suggestion(&list, i, text, syntax, *view) {
                        (*jump, *recenter, *mark) = (Some(to), false, None);
                        *scroll_to = scroll.or(*scroll_to);
                    }
                }
            }

            // What a lookup had to say, under the cursor, for a few seconds
            // or until the cursor moves.
            if let Some((_, _, until)) = note.as_mut().filter(|n| n.2 == 0.0) {
                *until = now + 6.0;
            }
            // A cursor still on its way there has not moved away.
            if jump.is_none() && note.as_ref().is_some_and(|(_, at, until)| edited || *at != cursor.0 || now >= *until)
            {
                *note = None;
            }
            if let Some((said, at, until)) = note.as_ref() {
                let under = word_rect(*at, *at).left_bottom() + egui::vec2(0.0, 4.0);
                egui::Area::new(id.with("note")).order(egui::Order::Tooltip).fixed_pos(under).interactable(false).show(
                    ui.ctx(),
                    |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.set_max_width(460.0);
                            ui.label(RichText::new(said).color(theme().dim).size(size * 0.9));
                        });
                    },
                );
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((until - now).max(0.0) + 0.05));
            }

            // Line numbers for the rows on screen.
            let first = ((clip.top() - top) / row_h).floor().max(0.0) as usize;
            let last = (((clip.bottom() - top) / row_h).ceil().max(0.0) as usize).min(line_count);
            let number_offset = (row_h - size * 1.2).max(0.0) / 2.0;
            // A faint rule between the numbers and the code.
            let rule = gutter.right() - 14.0;
            ui.painter().vline(rule, clip.y_range(), egui::Stroke::new(1.0, theme().indent_guide));
            for i in first..last {
                let current = i as u32 + 1 == cursor.1;
                ui.painter().text(
                    egui::pos2(gutter.right() - 32.0, top + i as f32 * row_h + number_offset),
                    Align2::RIGHT_TOP,
                    (i + 1).to_string(),
                    highlight::code_font(size * 0.92),
                    if marked_lines.contains(&i) {
                        theme().red
                    } else if current {
                        theme().text
                    } else {
                        theme().line_number
                    },
                );
                // Who last changed it, once for each run of lines from the
                // same commit, and on the top row so it is never unnamed.
                let y = top + i as f32 * row_h + number_offset;
                if let Some(shown) = blame.shown.as_ref().filter(|_| blame.on) {
                    let commit = shown.lines.get(i).copied().flatten();
                    let starts = i == first || shown.lines.get(i - 1).copied().flatten() != commit;
                    if let Some(c) = commit.map(|c| &shown.commits[c]).filter(|_| starts) {
                        let author: String = if c.author.chars().count() > 12 {
                            c.author.chars().take(11).chain(['…']).collect()
                        } else {
                            c.author.clone()
                        };
                        ui.painter().text(
                            egui::pos2(gutter.left() + 8.0, y),
                            Align2::LEFT_TOP,
                            format!("{}  {author}", c.date()),
                            highlight::code_font(size * 0.85),
                            theme().dim,
                        );
                    }
                } else if blame.on && i == first {
                    let said = if blame.trouble.is_some() { "No history" } else { "Blaming…" };
                    ui.painter().text(
                        egui::pos2(gutter.left() + 8.0, y),
                        Align2::LEFT_TOP,
                        said,
                        highlight::code_font(size * 0.85),
                        theme().dim,
                    );
                }
            }

            // What changed since the last commit: green for new lines,
            // orange for edited ones and where lines were removed; one bar
            // for each run of lines changed alike.
            if let Some((_, marks)) = changes.as_ref() {
                let bar = |from: f32, to: f32, color: Color32| {
                    let rect = egui::Rect::from_min_max(
                        egui::pos2(gutter.right() - 9.0, from),
                        egui::pos2(gutter.right() - 6.0, to),
                    );
                    ui.painter().rect_filled(rect, 1.5, color);
                };
                for (from, to, kind) in change_runs(marks, first, last) {
                    let (y, end) = (top + from as f32 * row_h, top + to as f32 * row_h);
                    match kind {
                        edit::Change::Added => bar(y, end, theme().added),
                        edit::Change::Modified => bar(y, end, theme().modified),
                        _ => bar(y - 3.0, y + 4.0, theme().modified),
                    }
                }
            }

            // The blame column: hover for the commit, click to show it,
            // right-click for more. The line numbers' menu turns it on.
            let numbers =
                egui::Rect::from_x_y_ranges(gutter.left()..=rule - 1.0, top..=top + line_count as f32 * row_h);
            let hit = ui.interact(numbers, id.with("gutter"), Sense::click());
            let row_at = |p: egui::Pos2| ((p.y - top) / row_h).floor().max(0.0) as usize;
            if let Some(p) = hit.hover_pos().filter(|p| blame.on && p.x < gutter.left() + blame_w) {
                if let Some(c) = blamed(blame, row_at(p)) {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    if hit.clicked() {
                        nav = Some(Nav::ShowCommit(c.id.clone()));
                    }
                    hit.clone().on_hover_ui_at_pointer(|ui| {
                        ui.set_max_width(460.0);
                        ui.label(
                            RichText::new(format!("{}   {}   {}", c.short(), c.author, c.date())).color(theme().dim),
                        );
                        ui.label(RichText::new(&c.summary).color(theme().text));
                        ui.label(
                            RichText::new("Click to show the commit. Right-click to copy its hash.")
                                .color(theme().dim)
                                .size(size * 0.8),
                        );
                    });
                } else if let Some(trouble) = &blame.trouble {
                    hit.clone().on_hover_text_at_pointer(format!("git has no history for this file: {trouble}"));
                } else if blame.shown.is_some() {
                    hit.clone().on_hover_text_at_pointer("Not committed yet");
                }
            }
            if let Some(p) = hit.interact_pointer_pos().filter(|_| hit.secondary_clicked()) {
                ui.ctx().data_mut(|d| d.insert_temp(id.with("gutter_row"), row_at(p)));
            }
            hit.context_menu(|ui| {
                let row = ui.ctx().data(|d| d.get_temp::<usize>(id.with("gutter_row"))).unwrap_or(0);
                if !blame.on {
                    if ui.button("Show blame").clicked() {
                        blame.on = true;
                        ui.close();
                    }
                    return;
                }
                if let Some(c) = blamed(blame, row) {
                    if ui.button(format!("Copy commit hash   {}", c.short())).clicked() {
                        ui.ctx().copy_text(c.id.clone());
                        ui.close();
                    }
                    if ui.button("Show commit").clicked() {
                        nav = Some(Nav::ShowCommit(c.id));
                        ui.close();
                    }
                    ui.separator();
                }
                if ui.button("Hide blame").clicked() {
                    blame.on = false;
                    ui.close();
                }
            });

            // Indent guides: a faint line at each level a row is nested under.
            // A blank row continues the guides of the next row with text.
            let step = ui.painter().layout_no_wrap("    ".to_string(), font.clone(), theme().text).size().x;
            let mut levels: Vec<Option<usize>> = text
                .as_str()
                .lines()
                .skip(first)
                .take(last.saturating_sub(first))
                .map(|line| {
                    let width: usize = line
                        .chars()
                        .take_while(|c| *c == ' ' || *c == '\t')
                        .map(|c| if c == '\t' { 4 } else { 1 })
                        .sum();
                    (!line.trim().is_empty()).then_some(width / 4)
                })
                .collect();
            let mut below = 0;
            for level in levels.iter_mut().rev() {
                below = *level.get_or_insert(below);
            }
            for (i, level) in levels.iter().enumerate() {
                let y = top + (first + i) as f32 * row_h;
                for k in 1..level.unwrap_or(0) {
                    let x = (out.galley_pos.x + k as f32 * step).round() + 0.5;
                    ui.painter().line_segment(
                        [egui::pos2(x, y), egui::pos2(x, y + row_h)],
                        egui::Stroke::new(1.0, theme().indent_guide),
                    );
                }
            }

            let row_rect = |line: u32| {
                let y = top + line.saturating_sub(1) as f32 * row_h;
                egui::Rect::from_min_size(egui::pos2(out.galley_pos.x, y), egui::vec2(8.0, row_h))
            };
            if let Some((line, col)) = jump.take() {
                let index = char_index(text, line, col);
                let mut state = out.state.clone();
                state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(index))));
                state.store(ui.ctx(), id);
                let align = std::mem::replace(recenter, true).then_some(Align::Center);
                if std::mem::take(to_top) {
                    // With the line above it, so it does not sit on the edge.
                    ui.scroll_to_rect(row_rect(line.saturating_sub(1).max(1)), Some(Align::Min));
                } else {
                    ui.scroll_to_rect(row_rect(line), align);
                }
                out.response.response.request_focus();
                let (l, c) = line_col(text, index);
                *cursor = (index, l, c);
            }
            if let Some((a, b)) = select.take() {
                // A find match: select it and bring it into view, but leave the
                // keyboard in the find field.
                let mut state = out.state.clone();
                state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
                state.store(ui.ctx(), id);
                let (l, c) = line_col(text, b);
                *cursor = (b, l, c);
                // Lines just edited are where the user is looking.
                if std::mem::replace(recenter, true) {
                    ui.scroll_to_rect(row_rect(l), Some(Align::Center));
                }
            }

            // A right-click inside the selection keeps it, for the menu to act on.
            let (right_pressed, right_down) = ui.input(|i| {
                let button = egui::PointerButton::Secondary;
                (i.pointer.button_pressed(button), i.pointer.button_down(button))
            });
            if right_pressed && out.response.response.hovered() {
                if kept.0 < kept.1 && (kept.0..=kept.1).contains(&cursor.0) {
                    let mut state = out.state.clone();
                    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(kept.0), CCursor::new(kept.1))));
                    state.store(ui.ctx(), id);
                } else {
                    *kept = (0, 0);
                }
            } else if !right_down && !out.response.response.context_menu_opened() {
                *kept = out
                    .cursor_range
                    .map(|r| (usize::from(r.primary.index), usize::from(r.secondary.index)))
                    .map_or((0, 0), |(p, q)| (p.min(q), p.max(q)));
            }
            let selected = kept.0 < kept.1;

            let word = word_at(text, cursor.0);
            if out.response.response.clicked() && ui.input(|i| i.modifiers.command) {
                nav = word.clone().map(Nav::Definition);
            }
            out.response.response.context_menu(|ui| {
                // The editor does these itself, as it does for ⌘X, ⌘C and ⌘V.
                let ask = |ui: &mut egui::Ui, label: &str, enabled: bool, command: egui::ViewportCommand| {
                    if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                        ui.memory_mut(|m| m.request_focus(id));
                        ui.ctx().send_viewport_cmd(command);
                        ui.close();
                    }
                };
                ask(ui, "Cut   ⌘X", selected, egui::ViewportCommand::RequestCut);
                ask(ui, "Copy   ⌘C", selected, egui::ViewportCommand::RequestCopy);
                ask(ui, "Paste   ⌘V", true, egui::ViewportCommand::RequestPaste);
                ui.separator();
                if let Some(word) = &word {
                    if ui.button(format!("Go to declaration of {word}   ⌘B")).clicked() {
                        nav = Some(Nav::Definition(word.clone()));
                        ui.close();
                    }
                    if ui.button(format!("Find usages of {word}   ⌥F7")).clicked() {
                        nav = Some(Nav::Usages(word.clone()));
                        ui.close();
                    }
                    if ui.button(format!("Find implementations of {word}   ⌘⌥B")).clicked() {
                        nav = Some(Nav::Implementations(word.clone()));
                        ui.close();
                    }
                    if ui.button(format!("Rename {word}…   ⇧F6")).clicked() {
                        nav = Some(Nav::Rename(word.clone()));
                        ui.close();
                    }
                    ui.separator();
                }
                ui.menu_button("Git", |ui| {
                    if ui.button("Compare with Branch or Commit…").clicked() {
                        nav = Some(Nav::CompareBranch);
                        ui.close();
                    }
                    if ui.button(if blame.on { "Hide Blame" } else { "Show Blame" }).clicked() {
                        blame.on = !blame.on;
                        ui.close();
                    }
                });
            });
        });
    });
    view.2 = scrolled.state.clamped_offset().y;
    nav
}

/// What Enter does with bytes `s..e` selected: the text that goes before
/// the cursor, the text that goes after it, and where the replaced range ends.
fn enter_edit(text: &str, syntax: Syntax, s: usize, e: usize) -> (String, String, usize) {
    let insert = edit::newline_indent(text, s, &format::indent_step(text, syntax));
    // Between a bracket pair, the closing one moves to its own line.
    let closing = edit::newline_closing(text, s, e).unwrap_or_default();
    // Before a closing bracket that ends the line, the bracket goes
    // to its own line, level with the line that opened it.
    let level = edit::closer_ahead(text, e)
        .filter(|_| closing.is_empty())
        .and_then(|c| highlight::bracket_at(text, syntax, c).filter(|pair| pair.1 == c))
        .map(|(open, c)| (format!("\n{}", edit::indent_at(text, open)), c));
    match level {
        Some((insert, closer)) => (insert, closing, closer),
        None => (insert, closing, e),
    }
}

/// A dialog: a question or a form over the window, with room around what
/// is in it.
pub(crate) fn dialog_box(name: &'static str) -> egui::Modal {
    let shadow = egui::Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(110) };
    let frame = egui::Frame::new()
        .fill(theme().bg_panel)
        .stroke(egui::Stroke::new(1.0, theme().line))
        .corner_radius(12)
        .inner_margin(egui::Margin::symmetric(22, 18))
        .shadow(shadow);
    egui::Modal::new(egui::Id::unique(("dialog", name))).frame(frame)
}

/// A field for a command, in a form.
fn setting_field(text: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text)
        .desired_width(f32::INFINITY)
        .margin(egui::Margin::symmetric(8, 6))
        .font(egui::TextStyle::Monospace)
}

/// The heading of a part of a form, with a rule running on from it.
fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(18.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).strong());
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().hline(rect.x_range(), rect.center().y, egui::Stroke::new(1.0, theme().line));
    });
    ui.add_space(8.0);
}

/// Whether the project declares a type named `ty`, so that a name of a
/// library is not taken for it.
fn project_declares_type(index: &Index, ty: &str) -> bool {
    let types = ["class", "interface", "object", "enum", "typealias", "annotation"];
    let hits = index.defs(ty, None, None, 50).unwrap_or_default();
    hits.iter().any(|d| d.name == ty && types.contains(&d.kind.as_str()))
}

/// A picture as something the graphics card can draw.
fn texture_of(ctx: &egui::Context, name: &str, picture: &preview::Picture) -> egui::TextureHandle {
    let image = egui::ColorImage::from_rgba_unmultiplied([picture.width, picture.height], &picture.rgba);
    ctx.load_texture(name, image, egui::TextureOptions::LINEAR)
}

/// A picture with its longer side `longest` points, on the chequered ground
/// that shows which parts are see-through.
fn show_picture(ui: &mut egui::Ui, texture: &egui::TextureHandle, longest: f32) {
    let own = texture.resolution_vec2();
    let size = own * (longest / own.max_elem().max(1.0));
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let (dark, light) = if theme().dark { (0x3a, 0x48) } else { (0xd8, 0xee) };
    painter.rect_filled(rect, 0.0, Color32::from_gray(dark));
    const CELL: f32 = 8.0;
    let (cols, rows) = ((size.x / CELL).ceil() as usize, (size.y / CELL).ceil() as usize);
    for row in 0..rows.min(400) {
        for col in (row % 2..cols.min(400)).step_by(2) {
            let corner = rect.min + egui::vec2(col as f32 * CELL, row as f32 * CELL);
            painter.rect_filled(
                egui::Rect::from_min_size(corner, egui::Vec2::splat(CELL)),
                0.0,
                Color32::from_gray(light),
            );
        }
    }
    let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    painter.image(texture.id(), rect, whole, Color32::WHITE);
}

/// The colour that stands in for what a drawable takes from the theme.
fn stand_in() -> [u8; 4] {
    let c = theme().text;
    [c.r(), c.g(), c.b(), 255]
}

/// Draws the file when it is a picture written as text, a vector drawable
/// or an SVG, and again when its text changes. Whether there is a picture.
fn draw_file(ctx: &egui::Context, buf: &mut Buffer) -> bool {
    let (vector, svg) = (preview::is_vector(&buf.text), preview::is_svg(&buf.text));
    if buf.syntax != Syntax::Xml || !(vector || svg) {
        buf.drawable = None;
        return false;
    }
    let hash = hash_of(&buf.text);
    if buf.drawable.as_ref().is_none_or(|d| d.0 != hash) {
        let (read, unit) = if vector {
            (preview::vector(&buf.text, &preview::colors_beside(&buf.path), stand_in()), " dp")
        } else {
            (preview::svg(&buf.text, stand_in()), "")
        };
        let drawn = read.map(|vector| {
            let picture = preview::render(&vector, 1024);
            (texture_of(ctx, "drawable", &picture), format!("{} × {}{unit}", vector.width, vector.height))
        });
        // Text that does not read for a moment, mid-edit, keeps the last picture.
        let kept = buf.drawable.take().and_then(|d| d.1);
        buf.drawable = Some((hash, drawn.or(kept)));
    }
    matches!(buf.drawable, Some((_, Some(_))))
}

/// The picture of a tab in `area`, with its size above it: a drawing as
/// large as there is room for, a bitmap no larger than it is.
fn picture_side(ui: &mut egui::Ui, buf: &Buffer, area: egui::Rect, drawing: bool) {
    let Some((_, Some((texture, size)))) = &buf.drawable else { return };
    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    painter.text(
        area.left_top() + egui::vec2(14.0, 10.0),
        Align2::LEFT_TOP,
        size,
        FontId::proportional(12.0),
        theme().dim,
    );
    let room = egui::Rect::from_min_max(area.min + egui::vec2(20.0, 38.0), area.max - egui::vec2(20.0, 20.0));
    if room.width() < 16.0 || room.height() < 16.0 {
        return;
    }
    let own = texture.resolution_vec2();
    let fits = (room.width() / own.x).min(room.height() / own.y) * own.max_elem();
    let most = if drawing { 720.0 } else { (own.max_elem() / ui.ctx().pixels_per_point()).max(64.0) };
    let longest = fits.min(most);
    let at = egui::Rect::from_center_size(room.center(), own * (longest / own.max_elem().max(1.0)));
    ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
        ui.set_clip_rect(area.intersect(ui.clip_rect()));
        show_picture(ui, texture, longest);
    });
}

/// The file a drawable's name stands for, drawn: one in the module the name
/// was read in before others, a vector before a bitmap, and of bitmaps the
/// densest.
fn drawable_picture(index: &Index, root: &Path, rel: &str, name: &str) -> Option<(preview::Picture, String)> {
    let is_one = |path: &str| {
        let mut parts = path.rsplit('/');
        let (file, dir) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        (dir.starts_with("drawable") || dir.starts_with("mipmap"))
            && file.rsplit_once('.').is_some_and(|(stem, ext)| stem == name && (ext == "xml" || ext == "png"))
    };
    let module = rel.split("/src/").next().unwrap_or("");
    let mut found: Vec<String> =
        index.files(name, 400).unwrap_or_default().into_iter().filter(|p| is_one(p) && in_project(p)).collect();
    // Bitmaps are not in the index: look in the module's own resources.
    for set in std::fs::read_dir(root.join(module).join("src")).into_iter().flatten().flatten().take(50) {
        for dir in std::fs::read_dir(set.path().join("res")).into_iter().flatten().flatten().take(400) {
            for ext in ["xml", "png"] {
                let file = dir.path().join(format!("{name}.{ext}"));
                let here = file.strip_prefix(root).ok().map(|p| p.to_string_lossy().to_string());
                if let Some(here) = here.filter(|h| is_one(h) && !found.contains(h) && file.is_file()) {
                    found.push(here);
                }
            }
        }
    }
    let density = |path: &str| ["xxxhdpi", "xxhdpi", "xhdpi", "hdpi", "mdpi"].iter().position(|d| path.contains(d));
    found.sort_by_key(|p| (!p.starts_with(module), !p.ends_with(".xml"), density(p).unwrap_or(9), p.len()));
    found.into_iter().take(6).find_map(|file| {
        let path = root.join(&file);
        if !std::fs::metadata(&path).is_ok_and(|m| m.len() <= 30 * 1024 * 1024) {
            return None;
        }
        let picture = if file.ends_with(".png") {
            preview::png(&std::fs::read(&path).ok()?)?
        } else {
            let text = std::fs::read_to_string(&path).ok()?;
            preview::render(&preview::vector(&text, &preview::colors_beside(&path), stand_in())?, 192)
        };
        Some((picture, file))
    })
}

/// The small drawings on buttons: lines, so they are sharp at any size and
/// take the theme's colours.
#[derive(Clone, Copy)]
enum Glyph {
    Search,
    Settings,
    Branch,
    Folder,
    Changes,
    Hammer,
    Results,
    Log,
    Play,
    Stop,
    Phone,
}

/// The width of the strip of icons at the left.
const STRIP: f32 = 42.0;

/// An icon of the strip, on the accent colour while what it opens is open.
fn strip_button(ui: &mut egui::Ui, glyph: Glyph, open: bool, about: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(30.0), Sense::click());
    let color = if open {
        ui.painter().rect_filled(rect, 7.0, theme().accent);
        Color32::WHITE
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 7.0, theme().widget_hover);
        theme().strong
    } else {
        theme().icon_grey
    };
    paint_glyph(ui.painter(), rect.center(), glyph, color);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, about));
    response.on_hover_text(about)
}

/// A button that is only a drawing: no background until the pointer is on it.
fn icon_button(ui: &mut egui::Ui, glyph: Glyph) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(TOOLBAR_ITEM), egui::Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 6.0, theme().widget_hover);
    }
    let color = if response.hovered() { theme().strong } else { theme().icon_grey };
    paint_glyph(ui.painter(), rect.center(), glyph, color);
    response
}

/// A button of the toolbar that does something: a drawing in its own colour.
fn action_button(ui: &mut egui::Ui, glyph: Glyph, color: Color32, name: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(TOOLBAR_ITEM), egui::Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 6.0, theme().widget_hover);
    }
    paint_glyph(ui.painter(), rect.center(), glyph, if ui.is_enabled() { color } else { theme().dim });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    response
}

/// The height of the toolbar, which is also the window's title bar, and of
/// everything in it.
const TOOLBAR: f32 = 44.0;
const TOOLBAR_ITEM: f32 = 28.0;
/// Between two groups of the toolbar: what belongs together is closer.
const TOOLBAR_GROUPS: f32 = 24.0;

/// The room the window's own buttons take at the left of the toolbar. None in
/// full screen, where macOS hides them.
fn window_buttons(ctx: &egui::Context) -> f32 {
    let hidden = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
    if cfg!(target_os = "macos") && !hidden {
        86.0 / ctx.zoom_factor()
    } else {
        0.0
    }
}

/// What the project calls itself in its Gradle settings, else its folder.
pub(crate) fn project_name(root: &Path) -> String {
    let named = ["settings.gradle.kts", "settings.gradle"].iter().find_map(|file| {
        let text = std::fs::read_to_string(root.join(file)).ok()?;
        let value = text.lines().find_map(|l| l.trim().strip_prefix("rootProject.name"))?;
        let value = value.trim_start().strip_prefix('=')?.trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let name = value[1..].split(quote).next()?.trim();
        // A name that is worked out (`"$prefix-app"`) says nothing here.
        (!name.is_empty() && !name.contains('$')).then(|| name.to_string())
    });
    named.unwrap_or_else(|| root.file_name().unwrap_or_default().to_string_lossy().to_string())
}

/// One or two letters for a project: `JT` for JamTuner or jam-tuner.
fn initials(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let starts = |i: usize| {
        let before = i.checked_sub(1).map(|b| chars[b]);
        chars[i].is_alphanumeric()
            && before.is_none_or(|b| !b.is_alphanumeric() || (b.is_lowercase() && chars[i].is_uppercase()))
    };
    (0..chars.len()).filter(|i| starts(*i)).take(2).flat_map(|i| chars[i].to_uppercase()).collect()
}

/// The open project: a badge in a colour of its own, always the same for the
/// same name, and the name.
fn project_button(ui: &mut egui::Ui, name: &str, open: bool) -> egui::Response {
    let font = egui::FontId::new(egui::TextStyle::Body.resolve(ui.style()).size, egui::FontFamily::Proportional);
    let text = ui.painter().layout_no_wrap(name.to_string(), font, theme().strong);
    let (pad, badge) = (6.0, if open { 20.0 } else { 0.0 });
    let gap = if open { 8.0 } else { 0.0 };
    let size = egui::vec2(pad * 2.0 + badge + gap + text.size().x + 16.0, TOOLBAR_ITEM);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() || project_menu_open(ui.ctx()) {
        ui.painter().rect_filled(rect, 6.0, theme().widget_hover);
    } else if !open {
        ui.painter().rect_filled(rect, 6.0, theme().widget);
    }
    if open {
        project_badge(ui.painter(), egui::pos2(rect.left() + pad + badge / 2.0, rect.center().y), name);
    }
    let at = egui::pos2(rect.left() + pad + badge + gap, rect.center().y - text.size().y / 2.0);
    ui.painter().galley(at, text, theme().strong);
    chevron(ui.painter(), egui::pos2(rect.right() - pad - 4.5, rect.center().y));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The branch on the colour it has on the Dock icon.
fn branch_mark(ui: &mut egui::Ui, branch: &str) -> egui::Response {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut job = egui::text::LayoutJob::simple_singleline(branch.to_string(), font, Color32::WHITE);
    job.wrap = egui::text::TextWrapping::truncate_at_width(240.0);
    let text = ui.painter().layout_job(job);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(text.size().x + 34.0, 22.0), Sense::hover());
    let (r, g, b) = badge::colour(branch);
    ui.painter().rect_filled(rect, 6.0, Color32::from_rgb(r, g, b));
    paint_glyph(ui.painter(), egui::pos2(rect.left() + 14.0, rect.center().y), Glyph::Branch, Color32::WHITE);
    ui.painter().galley(egui::pos2(rect.left() + 25.0, rect.center().y - text.size().y / 2.0), text, Color32::WHITE);
    resp
}

/// The mark of a button that opens a menu.
fn chevron(painter: &egui::Painter, centre: egui::Pos2) {
    let line = [(-3.5, -1.5), (0.0, 2.0), (3.5, -1.5)].map(|(x, y)| centre + egui::vec2(x, y));
    painter.add(egui::Shape::line(line.to_vec(), egui::Stroke::new(1.3, theme().dim)));
}

/// A project's letters on a colour of its own, always the same for its name.
fn project_badge(painter: &egui::Painter, centre: egui::Pos2, name: &str) {
    const COLOURS: [(u8, u8, u8); 6] =
        [(196, 98, 62), (58, 118, 196), (62, 138, 92), (138, 92, 184), (176, 76, 112), (40, 132, 142)];
    let sum = name.bytes().fold(0usize, |sum, b| sum.wrapping_mul(31).wrapping_add(b.into()));
    let (r, g, b) = COLOURS[sum % COLOURS.len()];
    painter.rect_filled(egui::Rect::from_center_size(centre, egui::Vec2::splat(20.0)), 5.0, Color32::from_rgb(r, g, b));
    painter.text(centre, Align2::CENTER_CENTER, initials(name), FontId::proportional(10.5), Color32::WHITE);
}

/// The width of the project menu.
const PROJECT_MENU: f32 = 580.0;
const PROJECT_ROW: f32 = 52.0;

fn project_menu_id() -> egui::Id {
    egui::Id::unique("project menu")
}

fn project_menu_open(ctx: &egui::Context) -> bool {
    egui::Popup::is_id_open(ctx, project_menu_id())
}

/// A row of the project menu, lit when the pointer or the arrow keys are on it.
fn menu_row(ui: &mut egui::Ui, height: f32, lit: bool, name: &str) -> (egui::Rect, egui::Response) {
    let (rect, row) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::click());
    if lit || row.contains_pointer() {
        ui.painter().rect_filled(rect, 6.0, if lit { theme().selection } else { theme().widget_hover });
    }
    row.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, name));
    (rect, row)
}

fn open_folder_row(ui: &mut egui::Ui, lit: bool) -> egui::Response {
    let (rect, row) = menu_row(ui, 36.0, lit, "Open…");
    let icon = egui::pos2(rect.left() + 20.0, rect.center().y);
    tree::paint_icon(ui.painter(), icon, tree::Icon::Folder, theme().icon_grey);
    let at = egui::pos2(rect.left() + 40.0, rect.center().y);
    ui.painter().text(at, Align2::LEFT_CENTER, "Open…", FontId::proportional(14.0), theme().strong);
    row
}

/// A project in the menu: its badge, name and branch, and its folder below.
/// True when it is to be taken off the list.
fn project_row(ui: &mut egui::Ui, project: &Project, home: &str, lit: bool, here: bool) -> (egui::Response, bool) {
    let (rect, row) = menu_row(ui, PROJECT_ROW, lit, &project.name);
    if !ui.is_rect_visible(rect) {
        return (row, false);
    }
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    project_badge(&painter, egui::pos2(rect.left() + 20.0, rect.center().y), &project.name);
    let (left, right) = (rect.left() + 40.0, rect.right() - 30.0);
    let (first, second) = (rect.top() + 17.0, rect.top() + 36.0);
    let line = |text: &str, size: f32, color: Color32, width: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), FontId::proportional(size), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let put = |x: f32, y: f32, text: Arc<egui::Galley>| {
        let end = x + text.size().x;
        painter.galley(egui::pos2(x, y - text.size().y / 2.0), text, theme().strong);
        end
    };
    let end = put(left, first, line(&project.name, 14.0, theme().strong, (right - left) * 0.6));
    if !project.branch.is_empty() {
        paint_glyph(&painter, egui::pos2(end + 16.0, first), Glyph::Branch, theme().dim);
        put(end + 26.0, first, line(&project.branch, 12.5, theme().dim, right - end - 26.0));
    }
    // The end of a path says more than its start.
    let folder = projects::shown(&project.path, home);
    let fits = |text: &str| line(text, 12.0, theme().dim, f32::INFINITY).size().x <= right - left;
    put(left, second, line(&gitwin::shortened(&folder, fits), 12.0, theme().dim, right - left));

    let mark = egui::pos2(rect.right() - 16.0, rect.center().y);
    if here {
        let tick = [(-4.0, 0.0), (-1.0, 3.0), (4.5, -3.5)].map(|(x, y)| mark + egui::vec2(x, y));
        painter.add(egui::Shape::line(tick.to_vec(), egui::Stroke::new(1.6, theme().accent)));
        return (row, false);
    }
    if !row.contains_pointer() {
        return (row, false);
    }
    let button = egui::Rect::from_center_size(mark, egui::Vec2::splat(18.0));
    let remove = ui.interact(button, ui.scope_id().with(("forget", &project.path)), Sense::click());
    let color = if remove.hovered() { theme().strong } else { theme().dim };
    for (x, y) in [(3.5, 3.5), (3.5, -3.5)] {
        painter.line_segment([mark - egui::vec2(x, y), mark + egui::vec2(x, y)], egui::Stroke::new(1.3, color));
    }
    let gone = remove.on_hover_text("Remove from this list. The project itself is not touched.").clicked();
    (row, gone)
}

fn glyph(ui: &mut egui::Ui, glyph: Glyph, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 16.0), egui::Sense::hover());
    paint_glyph(ui.painter(), rect.center(), glyph, color);
}

/// A line with round ends.
fn stroke(painter: &egui::Painter, a: egui::Pos2, b: egui::Pos2, pen: egui::Stroke) {
    painter.line_segment([a, b], pen);
    painter.circle_filled(a, pen.width / 2.0 - 0.15, pen.color);
    painter.circle_filled(b, pen.width / 2.0 - 0.15, pen.color);
}

/// The outline through `corners`, each rounded off from `radius` before it.
fn rounded(corners: &[egui::Pos2], radius: f32, pen: egui::Stroke) -> egui::Shape {
    let n = corners.len();
    let mut points = Vec::new();
    for (i, corner) in corners.iter().enumerate() {
        let towards = |other: egui::Pos2| {
            let way = other - *corner;
            *corner + way.normalized() * radius.min(way.length() / 2.0)
        };
        let (from, to) = (towards(corners[(i + n - 1) % n]), towards(corners[(i + 1) % n]));
        for step in 0..=6 {
            let t = step as f32 / 6.0;
            points.push(from.lerp(*corner, t).lerp(corner.lerp(to, t), t));
        }
    }
    egui::Shape::closed_line(points, pen)
}

fn paint_glyph(painter: &egui::Painter, c: egui::Pos2, glyph: Glyph, color: Color32) {
    let p = |dx: f32, dy: f32| egui::pos2(c.x + dx, c.y + dy);
    let pen = egui::Stroke::new(1.4, color);
    match glyph {
        Glyph::Search => {
            painter.circle_stroke(p(-1.0, -1.0), 4.5, pen);
            painter.line_segment([p(2.4, 2.4), p(6.0, 6.0)], pen);
        }
        // Three sliders.
        Glyph::Settings => {
            for (dy, knob) in [(-4.5, 2.5), (0.0, -2.5), (4.5, 1.0)] {
                painter.line_segment([p(-6.0, dy), p(6.0, dy)], pen);
                painter.circle_filled(p(knob, dy), 2.2, color);
            }
        }
        Glyph::Folder => {
            let edge = [(-8.0, -6.5), (-2.6, -6.5), (-0.4, -4.0), (8.0, -4.0), (8.0, 6.5), (-8.0, 6.5)];
            painter.add(rounded(&edge.map(|(x, y)| p(x, y)), 1.8, pen));
        }
        // A page with what was added and what was taken out.
        Glyph::Changes => {
            let page = [(-6.5, -8.0), (6.5, -8.0), (6.5, 8.0), (-6.5, 8.0)];
            painter.add(rounded(&page.map(|(x, y)| p(x, y)), 2.4, pen));
            stroke(painter, p(-2.8, -2.6), p(2.8, -2.6), pen);
            stroke(painter, p(0.0, -5.4), p(0.0, 0.2), pen);
            stroke(painter, p(-2.8, 4.2), p(2.8, 4.2), pen);
        }
        // The head across the end of the handle.
        Glyph::Hammer => {
            let head = [(-2.2, -5.6), (0.6, -8.4), (8.4, -0.6), (5.6, 2.2)];
            painter.add(rounded(&head.map(|(x, y)| p(x, y)), 1.4, pen));
            stroke(painter, p(1.4, -1.4), p(-7.2, 7.2), egui::Stroke::new(2.0, color));
        }
        Glyph::Results => {
            painter.circle_stroke(p(-1.4, -1.4), 5.6, pen);
            stroke(painter, p(2.8, 2.8), p(7.2, 7.2), pen);
        }
        // Logcat's cat.
        Glyph::Log => {
            // Pointed ears, then round the cheeks and the chin.
            let mut face = vec![p(-5.6, -8.2), p(-1.9, -4.6), p(1.9, -4.6), p(5.6, -8.2)];
            face.extend((0..=12).map(|i| {
                let (y, x) = (i as f32 * std::f32::consts::PI / 12.0).sin_cos();
                p(x * 6.0, 0.8 + y * 5.8)
            }));
            painter.add(rounded(&face, 0.7, pen));
            for side in [-1.0, 1.0] {
                painter.circle_filled(p(side * 2.4, -0.4), 1.0, color);
                let whisker = egui::Stroke::new(1.1, color);
                stroke(painter, p(side * 4.2, 1.9), p(side * 9.0, 0.9), whisker);
                stroke(painter, p(side * 4.0, 3.7), p(side * 8.6, 4.7), whisker);
            }
            let nose = vec![p(-1.3, 1.9), p(1.3, 1.9), p(0.0, 3.5)];
            painter.add(egui::Shape::convex_polygon(nose, color, egui::Stroke::NONE));
        }
        Glyph::Play => {
            let corners = [(-4.5, -6.5), (6.5, 0.0), (-4.5, 6.5)].map(|(x, y)| p(x, y));
            painter.add(egui::Shape::convex_polygon(corners.to_vec(), color, egui::Stroke::new(1.0, color)));
        }
        Glyph::Stop => {
            painter.rect_filled(egui::Rect::from_center_size(c, egui::Vec2::splat(11.0)), 2.0, color);
        }
        Glyph::Phone => {
            let phone = egui::Rect::from_center_size(c, egui::vec2(9.0, 14.0));
            painter.rect_stroke(phone, 2.0, pen, egui::StrokeKind::Middle);
            stroke(painter, p(-1.2, 4.4), p(1.2, 4.4), pen);
        }
        // A trunk, and a branch leaving it.
        Glyph::Branch => {
            painter.line_segment([p(-3.0, -3.5), p(-3.0, 3.5)], pen);
            painter.add(egui::Shape::line(vec![p(-3.0, 1.0), p(-1.0, -0.5), p(3.0, -1.0), p(3.0, -3.5)], pen));
            for (dx, dy) in [(-3.0, -5.0), (-3.0, 5.0), (3.0, -5.0)] {
                painter.circle_stroke(p(dx, dy), 1.6, pen);
            }
        }
    }
}

/// The space between the window's surfaces, and around them.
const GAP: i8 = 6;

/// One of the window's surfaces: a rounded area in its own colour, filling
/// the panel it is in but for `outer`.
fn surface(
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

/// A log line as shown: time, level, the app it came from (or the process
/// number when the app is not known), tag and message.
fn log_row(text: &str, process: &str) -> String {
    const WIDTH: usize = 28;
    let Some(p) = android::log_parts(text) else { return text.to_string() };
    let app = match process.chars().count() {
        0 => format!("pid {}", p.pid),
        n if n > WIDTH => format!("…{}", process.chars().skip(n - WIDTH + 1).collect::<String>()),
        _ => process.to_string(),
    };
    format!("{}  {}  {app:<WIDTH$}  {}: {}", p.stamp, p.level, p.tag, p.message)
}

/// The sizes text can have.
const TEXT_SIZES: std::ops::RangeInclusive<f32> = 8.0..=40.0;

/// ⌘ + scroll wheel, or a pinch, over `area` changes the size of the text.
pub(crate) fn pinch_text(ui: &egui::Ui, area: egui::Rect, size: &mut f32) {
    let zoom = ui.input(|i| i.zoom_delta());
    if (zoom - 1.0).abs() > 0.001 && ui.rect_contains_pointer(area) {
        *size = (*size * zoom).clamp(*TEXT_SIZES.start(), *TEXT_SIZES.end());
    }
}

/// ⌘+ and ⌘− change the size of the text by a point.
pub(crate) fn text_keys(ctx: &egui::Context, size: &mut f32) {
    let by = ctx.input_mut(|i| {
        let up = i.consume_key(Modifiers::COMMAND, Key::Plus) || i.consume_key(Modifiers::COMMAND, Key::Equals);
        f32::from(up) - f32::from(i.consume_key(Modifiers::COMMAND, Key::Minus))
    });
    if by != 0.0 {
        *size = (size.round() + by).clamp(*TEXT_SIZES.start(), *TEXT_SIZES.end());
    }
}

/// The entries about the selection in the menu of the Build and Logcat
/// lines. Gives what is to be copied.
fn selection_menu(ui: &mut egui::Ui, selection: &mut console::Selection, lines: &console::Lines) -> Option<String> {
    let mut copy = None;
    let button = |name, keys| egui::Button::new(name).shortcut_text(keys);
    if ui.add_enabled(!selection.is_empty(), button("Copy", "⌘C")).clicked() {
        copy = selection.text(lines);
        ui.close();
    }
    if ui.add(button("Select All", "⌘A")).clicked() {
        selection.select_all(lines);
        ui.close();
    }
    ui.separator();
    copy
}

/// Whether a path stored in the index stays inside the project: relative,
/// with no step up. The index is a file in the project folder, so a
/// repository could ship one made to point elsewhere.
fn in_project(rel: &str) -> bool {
    use std::path::Component;
    !rel.is_empty() && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// Whether `path`, a file of the project by its name, is in truth somewhere
/// else: a symbolic link, or inside a linked folder, that points out of
/// `root`. A cloned project could carry one to any file on the machine.
fn leads_outside(root: &Path, path: &Path) -> bool {
    path.starts_with(root) && path.canonicalize().is_ok_and(|real| !real.starts_with(root))
}

/// Where a link in a document in `here` leads, when that is inside `within`.
/// Worked out from the names alone: `..` may climb, but not out.
fn link_target(within: &Path, here: &Path, link: &str) -> Option<PathBuf> {
    use std::path::Component;
    if link.is_empty() {
        return None;
    }
    let mut target = PathBuf::new();
    for part in here.join(link).components() {
        match part {
            Component::ParentDir => {
                if !target.pop() {
                    return None;
                }
            }
            Component::CurDir => {}
            other => target.push(other),
        }
    }
    target.starts_with(within).then_some(target)
}

/// Byte ranges, in ascending order, as char ranges.
/// A wavy line along the bottom of `rect`: something is wrong here.
fn squiggle(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    const STEP: f32 = 2.0;
    let y = rect.bottom() - 1.5;
    let width = rect.width().max(STEP * 2.0);
    let points: Vec<egui::Pos2> = (0..=(width / STEP).ceil() as usize)
        .map(|i| egui::pos2(rect.left() + i as f32 * STEP, if i % 2 == 0 { y + 1.2 } else { y - 1.2 }))
        .collect();
    painter.add(egui::Shape::line(points, egui::Stroke::new(1.0, color)));
}

fn char_ranges(text: &str, bytes: &[std::ops::Range<usize>]) -> Vec<(usize, usize)> {
    let (mut chars, mut at) = (0, 0);
    let mut count_to = |to: usize| {
        chars += text[at..to].chars().count();
        at = to;
        chars
    };
    bytes.iter().map(|r| (count_to(r.start), count_to(r.end))).collect()
}

/// The identifier a char index is in, as a char range.
fn word_range(text: &str, char_idx: usize) -> Option<(usize, usize)> {
    let byte = edit::byte_of_char(text, char_idx);
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let before = text[..byte].chars().rev().take_while(|c| is_word(*c)).count();
    let after = text[byte..].chars().take_while(|c| is_word(*c)).count();
    (after > 0).then_some((char_idx - before, char_idx + after))
}

/// A card looked up in the index: the editor it is for, the word, the card.
type HoverReply = (egui::Id, (usize, usize), Option<HoverCard>);

/// Cards that need the index are looked up off the interface thread: on a
/// very large project a common name takes seconds.
struct HoverJobs {
    tx: Sender<HoverReply>,
    rx: Receiver<HoverReply>,
    /// One lookup at a time.
    busy: bool,
}

/// Whether the name at chars `a..b` is answered from the file alone.
fn hover_is_local(text: &str, syntax: Syntax, a: usize, b: usize) -> bool {
    let (from, to) = (edit::byte_of_char(text, a), edit::byte_of_char(text, b));
    let word = &text[from..to];
    highlight::is_keyword(word, syntax)
        || !word.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
        || (syntax == Syntax::Kotlin && word == "it")
        || highlight::same_name(text, syntax, from).1.is_some()
}

/// Answers the editor's request for a card about the word it names: at once
/// when the file is enough, otherwise when the index has been asked.
fn fill_hover(jobs: &mut HoverJobs, db: Option<&PathBuf>, root: Option<&Path>, buf: &mut Buffer, ctx: &egui::Context) {
    let Some((a, b)) = buf.hover.ask.take() else { return };
    if hover_is_local(&buf.text, buf.syntax, a, b) {
        match hover_card(None, None, (&buf.rel, &buf.text, buf.syntax), a, b) {
            Some(card) => buf.hover.card = Some(card),
            None => buf.hover.none = Some((a, b)),
        }
        return;
    }
    let (Some(db), Some(root), false) = (db.cloned(), root.map(Path::to_path_buf), jobs.busy) else {
        // Asked again on the next frame the pointer still rests there.
        return;
    };
    jobs.busy = true;
    let (id, rel, text, syntax) = (buf.id, buf.rel.clone(), buf.text.clone(), buf.syntax);
    let (tx, ctx) = (jobs.tx.clone(), ctx.clone());
    std::thread::spawn(move || {
        let card =
            Index::open(&db).ok().and_then(|index| hover_card(Some(&index), Some(&root), (&rel, &text, syntax), a, b));
        let _ = tx.send((id, (a, b), card));
        ctx.request_repaint();
    });
}

/// What can be said about the name at chars `a..b` without a compiler: for a
/// name local to a function, where it is declared and its type if that is
/// written or plain to see; for any other, its declaration from the index.
fn hover_card(
    index: Option<&Index>,
    root: Option<&Path>,
    (rel, text, syntax): (&str, &str, Syntax),
    a: usize,
    b: usize,
) -> Option<HoverCard> {
    use highlight::LocalKind;
    let (from, to) = (edit::byte_of_char(text, a), edit::byte_of_char(text, b));
    let word = &text[from..to];
    if highlight::is_keyword(word, syntax) || !word.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') {
        return None;
    }
    // A drawable named in code or in XML: show it.
    let names_drawable =
        ["R.drawable.", "R.mipmap.", "@drawable/", "@mipmap/"].iter().any(|p| text[..from].ends_with(p));
    if let (true, Some(index), Some(root)) = (names_drawable, index, root) {
        if let Some((picture, file)) = drawable_picture(index, root, rel, word) {
            let size = format!("{} × {} px", picture.width, picture.height);
            let size = if file.ends_with(".xml") { "Vector drawable".to_string() } else { size };
            return Some(HoverCard {
                range: (a, b),
                hash: hash_of(text),
                pinned: false,
                code: Vec::new(),
                notes: vec![format!("{file}  ·  {size}")],
                image: Some(picture),
                texture: Default::default(),
            });
        }
    }
    let card = |code: Vec<(String, Syntax)>, notes: Vec<String>| {
        Some(HoverCard {
            range: (a, b),
            hash: hash_of(text),
            pinned: false,
            code,
            notes,
            image: None,
            texture: Default::default(),
        })
    };
    let line_at = |byte: usize| {
        let start = text[..byte].rfind('\n').map_or(0, |p| p + 1);
        let end = text[byte..].find('\n').map_or(text.len(), |p| byte + p);
        (start, &text[start..end])
    };
    if let (_, Some(local)) = highlight::same_name(text, syntax, from) {
        let (start, line) = line_at(local.at);
        let after = &line[local.at - start + word.len()..];
        let what = match local.kind {
            LocalKind::Variable => "Local variable",
            LocalKind::Parameter => "Parameter",
            LocalKind::LambdaParameter => "Lambda parameter",
        };
        let on_line = line_col(text, text[..local.at].chars().count()).0;
        let mut notes = vec![format!("{what}, declared on line {on_line}")];
        let typed = after.trim_start().starts_with(':');
        let mut shown = line.trim().to_string();
        if !typed {
            let guess = (local.kind == LocalKind::Variable)
                .then(|| after.trim_start().strip_prefix('=').filter(|rest| !rest.starts_with('=')))
                .flatten()
                .and_then(scope::guess_type);
            match guess {
                Some(ty) => {
                    let decl = line[..local.at - start].trim_start();
                    shown = format!("{decl}{word}: {ty}");
                    notes.insert(0, line.trim().to_string());
                }
                None => notes.push("Its type is inferred: only a compiler can tell".to_string()),
            }
        }
        // The first note is the declaration when the card's code is a summary.
        if notes.len() == 2 && notes[0] == line.trim() {
            return card(vec![(shown, syntax), (notes.remove(0), syntax)], notes);
        }
        return card(vec![(shown, syntax)], notes);
    }
    if syntax == Syntax::Kotlin && word == "it" {
        return card(
            vec![("it".to_string(), syntax)],
            vec![
                "The parameter of the lambda it is in".to_string(),
                "Its type is inferred: only a compiler can tell".to_string(),
            ],
        );
    }
    let (index, root) = (index?, root?);
    // On a declaration: the file's own entries say so without a search
    // through every declaration by that name.
    let on_line = line_col(text, a).0;
    let (row_start, row) = line_at(from);
    let on_name = |d: &SymbolHit| scope::name_offset(row, word, d.col) == Some(from - row_start);
    let own =
        index.outline(rel).unwrap_or_default().into_iter().find(|d| d.name == word && d.line == on_line && on_name(d));
    let on_own = own.is_some();
    let mut defs: Vec<SymbolHit> = match own {
        Some(d) => vec![d],
        None => index.defs(word, None, None, 200).unwrap_or_default().into_iter().filter(|d| d.name == word).collect(),
    };
    // `client.onJsAlert` with `client: WebViewClient`: not a project class's
    // `onJsAlert`, only an extension on that type.
    if !on_own {
        let (start, row) = line_at(from);
        if let Some(ty) = scope::library_receiver(text, row, from - start, syntax == Syntax::Kotlin) {
            if !project_declares_type(index, &ty) {
                defs.retain(|d| d.container.is_empty() && d.signature.contains(ty.as_str()));
            }
        }
    }
    if defs.is_empty() {
        let (start, row) = line_at(from);
        return card(Vec::new(), vec![scope::origin(text, row, from - start, word, syntax == Syntax::Kotlin)]);
    }
    let (line, col) = line_col(text, a);
    let describe = |d: &SymbolHit| {
        let mut parts = vec![d.kind.clone()];
        if !d.container.is_empty() {
            parts.push(format!("in {}", d.container));
        }
        if !d.package.is_empty() {
            parts.push(d.package.clone());
        }
        if !d.module.is_empty() {
            parts.push(d.module.clone());
        }
        let file = d.path.rsplit('/').next().unwrap_or(&d.path);
        (
            (d.signature.trim().to_string(), Syntax::from_path(Path::new(&d.path))),
            format!("{} — {file}:{}", parts.join(" · "), d.line),
        )
    };
    // Among those fetched, or, for a name too common to be, from its file.
    let at = |rel: &str, l: u32| {
        defs.iter()
            .find(|d| d.path == rel && d.line == l)
            .cloned()
            .or_else(|| index.outline(rel).unwrap_or_default().into_iter().find(|d| d.name == word && d.line == l))
    };
    let found: Vec<SymbolHit> = match at(rel, line).filter(|_| on_own) {
        // The pointer is on the declaration itself.
        Some(d) => vec![d],
        None => {
            let texts = HashMap::from([(rel.to_string(), text.to_string())]);
            let here = Some((rel.to_string(), line, col));
            match resolve_nav(index, root, &Nav::Definition(word.to_string()), here, texts) {
                NavOutcome::Jump(rel, (l, _)) => at(&rel, l).into_iter().collect(),
                NavOutcome::List { rows, .. } => rows.iter().take(5).filter_map(|r| at(&r.rel, r.line)).collect(),
                NavOutcome::Rename { .. } | NavOutcome::Note(_) => Vec::new(),
            }
        }
    };
    let (mut code, mut notes) = (Vec::new(), Vec::new());
    match found.as_slice() {
        [] => return None,
        [only] => {
            let (line, note) = describe(only);
            code.push(line);
            notes.push(note);
        }
        many => {
            // Which one is meant cannot be told from the text.
            notes.push(if many.len() < 5 {
                format!("{} declarations by this name", many.len())
            } else {
                "Several declarations by this name".to_string()
            });
            for d in many.iter().take(4) {
                let (line, note) = describe(d);
                code.push(line);
                notes.push(note);
            }
        }
    }
    card(code, notes)
}

/// What a lookup found: one place to jump to, or a list for the Find panel.
enum NavOutcome {
    Jump(String, (u32, u32)),
    List {
        title: String,
        rows: Vec<FindRow>,
    },
    /// The places a rename would change, each with whether it is certain.
    Rename {
        rows: Vec<(FindRow, bool)>,
        note: String,
    },
    /// Nowhere to go, and why.
    Note(String),
}

/// The languages that use each other's declarations by name. Files that are
/// of none of them are `None`.
fn language_group(rel: &str) -> Option<u8> {
    if bazel::is_bazel(rel) {
        return Some(3);
    }
    match Path::new(rel).extension()?.to_str()? {
        "kt" | "kts" | "java" | "gradle" | "xml" => Some(0),
        "swift" | "m" | "mm" | "h" => Some(1),
        "rs" => Some(2),
        "dart" => Some(4),
        _ => None,
    }
}

/// The same lookups for a Bazel label, asked for at `line` of the file `rel`.
/// `None` leaves it to the lookup by name.
fn resolve_label(
    index: &Index,
    root: &Path,
    nav: &Nav,
    (rel, line): (&str, u32),
    place: bazel::Place,
    text_of: &mut dyn FnMut(&str) -> String,
) -> Option<NavOutcome> {
    let (dir, name) = match place {
        bazel::Place::File(file) => return matches!(nav, Nav::Definition(_)).then_some(NavOutcome::Jump(file, (1, 1))),
        bazel::Place::Elsewhere(repo) => {
            let note = format!("It is in the repository @{repo}, which is not part of this project.");
            return matches!(nav, Nav::Definition(_)).then_some(NavOutcome::Note(note));
        }
        bazel::Place::Target { dir, name } => (dir, name),
    };
    let decl = bazel::target(index, root, &dir, &name);
    let on_decl = decl.as_ref().is_some_and(|d| d.path == rel && d.line == line);
    match nav {
        Nav::Definition(_) if !on_decl => {
            return Some(match decl {
                Some(d) => NavOutcome::Jump(d.path, (d.line, d.col)),
                None => {
                    let package = if dir.is_empty() { "the top folder" } else { &dir };
                    NavOutcome::Note(format!(
                        "No target called {name} is written out in the BUILD file of {package}: a macro may create it."
                    ))
                }
            });
        }
        Nav::Definition(_) | Nav::Usages(_) | Nav::Rename(_) => {}
        _ => return None,
    }
    if let Nav::Rename(asked) = nav {
        if *asked != name {
            let note = format!("{asked} is a part of the target name {name}, which cannot be renamed from here.");
            return Some(NavOutcome::Rename { rows: Vec::new(), note });
        }
    }
    let mut rows = Vec::new();
    for h in index.refs(&name, None, None, 20_000).map(|(hits, _)| hits).unwrap_or_default() {
        if !bazel::is_bazel(&h.path) {
            continue;
        }
        let text = text_of(&h.path);
        if bazel::names(root, &h.path, &text, (h.line, h.col), &dir, &name) {
            let written = text.lines().nth(h.line.saturating_sub(1) as usize).unwrap_or_default();
            // `//app/lib` is short for `//app/lib:lib`: there the name is the
            // folder's, and changing it would name another package.
            let whole = written.get(..h.col.saturating_sub(1) as usize).is_some_and(|before| before.ends_with(':'));
            let text = written.trim().to_string();
            rows.push((FindRow { tag: "label".to_string(), text, rel: h.path, line: h.line, col: h.col }, whole));
        }
    }
    if let Nav::Rename(_) = nav {
        let short = rows.iter().filter(|(_, whole)| !whole).count();
        let known = decl.is_some();
        for (_, ticked) in &mut rows {
            *ticked &= known;
        }
        if let Some(d) = decl {
            let found =
                FindRow { tag: "declaration".to_string(), text: d.signature, rel: d.path, line: d.line, col: d.col };
            rows.insert(0, (found, true));
        }
        let note = if !known {
            format!("No target called {name} is written out in its BUILD file, so nothing is ticked.")
        } else if short > 0 {
            "Unticked labels are short for a package of the same name: write them out with a colon first.".to_string()
        } else {
            String::new()
        };
        return Some(NavOutcome::Rename { rows, note });
    }
    let rows: Vec<FindRow> = rows.into_iter().map(|(row, _)| row).collect();
    Some(NavOutcome::List { title: format!("Usages of //{dir}:{name} — {} found", rows.len()), rows })
}

/// Two notes as one.
fn with_note(mut note: String, more: String) -> String {
    if !note.is_empty() && !more.is_empty() {
        note.push(' ');
    }
    note + &more
}

/// What a rename of `decls` leaves alone that may need changing by hand.
fn elsewhere_note(index: &Index, name: &str, decls: &[&SymbolHit], family: &[String], beyond: u64) -> String {
    let mut note = String::new();
    if beyond > 0 {
        let uses = if beyond == 1 { "use of the name is" } else { "uses of the name are" };
        note = format!("{beyond} more {uses} in files that don't mention the class, and not listed.");
    }
    // Java reads a Kotlin property through its getter.
    let property = decls.iter().any(|d| d.kind == "property" && d.path.ends_with(".kt"));
    let mut letters = name.chars();
    if let (true, Some(first)) = (property, letters.next()) {
        let rest = first.to_uppercase().to_string() + letters.as_str();
        let of = |name: String| {
            let hits = index.refs_near(&name, family, 2000).unwrap_or_default();
            hits.iter().filter(|h| h.path.ends_with(".java")).count()
        };
        let calls = of(format!("get{rest}")) + of(format!("set{rest}"));
        if calls > 0 {
            note = with_note(note, format!("Java code near it calls get{rest} or set{rest} ({calls} times): change those by hand if they are its own."));
        }
    }
    note
}

/// The uses of a name that is local to a function or a constructor.
fn local_outcome(
    index: &Index,
    nav: &Nav,
    source: &uses::Source,
    same: &[std::ops::Range<usize>],
    local: highlight::Local,
    text_of: &mut dyn FnMut(&str) -> String,
) -> NavOutcome {
    let name = nav.name();
    let mut lines: HashMap<String, uses::Source> = HashMap::new();
    let mut rows: Vec<(FindRow, bool)> = Vec::new();
    for (i, (rel, line, col, sure)) in uses::of_local(index, source, (same, local), text_of).into_iter().enumerate() {
        let is_declaration = same.get(i).is_some_and(|at| at.start == local.at);
        if is_declaration && !matches!(nav, Nav::Rename(_)) {
            continue;
        }
        let tag = match (is_declaration, sure, i < same.len()) {
            (true, ..) => "declaration",
            (_, false, _) => "maybe",
            (_, _, true) => "read",
            _ => "argument",
        };
        let file = lines.entry(rel.clone()).or_insert_with(|| uses::Source::new(&rel, text_of(&rel)));
        let text = file.line(line).trim().to_string();
        rows.push((FindRow { tag: tag.to_string(), text, rel, line, col }, sure));
    }
    if let Nav::Rename(_) = nav {
        rows.sort_by(|(a, _), (b, _)| (&a.rel, a.line, a.col).cmp(&(&b.rel, b.line, b.col)));
        let note = match rows.iter().any(|(_, sure)| !sure) {
            true => "Unticked places name a parameter of another function by the same name, perhaps.".to_string(),
            false => String::new(),
        };
        return NavOutcome::Rename { rows, note };
    }
    let rows: Vec<FindRow> = rows.into_iter().map(|(row, _)| row).collect();
    NavOutcome::List { title: format!("Usages of {name} — {} found", rows.len()), rows }
}

/// The same lookups for an Android resource, named in code or in XML at
/// `here`. `None` when there is none there.
fn resolve_resource(
    index: &Index,
    root: &Path,
    nav: &Nav,
    (rel, line, col): &(String, u32, u32),
    text_of: &mut dyn FnMut(&str) -> String,
) -> Option<NavOutcome> {
    if matches!(nav, Nav::Implementations(_)) {
        return None;
    }
    let text = text_of(rel);
    let row = text.lines().nth(line.saturating_sub(1) as usize)?;
    let in_xml = android::names_resources(rel);
    let is_values = |rel: &str| rel.contains("/values/") || rel.contains("/values-");
    let (kind, name, declares) = if in_xml {
        let named = android::xml_names(row, *line, is_values(rel));
        let found = named.into_iter().find(|n| (n.col..=n.col + n.name.chars().count() as u32).contains(col))?;
        (found.kind, found.name.to_string(), found.declares)
    } else {
        let at = scope::name_offset(row, nav.name(), *col)?;
        let (kind, name) = android::code_resource(&text, row, at)?;
        (kind.to_string(), name.to_string(), false)
    };
    // Code writes the dots of `Theme.App` as underscores.
    let plain = |name: &str| name.replace('.', "_");
    let wanted = plain(&name);
    let files = list_files(root);
    let mut declared: Vec<FindRow> = Vec::new();
    let mut used: Vec<FindRow> = Vec::new();
    for rel in files.iter().filter(|rel| android::is_file_of(rel, &kind, &wanted)) {
        let text = rel.rsplit('/').next().unwrap_or(rel).to_string();
        declared.push(FindRow { tag: "file".to_string(), text, rel: rel.clone(), line: 1, col: 1 });
    }
    let of_file = !declared.is_empty();
    let xml: Vec<&String> = files.iter().filter(|rel| android::names_resources(rel)).collect();
    // Read by several threads: a large project has tens of thousands.
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let search = |rels: &[&String]| {
        let mut found = Vec::new();
        for rel in rels {
            let Ok(text) = std::fs::read_to_string(root.join(rel.as_str())) else { continue };
            for (i, line) in text.lines().enumerate() {
                // Cheap to rule out: the first part of the name is not there.
                if !line.contains(name.split(['.', '_']).next().unwrap_or(&name)) {
                    continue;
                }
                for n in android::xml_names(line, i as u32 + 1, is_values(rel)) {
                    if n.kind == kind && plain(n.name) == wanted {
                        let tag = if n.declares { "declaration" } else { "xml" }.to_string();
                        let text = line.trim().to_string();
                        found.push((n.declares, FindRow { tag, text, rel: rel.to_string(), line: n.line, col: n.col }));
                    }
                }
            }
        }
        found
    };
    let found = std::thread::scope(|threads| {
        let parts = xml.chunks(xml.len().div_ceil(workers).max(1));
        let running: Vec<_> = parts.map(|part| threads.spawn(|| search(part))).collect();
        running.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect::<Vec<_>>()
    });
    for (declares, row) in found {
        if declares { &mut declared } else { &mut used }.push(row);
    }
    // Several modules can have one by the same name.
    let modules: HashSet<String> = declared.iter().map(|d| android::module_dir(&d.rel).to_string()).collect();
    let own = |rel: &str| Some(android::module_dir(rel).to_string()).filter(|m| modules.contains(m));
    let target = own(rel).or_else(|| modules.iter().next().filter(|_| modules.len() == 1).cloned());
    if let Some(target) = &target {
        declared.retain(|d| android::module_dir(&d.rel) == target);
    }
    if matches!(nav, Nav::Definition(_)) && !declares {
        if declared.is_empty() {
            return in_xml.then(|| NavOutcome::Note(format!("@{kind}/{name} isn't declared in this project.")));
        }
        // The default one, not a translation of it.
        declared.sort_by_key(|d| (d.rel.contains("/values-"), !d.rel.contains("/main/"), d.rel.clone(), d.line));
        let defaults = declared.iter().filter(|d| !is_values(&d.rel) || d.rel.contains("/values/")).count();
        if target.is_some() && (defaults <= 1 || of_file) {
            let first = declared.remove(0);
            return Some(NavOutcome::Jump(first.rel, (first.line, first.col)));
        }
        let title = format!("Declarations of @{kind}/{name} — {} found", declared.len());
        return Some(NavOutcome::List { title, rows: declared });
    }
    for h in index.refs(&wanted, None, None, 200_000).map(|(hits, _)| hits).unwrap_or_default() {
        if !matches!(h.kind, RefKind::Read | RefKind::Name) || language_group(&h.path) != Some(0) {
            continue;
        }
        let text = text_of(&h.path);
        let line = text.lines().nth(h.line.saturating_sub(1) as usize).unwrap_or_default();
        let Some(at) = scope::name_offset(line, &wanted, h.col) else { continue };
        if android::code_resource(&text, line, at).is_some_and(|(k, _)| k == kind) {
            let (text, col) = (line.trim().to_string(), line[..at].chars().count() as u32 + 1);
            used.push(FindRow { tag: "code".to_string(), text, rel: h.path, line: h.line, col });
        }
    }
    // Of a module with one of its own, a use is that module's.
    let mut rows: Vec<(FindRow, bool)> = Vec::new();
    for mut row in used {
        let sure = match own(&row.rel) {
            Some(module) => {
                if Some(&module) != target.as_ref() && target.is_some() {
                    continue;
                }
                true
            }
            None => modules.len() <= 1,
        };
        if !sure {
            row.tag = "maybe".to_string();
        }
        rows.push((row, sure));
    }
    rows.sort_by(|(a, _), (b, _)| (&a.rel, a.line, a.col).cmp(&(&b.rel, b.line, b.col)));
    if let Nav::Rename(old) = nav {
        let note = if of_file {
            "This resource is a file: rename the file first, then change its uses here. Nothing is ticked."
        } else if *old != name {
            "A name with dots in it can't be renamed here. Nothing is ticked."
        } else if declared.is_empty() || target.is_none() {
            "It is not clear which declaration is meant: nothing is ticked."
        } else if kind == "id" {
            "Names that view binding makes from this id are not changed."
        } else if rows.iter().any(|(_, sure)| !sure) {
            "Unticked places may mean another module's resource by the same name."
        } else {
            ""
        };
        let known = !of_file && *old == name && !declared.is_empty() && target.is_some();
        rows.iter_mut().for_each(|(_, on)| *on &= known);
        rows.extend(declared.into_iter().filter(|_| !of_file).map(|d| (d, known)));
        rows.sort_by(|(a, _), (b, _)| (&a.rel, a.line, a.col).cmp(&(&b.rel, b.line, b.col)));
        return Some(NavOutcome::Rename { rows, note: note.to_string() });
    }
    let possible = rows.iter().filter(|(_, sure)| !sure).count();
    let title = match possible {
        0 => format!("Usages of @{kind}/{name} — {} found", rows.len()),
        _ => format!("Usages of @{kind}/{name} — {} found, {possible} possible", rows.len() - possible),
    };
    rows.sort_by_key(|(_, sure)| !sure);
    Some(NavOutcome::List { title, rows: rows.into_iter().map(|(row, _)| row).collect() })
}

/// Go to declaration, find usages or find implementations of a name. When
/// the name is a member, the class it belongs to is worked out from the text
/// (see `scope`), so that `floor.update()` is about `NoiseFloor.update` and
/// not every `update` in the project. Runs off the UI thread: `texts` holds
/// the open files as they are in the editor, `here` where the request was
/// made if it was made on this name.
fn resolve_nav(
    index: &Index,
    root: &Path,
    nav: &Nav,
    here: Option<(String, u32, u32)>,
    mut texts: HashMap<String, String>,
) -> NavOutcome {
    let name = nav.name().to_string();
    let mut text_of = |rel: &str| -> String {
        texts
            .entry(rel.to_string())
            .or_insert_with(|| {
                if in_project(rel) {
                    std::fs::read_to_string(root.join(rel)).unwrap_or_default()
                } else {
                    String::new()
                }
            })
            .clone()
    };
    let line_of = |text: &str, line: u32| -> String {
        text.lines().nth(line.saturating_sub(1) as usize).unwrap_or_default().to_string()
    };
    // A label or a target in a Bazel file says which package it means, so it
    // is followed exactly, not by name.
    if let Some((rel, line, col)) = here.as_ref().filter(|(rel, ..)| bazel::is_bazel(rel)) {
        let text = text_of(rel);
        let at = char_index(&text, *line, *col);
        let at = text.char_indices().nth(at).map_or(text.len(), |(i, _)| i);
        if let Some(place) = bazel::place_at(index, root, rel, &text, at) {
            if let Some(outcome) = resolve_label(index, root, nav, (rel, *line), place, &mut text_of) {
                return outcome;
            }
        }
    }

    if let Some(outcome) = here.as_ref().and_then(|here| resolve_resource(index, root, nav, here, &mut text_of)) {
        return outcome;
    }

    // What another language calls by the same name is something else.
    let group = here.as_ref().and_then(|(rel, ..)| language_group(rel));
    let same_language = |path: &str| group.is_none() || language_group(path) == group;

    let is_type = |d: &SymbolHit| {
        ["class", "interface", "object", "enum", "typealias", "record"].iter().any(|k| d.kind.contains(k))
    };
    let last = |container: &str| uses::owner_of(container).to_string();

    if let Nav::Implementations(_) = nav {
        let rows: Vec<FindRow> = index
            .impls_transitive(&name, None)
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, h)| same_language(&h.path))
            .map(|(_, h)| FindRow { tag: h.kind, text: h.signature, rel: h.path, line: h.line, col: h.col })
            .collect();
        return NavOutcome::List { title: format!("Implementations of {name} — {} found", rows.len()), rows };
    }

    const MANY: usize = 2000;
    let mut defs = index.defs(&name, None, None, MANY).unwrap_or_default();
    let fetched = defs.len();
    defs.retain(|d| same_language(&d.path));
    // A name declared in thousands of classes: the declaration asked about
    // may not be among those fetched, but its file knows it.
    if let Some((rel, line, _)) =
        here.as_ref().filter(|(rel, line, _)| !defs.iter().any(|d| d.path == *rel && d.line == *line))
    {
        let own = index.outline(rel).unwrap_or_default().into_iter().find(|d| d.name == name && d.line == *line);
        defs.extend(own);
    }
    let source = here.as_ref().map(|(rel, ..)| uses::Source::new(rel, text_of(rel)));
    // The byte of the name asked about, in the file and in its line.
    let asked =
        source.as_ref().zip(here.as_ref()).and_then(|(s, (_, line, col))| s.place_of_cursor(&name, *line, *col));
    // `val state = other.state`: only the first `state` is declared there.
    let on_name = |d: &SymbolHit| {
        source.as_ref().is_some_and(|s| s.rel == d.path && s.place(&name, d.line, d.col) == asked && asked.is_some())
    };
    let on_decl_found = here
        .as_ref()
        .and_then(|(rel, line, _)| defs.iter().find(|d| d.path == *rel && d.line == *line && on_name(d)))
        .cloned();
    let on_decl = on_decl_found.as_ref();
    if let (Nav::Usages(_) | Nav::Rename(_), Some(source), Some((at, _))) = (nav, &source, asked) {
        if let Some((same, local)) = uses::local_at(source, at) {
            return local_outcome(index, nav, source, &same, local, &mut text_of);
        }
    }
    // The classes with a member by this name.
    let declared_in: HashSet<String> =
        defs.iter().filter(|d| !is_type(d) && !d.container.is_empty()).map(|d| last(&d.container)).collect();
    // On a declaration there is nowhere to go, so ⌘B lists its usages,
    // as Android Studio does.
    let want_usages = matches!(nav, Nav::Usages(_) | Nav::Rename(_)) || on_decl.is_some();

    if let (Nav::Definition(_), Some((rel, line, col))) = (nav, &here) {
        let text = text_of(rel);
        let start: usize = text.split_inclusive('\n').take(line.saturating_sub(1) as usize).map(str::len).sum();
        let row = line_of(&text, *line);
        let in_row = row.char_indices().nth(col.saturating_sub(1) as usize).map_or(row.len(), |(i, _)| i);
        // A name local to a function is declared in this file.
        if let (_, Some(local)) = highlight::same_name(&text, Syntax::from_path(Path::new(rel)), start + in_row) {
            if (local.at..=local.at + name.len()).contains(&(start + in_row)) {
                let what = match local.kind {
                    highlight::LocalKind::Variable => "a local variable",
                    highlight::LocalKind::Parameter => "a parameter",
                    highlight::LocalKind::LambdaParameter => "a lambda parameter",
                };
                return NavOutcome::Note(format!("{name} is {what}, declared here."));
            }
            return NavOutcome::Jump(rel.clone(), line_col(&text, text[..local.at].chars().count()));
        }
        let at = scope::name_offset(&row, &name, *col).unwrap_or(in_row);
        let kotlin = Syntax::from_path(Path::new(rel)) == Syntax::Kotlin;
        // On a library type: an extension of the project's, not a member of
        // one of its classes that happens to share the name.
        if let Some(ty) = scope::library_receiver(&text, &row, at, kotlin) {
            if !project_declares_type(index, &ty) {
                defs.retain(|d| d.container.is_empty() && d.signature.contains(ty.as_str()));
            }
        }
        // Not the project's: say so where the question was asked.
        if defs.is_empty() {
            return NavOutcome::Note(scope::origin(&text, &row, at, &name, kotlin));
        }
    }

    // The class the member belongs to.
    let owner: Option<String> = match (on_decl, &here) {
        (Some(d), _) => (!d.container.is_empty() && !is_type(d)).then(|| last(&d.container)),
        (None, Some((rel, line, col))) => {
            let text = text_of(rel);
            let line_text = line_of(&text, *line);
            let around = || uses::enclosing_owner(index, source.as_ref()?, asked?.0, &declared_in);
            let receiver = match (&source, asked) {
                (Some(source), Some((at, _))) => Some(source.receiver(at)),
                _ => scope::name_offset(&line_text, &name, *col).map(|at| scope::receiver(&line_text, at)),
            };
            match receiver {
                Some(scope::Receiver::Name(x)) => scope::declared_type(&text, &x),
                Some(scope::Receiver::None | scope::Receiver::This) => around().or_else(|| {
                    // A member of the class this file declares, if it has one by that name.
                    let mut own: Vec<String> = defs
                        .iter()
                        .filter(|d| d.path == *rel && !d.container.is_empty() && !is_type(d))
                        .map(|d| last(&d.container))
                        .collect();
                    own.dedup();
                    (own.len() == 1).then(|| own.remove(0))
                }),
                _ => None,
            }
        }
        _ => None,
    };
    let family = owner.as_ref().map(|o| index.family(o).unwrap_or_else(|_| vec![o.clone()])).unwrap_or_default();
    // Likewise the members of the class and its family: asked for by owner
    // when the name is too common for them to be among those fetched.
    if fetched >= MANY {
        for ty in family.iter().take(40) {
            for d in index.defs(&format!("{ty}.{name}"), None, None, 50).unwrap_or_default() {
                if same_language(&d.path) && !defs.iter().any(|o| o.path == d.path && o.line == d.line) {
                    defs.push(d);
                }
            }
        }
    }
    let members: Vec<&SymbolHit> =
        defs.iter().filter(|d| !is_type(d) && family.contains(&last(&d.container))).collect();
    // The name is not a member of that class after all (a local, a
    // library call): fall back to matching by name alone.
    let owner = owner.filter(|_| !members.is_empty());
    let shown_name = match &owner {
        Some(o) => format!("{o}.{name}"),
        None => name.clone(),
    };

    if !want_usages {
        let exact: Vec<&SymbolHit> = members.iter().copied().filter(|d| Some(last(&d.container)) == owner).collect();
        // `Result.Success`, `Topic::asEntity`: the one in that class, or on it.
        let on_type = source.as_ref().zip(asked).and_then(|(s, (at, _))| match s.receiver(at) {
            scope::Receiver::Name(x) if x.starts_with(char::is_uppercase) => Some(x),
            _ => None,
        });
        let on_type: Vec<&SymbolHit> = on_type.map_or(Vec::new(), |x| {
            let extends = format!("{x}.{name}");
            defs.iter().filter(|d| last(&d.container) == x || scope::mentions(&d.signature, &extends)).collect()
        });
        let hits: Vec<&SymbolHit> = match &owner {
            Some(_) if !exact.is_empty() => exact,
            None if !on_type.is_empty() => on_type,
            Some(_) => members,
            None => defs.iter().collect(),
        };
        // A single declaration is a jump, not a list.
        if let [only] = hits.as_slice() {
            let (rel, pos) = (only.path.clone(), (only.line, only.col));
            return NavOutcome::Jump(rel, pos);
        }
        let rows: Vec<FindRow> = hits
            .into_iter()
            .map(|h| FindRow {
                tag: h.kind.clone(),
                text: h.signature.clone(),
                rel: h.path.clone(),
                line: h.line,
                col: h.col,
            })
            .collect();
        return NavOutcome::List { title: format!("Declarations of {shown_name} — {} found", rows.len()), rows };
    }

    let renaming = matches!(nav, Nav::Rename(_));
    let top_level: HashSet<String> =
        defs.iter().filter(|d| !is_type(d) && d.container.is_empty()).map(|d| d.package.clone()).collect();
    // The file being looked at: uses come file by file.
    let mut file: Option<uses::Source> = None;
    let mut beyond = 0;
    let row = |h: &lightdroid_core::query::RefHit, col: u32, tag: &str, text: &str| FindRow {
        tag: tag.to_string(),
        text: text.trim().to_string(),
        rel: h.path.clone(),
        line: h.line,
        col,
    };
    let (mut sure, mut maybe, more) = if owner.is_some() {
        // Files where a call with no receiver is a call on this class.
        let mut inside: HashSet<String> = members.iter().map(|d| d.path.clone()).collect();
        for ty in &family {
            for d in index.defs(ty, None, None, 200).unwrap_or_default() {
                if is_type(&d) {
                    inside.insert(d.path);
                }
            }
        }
        // Its constructor's property is also the name of an argument.
        let constructed: HashSet<String> = members
            .iter()
            .filter_map(|d| {
                let source = uses::Source::new(&d.path, text_of(&d.path));
                let class = source.callee(source.place(&name, d.line, d.col)?.0)?.0.to_string();
                family.contains(&class).then_some(class)
            })
            .collect();
        let member = uses::Member { name: &name, family: &family, inside, constructed, declared_in, top_level };
        // A file that uses the member need not name the class: `it.title`.
        // When no other class has one by that name those are looked at too.
        let only = fetched < MANY && defs.iter().all(|d| members.iter().any(|m| std::ptr::eq(*m, d)));
        let hits = match only {
            true => index.refs(&name, None, None, 200_000).map(|r| r.0),
            false => index.refs_near(&name, &family, 200_000),
        };
        let hits = hits.unwrap_or_default();
        beyond = index.refs(&name, None, None, 0).map_or(0, |r| r.1).saturating_sub(hits.len() as u64);
        let (mut sure, mut maybe) = (Vec::new(), Vec::new());
        for h in hits.iter().filter(|h| same_language(&h.path)) {
            if file.as_ref().is_none_or(|f| f.rel != h.path) {
                file = Some(uses::Source::new(&h.path, text_of(&h.path)));
            }
            let Some(source) = file.as_mut() else { continue };
            let Some((at, in_line)) = source.place(&name, h.line, h.col) else { continue };
            let col = source.column(h.line, in_line);
            match member.judge(source, h, at) {
                uses::Verdict::Yes => sure.push(row(h, col, h.kind.label(), source.line(h.line))),
                uses::Verdict::Maybe => maybe.push(row(h, col, "maybe", source.line(h.line))),
                uses::Verdict::No => {}
            }
        }
        (sure, maybe, None)
    } else {
        // A rename has to have them all; a list is long enough before that.
        let limit = if renaming { 200_000 } else { 2000 };
        let (hits, total) = index.refs(&name, None, None, limit).unwrap_or_default();
        // A function or property of no class: the one the cursor is on, or
        // the only one there is.
        let single = on_decl.or(defs.first().filter(|d| {
            defs.len() == 1
                || top_level.len() == 1 && declared_in.is_empty() && defs.iter().all(|o| o.package == d.package)
        }));
        let function = single.filter(|d| d.container.is_empty() && !is_type(d) && language_group(&d.path) == Some(0));
        let mut dropped = 0;
        // A type declared inside another, when other types share its name:
        // `LoginState.Success` beside `Result.Success`. Which one a use means
        // shows in how it is written or imported.
        let rivals: Vec<&SymbolHit> = defs.iter().filter(|d| is_type(d)).collect();
        let target = on_decl.filter(|d| is_type(d) && !d.container.is_empty() && rivals.len() > 1);
        let (mut sure, mut maybe) = (Vec::new(), Vec::new());
        for h in hits.iter().filter(|h| same_language(&h.path)) {
            if file.as_ref().is_none_or(|f| f.rel != h.path) {
                file = Some(uses::Source::new(&h.path, text_of(&h.path)));
            }
            let Some(source) = file.as_mut() else { continue };
            let place = source.place(&name, h.line, h.col);
            let col = place.map_or(h.col, |(_, in_line)| source.column(h.line, in_line));
            let found = row(h, col, h.kind.label(), source.line(h.line));
            if let (Some(d), Some((at, _))) = (function, place) {
                match uses::judge_top_level(d, &top_level, &declared_in, source, h, at) {
                    uses::Verdict::Yes => sure.push(found),
                    uses::Verdict::Maybe => maybe.push(FindRow { tag: "maybe".to_string(), ..found }),
                    uses::Verdict::No => dropped += 1,
                }
                continue;
            }
            // The name of an argument is a parameter's, whatever this is.
            if h.kind == RefKind::Argument {
                dropped += 1;
                continue;
            }
            let (text, line_text) = (&source.text, source.line(h.line));
            let Some(d) = target else {
                sure.push(found);
                continue;
            };
            let outer = last(&d.container);
            let others: Vec<String> = rivals
                .iter()
                .filter(|o| o.container != d.container)
                .map(|o| last(&o.container))
                .filter(|c| !c.is_empty())
                .collect();
            let written = |text: &str, outer: &str| scope::mentions(text, &format!("{outer}.{name}"));
            let imported = |outer: &str| {
                text.lines()
                    .map(str::trim)
                    .filter(|l| l.starts_with("import "))
                    .any(|l| written(l, outer) || l.trim_end_matches(';').ends_with(&format!(".{outer}.*")))
            };
            if written(line_text, &outer) || h.path == d.path {
                sure.push(found);
            } else if others.iter().any(|o| written(line_text, o)) {
                // Another type's.
            } else if imported(&outer) {
                sure.push(found);
            } else if !others.iter().any(|o| imported(o)) {
                maybe.push(FindRow { tag: "maybe".to_string(), ..found });
            }
        }
        (sure, maybe, (total as usize > hits.len()).then_some(total - dropped))
    };

    if let Nav::Rename(_) = nav {
        // What declares the name: the members of the class and its family,
        // the declaration the cursor is on, or everything by that name.
        let decls: Vec<&SymbolHit> = if owner.is_some() {
            members.clone()
        } else if let Some(d) = on_decl {
            defs.iter().filter(|o| o.container == d.container && o.package == d.package).collect()
        } else {
            defs.iter().collect()
        };
        let places: HashSet<(&str, &str)> = defs.iter().map(|d| (d.container.as_str(), d.package.as_str())).collect();
        // Certain only when it is clear which declaration is meant.
        let known = !decls.is_empty() && (owner.is_some() || on_decl.is_some() || places.len() == 1);
        let note = if decls.is_empty() {
            format!("No declaration of {name} is in the index: it may be a local name, so every use by that name is listed and none is ticked.")
        } else if !known {
            format!("{} declarations are called {name} and it is not clear which is meant: nothing is ticked. Start from the declaration to be exact.", places.len())
        } else if !maybe.is_empty() {
            "Unticked places could not be told apart from another declaration by that name.".to_string()
        } else {
            String::new()
        };
        let note = with_note(note, elsewhere_note(index, &name, &decls, &family, beyond));
        let mut rows: Vec<(FindRow, bool)> = decls
            .iter()
            .map(|d| {
                let text = text_of(&d.path);
                let found = FindRow {
                    tag: "declaration".to_string(),
                    text: line_of(&text, d.line).trim().to_string(),
                    rel: d.path.clone(),
                    line: d.line,
                    col: d.col,
                };
                (found, known)
            })
            .collect();
        rows.extend(sure.into_iter().map(|r| (r, known)));
        rows.extend(maybe.into_iter().map(|r| (r, false)));
        // By file, then in reading order.
        rows.sort_by(|(a, _), (b, _)| (&a.rel, a.line, a.col).cmp(&(&b.rel, b.line, b.col)));
        rows.dedup_by(|(a, _), (b, _)| (&a.rel, a.line, a.col) == (&b.rel, b.line, b.col));
        return NavOutcome::Rename { rows, note };
    }

    let title = match (more, maybe.len()) {
        (Some(total), _) => format!("Usages of {shown_name} — first {} of {total}", sure.len() + maybe.len()),
        (None, 0) => format!("Usages of {shown_name} — {} found", sure.len()),
        (None, possible) => format!("Usages of {shown_name} — {} found, {possible} possible", sure.len()),
    };
    sure.append(&mut maybe);
    NavOutcome::List { title, rows: sure }
}

/// The file as it is on `branch`, if the branch has it.
fn file_at(path: &Path, branch: &str) -> Option<String> {
    let (dir, name) = (path.parent()?, path.file_name()?.to_str()?);
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["show", "--no-textconv", &format!("{branch}:./{name}")])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8(out.stdout).ok()).flatten()
}

/// What `git diff --name-status -z` says: a status, a path, and so on.
/// Whatever is not an addition or a deletion counts as a difference.
fn parse_name_status(out: &str) -> Vec<(char, String)> {
    let mut parts = out.split('\0').filter(|part| !part.is_empty());
    let mut files = Vec::new();
    while let (Some(status), Some(path)) = (parts.next(), parts.next()) {
        let status = match status.chars().next() {
            Some('A') => 'A',
            Some('D') => 'D',
            _ => 'M',
        };
        files.push((status, path.to_string()));
    }
    files
}

/// The files under `root` that differ from `branch`: as they are on disk,
/// committed or not, with new files git does not track yet. Nothing is
/// fetched: the branch is read as this Mac has it.
fn changed_files(root: &Path, branch: &str) -> Result<Vec<(char, String)>, String> {
    let git = |args: &[&str]| {
        let out =
            std::process::Command::new("git").arg("-C").arg(root).args(args).output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).to_string())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("git could not compare").to_string())
        }
    };
    let mut files =
        parse_name_status(&git(&["diff", "--name-status", "--no-renames", "--relative", "-z", branch, "--"])?);
    let new = git(&["ls-files", "--others", "--exclude-standard", "-z"]).unwrap_or_default();
    files.extend(new.split('\0').filter(|path| !path.is_empty()).map(|path| ('A', path.to_string())));
    files.retain(|(_, rel)| in_project(rel));
    files.sort_by(|a, b| {
        a.1.rsplit_once('/').unwrap_or(("", a.1.as_str())).cmp(&b.1.rsplit_once('/').unwrap_or(("", b.1.as_str())))
    });
    files.dedup_by(|a, b| a.1 == b.1);
    files.truncate(5000);
    Ok(files)
}

/// The branches of the repository `dir` is in, most recently committed
/// first. Only the local ones: what a remote has is not this editor's to show.
fn branches(dir: &Path) -> Vec<(String, bool)> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["for-each-ref", "--sort=-committerdate", "--format=%(refname)", "refs/heads"])
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(out) = out else { return Vec::new() };
    let mut all = parse_branches(&String::from_utf8_lossy(&out.stdout));
    all.sort_by_key(|(_, remote)| *remote);
    all
}

/// The commits to offer for comparing with, newest first: those that
/// changed the file, or the latest of the folder's repository. Read from
/// what this Mac has; nothing is fetched.
fn commits(path: &Path, whole: bool) -> Vec<(String, String, String)> {
    let dir = if whole { path } else { path.parent().unwrap_or(Path::new(".")) };
    let mut git = std::process::Command::new("git");
    git.arg("-C").arg(dir).args(["log", "-n", "100", "--format=%h%x09%cr%x09%s"]);
    if let Some(name) = path.file_name().filter(|_| !whole) {
        git.arg("--").arg(Path::new(".").join(name));
    }
    match git.stderr(std::process::Stdio::null()).output() {
        Ok(out) if out.status.success() => parse_commits(&String::from_utf8_lossy(&out.stdout)),
        _ => Vec::new(),
    }
}

/// What `git log --format=%h%x09%cr%x09%s` says: an id, how long ago and
/// the first line of the message on each line.
fn parse_commits(log: &str) -> Vec<(String, String, String)> {
    log.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let (id, when) = (parts.next()?.trim(), parts.next()?.trim());
            let ok = !id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit());
            ok.then(|| (id.to_string(), when.to_string(), parts.next().unwrap_or("").trim().to_string()))
        })
        .collect()
}

/// Whether what was typed can be handed to git as a revision: not an
/// option, and nothing that would be read as more than one argument or as
/// a range of commits.
fn is_revision(typed: &str) -> bool {
    !typed.is_empty()
        && !typed.starts_with('-')
        && !typed.contains("..")
        && !typed.chars().any(|c| c.is_whitespace() || c.is_control() || c == ':')
}

/// The commit a typed revision stands for (an id, a tag, `HEAD~2`), as
/// its short id; nothing when git knows none by that name.
fn resolve_revision(dir: &Path, typed: &str) -> Option<String> {
    if !is_revision(typed) {
        return None;
    }
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--verify", "--quiet", "--short", &format!("{typed}^{{commit}}")])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let id = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit())).then_some(id)
}

fn parse_branches(refs: &str) -> Vec<(String, bool)> {
    refs.lines()
        .filter_map(|r| match r.trim().strip_prefix("refs/heads/") {
            Some(local) => Some((local.to_string(), false)),
            // origin/HEAD only points at another branch in the list.
            None => {
                r.trim().strip_prefix("refs/remotes/").filter(|b| !b.ends_with("/HEAD")).map(|b| (b.to_string(), true))
            }
        })
        .collect()
}

/// The file as last committed, if it is tracked by git.
fn committed(path: &Path) -> Option<String> {
    let (dir, name) = (path.parent()?, path.file_name()?.to_str()?);
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["show", "--no-textconv", &format!("HEAD:./{name}")])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8(out.stdout).ok()).flatten()
}

fn is_markdown(path: &Path) -> bool {
    matches!(path.extension().and_then(|e| e.to_str()), Some("md" | "markdown"))
}

/// 1-based line and column of a char index.
fn line_col(text: &str, char_idx: usize) -> (u32, u32) {
    let (mut line, mut col) = (1u32, 1u32);
    for c in text.chars().take(char_idx) {
        if c == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// Char index of a 1-based line and column, clamped to the line.
fn char_index(text: &str, line: u32, col: u32) -> usize {
    let mut index = 0usize;
    for (i, l) in text.split('\n').enumerate() {
        let len = l.chars().count();
        if i as u32 + 1 == line {
            return index + (col.saturating_sub(1) as usize).min(len);
        }
        index += len + 1;
    }
    text.chars().count()
}

/// The identifier touching a char index, if any.
fn word_at(text: &str, char_idx: usize) -> Option<String> {
    let chars: Vec<char> = {
        // Only the cursor's line is needed.
        let byte = text.char_indices().nth(char_idx).map_or(text.len(), |(b, _)| b);
        let start = text[..byte].rfind('\n').map_or(0, |p| p + 1);
        let end = text[byte..].find('\n').map_or(text.len(), |p| byte + p);
        let col = text[start..byte].chars().count();
        let line: Vec<char> = text[start..end].chars().collect();
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let mut a = col.min(line.len());
        let mut b = a;
        while a > 0 && is_word(line[a - 1]) {
            a -= 1;
        }
        while b < line.len() && is_word(line[b]) {
            b += 1;
        }
        line[a..b].to_vec()
    };
    let word: String = chars.into_iter().collect();
    (!word.is_empty() && !word.chars().next().unwrap().is_numeric()).then_some(word)
}

/// Every file under `root` that the project tree would show, relative to it.
fn list_files(root: &Path) -> Vec<String> {
    let others = inner_worktrees(root);
    let mut builder = ignore::WalkBuilder::new(root);
    builder.hidden(true).follow_links(false).filter_entry(move |e| {
        if !e.file_type().is_some_and(|t| t.is_dir()) {
            return true;
        }
        match e.file_name().to_string_lossy().as_ref() {
            _ if others.iter().any(|o| o == e.path()) => false,
            "node_modules" => false,
            "build" => !e
                .path()
                .parent()
                .is_some_and(|p| p.join("build.gradle.kts").exists() || p.join("build.gradle").exists()),
            _ => true,
        }
    });
    let mut out: Vec<String> = builder
        .build()
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .filter_map(|e| e.path().strip_prefix(root).ok().map(|p| p.to_string_lossy().replace('\\', "/")))
        .collect();
    out.sort();
    out
}

/// The part of what was typed that is about the name itself: the member in
/// `Owner.member`, the file in `folder/file`.
fn typed_name<'a>(query: &'a str, item: &PaletteItem) -> &'a str {
    let query = query.trim().trim_end_matches('.');
    let mark = if item.pos.is_some() { '.' } else { '/' };
    query.rsplit(mark).next().unwrap_or(query)
}

/// One result of a search: its icon, its name with the letters that match
/// marked, and where it is, as much as there is room for.
fn palette_row(ui: &egui::Ui, rect: egui::Rect, item: &PaletteItem, icon: tree::Icon, query: &str) {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let font = egui::TextStyle::Button.resolve(ui.style());
    let name = item.title.trim_start();
    let left = rect.left() + 8.0 + (item.title.len() - name.len()) as f32 * 4.0;
    tree::paint_icon(&painter, egui::pos2(left + 8.0, rect.center().y), icon, tree::file_color(&item.title));

    let letters = uses::named_letters(typed_name(query, item), name);
    let mut job = egui::text::LayoutJob::default();
    for (i, c) in name.chars().enumerate() {
        let color = if letters.contains(&i) { theme::MARK.1 } else { theme().text };
        job.append(c.encode_utf8(&mut [0; 4]), 0.0, egui::TextFormat::simple(font.clone(), color));
    }
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let at = egui::pos2(left + 24.0, rect.center().y - galley.size().y / 2.0);
    for run in letters.chunk_by(|a, b| a + 1 == *b) {
        let x = |i: usize| galley.pos_from_cursor(egui::text::CCursor::new(i)).left();
        let (from, to) = (x(run[0]), x(run[run.len() - 1] + 1));
        let mark = egui::Rect::from_x_y_ranges(at.x + from..=at.x + to, at.y..=at.y + galley.size().y);
        painter.rect_filled(mark.expand2(egui::vec2(0.5, 1.0)), 3.0, theme::MARK.0);
    }
    let end = at.x + galley.size().x + 12.0;
    painter.galley(at, galley, theme().text);

    let small = FontId::new(font.size * 0.95, font.family);
    let mut job = egui::text::LayoutJob::simple_singleline(item.detail.clone(), small, theme().dim);
    job.wrap = egui::text::TextWrapping::truncate_at_width((rect.right() - 8.0 - end).max(0.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    painter.galley(egui::pos2(end, rect.center().y - galley.size().y / 2.0), galley, theme().dim);
}

/// A declaration's name in a list: `load()`, `Foo`.
fn shown_name(h: &SymbolHit) -> String {
    match h.kind.as_str() {
        "fun" => format!("{}()", h.name),
        _ => h.name.clone(),
    }
}

/// Declarations `query` names, best first, each with its rank (see
/// `uses::name_rank`). `Owner.member` looks for a member of that class.
fn match_symbols(index: &Index, query: &str, limit: usize) -> Vec<(u8, SymbolHit)> {
    // A dot just typed is still about the name before it.
    let query = query.trim_end_matches('.');
    let (owner, name) = query.rsplit_once('.').map_or((None, query), |(owner, name)| (Some(owner), name));
    let find = |pattern: String| {
        let pattern = owner.map_or(pattern.clone(), |owner| format!("{owner}.{pattern}"));
        index.defs(&pattern, None, None, 400).unwrap_or_default()
    };
    // Those that start with it are asked for on their own: in a large project
    // the others alone can be more than are fetched.
    let mut hits = find(format!("{name}*"));
    hits.extend(find(format!("*{name}*")));
    if owner.is_none() {
        hits.extend(index.defs_spelled(name, |found| uses::name_rank(name, found), 400).unwrap_or_default());
    }
    let mut seen = HashSet::new();
    hits.retain(|h| seen.insert((h.path.clone(), h.line, h.col)));
    let mut hits: Vec<(u8, SymbolHit)> =
        hits.into_iter().filter_map(|h| Some((uses::name_rank(name, &h.name)?, h))).collect();
    hits.sort_by_key(|(rank, h)| {
        let kind = match h.kind.as_str() {
            "fun" => 1,
            "property" | "enum entry" => 2,
            _ => 0,
        };
        (*rank, kind, h.name.len(), h.path.len())
    });
    hits.truncate(limit);
    hits
}

/// Files whose name matches `query`, best first, each with its rank (see
/// `uses::name_rank`): `upvm` finds `UserProfileViewModel.kt`. A query
/// containing `/` matches against the whole path.
fn match_files<'a>(files: &'a [String], query: &str, limit: usize) -> Vec<(u8, &'a String)> {
    if query.is_empty() {
        return Vec::new();
    }
    let by_path = query.contains('/');
    let lower = query.to_lowercase();
    let mut scored: Vec<(u8, usize, usize, &String)> = files
        .iter()
        .filter_map(|rel| {
            let name = rel.rsplit('/').next().unwrap_or(rel);
            let rank = if by_path {
                let path = rel.to_lowercase();
                let starts = path.starts_with(&lower);
                path.contains(&lower).then_some(if path == lower { 0 } else { 2 - u8::from(starts) })?
            } else if name.rsplit_once('.').is_some_and(|(stem, _)| stem.to_lowercase() == lower) {
                0
            } else {
                uses::name_rank(query, name)?
            };
            Some((rank, name.len(), rel.len(), rel))
        })
        .collect();
    scored.sort();
    scored.into_iter().take(limit).map(|s| (s.0, s.3)).collect()
}

/// Whether a change to this path (relative to the project) matters to the
/// editor. Build output, caches and git's own bookkeeping do not; a commit or
/// a checkout does, and shows as a change to HEAD or a branch.
pub(crate) fn worth_watching(rel: &Path) -> bool {
    let parts: Vec<_> = rel.iter().map(|p| p.to_string_lossy()).collect();
    if parts.first().is_some_and(|p| p == ".git") {
        return parts.len() == 2 && parts[1] == "HEAD" || parts.get(1).is_some_and(|p| p == "refs");
    }
    let in_sources = parts.iter().any(|p| p == "src");
    !parts.iter().any(|p| {
        matches!(p.as_ref(), ".lightdroid" | ".gradle" | ".idea" | ".kotlin" | ".git" | "node_modules")
            || p.starts_with("bazel-")
            || (p == "build" && !in_sources)
    })
}

/// Watches the project folder, and git's when it is elsewhere: for a worktree,
/// or a project inside a bigger repository. The first change after a quiet spell sends one
/// `FsChanged`; more are held back until the editor has dealt with it.
fn watch(
    root: &Path,
    pending: Arc<std::sync::atomic::AtomicBool>,
    tx: Sender<Msg>,
    ctx: egui::Context,
) -> Option<notify::RecommendedWatcher> {
    use notify::Watcher;
    use std::sync::atomic::Ordering;
    let base = root.to_path_buf();
    let git = git_dir(root).filter(|git| !git.starts_with(root)).map(|git| git.canonicalize().unwrap_or(git));
    let refs = git.as_deref().map(|git| common_dir(git).join("refs"));
    let (head, branches) = (git.as_deref().map(|git| git.join("HEAD")), refs.clone());
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        if matches!(event.kind, notify::EventKind::Access(_)) {
            return;
        }
        let relevant = event.paths.iter().any(|p| {
            p.strip_prefix(&base).is_ok_and(worth_watching)
                || head.as_ref() == Some(p)
                || branches.as_ref().is_some_and(|refs| p.starts_with(refs))
        });
        if relevant && !pending.swap(true, Ordering::Relaxed) {
            let _ = tx.send(Msg::FsChanged);
            ctx.request_repaint();
        }
    })
    .ok()?;
    watcher.watch(root, notify::RecursiveMode::Recursive).ok()?;
    // Without these the project still opens, and follows its own files.
    if let (Some(git), Some(refs)) = (git, refs) {
        let _ = watcher.watch(&git, notify::RecursiveMode::NonRecursive);
        let _ = watcher.watch(&refs, notify::RecursiveMode::Recursive);
    }
    Some(watcher)
}

pub(crate) fn read_branch(root: &Path) -> String {
    git_dir(root)
        .and_then(|git| std::fs::read_to_string(git.join("HEAD")).ok())
        .map(|s| {
            s.trim().strip_prefix("ref: refs/heads/").map_or_else(|| s.trim().chars().take(8).collect(), str::to_string)
        })
        .unwrap_or_default()
}

/// Changes whenever HEAD moves (commit, checkout, pull), read straight from
/// the files in `.git` so no git process has to run.
fn head_id(root: &Path) -> String {
    let Some(git) = git_dir(root) else { return String::new() };
    let common = common_dir(&git);
    let head = std::fs::read_to_string(git.join("HEAD")).unwrap_or_default();
    let target = head.trim().strip_prefix("ref: ").map(|r| {
        std::fs::read_to_string(common.join(r)).unwrap_or_else(|_| {
            format!("{:?}", std::fs::metadata(common.join("packed-refs")).and_then(|m| m.modified()).ok())
        })
    });
    format!("{head}{}", target.unwrap_or_default())
}

/// Whether these events complete a double tap of Shift. Read from the events,
/// not from the state at frame time: a quick tap can go down and up again
/// between two frames. Anything else pressed in between cancels it; Shift
/// itself also arrives as a key press, which must not.
fn double_shift(events: &[egui::Event], was_down: &mut bool, last_tap: &mut Option<Instant>) -> bool {
    let mut hit = false;
    for event in events {
        match event {
            egui::Event::ModifiersChanged(mods) => {
                if mods.shift && !*was_down {
                    match *last_tap {
                        _ if !mods.shift_only() => *last_tap = None,
                        Some(t) if t.elapsed().as_millis() < 500 => {
                            *last_tap = None;
                            hit = true;
                        }
                        _ => *last_tap = Some(Instant::now()),
                    }
                } else if mods.any() && !mods.shift_only() {
                    *last_tap = None;
                }
                *was_down = mods.shift;
            }
            egui::Event::Key { key: Key::ShiftLeft | Key::ShiftRight, .. } => {}
            egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::PointerButton { .. } => *last_tap = None,
            _ => {}
        }
    }
    hit
}

/// Turns off a font's ligatures, so `!=` and `>=` show as typed instead of
/// as one combined symbol. The text layout always applies the features named
/// `calt` and `liga`; renaming them in the font's own table leaves nothing to
/// apply. The new names sort in the same place, so the table stays ordered.
/// Does nothing to a font collection or to data it cannot read.
fn without_ligatures(font: &mut [u8]) {
    let u16_at = |d: &[u8], at: usize| d.get(at..at + 2).map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])));
    let u32_at = |d: &[u8], at: usize| d.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let Some(tables) = u16_at(font, 4) else { return };
    let gsub = (0..tables).map(|i| 12 + i * 16).find(|&rec| font.get(rec..rec + 4) == Some(b"GSUB"));
    let Some(gsub) = gsub.and_then(|rec| u32_at(font, rec + 8)) else { return };
    let Some(list) = u16_at(font, gsub + 6).map(|off| gsub + off) else { return };
    let Some(count) = u16_at(font, list) else { return };
    for i in 0..count {
        let at = list + 2 + i * 6;
        if let Some(tag) = font.get_mut(at..at + 4) {
            if tag == b"calt" || tag == b"liga" {
                tag[3] = b'0';
            }
        }
    }
}

/// First font file that exists, as (bytes, index within the file).
fn load_font(candidates: &[(&str, u32)]) -> Option<(Vec<u8>, u32)> {
    let home = std::env::var("HOME").unwrap_or_default();
    candidates.iter().find_map(|(path, index)| {
        let path = path.replace('~', &home);
        std::fs::read(path).ok().map(|bytes| (bytes, *index))
    })
}

/// JetBrains Mono for code and Inter for the interface when they are on this
/// Mac (Android Studio ships both), otherwise the system fonts. The fonts
/// built into egui stay as fallbacks for symbols.
///
/// `review` is the key of the theme for reviews.
fn setup_fonts(ctx: &egui::Context, review: &str) {
    const JBR: &str = "/Applications/Android Studio.app/Contents/jbr/Contents/Home/lib/fonts";
    let code = load_font(&[
        ("~/Library/Fonts/JetBrainsMono-Regular.ttf", 0),
        ("/Library/Fonts/JetBrainsMono-Regular.ttf", 0),
        (&format!("{JBR}/JetBrainsMono-Regular.ttf"), 0),
        ("~/Applications/Android Studio.app/Contents/jbr/Contents/Home/lib/fonts/JetBrainsMono-Regular.ttf", 0),
        ("/System/Library/Fonts/SFNSMono.ttf", 0),
        ("/System/Library/Fonts/Menlo.ttc", 0),
    ]);
    let interface = load_font(&[
        ("~/Library/Fonts/Inter-Regular.otf", 0),
        ("~/Library/Fonts/Inter-Regular.ttf", 0),
        ("/Library/Fonts/Inter-Regular.otf", 0),
        (&format!("{JBR}/Inter-Regular.otf"), 0),
        ("/System/Library/Fonts/SFNS.ttf", 0),
        ("/System/Library/Fonts/HelveticaNeue.ttc", 0),
    ]);
    let mut fonts = egui::FontDefinitions::default();
    for (name, family, loaded) in [
        ("lightdroid-code", egui::FontFamily::Monospace, code),
        ("lightdroid-ui", egui::FontFamily::Proportional, interface),
    ] {
        if let Some((mut bytes, index)) = loaded {
            // Also in the interface font, which would turn the x in
            // `Mapper0000x31` into a multiplication sign.
            without_ligatures(&mut bytes);
            let mut data = egui::FontData::from_owned(bytes);
            data.index = index;
            fonts.font_data.insert(name.to_string(), Arc::new(data));
            fonts.families.entry(family).or_default().insert(0, name.to_string());
        }
    }
    // The editor's own family: the theme's font for code when it has one,
    // then what the rest of the window uses for code. The same for reviews,
    // which can have another theme.
    let own = theme();
    let review = theme::known(review).unwrap_or(own);
    for (family, theme) in [(highlight::CODE_FAMILY, own), (highlight::REVIEW_FAMILY, review)] {
        let mut names = fonts.families.get(&egui::FontFamily::Monospace).cloned().unwrap_or_default();
        if let Some((mut bytes, _)) = load_font(&[(theme.code_font, 0)]) {
            without_ligatures(&mut bytes);
            let mut data = egui::FontData::from_owned(bytes);
            // The system's own font for code starts out light.
            if data.variation_axes().iter().any(|axis| axis.tag == "wght") {
                data.tweak.coords.push(b"wght", 400.0);
            }
            fonts.font_data.insert(family.to_string(), Arc::new(data));
            names.insert(0, family.to_string());
        }
        fonts.families.insert(egui::FontFamily::Name(family.into()), names);
    }
    ctx.set_fonts(fonts);
}

/// Where imported colour schemes are kept: beside the editor's settings.
fn themes_dir() -> PathBuf {
    // Somewhere else for a scripted run, which leaves the real ones alone.
    if let Some(dir) = std::env::var_os("LIGHTDROID_THEMES") {
        return PathBuf::from(dir);
    }
    eframe::storage_dir("lightdroid-ide").unwrap_or_else(std::env::temp_dir).join("themes")
}

fn setup_style(ctx: &egui::Context, saved: Option<String>) {
    // ⌘+ and ⌘− are for the text (`text_keys`), not for the whole interface.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    theme::load_custom(&themes_dir());
    let saved = std::env::var("LIGHTDROID_THEME").ok().or(saved);
    theme::select(saved.as_deref().unwrap_or(""), ctx);
    setup_fonts(ctx, "");
    ctx.all_styles_mut(|s| {
        // Tooltips are for whoever stops to wonder: they wait, and passing
        // from one row to the next does not bring up one after another.
        s.interaction.tooltip_delay = 1.0;
        s.interaction.tooltip_grace_time = 0.0;
        use egui::TextStyle::*;
        s.text_styles.insert(Body, FontId::proportional(13.0));
        s.text_styles.insert(Button, FontId::proportional(13.0));
        s.text_styles.insert(Small, FontId::proportional(11.5));
        s.text_styles.insert(Monospace, FontId::monospace(12.0));
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(8.0, 3.0);
    });
}

#[cfg(test)]
#[path = "./app_test.rs"]
mod app_test;

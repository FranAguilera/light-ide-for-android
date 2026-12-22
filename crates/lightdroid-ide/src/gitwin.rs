//! The Changes and History window: a window of its own beside the editor,
//! for the local repository only. Changes lists what differs from the last
//! commit, with a box to commit the ticked files; History lists the commits,
//! what each changed, and squashes the newest ones into one. Both show a
//! file's difference side by side, read-only: a double click opens the file
//! in the editor. git runs on a thread of its own, so a large repository
//! never stops the window.

use crate::compare::{self, Side};
use crate::git::{self, Change, Commit, Kind, Repo};
use crate::highlight::{self, Syntax};
use crate::theme::{self, theme};
use eframe::egui::{self, Align2, Color32, FontId, Key, Modifiers, RichText, Sense};
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The window's id among the app's windows.
pub fn id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("changes and history")
}

/// Unchanged lines kept around each difference.
const CONTEXT: usize = 3;

/// How long changes on disk must stop before the repository is read again.
const SETTLE: Duration = Duration::from_millis(300);

/// Whether a change at this path, under the repository's top folder or in
/// git's own folder (`in_git`), can change what the window shows. Build
/// output and caches cannot; git's index, HEAD and branches can.
pub fn matters(rel: &Path, in_git: bool) -> bool {
    if in_git {
        let first = rel.iter().next().map(|p| p.to_string_lossy());
        return matches!(first.as_deref(), Some("index" | "HEAD" | "packed-refs" | "refs"));
    }
    crate::app::worth_watching(rel)
}

/// Watches the repository, and git's folder when it is elsewhere.
fn watch(repo: &Repo, changed: Arc<AtomicBool>, ctx: egui::Context) -> Option<notify::RecommendedWatcher> {
    use notify::Watcher;
    let (top, git) = (repo.top.clone(), repo.git_dir()?);
    let git_outside = !git.starts_with(&top);
    let (top_seen, git_seen) = (top.clone(), git.clone());
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        if matches!(event.kind, notify::EventKind::Access(_)) {
            return;
        }
        let relevant = event.paths.iter().any(|p| match p.strip_prefix(&git_seen) {
            Ok(rel) => matters(rel, true),
            Err(_) => p.strip_prefix(&top_seen).is_ok_and(|rel| matters(rel, false)),
        });
        if relevant && !changed.swap(true, Ordering::Relaxed) {
            ctx.request_repaint();
        }
    })
    .ok()?;
    watcher.watch(&top, notify::RecursiveMode::Recursive).ok()?;
    if git_outside {
        watcher.watch(&git, notify::RecursiveMode::Recursive).ok()?;
    }
    Some(watcher)
}

/// The most commits listed.
const HISTORY: usize = 1000;

/// The most older commits a search through all the history lists.
const MOST_OLDER: usize = 1000;

/// The height of a commit in History.
const COMMIT_ROW: f32 = 46.0;

/// The id of the box that filters the commits.
fn filter_id() -> egui::Id {
    egui::Id::unique("history filter")
}

/// One row of a side-by-side difference.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Row {
    /// A line of each side, or of one, counted from 0. `changed` inside a
    /// difference.
    Line { old: Option<usize>, new: Option<usize>, changed: bool },
    /// This many unchanged lines left out.
    Gap(usize),
}

/// The rows that show `diffs` between texts of `old_len` and `new_len`
/// lines: each difference with a few unchanged lines around it, or every
/// line when `whole`.
pub fn rows(diffs: &[compare::Diff], old_len: usize, new_len: usize, whole: bool) -> Vec<Row> {
    let mut out = Vec::new();
    // Unchanged lines from `o` and `n`: all of them, or their ends.
    let same = |out: &mut Vec<Row>, o: usize, n: usize, len: usize, first: bool, last: bool| {
        let head = if first { 0 } else { CONTEXT };
        let tail = if last { 0 } else { CONTEXT };
        let line = |k: usize| Row::Line { old: Some(o + k), new: Some(n + k), changed: false };
        // A gap of one line hides nothing worth hiding.
        if whole || len <= head + tail + 1 {
            out.extend((0..len).map(line));
        } else {
            out.extend((0..head).map(line));
            out.push(Row::Gap(len - head - tail));
            out.extend((len - tail..len).map(line));
        }
    };
    let (mut o, mut n) = (0, 0);
    for (i, d) in diffs.iter().enumerate() {
        same(&mut out, o, n, d.old.start.saturating_sub(o), i == 0, false);
        let (a, b) = (d.old.len(), d.new.len());
        for k in 0..a.max(b) {
            let old = (k < a).then_some(d.old.start + k);
            let new = (k < b).then_some(d.new.start + k);
            out.push(Row::Line { old, new, changed: true });
        }
        (o, n) = (d.old.end, d.new.end);
    }
    same(&mut out, o, n, old_len.saturating_sub(o).min(new_len.saturating_sub(n)), diffs.is_empty(), true);
    out
}

/// A file's difference, side by side.
struct DiffView {
    path: String,
    syntax: Syntax,
    left: Side,
    right: Side,
    diffs: Vec<compare::Diff>,
    rows: Vec<Row>,
    whole: bool,
    /// Why the file is not shown as text.
    note: Option<&'static str>,
    /// The right side is the file on disk, so it can be opened to work on.
    on_disk: bool,
    added: usize,
    removed: usize,
    /// How far both sides are scrolled sideways, and how far they can be.
    across: f32,
    widest: f32,
}

impl DiffView {
    fn new(path: &str, old: Option<Vec<u8>>, new: Option<Vec<u8>>, on_disk: bool) -> Self {
        let (old, new) = (git::as_text(old), git::as_text(new));
        let note = old.as_ref().err().or(new.as_ref().err()).copied();
        let (old, new) = (old.unwrap_or_default(), new.unwrap_or_default());
        let (old, new) = if note.is_some() { (String::new(), String::new()) } else { (old, new) };
        let diffs = compare::diffs(&old, &new);
        let mut view = DiffView {
            path: path.to_string(),
            syntax: Syntax::from_path(Path::new(path)),
            left: Side::new(old),
            right: Side::new(new),
            added: diffs.iter().map(|d| d.new.len()).sum(),
            removed: diffs.iter().map(|d| d.old.len()).sum(),
            diffs,
            rows: Vec::new(),
            whole: false,
            note,
            on_disk,
            across: 0.0,
            widest: 0.0,
        };
        view.lay_out();
        view
    }

    fn lay_out(&mut self) {
        self.rows = rows(&self.diffs, self.left.len(), self.right.len(), self.whole);
    }

    /// The first changed line of the file on the right, from 1.
    fn first_change(&self) -> u32 {
        self.diffs.first().map_or(1, |d| d.new.start.min(self.right.len().saturating_sub(1)) as u32 + 1)
    }

    /// The bar above the difference.
    fn header(&mut self, ui: &mut egui::Ui) -> Option<u32> {
        let mut open = None;
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label(path_job(&self.path, ui.style().text_styles[&egui::TextStyle::Body].size));
            if self.note.is_none() {
                ui.label(RichText::new(format!("+{}", self.added)).color(theme().added));
                ui.label(RichText::new(format!("−{}", self.removed)).color(theme().red));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                if self.on_disk
                    && ui.button("Open in Editor").on_hover_text("Or double-click a line on the right").clicked()
                {
                    open = Some(self.first_change());
                }
                if self.note.is_none() {
                    let label = if self.whole { "Changes Only" } else { "Whole File" };
                    if ui.button(label).clicked() {
                        self.whole = !self.whole;
                        self.lay_out();
                    }
                }
            });
        });
        open
    }

    /// Draws the two sides. Gives a line of the right side, from 1, when one
    /// was double-clicked to be opened.
    fn show(&mut self, ui: &mut egui::Ui, size: f32) -> Option<u32> {
        if let Some(note) = self.note {
            centred(ui, note, "");
            return None;
        }
        if self.rows.is_empty() {
            centred(ui, "No differences in the text", "Only the file's mode or name changed.");
            return None;
        }
        let row_h = (size * highlight::line_height()).round();
        let full = ui.available_rect_before_wrap();
        // A file that is new, or gone, has one side: it gets all the width.
        let has = |side: fn(&Row) -> bool| self.rows.iter().any(side);
        let old_side = has(|row| matches!(row, Row::Line { old: Some(_), .. }));
        let new_side = has(|row| matches!(row, Row::Line { new: Some(_), .. }));
        let both = old_side && new_side;
        let half = if both { ((full.width() - 1.0) / 2.0).floor() } else { full.width() };
        let digits = self.left.len().max(self.right.len()).to_string().len().max(3);
        let gutter = digits as f32 * size * 0.62 + 30.0;
        if ui.rect_contains_pointer(full) {
            self.across -= ui.input(|i| i.smooth_scroll_delta.x);
        }
        self.across = self.across.clamp(0.0, (self.widest - (half - gutter) + 24.0).max(0.0));
        let (mut open, mut expand) = (None, false);
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row_h, self.rows.len(), |ui, range| {
            for i in range {
                let row = self.rows[i];
                let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), Sense::click());
                let clip = ui.clip_rect();
                let painter = ui.painter().with_clip_rect(rect.intersect(clip));
                match row {
                    Row::Gap(hidden) => {
                        painter.rect_filled(rect, 0.0, theme().bg_faint);
                        let text = match hidden {
                            1 => "⋯   1 unchanged line".to_string(),
                            n => format!("⋯   {n} unchanged lines"),
                        };
                        painter.text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            text,
                            FontId::proportional(size * 0.9),
                            theme().dim,
                        );
                        if response.on_hover_text("Show the whole file").clicked() {
                            expand = true;
                        }
                    }
                    Row::Line { old, new, changed } => {
                        if both {
                            painter.vline(rect.left() + half + 0.5, rect.y_range(), (1.0, theme().line));
                        }
                        let sides = [
                            (rect.with_max_x(rect.left() + half), old, theme().red, "−"),
                            (rect.with_min_x(rect.right() - half), new, theme().added, "+"),
                        ];
                        for (n, (area, line, colour, mark)) in sides.into_iter().enumerate() {
                            if !both && ![old_side, new_side][n] {
                                continue;
                            }
                            if changed {
                                let fill = match line {
                                    Some(_) => match theme().diff {
                                        Some((added, removed)) => [removed, added][n],
                                        None => colour.gamma_multiply(0.2),
                                    },
                                    None => theme().bg_faint,
                                };
                                painter.rect_filled(area, 0.0, fill);
                                // A deeper shade behind the numbers.
                                if line.is_some() && theme().diff.is_some() {
                                    let numbers = area.with_max_x(area.left() + gutter - 16.0);
                                    painter.rect_filled(numbers, 0.0, fill.lerp_to_gamma(colour, 0.14));
                                }
                            }
                            let Some(line) = line else { continue };
                            let font = highlight::code_font(size * 0.92);
                            let y = area.center().y;
                            painter.text(
                                egui::pos2(area.left() + gutter - 20.0, y),
                                Align2::RIGHT_CENTER,
                                (line + 1).to_string(),
                                font.clone(),
                                theme().line_number,
                            );
                            if changed {
                                painter.text(
                                    egui::pos2(area.left() + gutter - 12.0, y),
                                    Align2::LEFT_CENTER,
                                    mark,
                                    font,
                                    colour,
                                );
                            }
                            let side = if n == 0 { &mut self.left } else { &mut self.right };
                            let galley = side.line(ui, line, self.syntax, size);
                            self.widest = self.widest.max(galley.size().x);
                            let code = area.with_min_x(area.left() + gutter).intersect(clip);
                            let at = egui::pos2(area.left() + gutter - self.across, y - galley.size().y / 2.0);
                            ui.painter().with_clip_rect(code).galley(at, galley, theme().text);
                        }
                        if self.on_disk && response.double_clicked() {
                            open = new.or(old.map(|o| o.min(self.right.len().saturating_sub(1)))).map(|l| l as u32 + 1);
                        }
                    }
                }
            }
        });
        if expand {
            self.whole = true;
            self.lay_out();
        }
        open
    }
}

/// A path as the lists show it: the folder dim, the name strong.
fn path_job(path: &str, size: f32) -> egui::text::LayoutJob {
    let (dir, name) = match path.rsplit_once('/') {
        Some((dir, name)) => (format!("{dir}/"), name),
        None => (String::new(), path),
    };
    let mut job = egui::text::LayoutJob::default();
    let font = FontId::proportional(size);
    job.append(&dir, 0.0, egui::TextFormat::simple(font.clone(), theme().dim));
    job.append(name, 0.0, egui::TextFormat::simple(font, theme().strong));
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job
}

/// A path cut to fit: whole if it does, else with folders left out from
/// the top, so that the file's name always shows.
pub fn shortened(path: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(path) {
        return path.to_string();
    }
    let parts: Vec<&str> = path.split('/').collect();
    for skip in 1..parts.len() {
        let tail = format!("…/{}", parts[skip..].join("/"));
        if fits(&tail) {
            return tail;
        }
    }
    parts.last().unwrap_or(&path).to_string()
}

/// A path laid out to fit `width`, as the lists show it.
fn fitted_path(ui: &egui::Ui, path: &str, size: f32, width: f32) -> std::sync::Arc<egui::Galley> {
    let font = FontId::proportional(size);
    let wide = |text: &str| ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE).size().x);
    let mut job = path_job(&shortened(path, |p| wide(p) <= width), size);
    job.wrap.max_width = width;
    ui.fonts_mut(|f| f.layout_job(job))
}

/// A message in the middle of an empty area.
/// A spinner and what is being read, in the middle of what is left.
fn loading(ui: &mut egui::Ui, what: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() / 2.0 - 20.0).max(10.0));
        ui.add(egui::Spinner::new().color(theme().dim));
        ui.label(RichText::new(what).color(theme().dim));
    });
}

fn centred(ui: &mut egui::Ui, title: &str, detail: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() / 2.0 - 30.0).max(10.0));
        ui.label(RichText::new(title).color(theme().strong).size(15.0));
        if !detail.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(detail).color(theme().dim));
        }
    });
}

/// The mark beside a changed file: what happened to it.
fn kind_mark(painter: &egui::Painter, centre: egui::Pos2, kind: Kind) {
    let (colour, mark) = match kind {
        Kind::Added => (theme().added, "+"),
        Kind::Modified => (theme().modified, "•"),
        Kind::Deleted => (theme().red, "−"),
        Kind::Conflict => (theme().red, "!"),
    };
    let rect = egui::Rect::from_center_size(centre, egui::vec2(14.0, 14.0));
    painter.rect_stroke(rect, 3.0, (1.3, colour), egui::StrokeKind::Inside);
    painter.text(centre, Align2::CENTER_CENTER, mark, FontId::monospace(11.0), colour);
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Added => "Added",
        Kind::Modified => "Modified",
        Kind::Deleted => "Deleted",
        Kind::Conflict => "Conflict: both sides changed it",
    }
}

/// What the window asks of the editor.
pub enum Action {
    None,
    Close,
    /// Open this file at this line, from 1, and bring the editor forward.
    Open(PathBuf, u32),
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Changes,
    History,
}

/// What git said when it was last asked.
struct Read {
    branch: String,
    changes: Result<Vec<Change>, String>,
    log: Result<Vec<Commit>, String>,
}

/// How a commit, a discard or a squash went.
struct Outcome {
    text: String,
    error: bool,
    /// HEAD now and before, when it moved and can be moved back.
    undo: Option<(String, String)>,
    /// The commit box is emptied: its message was committed.
    clear: bool,
    /// The commit box gets this back: the commit it was used for was undone.
    refill: Option<String>,
}

impl Outcome {
    fn done(text: String) -> Self {
        Outcome { text, error: false, undo: None, clear: false, refill: None }
    }

    fn failed(text: String) -> Self {
        Outcome { error: true, ..Outcome::done(text) }
    }
}

/// A commit picked in History: its message and files.
struct Shown {
    commit: Commit,
    message: String,
    files: Result<Vec<Change>, String>,
    file: Option<usize>,
}

/// The commits behind the listed ones that match the filter, as a search
/// through all the history finds them.
struct Older {
    commits: Vec<Commit>,
    /// Matches as they come, then how it ended; nothing once it has.
    coming: Option<Receiver<Result<Commit, Result<(), String>>>>,
    trouble: Option<String>,
    stop: Arc<AtomicBool>,
}

impl Drop for Older {
    /// The filter changed or the window closed: git need not go on.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A question on screen.
enum Confirm {
    Discard(Change),
    DiscardMany(Vec<Change>),
    Revert(Commit),
    Squash { count: usize, message: String, focus: bool },
}

pub struct GitWindow {
    repo: Option<Repo>,
    /// The repository's folder name.
    name: String,
    branch: String,
    tab: Tab,
    changes: Vec<Change>,
    /// Files left out of the next commit; the rest are ticked.
    unticked: HashSet<String>,
    /// The file picked in Changes.
    change: Option<String>,
    log: Vec<Commit>,
    /// What History is narrowed down to, as typed.
    filter: String,
    /// The commits the filter leaves, by place in `log` and then in `older`.
    rows: Vec<usize>,
    older: Option<Older>,
    /// How far down History is, and how tall it is on screen.
    scrolled: (f32, f32),
    /// The filter changed: the list starts from the top.
    to_top: bool,
    /// Commits picked in History, by place in `log` and `older`, and where a ⇧-click
    /// range starts.
    picked: BTreeSet<usize>,
    anchor: usize,
    shown: Option<Shown>,
    diff: Option<DiffView>,
    summary: String,
    description: String,
    busy: Option<Receiver<(Option<Outcome>, Read)>>,
    /// Read again once the work under way is done.
    wanted: bool,
    banner: Option<Outcome>,
    /// What stopped git from reading the repository.
    trouble: Option<String>,
    confirm: Option<Confirm>,
    was_focused: bool,
    /// Where the window first opens; and where it is, to open there next time.
    start: Option<egui::Rect>,
    pub place: Option<egui::Rect>,
    /// The key of the theme for reviews, as the menu here last left it;
    /// empty for the editor's.
    pub theme: String,
    /// Set once git has answered for the first time.
    read_once: bool,
    /// The list moved with ↑ or ↓: bring the picked row into view.
    reveal: bool,
    /// A picture of the window to save, for scripted screenshots.
    pub shot: Option<PathBuf>,
    /// Sees files change on disk, and git's own files: a commit, a checkout
    /// or a staged file elsewhere shows up without asking.
    _watcher: Arc<std::sync::Mutex<Option<notify::RecommendedWatcher>>>,
    changed: Arc<AtomicBool>,
    /// When the last change was seen: read once things settle.
    changed_at: Option<Instant>,
    /// Scripted presses of the dialog's button, Commit and Undo.
    demo_go: bool,
    demo_commit: bool,
    demo_undo: bool,
    /// A commit opened from the editor's blame, shown on its own without
    /// the list: reaching an old one there would mean reading the history
    /// as far back as it is. Opening the window again brings the list back.
    alone: bool,
    /// A commit being read on another thread, by its id: its message, its
    /// files and the first file's difference arrive together.
    opening: Option<(String, Receiver<Opened>)>,
    /// A file of the commit shown, its difference being worked out.
    opening_file: Option<Receiver<DiffView>>,
    ctx: egui::Context,
}

/// A commit read on another thread, with its first file's difference.
type Opened = (Shown, Option<DiffView>);

/// A file of a commit beside the same file in the commit before it.
fn commit_diff(repo: &Repo, commit: &Commit, path: &str) -> DiffView {
    let old = commit.parents.first().and_then(|p| repo.file_at(p, path));
    DiffView::new(path, old, repo.file_at(&commit.id, path), false)
}

/// What the window shows of the repository. git is asked three things at
/// once: one after another took as long as all three, `status` most of it.
fn read(repo: &Repo) -> Read {
    std::thread::scope(|scope| {
        let changes = scope.spawn(|| repo.status());
        let log = scope.spawn(|| repo.log(HISTORY));
        let branch = repo.branch();
        let failed = "git stopped before it answered";
        Read {
            branch,
            changes: changes.join().unwrap_or_else(|_| Err(failed.to_string())),
            log: log.join().unwrap_or_else(|_| Err(failed.to_string())),
        }
    })
}

impl GitWindow {
    /// The window for the repository `dir` is in. `place` is where it was
    /// last time: its position on screen and the size of its inside.
    pub fn new(dir: &Path, place: Option<egui::Rect>, ctx: &egui::Context) -> Self {
        let repo = Repo::open(dir);
        let changed = Arc::new(AtomicBool::new(false));
        // Watching a large repository takes a moment: done on another
        // thread, and kept while the window is open.
        let watcher = Arc::new(std::sync::Mutex::new(None));
        if let Some(repo) = repo.clone() {
            let (kept, changed, ctx) = (watcher.clone(), changed.clone(), ctx.clone());
            std::thread::spawn(move || {
                let made = watch(&repo, changed, ctx);
                if let Ok(mut kept) = kept.lock() {
                    *kept = made;
                }
            });
        }
        let name = repo
            .as_ref()
            .map_or(dir, |r| r.top.as_path())
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        GitWindow {
            theme: String::new(),
            trouble: repo.is_none().then(|| "This folder is not in a git repository".to_string()),
            repo,
            name,
            branch: String::new(),
            tab: Tab::Changes,
            changes: Vec::new(),
            unticked: HashSet::new(),
            change: None,
            log: Vec::new(),
            filter: String::new(),
            rows: Vec::new(),
            older: None,
            scrolled: (0.0, 0.0),
            to_top: false,
            picked: BTreeSet::new(),
            anchor: 0,
            shown: None,
            diff: None,
            summary: String::new(),
            description: String::new(),
            busy: None,
            wanted: true,
            banner: None,
            confirm: None,
            was_focused: true,
            start: place,
            place,
            read_once: false,
            reveal: false,
            shot: None,
            _watcher: watcher,
            changed,
            changed_at: None,
            demo_go: false,
            demo_commit: false,
            demo_undo: false,
            alone: false,
            opening: None,
            opening_file: None,
            ctx: ctx.clone(),
        }
    }

    /// How the window is made; the same each frame, so that moving it is
    /// not undone.
    pub fn builder(&self) -> egui::ViewportBuilder {
        let title = if self.name.is_empty() {
            "Changes and History".to_string()
        } else {
            format!("{} — Changes and History", self.name)
        };
        let mut builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size(self.start.map_or(egui::vec2(1180.0, 780.0), |r| r.size()))
            .with_min_inner_size([680.0, 420.0]);
        if let Some(start) = self.start {
            builder = builder.with_position(start.min);
        }
        builder
    }

    /// Reads the repository again soon: the editor saw files change.
    pub fn refresh(&mut self) {
        self.wanted = true;
    }

    /// Runs `work` on a thread, then reads the repository again.
    fn spawn(&mut self, ctx: &egui::Context, work: impl FnOnce(&Repo) -> Option<Outcome> + Send + 'static) {
        let Some(repo) = self.repo.clone() else { return };
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome = work(&repo);
            let read = read(&repo);
            let _ = tx.send((outcome, read));
            ctx.request_repaint();
        });
        self.busy = Some(rx);
        self.wanted = false;
    }

    /// Takes in what the thread found.
    fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.busy else { return };
        let (outcome, read) = match rx.try_recv() {
            Ok(done) => done,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.busy = None;
                return;
            }
        };
        self.busy = None;
        self.read_once = true;
        if let Some(outcome) = outcome {
            if outcome.clear {
                self.summary.clear();
                self.description.clear();
            }
            if let Some(message) = &outcome.refill {
                if self.summary.trim().is_empty() && self.description.trim().is_empty() {
                    let (summary, rest) = message.split_once('\n').unwrap_or((message, ""));
                    self.summary = summary.trim().to_string();
                    self.description = rest.trim().to_string();
                }
            }
            self.banner = Some(outcome);
        }
        self.branch = read.branch;
        self.trouble = read.changes.as_ref().err().or(read.log.as_ref().err()).cloned();
        let changes = read.changes.unwrap_or_default();
        self.unticked.retain(|p| changes.iter().any(|c| &c.path == p));
        self.changes = changes;
        let log = read.log.unwrap_or_default();
        let same_history = log.iter().map(|c| &c.id).eq(self.log.iter().map(|c| &c.id));
        self.log = log;
        if !same_history {
            // What was found further back followed the old list.
            self.older = None;
            // Keep the commit on screen if it is still there.
            let current = self.shown.as_ref().map(|s| &s.commit.id).or(self.opening.as_ref().map(|(id, _)| id));
            let kept = current.and_then(|id| self.log.iter().position(|c| &c.id == id));
            self.picked = kept.into_iter().collect();
            self.anchor = kept.unwrap_or(0);
            if kept.is_none() && !self.alone {
                (self.shown, self.opening, self.opening_file) = (None, None, None);
                if self.tab == Tab::History {
                    self.diff = None;
                }
            }
        }
        self.fill_rows();
        // The file on screen may have changed on disk.
        if self.tab == Tab::Changes {
            let picked = self.change.clone().filter(|p| self.changes.iter().any(|c| &c.path == p));
            match picked.or_else(|| self.changes.first().map(|c| c.path.clone())) {
                Some(path) => self.show_change(&path),
                None => {
                    self.change = None;
                    self.diff = None;
                }
            }
        }
        if self.wanted {
            self.start_reading(ctx);
        }
    }

    fn start_reading(&mut self, ctx: &egui::Context) {
        if self.busy.is_none() {
            self.spawn(ctx, |_| None);
        } else {
            self.wanted = true;
        }
    }

    /// Shows a file of Changes: the last commit's against the disk's.
    fn show_change(&mut self, path: &str) {
        let Some(repo) = &self.repo else { return };
        let whole = self.diff.as_ref().is_some_and(|d| d.path == path && d.on_disk && d.whole);
        let old = repo.file_at("HEAD", path);
        let mut view = DiffView::new(path, old, repo.file_now(path), true);
        if whole {
            view.whole = true;
            view.lay_out();
        }
        let (across, widest) =
            self.diff.as_ref().filter(|d| d.path == path).map_or((0.0, 0.0), |d| (d.across, d.widest));
        (view.across, view.widest) = (across, widest);
        self.change = Some(path.to_string());
        self.diff = Some(view);
    }

    /// Shows a commit in History: the editor's blame asked for it.
    pub fn reveal(&mut self, id: &str) {
        let Some(commit) = self.repo.as_ref().and_then(|r| r.find_commit(id)) else { return };
        self.tab = Tab::History;
        // Picked in the list too, if it is there, for when the list is back.
        let at = self.log.iter().position(|c| c.id == commit.id);
        (self.picked, self.anchor) = (at.into_iter().collect(), at.unwrap_or(0));
        self.alone = true;
        self.show(commit);
    }

    /// The window opened again from the menu: the list is back.
    pub fn show_list(&mut self) {
        if std::mem::take(&mut self.alone) && self.picked.is_empty() {
            (self.shown, self.diff, self.opening, self.opening_file) = (None, None, None, None);
        }
    }

    /// A commit of History, by place.
    fn commit(&self, at: usize) -> Option<&Commit> {
        let older = || self.older.as_ref()?.commits.get(at - self.log.len());
        self.log.get(at).or_else(older)
    }

    fn filtering(&self) -> bool {
        !self.filter.trim().is_empty()
    }

    /// Works out which commits the filter leaves. The older ones were found
    /// with it, so all of them stay.
    fn fill_rows(&mut self) {
        let words = git::filter_words(&self.filter);
        self.rows = (0..self.log.len()).filter(|i| git::matches(&self.log[*i], &words)).collect();
        let older = self.older.as_ref().map_or(0, |o| o.commits.len());
        self.rows.extend(self.log.len()..self.log.len() + older);
    }

    /// Narrows History down to the commits with these words. The commit on
    /// screen stays there, and is brought into view when the filter goes.
    fn set_filter(&mut self, filter: String) {
        let same = git::filter_words(&filter) == git::filter_words(&self.filter);
        self.filter = filter;
        if same {
            return;
        }
        self.older = None;
        // Commits apart in the history can be neighbours here: only one is
        // picked at a time. One found further back is in no list any more.
        if self.picked.len() > 1 || self.picked.first().is_some_and(|i| *i >= self.log.len()) {
            self.picked.clear();
            self.anchor = 0;
        }
        self.fill_rows();
        self.to_top = true;
        self.reveal = !self.filtering();
    }

    /// Looks for the filter in the commits behind the listed ones, on
    /// another thread. They show as they are found.
    fn search_older(&mut self) {
        let (Some(repo), Some(tip)) = (self.repo.clone(), self.log.first().cloned()) else { return };
        let (words, skip) = (git::filter_words(&self.filter), self.log.len());
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.older = Some(Older { commits: Vec::new(), coming: Some(rx), trouble: None, stop: stop.clone() });
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let mut found = 0;
            let ended = repo.walk_log(&tip, skip, &stop, |commit| {
                if git::matches(&commit, &words) {
                    found += 1;
                    let _ = tx.send(Ok(commit));
                    ctx.request_repaint();
                }
                found < MOST_OLDER
            });
            let _ = tx.send(Err(ended));
            ctx.request_repaint();
        });
    }

    /// Takes in what the search through all the history found so far.
    fn take_older(&mut self) {
        let Some(older) = &mut self.older else { return };
        let Some(coming) = &older.coming else { return };
        let before = older.commits.len();
        let ended = loop {
            match coming.try_recv() {
                Ok(Ok(commit)) => older.commits.push(commit),
                Ok(Err(ended)) => break Some(ended),
                Err(TryRecvError::Empty) => break None,
                Err(TryRecvError::Disconnected) => break Some(Err("The search stopped".to_string())),
            }
        };
        if let Some(ended) = ended {
            older.trouble = ended.err();
            older.coming = None;
        }
        if older.commits.len() != before {
            self.fill_rows();
        }
    }

    /// Shows the commit picked in History, with its first file.
    fn show_commit(&mut self, at: usize) {
        if let Some(commit) = self.commit(at).cloned() {
            self.show(commit);
        }
    }

    /// Reads a commit on another thread; the commit area says it is loading
    /// until it is in. A commit picked meanwhile takes its place.
    fn show(&mut self, commit: Commit) {
        let Some(repo) = self.repo.clone() else { return };
        let (tx, rx) = channel();
        let (ctx, id) = (self.ctx.clone(), commit.id.clone());
        std::thread::spawn(move || {
            let files = repo.commit_files(&commit);
            let message = repo.message(&commit.id);
            let first = files.as_ref().ok().and_then(|f| f.first()).map(|f| commit_diff(&repo, &commit, &f.path));
            let file = first.as_ref().map(|_| 0);
            let _ = tx.send((Shown { commit, message, files, file }, first));
            ctx.request_repaint();
        });
        (self.opening, self.opening_file, self.shown, self.diff) = (Some((id, rx)), None, None, None);
    }

    fn show_commit_file(&mut self, at: usize) {
        let (Some(repo), Some(shown)) = (self.repo.clone(), &mut self.shown) else { return };
        let Some(path) = shown.files.as_ref().ok().and_then(|f| f.get(at)).map(|f| f.path.clone()) else { return };
        let (tx, rx) = channel();
        let (ctx, commit) = (self.ctx.clone(), shown.commit.clone());
        std::thread::spawn(move || {
            let _ = tx.send(commit_diff(&repo, &commit, &path));
            ctx.request_repaint();
        });
        shown.file = Some(at);
        (self.opening_file, self.diff) = (Some(rx), None);
    }

    /// Takes in a commit, or a file of one, read on another thread.
    fn take_opened(&mut self) {
        if let Some((_, rx)) = &self.opening {
            match rx.try_recv() {
                Ok((shown, diff)) => (self.shown, self.diff, self.opening) = (Some(shown), diff, None),
                Err(TryRecvError::Disconnected) => self.opening = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.opening_file {
            match rx.try_recv() {
                Ok(diff) => (self.diff, self.opening_file) = (Some(diff), None),
                Err(TryRecvError::Disconnected) => self.opening_file = None,
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    /// The window, drawn into its own viewport.
    /// `size` is that of the code, which can be changed here too.
    pub fn ui(&mut self, ui: &mut egui::Ui, size: &mut f32) -> Action {
        let ctx = ui.ctx().clone();
        crate::app::text_keys(&ctx, size);
        crate::app::pinch_text(ui, ui.max_rect(), size);
        let size = (*size * 2.0).round() / 2.0;
        let mut action = Action::None;
        self.poll(&ctx);
        self.take_opened();
        self.take_older();
        let (close, focused, outer, inner) = ui.input(|i| {
            let v = i.viewport();
            (v.close_requested(), i.focused, v.outer_rect, v.inner_rect)
        });
        if let (Some(outer), Some(inner)) = (outer, inner) {
            self.place = Some(egui::Rect::from_min_size(outer.min, inner.size()));
        }
        // Coming back to the window: whatever was done meanwhile shows.
        if focused && !self.was_focused {
            self.wanted = true;
        }
        self.was_focused = focused;
        // Changes come in bursts (a save, a checkout): read once they stop.
        if self.changed.swap(false, Ordering::Relaxed) {
            self.changed_at = Some(Instant::now());
        }
        if let Some(at) = self.changed_at {
            let wait = SETTLE.saturating_sub(at.elapsed());
            if wait.is_zero() {
                self.changed_at = None;
                self.wanted = true;
            } else {
                ctx.request_repaint_after(wait);
            }
        }
        if self.wanted && self.repo.is_some() {
            self.start_reading(&ctx);
        }
        let keys_free = self.confirm.is_none();
        let shut = keys_free
            && ui.input_mut(|i| {
                i.consume_key(Modifiers::COMMAND, Key::W) || i.consume_key(Modifiers::COMMAND, Key::Num0)
            });
        if close || shut {
            return Action::Close;
        }
        let focus = ctx.memory(|m| m.focused());
        if keys_free && self.tab == Tab::History && !self.alone {
            if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
                ctx.memory_mut(|m| m.request_focus(filter_id()));
            }
            if !self.filter.is_empty() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.set_filter(String::new());
            }
        }
        // ↑ and ↓ go through the commits from the filter too.
        if keys_free && focus.is_none_or(|id| id == filter_id() && self.tab == Tab::History) {
            let step = ui.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::ArrowDown) as i32
                    - i.consume_key(Modifiers::NONE, Key::ArrowUp) as i32
            });
            if step != 0 && !self.alone {
                self.step(step);
            }
        }

        let back = egui::Frame::new().fill(theme().bg_window);
        egui::Panel::top("git header")
            .frame(back.inner_margin(egui::Margin::symmetric(12, 9)))
            .show_separator_line(false)
            .show(ui, |ui| self.header(ui, &ctx));
        if self.banner.is_some() {
            egui::Panel::top("git banner")
                .frame(back.inner_margin(egui::Margin { left: 8, right: 8, top: 0, bottom: 6 }))
                .show_separator_line(false)
                .show(ui, |ui| self.banner_ui(ui, &ctx));
        }
        let gap = 6;
        // A commit opened from blame is shown on its own, without the list.
        if !self.alone {
            egui::Panel::left("git list")
                .frame(back.inner_margin(egui::Margin { left: gap, right: gap / 2, top: 0, bottom: gap }))
                .show_separator_line(false)
                .resizable(true)
                .default_size(330.0)
                .min_size(240.0)
                .show(ui, |ui| {
                    surface(ui, theme().bg_panel, egui::Margin::symmetric(0, 6), |ui| {
                        self.tabs(ui);
                        match self.tab {
                            Tab::Changes => self.changes_ui(ui, &ctx, &mut action),
                            Tab::History => self.history_ui(ui),
                        }
                    });
                });
        }
        egui::CentralPanel::default()
            .frame(back.inner_margin(egui::Margin { left: gap / 2, right: gap, top: 0, bottom: gap }))
            .show(ui, |ui| {
                surface(ui, theme().bg_editor, egui::Margin::symmetric(0, 6), |ui| {
                    if let Some(open) = self.main_ui(ui, size) {
                        action = open;
                    }
                });
            });
        self.confirm_ui(&ctx);
        if self.settled() {
            if let Some(path) = self.shot.take() {
                ctx.request_screenshot(move |image| {
                    let (w, h) = (image.width() as u32, image.height() as u32);
                    let _ = image::save_buffer(&path, image.as_raw(), w, h, image::ColorType::Rgba8);
                });
            }
        }
        action
    }

    /// A scripted step, for screenshots: `history`, `changes`, `pick:A-B`
    /// (commits by place), `file:N` (a changed file by place), `squash`,
    /// `discard:N`, `discardall`, `revert:N`, `summary:TEXT`, `filter:TEXT`,
    /// `older` (search all the history).
    pub fn demo(&mut self, step: &str) {
        let (name, arg) = step.split_once(':').unwrap_or((step, ""));
        match name {
            "history" => {
                self.tab = Tab::History;
                self.picked = BTreeSet::from([0]);
                self.show_commit(0);
            }
            "changes" => self.tab = Tab::Changes,
            "pick" => {
                let (a, b) = arg.split_once('-').unwrap_or((arg, arg));
                let (a, b) = (a.parse().unwrap_or(0), b.parse().unwrap_or(0));
                self.picked = (a..=b).filter(|i| *i < self.log.len()).collect();
                if a == b {
                    self.show_commit(a);
                } else {
                    self.shown = None;
                    self.diff = None;
                }
            }
            "file" => {
                if let Some(path) = arg.parse::<usize>().ok().and_then(|i| self.changes.get(i)).map(|c| c.path.clone())
                {
                    self.show_change(&path);
                }
            }
            "squash" => self.ask_squash(),
            "discard" => {
                if let Some(change) = arg.parse::<usize>().ok().and_then(|i| self.changes.get(i)) {
                    self.confirm = Some(Confirm::Discard(change.clone()));
                }
            }
            "revert" => {
                if let Some(commit) = arg.parse::<usize>().ok().and_then(|i| self.log.get(i)) {
                    self.confirm = Some(Confirm::Revert(commit.clone()));
                }
            }
            "filter" => self.set_filter(arg.to_string()),
            "older" => self.search_older(),
            "discardall" => self.ask_discard_ticked(),
            "summary" => self.summary = arg.to_string(),
            "confirm" => self.demo_go = true,
            "commit" => self.demo_commit = true,
            "undo" => self.demo_undo = true,
            _ => {}
        }
    }

    /// Whether git has answered and nothing is under way: scripted steps wait for it.
    pub fn settled(&self) -> bool {
        let searching = self.older.as_ref().is_some_and(|o| o.coming.is_some());
        self.read_once && self.busy.is_none() && self.opening.is_none() && self.opening_file.is_none() && !searching
    }

    /// ↑ or ↓ in the list on screen.
    fn step(&mut self, by: i32) {
        match self.tab {
            Tab::Changes => {
                let at = self.change.as_ref().and_then(|p| self.changes.iter().position(|c| &c.path == p));
                let next = at.map_or(0, |i| (i as i32 + by).clamp(0, self.changes.len() as i32 - 1) as usize);
                if let Some(path) = self.changes.get(next).map(|c| c.path.clone()) {
                    self.show_change(&path);
                    self.reveal = true;
                }
            }
            Tab::History => {
                let at = self.picked.first().and_then(|p| self.rows.iter().position(|r| r == p));
                let next = at.map_or(0, |i| (i as i32 + by).clamp(0, self.rows.len() as i32 - 1) as usize);
                if let Some(&next) = self.rows.get(next) {
                    self.picked = BTreeSet::from([next]);
                    self.anchor = next;
                    self.show_commit(next);
                    self.reveal = true;
                }
            }
        }
    }

    fn header(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&self.name).strong().size(15.0));
            if !self.branch.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new("on").color(theme().dim));
                ui.label(RichText::new(&self.branch).color(theme().strong).monospace());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let busy = self.busy.is_some();
                if ui
                    .add_enabled(!busy && self.repo.is_some(), egui::Button::new("Refresh"))
                    .on_hover_text("Read the repository again. This happens on its own when files or git change; the button is there in case something was missed.")
                    .clicked()
                {
                    self.start_reading(ctx);
                }
                theme::picker(ui, "Theme", &mut self.theme);
                if busy {
                    ui.spinner();
                }
                ui.label(RichText::new("Local only: nothing is fetched or pushed").color(theme().dim).small());
            });
        });
    }

    fn banner_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(banner) = &self.banner else { return };
        let colour = if banner.error { theme().red } else { theme().green };
        let (mut close, mut undo) = (false, None);
        egui::Frame::new()
            .fill(colour.gamma_multiply(0.14))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(12, 7))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&banner.text).color(theme().strong));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("×").on_hover_text("Dismiss").clicked() {
                            close = true;
                        }
                        if let Some(heads) = &banner.undo {
                            let scripted = std::mem::take(&mut self.demo_undo);
                            if ui.add_enabled(self.busy.is_none(), egui::Button::new("Undo")).clicked() || scripted {
                                undo = Some(heads.clone());
                            }
                        }
                    });
                });
            });
        if close {
            self.banner = None;
        }
        if let Some((now, before)) = undo {
            let refill =
                self.repo.as_ref().map(|r| r.message(&now)).filter(|_| self.banner.as_ref().is_some_and(|b| b.clear));
            self.spawn(ctx, move |repo| {
                Some(match repo.move_head(&now, &before) {
                    Ok(()) => Outcome {
                        refill,
                        ..Outcome::done(
                            "Undone. The files are as they were: what was committed shows as changes again."
                                .to_string(),
                        )
                    },
                    Err(e) => Outcome::failed(format!("Could not undo: {e}")),
                })
            });
        }
    }

    fn tabs(&mut self, ui: &mut egui::Ui) {
        let width = (ui.available_width() - 12.0) / 2.0;
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            for (tab, label) in [
                (
                    Tab::Changes,
                    match self.changes.len() {
                        0 => "Changes".to_string(),
                        n => format!("Changes  {n}"),
                    },
                ),
                (Tab::History, "History".to_string()),
            ] {
                let on = self.tab == tab;
                let text = RichText::new(label).color(if on { theme().strong } else { theme().dim });
                let button = egui::Button::new(text)
                    .fill(if on { theme().widget } else { Color32::TRANSPARENT })
                    .min_size(egui::vec2(width, 28.0));
                if ui.add(button).clicked() && !on {
                    self.tab = tab;
                    self.diff = None;
                    match tab {
                        Tab::Changes => {
                            if let Some(path) =
                                self.change.clone().or_else(|| self.changes.first().map(|c| c.path.clone()))
                            {
                                self.show_change(&path);
                            }
                        }
                        Tab::History => {
                            if let Some(at) = self.shown.as_ref().and(self.picked.first().copied()) {
                                self.show_commit(at);
                            } else if !self.log.is_empty() && self.picked.is_empty() {
                                self.picked.insert(0);
                                self.show_commit(0);
                            }
                        }
                    }
                }
            }
        });
        ui.add_space(4.0);
    }

    fn changes_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, action: &mut Action) {
        // The commit box sits at the bottom; the list takes the rest.
        egui::Panel::bottom("git commit box")
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 8, top: 8, bottom: 2 }))
            .show_separator_line(true)
            .show(ui, |ui| self.commit_box(ui, ctx));

        let ticked = self.changes.iter().filter(|c| !self.unticked.contains(&c.path)).count();
        if self.changes.is_empty() {
            if self.read_once {
                centred(ui, "No local changes", "Files you save in the editor show up here.");
            }
            return;
        }
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let mut all = ticked == self.changes.len();
            let some = ticked > 0 && !all;
            let label = match self.changes.len() {
                1 => "1 changed file".to_string(),
                n => format!("{n} changed files"),
            };
            let tick = egui::Checkbox::new(&mut all, RichText::new(label).color(theme().strong)).indeterminate(some);
            if ui.add(tick).clicked() {
                if all {
                    self.unticked.clear();
                } else {
                    self.unticked = self.changes.iter().map(|c| c.path.clone()).collect();
                }
            }
            // The ticked files, as for a commit.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                let text =
                    if ticked == self.changes.len() { "Discard All…".into() } else { format!("Discard {ticked}…") };
                let button = egui::Button::new(RichText::new(text).color(theme().dim));
                if ui
                    .add_enabled(ticked > 0 && self.busy.is_none(), button)
                    .on_hover_text("Discard all selected changes")
                    .clicked()
                {
                    self.ask_discard_ticked();
                }
            });
        });
        ui.add_space(2.0);
        let row_h = 26.0;
        let reveal = std::mem::take(&mut self.reveal);
        let mut pick = None;
        let mut discard = None;
        let mut discard_ticked = false;
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(
            ui,
            row_h,
            self.changes.len(),
            |ui, range| {
                for i in range {
                    let change = &self.changes[i];
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), Sense::click());
                    let on = self.change.as_ref() == Some(&change.path);
                    if on {
                        ui.painter().rect_filled(rect.shrink2(egui::vec2(4.0, 1.0)), 6.0, theme().selection);
                        if reveal {
                            ui.scroll_to_rect(rect, None);
                        }
                    } else if response.hovered() {
                        ui.painter().rect_filled(rect.shrink2(egui::vec2(4.0, 1.0)), 6.0, theme().row_hover);
                    }
                    let mut tick = !self.unticked.contains(&change.path);
                    let spot = egui::Rect::from_min_size(
                        egui::pos2(rect.left() + 10.0, rect.top() + 4.0),
                        egui::vec2(18.0, 18.0),
                    );
                    if ui.put(spot, egui::Checkbox::without_text(&mut tick)).changed() {
                        if tick {
                            self.unticked.remove(&change.path);
                        } else {
                            self.unticked.insert(change.path.clone());
                        }
                    }
                    let text = rect.with_min_x(rect.left() + 36.0).with_max_x(rect.right() - 30.0);
                    let galley = fitted_path(ui, &change.path, 13.0, text.width());
                    ui.painter().with_clip_rect(text).galley(
                        egui::pos2(text.left(), rect.center().y - galley.size().y / 2.0),
                        galley,
                        theme().text,
                    );
                    kind_mark(ui.painter(), egui::pos2(rect.right() - 18.0, rect.center().y), change.kind);
                    let new = if change.new { "  (not tracked yet)" } else { "" };
                    let response = response.on_hover_text(format!("{}\n{}{new}", change.path, kind_name(change.kind)));
                    if response.clicked() {
                        pick = Some(change.path.clone());
                    }
                    if response.double_clicked() && change.kind != Kind::Deleted {
                        pick = Some(change.path.clone());
                        *action =
                            Action::Open(self.repo.as_ref().map(|r| r.top.join(&change.path)).unwrap_or_default(), 0);
                    }
                    response.context_menu(|ui| {
                        if ui.add_enabled(change.kind != Kind::Deleted, egui::Button::new("Open in Editor")).clicked() {
                            *action = Action::Open(
                                self.repo.as_ref().map(|r| r.top.join(&change.path)).unwrap_or_default(),
                                0,
                            );
                            ui.close();
                        }
                        if ui.button("Copy File Path").clicked() {
                            ui.ctx().copy_text(change.path.clone());
                            ui.close();
                        }
                        ui.separator();
                        if ui.add_enabled(self.busy.is_none(), egui::Button::new("Discard Changes…")).clicked() {
                            discard = Some(change.clone());
                            ui.close();
                        }
                        let many = "Discard All Selected Changes…";
                        if ticked > 1 && ui.add_enabled(self.busy.is_none(), egui::Button::new(many)).clicked() {
                            discard_ticked = true;
                            ui.close();
                        }
                    });
                }
            },
        );
        if let Some(path) = pick {
            self.show_change(&path);
        }
        // Opened from the list: at the first change, where the diff shows it.
        if let Action::Open(_, line @ 0) = action {
            *line = self.diff.as_ref().map_or(1, DiffView::first_change);
        }
        if let Some(change) = discard {
            self.confirm = Some(Confirm::Discard(change));
        }
        if discard_ticked {
            self.ask_discard_ticked();
        }
    }

    /// Asks before discarding the changes to every ticked file.
    fn ask_discard_ticked(&mut self) {
        let mut ticked: Vec<Change> =
            self.changes.iter().filter(|c| !self.unticked.contains(&c.path)).cloned().collect();
        self.confirm = match ticked.len() {
            0 => None,
            1 => ticked.pop().map(Confirm::Discard),
            _ => Some(Confirm::DiscardMany(ticked)),
        };
    }

    fn commit_box(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let field =
            |text| egui::TextEdit::singleline(text).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 6));
        ui.add(field(&mut self.summary).hint_text("Summary (required)"));
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::multiline(&mut self.description)
                .desired_width(f32::INFINITY)
                .desired_rows(4)
                .margin(egui::Margin::symmetric(8, 6))
                .hint_text("Description"),
        );
        ui.add_space(6.0);
        let ticked: Vec<&Change> = self.changes.iter().filter(|c| !self.unticked.contains(&c.path)).collect();
        let conflict = ticked.iter().any(|c| c.kind == Kind::Conflict);
        let ready = !ticked.is_empty() && !self.summary.trim().is_empty() && !conflict && self.busy.is_none();
        let files = if ticked.len() == 1 { "1 file".to_string() } else { format!("{} files", ticked.len()) };
        let to = if self.branch.is_empty() || self.branch.starts_with("detached") {
            String::new()
        } else {
            format!(" to {}", self.branch)
        };
        let label = RichText::new(format!("Commit {files}{to}")).strong().color(if ready {
            Color32::WHITE
        } else {
            theme().dim
        });
        let button = egui::Button::new(label)
            .fill(if ready { theme().accent } else { theme().widget })
            .min_size(egui::vec2(ui.available_width(), 32.0));
        let why = if conflict {
            "Resolve the conflicts first, or untick those files"
        } else if ticked.is_empty() {
            "Tick the files to commit"
        } else if self.summary.trim().is_empty() {
            "Write a summary first"
        } else {
            "Commit the ticked files   ⌘↩"
        };
        let pressed = ui.add_enabled(ready, button).on_hover_text(why).on_disabled_hover_text(why).clicked();
        let key = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        if ready && (pressed || key || std::mem::take(&mut self.demo_commit)) {
            let paths: Vec<String> = ticked.iter().map(|c| c.path.clone()).collect();
            let mut message = self.summary.trim().to_string();
            if !self.description.trim().is_empty() {
                message = format!("{message}\n\n{}", self.description.trim());
            }
            let subject = self.summary.trim().to_string();
            self.spawn(ctx, move |repo| {
                let before = repo.head();
                Some(match repo.commit(&paths, &message) {
                    Ok(made) => Outcome {
                        undo: before.map(|before| (made, before)),
                        clear: true,
                        ..Outcome::done(format!("Committed “{subject}”"))
                    },
                    Err(e) => Outcome::failed(format!("Could not commit: {e}")),
                })
            });
        }
        ui.add_space(4.0);
    }

    fn history_ui(&mut self, ui: &mut egui::Ui) {
        if self.log.is_empty() {
            if self.read_once {
                centred(ui, "No commits yet", "Your first commit shows up here.");
            }
            return;
        }
        self.filter_box(ui);
        let row_h = COMMIT_ROW;
        let filtering = self.filtering();
        // Below what the filter leaves: whether there is more further back.
        let more = filtering && (self.log.len() >= HISTORY || self.rows.is_empty());
        let mut search = false;
        let (mut clicked, mut squash, mut revert) = (None, false, None);
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut list = egui::ScrollArea::vertical().id_salt("history").auto_shrink([false, false]);
        if let Some(offset) = self.scroll_to(row_h) {
            list = list.vertical_scroll_offset(offset);
        }
        let shown = list.show_rows(ui, row_h, self.rows.len() + more as usize, |ui, range| {
            for row in range {
                let Some(&i) = self.rows.get(row) else {
                    search |= self.more_row(ui, row_h);
                    continue;
                };
                let Some(commit) = self.commit(i) else { continue };
                let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), Sense::click());
                let on = self.picked.contains(&i);
                let area = rect.shrink2(egui::vec2(4.0, 1.0));
                if on {
                    ui.painter().rect_filled(area, 6.0, theme().selection);
                } else if response.hovered() {
                    ui.painter().rect_filled(area, 6.0, theme().row_hover);
                }
                let text = area.shrink2(egui::vec2(10.0, 5.0));
                let painter = ui.painter().with_clip_rect(text);
                let id = painter.text(
                    text.right_top(),
                    Align2::RIGHT_TOP,
                    &commit.short,
                    FontId::monospace(11.5),
                    theme().dim,
                );
                let mut subject = egui::text::LayoutJob::simple_singleline(
                    commit.subject.clone(),
                    FontId::proportional(13.5),
                    theme().strong,
                );
                subject.wrap = egui::text::TextWrapping::truncate_at_width(text.width() - id.width() - 8.0);
                let galley = ui.fonts_mut(|f| f.layout_job(subject));
                painter.galley(text.left_top(), galley, theme().strong);
                let merge = if commit.parents.len() > 1 { "  · merge" } else { "" };
                painter.text(
                    text.left_bottom(),
                    Align2::LEFT_BOTTOM,
                    format!("{} · {}{merge}", commit.author, commit.when),
                    FontId::proportional(12.0),
                    theme().dim,
                );
                if response.clicked() {
                    clicked = Some((i, ui.input(|i| i.modifiers)));
                }
                if response.secondary_clicked() && !on {
                    clicked = Some((i, Modifiers::NONE));
                }
                response.context_menu(|ui| {
                    let count = self.picked.len();
                    let merge = commit.parents.len() > 1;
                    let why = if merge {
                        "A merge has two sides to go back to: revert it in a terminal"
                    } else {
                        "Pick one commit to revert"
                    };
                    if ui
                        .add_enabled(count <= 1 && !merge && self.busy.is_none(), egui::Button::new("Revert Commit…"))
                        .on_disabled_hover_text(why)
                        .clicked()
                    {
                        revert = Some(commit.clone());
                        ui.close();
                    }
                    let label = if count > 1 { format!("Squash {count} Commits…") } else { "Squash…".to_string() };
                    if ui
                        .add_enabled(count > 1 && self.busy.is_none(), egui::Button::new(label))
                        .on_disabled_hover_text(if filtering {
                            "Clear the filter first: squashing takes the newest commits, all in a row"
                        } else {
                            "⇧-click to pick the newest commits, from the top of the list"
                        })
                        .clicked()
                    {
                        squash = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Copy SHA").clicked() {
                        ui.ctx().copy_text(commit.id.clone());
                        ui.close();
                    }
                });
            }
        });
        self.scrolled = (shown.state.clamped_offset().y, shown.inner_rect.height());
        if search {
            self.search_older();
        }
        if let Some((i, mods)) = clicked {
            // With a filter on, one at a time: neighbours here may be far apart.
            let mods = if filtering { Modifiers::NONE } else { mods };
            if mods.shift {
                let (a, b) = (self.anchor.min(i), self.anchor.max(i));
                self.picked = (a..=b).collect();
            } else if mods.command {
                if !self.picked.remove(&i) {
                    self.picked.insert(i);
                }
                self.anchor = i;
            } else {
                self.picked = BTreeSet::from([i]);
                self.anchor = i;
            }
            if self.picked.len() == 1 {
                let only = *self.picked.first().unwrap();
                if self.shown.as_ref().map(|s| &s.commit.id) != self.commit(only).map(|c| &c.id) {
                    self.show_commit(only);
                }
            } else {
                self.shown = None;
                self.diff = None;
            }
        }
        if let Some(commit) = revert {
            self.confirm = Some(Confirm::Revert(commit));
        }
        if squash {
            self.ask_squash();
        }
    }

    /// The box above the commits that narrows them down.
    fn filter_box(&mut self, ui: &mut egui::Ui) {
        let mut text = self.filter.clone();
        let mut clear = false;
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            let room = if text.is_empty() { 6.0 } else { 34.0 };
            ui.add(
                egui::TextEdit::singleline(&mut text)
                    .id(filter_id())
                    .desired_width(ui.available_width() - room)
                    .margin(egui::Margin::symmetric(8, 6))
                    .hint_text("Filter by title, author or SHA (⌘F)"),
            );
            if !self.filter.is_empty() {
                clear = ui.small_button("×").on_hover_text("Clear (Esc)").clicked();
            }
        });
        ui.add_space(4.0);
        if clear {
            text.clear();
        }
        if text != self.filter {
            self.set_filter(text);
        }
    }

    /// Where History is scrolled to when that has to change: to the top
    /// for a new filter, or as far as it takes to see the picked commit.
    fn scroll_to(&mut self, row_h: f32) -> Option<f32> {
        let (top, reveal) = (std::mem::take(&mut self.to_top), std::mem::take(&mut self.reveal));
        let picked = self.picked.first().filter(|_| reveal && self.picked.len() == 1);
        let Some(row) = picked.and_then(|p| self.rows.iter().position(|r| r == p)) else {
            return top.then_some(0.0);
        };
        let (from, height) = self.scrolled;
        let y = row as f32 * row_h;
        if top {
            // From another list: in the middle, among its neighbours.
            Some((y - (height - row_h) / 2.0).max(0.0))
        } else if y < from {
            Some(y)
        } else {
            (y + row_h > from + height).then_some(y + row_h - height)
        }
    }

    /// The last row under a filter: the search through all the history, or
    /// how it went. True when it is asked for.
    fn more_row(&self, ui: &mut egui::Ui, row_h: f32) -> bool {
        let all_listed = self.log.len() < HISTORY;
        let searching = self.older.as_ref().is_some_and(|o| o.coming.is_some());
        let none = self.rows.is_empty();
        let (title, detail) = match &self.older {
            _ if all_listed => ("No commits match", String::new()),
            None if none => ("Search all history…", format!("No match in the latest {HISTORY} commits")),
            None => ("Search all history…", format!("Only the latest {HISTORY} commits were searched")),
            Some(_) if searching => ("Searching all history…", "Esc stops it".to_string()),
            Some(Older { trouble: Some(e), .. }) => ("Search all history again…", e.clone()),
            Some(older) if older.commits.len() >= MOST_OLDER => {
                ("There are more", format!("The first {MOST_OLDER} older matches are listed: add a word"))
            }
            Some(_) if none => ("No commits match", "All of the history was searched".to_string()),
            Some(_) => ("That is all", "All of the history was searched".to_string()),
        };
        let link = !all_listed && self.older.as_ref().is_none_or(|o| o.trouble.is_some());
        let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), Sense::click());
        let area = rect.shrink2(egui::vec2(4.0, 1.0));
        if link && response.hovered() {
            ui.painter().rect_filled(area, 6.0, theme().row_hover);
        }
        let mut text = area.shrink2(egui::vec2(10.0, 5.0));
        if searching {
            let spinner =
                egui::Rect::from_center_size(egui::pos2(text.left() + 8.0, text.center().y), egui::vec2(16.0, 16.0));
            egui::Spinner::new().color(theme().dim).paint_at(ui, spinner);
            text.min.x += 26.0;
        }
        let painter = ui.painter().with_clip_rect(text);
        let colour = if link { theme().accent } else { theme().dim };
        painter.text(text.left_top(), Align2::LEFT_TOP, title, FontId::proportional(13.5), colour);
        painter.text(text.left_bottom(), Align2::LEFT_BOTTOM, detail, FontId::proportional(12.0), theme().dim);
        link && response.clicked()
    }

    /// Checks the picked commits can be squashed, and asks for the message.
    fn ask_squash(&mut self) {
        let count = self.picked.len();
        let from_top = self.picked.iter().copied().eq(0..count);
        let checked = if from_top {
            git::squashable(&self.log, count)
        } else {
            Err("Only the newest commits can be squashed: pick a run from the top of the list".to_string())
        };
        let Some(repo) = &self.repo else { return };
        let checked = checked.and_then(|_| match repo.remote_branches_with(&self.log[count - 1].id).first() {
            Some(remote) => Err(format!("These commits are already on {remote}: squashing would rewrite them there")),
            None => Ok(()),
        });
        match checked {
            Ok(()) => {
                let messages: Vec<String> = self.log[..count].iter().map(|c| repo.message(&c.id)).collect();
                self.confirm = Some(Confirm::Squash { count, message: git::squash_message(&messages), focus: true });
            }
            Err(e) => self.banner = Some(Outcome::failed(e)),
        }
    }

    /// The right of the window: the difference, with what it belongs to.
    fn main_ui(&mut self, ui: &mut egui::Ui, size: f32) -> Option<Action> {
        if let Some(trouble) = &self.trouble {
            centred(ui, trouble, "");
            return None;
        }
        match self.tab {
            Tab::Changes => {
                let view = self.diff.as_mut()?;
                let open = view.header(ui);
                ui.add_space(4.0);
                let open = view.show(ui, size).or(open);
                let top = self.repo.as_ref()?.top.join(&view.path);
                open.map(|line| Action::Open(top, line))
            }
            Tab::History => {
                if self.picked.len() > 1 {
                    self.squash_card(ui);
                    return None;
                }
                if self.opening.is_some() {
                    loading(ui, "Loading commit…");
                    return None;
                }
                let Some(shown) = &self.shown else {
                    if self.read_once && !self.log.is_empty() {
                        let several = if self.filtering() { "" } else { "⇧-click to pick several, to squash them." };
                        centred(ui, "Pick a commit", several);
                    }
                    return None;
                };
                self.commit_ui(ui, shown.file);
                if self.opening_file.is_some() {
                    loading(ui, "Loading the file…");
                    return None;
                }
                let view = self.diff.as_mut()?;
                view.header(ui);
                ui.add_space(4.0);
                view.show(ui, size);
                None
            }
        }
    }

    /// The commit picked in History: its message, and its files beside the
    /// difference.
    fn commit_ui(&mut self, ui: &mut egui::Ui, file: Option<usize>) {
        let Some(shown) = &self.shown else { return };
        let (subject, body) = shown.message.split_once('\n').unwrap_or((&shown.message, ""));
        let mut pick = None;
        egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 14, top: 4, bottom: 8 }).show(ui, |ui| {
            ui.label(RichText::new(subject).strong().size(15.0).color(theme().strong));
            if !body.trim().is_empty() {
                ui.add_space(2.0);
                egui::ScrollArea::vertical().id_salt("commit body").max_height(90.0).show(ui, |ui| {
                    ui.label(RichText::new(body.trim()).color(theme().text));
                });
            }
            ui.add_space(4.0);
            let c = &shown.commit;
            ui.label(RichText::new(format!("{} · {} · {}", c.short, c.author, c.when)).color(theme().dim).small());
        });
        ui.separator();
        match &shown.files {
            Err(e) => {
                ui.label(RichText::new(e).color(theme().red));
            }
            Ok(files) => {
                egui::Panel::left("git commit files")
                    .resizable(true)
                    .default_size(250.0)
                    .min_size(150.0)
                    .frame(egui::Frame::new().inner_margin(egui::Margin { left: 4, right: 4, top: 0, bottom: 0 }))
                    .show(ui, |ui| {
                        let label = if files.len() == 1 {
                            "1 changed file".to_string()
                        } else {
                            format!("{} changed files", files.len())
                        };
                        ui.label(RichText::new(label).color(theme().dim).small());
                        ui.spacing_mut().item_spacing.y = 0.0;
                        egui::ScrollArea::vertical().id_salt("commit files").auto_shrink([false, false]).show_rows(
                            ui,
                            24.0,
                            files.len(),
                            |ui, range| {
                                for i in range {
                                    let change = &files[i];
                                    let (rect, response) =
                                        ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), Sense::click());
                                    if file == Some(i) {
                                        ui.painter().rect_filled(
                                            rect.shrink2(egui::vec2(2.0, 1.0)),
                                            5.0,
                                            theme().selection,
                                        );
                                    } else if response.hovered() {
                                        ui.painter().rect_filled(
                                            rect.shrink2(egui::vec2(2.0, 1.0)),
                                            5.0,
                                            theme().row_hover,
                                        );
                                    }
                                    let text = rect.with_min_x(rect.left() + 8.0).with_max_x(rect.right() - 26.0);
                                    let galley = fitted_path(ui, &change.path, 12.5, text.width());
                                    ui.painter().with_clip_rect(text).galley(
                                        egui::pos2(text.left(), rect.center().y - galley.size().y / 2.0),
                                        galley,
                                        theme().text,
                                    );
                                    kind_mark(
                                        ui.painter(),
                                        egui::pos2(rect.right() - 14.0, rect.center().y),
                                        change.kind,
                                    );
                                    if response.on_hover_text(&change.path).clicked() {
                                        pick = Some(i);
                                    }
                                }
                            },
                        );
                    });
            }
        }
        if let Some(i) = pick {
            self.show_commit_file(i);
        }
    }

    /// Several commits picked: what squashing them does.
    fn squash_card(&mut self, ui: &mut egui::Ui) {
        let count = self.picked.len();
        let mut ask = false;
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() / 2.0 - 70.0).max(10.0));
            ui.label(RichText::new(format!("{count} commits picked")).color(theme().strong).size(16.0));
            ui.add_space(6.0);
            ui.label(RichText::new("Squashing makes them one commit, with one message.").color(theme().dim));
            ui.label(RichText::new("Your files are not touched, and Undo puts the commits back.").color(theme().dim));
            ui.add_space(12.0);
            let button =
                egui::Button::new(RichText::new(format!("Squash {count} Commits…")).strong().color(Color32::WHITE))
                    .fill(theme().accent)
                    .min_size(egui::vec2(200.0, 32.0));
            if ui.add_enabled(self.busy.is_none(), button).clicked() {
                ask = true;
            }
        });
        if ask {
            self.ask_squash();
        }
    }

    fn confirm_ui(&mut self, ctx: &egui::Context) {
        let Some(confirm) = &mut self.confirm else { return };
        let esc = ctx.input(|i| i.key_pressed(Key::Escape));
        let (mut go, mut close) = (std::mem::take(&mut self.demo_go), esc);
        let modal = crate::app::dialog_box("git confirm").show(ctx, |ui| {
            ui.set_width(500.0);
            match confirm {
                Confirm::Discard(change) => {
                    let name = change.path.rsplit('/').next().unwrap_or(&change.path);
                    ui.label(RichText::new(format!("Discard changes to {name}?")).strong().size(15.0));
                    ui.add_space(6.0);
                    let what = match (change.kind, change.new) {
                        (Kind::Added, _) => "The file is new since the last commit, so it is moved to the Trash.",
                        (Kind::Deleted, _) => "The file comes back as the last commit has it.",
                        _ => "The file goes back to how the last commit has it. Your version is moved to the Trash, so you can get it back from there.",
                    };
                    ui.label(RichText::new(what).color(theme().text));
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let discard = egui::Button::new(RichText::new("Discard").strong().color(Color32::WHITE)).fill(theme().red);
                            if ui.add(discard).clicked() {
                                go = true;
                            }
                            if ui.button("Cancel").clicked() {
                                close = true;
                            }
                        });
                    });
                }
                Confirm::DiscardMany(changes) => {
                    ui.label(RichText::new(format!("Discard changes to {} files?", changes.len())).strong().size(15.0));
                    ui.add_space(6.0);
                    let what = "They go back to how the last commit has them, and files new since then are removed. Your versions are moved to the Trash, in one folder, so you can get them back from there.";
                    ui.label(RichText::new(what).color(theme().text));
                    ui.add_space(8.0);
                    let row_h = 20.0;
                    egui::ScrollArea::vertical().max_height(200.0).auto_shrink([false, true]).show_rows(ui, row_h, changes.len(), |ui, range| {
                        for change in &changes[range] {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), Sense::hover());
                            kind_mark(ui.painter(), egui::pos2(rect.left() + 8.0, rect.center().y), change.kind);
                            let galley = fitted_path(ui, &change.path, 12.0, rect.width() - 36.0);
                            let at = egui::pos2(rect.left() + 22.0, rect.center().y - galley.size().y / 2.0);
                            ui.painter().galley(at, galley, theme().text);
                        }
                    });
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let text = RichText::new(format!("Discard {} Files", changes.len())).strong().color(Color32::WHITE);
                            if ui.add(egui::Button::new(text).fill(theme().red)).clicked() {
                                go = true;
                            }
                            if ui.button("Cancel").clicked() {
                                close = true;
                            }
                        });
                    });
                }
                Confirm::Revert(commit) => {
                    ui.label(RichText::new(format!("Revert “{}”?", commit.subject)).strong().size(15.0));
                    ui.add_space(6.0);
                    let what = "A new commit takes back what this one changed. The commit itself stays in the history, so this is safe when it is already pushed. Nothing is pushed for you.";
                    ui.label(RichText::new(what).color(theme().text));
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let text = RichText::new("Revert").strong().color(Color32::WHITE);
                            if ui.add(egui::Button::new(text).fill(theme().accent)).clicked() {
                                go = true;
                            }
                            if ui.button("Cancel").clicked() {
                                close = true;
                            }
                        });
                    });
                }
                Confirm::Squash { count, message, focus } => {
                    ui.label(RichText::new(format!("Squash {count} commits into one")).strong().size(15.0));
                    ui.add_space(6.0);
                    ui.label(RichText::new("The message of the new commit:").color(theme().dim));
                    let field = ui.add(
                        egui::TextEdit::multiline(message)
                            .desired_width(f32::INFINITY)
                            .desired_rows(8)
                            .margin(egui::Margin::symmetric(8, 6)),
                    );
                    if std::mem::take(focus) {
                        field.request_focus();
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("Your files and anything staged are left as they are.").color(theme().dim).small());
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let ok = !message.trim().is_empty();
                            let squash = egui::Button::new(RichText::new("Squash").strong().color(Color32::WHITE)).fill(theme().accent);
                            if ui.add_enabled(ok, squash).on_hover_text("⌘↩").clicked() {
                                go = true;
                            }
                            if ui.button("Cancel").clicked() {
                                close = true;
                            }
                        });
                    });
                    if !message.trim().is_empty() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
                        go = true;
                    }
                }
            }
        });
        if modal.should_close() {
            close = true;
        }
        if go {
            match self.confirm.take() {
                Some(Confirm::Discard(change)) => {
                    let name = change.path.rsplit('/').next().unwrap_or(&change.path).to_string();
                    self.spawn(ctx, move |repo| {
                        Some(match repo.discard(&change) {
                            Ok(()) if change.kind == Kind::Added => {
                                Outcome::done(format!("{name} was moved to the Trash"))
                            }
                            Ok(()) if change.kind == Kind::Deleted => Outcome::done(format!("{name} is back")),
                            Ok(()) => {
                                Outcome::done(format!("Discarded the changes to {name}. Your version is in the Trash."))
                            }
                            Err(e) => Outcome::failed(format!("Could not discard: {e}")),
                        })
                    });
                }
                Some(Confirm::DiscardMany(changes)) => {
                    let count = changes.len();
                    self.spawn(ctx, move |repo| {
                        Some(match repo.discard_all(&changes) {
                            Ok(0) => Outcome::done(format!(
                                "Discarded the changes to {count} files. Your versions are in the Trash."
                            )),
                            Ok(left) => Outcome::done(format!(
                                "Discarded the changes to {} files. {left} left alone: folders with a repository of their own.",
                                count - left
                            )),
                            Err(e) => Outcome::failed(format!("Could not discard: {e}")),
                        })
                    });
                }
                Some(Confirm::Revert(commit)) => {
                    self.spawn(ctx, move |repo| {
                        Some(match repo.revert(&commit) {
                            Ok(_) => Outcome::done(format!("Reverted “{}” in a new commit", commit.subject)),
                            Err(e) => Outcome::failed(format!("Could not revert {}: {e}", commit.short)),
                        })
                    });
                }
                Some(Confirm::Squash { count, message, .. }) => {
                    let log = self.log.clone();
                    self.spawn(ctx, move |repo| {
                        Some(match repo.squash(&log, count, &message) {
                            Ok((before, made)) => Outcome {
                                undo: Some((made, before)),
                                ..Outcome::done(format!("Squashed {count} commits into one"))
                            },
                            Err(e) => Outcome::failed(format!("Could not squash: {e}")),
                        })
                    });
                }
                None => {}
            }
        } else if close {
            self.confirm = None;
        }
    }
}

/// A rounded area in its own colour, filling the space it is in.
fn surface(ui: &mut egui::Ui, fill: Color32, inner: egui::Margin, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(fill).corner_radius(10).inner_margin(inner).show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        add(ui);
    });
}

#[cfg(test)]
#[path = "./gitwin_test.rs"]
mod gitwin_test;

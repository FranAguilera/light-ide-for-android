use crate::android::{self, Device, Msg, RunHandle, RunRequest, Sdk};
use crate::edit;
use crate::fileops;
use crate::highlight::{self, Syntax};
use crate::markdown;
use crate::scope;
use crate::testrun;
use crate::theme::{self, theme};
use crate::tree::{NewKind, Tree, TreeAction};
use eframe::egui::{
    self, text::CCursor, text_selection::CCursorRange, Align, Align2, Color32, FontId, Galley, Key, Modifiers,
    RichText, Sense, TextBuffer,
};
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
/// What Install runs in a project where nothing else was chosen.
const DEFAULT_INSTALL: &str = ":app:installDebug";

fn hash_of(text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

struct Buffer {
    path: PathBuf,
    rel: String,
    name: String,
    text: String,
    syntax: Syntax,
    saved_hash: u64,
    galley: Option<(u64, Arc<Galley>)>,
    /// Line and column (1-based) to move the cursor to on the next frame.
    jump: Option<(u32, u32)>,
    /// Whether that jump centres the line (navigation) or scrolls only as
    /// far as needed (line edits).
    recenter: bool,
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
    /// Markdown files open rendered; this switches to the source.
    preview: bool,
    /// The parsed document, for the text with this hash.
    rendered: Option<(u64, Vec<markdown::Block>)>,
}

impl Buffer {
    fn dirty(&self) -> bool {
        hash_of(&self.text) != self.saved_hash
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

enum Nav {
    Definition(String),
    Usages(String),
    Implementations(String),
}

impl Nav {
    fn name(&self) -> &str {
        match self {
            Nav::Definition(n) | Nav::Usages(n) | Nav::Implementations(n) => n,
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
enum BottomTab {
    Build,
    Find,
}

struct FindRow {
    rel: String,
    line: u32,
    col: u32,
    tag: String,
    text: String,
}

struct PaletteItem {
    title: String,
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

/// A question that needs an answer before anything else happens.
enum Dialog {
    New { kind: NewKind, dir: PathBuf, name: String, focus: bool, error: String },
    Rename { path: PathBuf, name: String, class: Option<String>, refs: bool, focus: bool, error: String },
    Delete { path: PathBuf },
    ReplaceAll { spec: FilesSearch, lines: usize },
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
    /// Symbol matches are still being looked up.
    pending: bool,
}

/// A second editor pane. The active file is in one half, `other` in the
/// opposite one.
struct Split {
    other: PathBuf,
    /// The active file is in the right (or bottom) half.
    active_second: bool,
    down: bool,
}

enum TabCmd {
    Close(usize),
    CloseOthers(usize),
    CloseAll,
    CloseLeft(usize),
    CloseRight(usize),
    Split(usize, bool),
    Unsplit,
    Tree(TreeAction),
}

pub struct App {
    root: Option<PathBuf>,
    tree: Option<Tree>,
    branch: String,
    tabs: Vec<Buffer>,
    active: usize,

    index: Option<Index>,
    db_path: Option<PathBuf>,
    indexing: bool,
    index_status: String,

    bottom: BottomTab,
    log: Vec<String>,
    find_title: String,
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
    /// What the last build's ambiguous task name could have meant: the name
    /// as asked, then the tasks to offer instead.
    task_choices: Option<(String, Vec<String>)>,
    /// The active tab and tab count when the tab bar last scrolled to show the
    /// active tab, so it scrolls again only when they change.
    tab_revealed: (usize, usize),
    /// Choices made from those offers for commands built from a template (the
    /// Test button): project folder, task as asked, task to run instead.
    task_aliases: Vec<(String, String, String)>,
    run: Option<RunHandle>,
    last_run_ok: Option<bool>,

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
    show_project: bool,
    show_bottom: bool,
    show_about: bool,
    show_settings: bool,
    /// The run-tests button, and the commands behind it.
    tests_enabled: bool,
    test_cmd: String,
    android_test_cmd: String,
    code_size: f32,
    shift_was_down: bool,
    last_shift_tap: Option<Instant>,
    menu: Option<crate::menu::AppMenu>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,

    started: Instant,
    /// Screenshot run: nothing is remembered for next time.
    scripted: bool,
    shot: Option<PathBuf>,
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
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, project: Option<PathBuf>, open: Option<String>) -> App {
        setup_style(&cc.egui_ctx, cc.storage.and_then(|s| s.get_string("theme")));
        let (tx, rx) = channel();
        let (nav_tx, nav_rx) = channel();
        let (pal_tx, pal_rx) = channel();
        let stored = |key: &str| cc.storage.and_then(|s| s.get_string(key));
        let mut app = App {
            root: None,
            tree: None,
            branch: String::new(),
            tabs: Vec::new(),
            active: 0,
            index: None,
            db_path: None,
            indexing: false,
            index_status: String::new(),
            bottom: BottomTab::Build,
            log: Vec::new(),
            find_title: String::new(),
            find_rows: Vec::new(),
            sdk: None,
            devices: Vec::new(),
            avds: Vec::new(),
            serial: None,
            gradle_args: DEFAULT_INSTALL.to_string(),
            install_tasks: stored("install_tasks")
                .map(|v| v.lines().filter_map(|l| l.split_once('\t')).map(|(p, t)| (p.into(), t.into())).collect())
                .unwrap_or_default(),
            task_choices: None,
            tab_revealed: (usize::MAX, 0),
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
            demo_enter: None,
            was_focused: true,
            split: None,
            shown: None,
            head: String::new(),
            ctx: cc.egui_ctx.clone(),
            watcher: None,
            nav_tx,
            nav_rx,
            nav_seq: 0,
            nav_busy: None,
            pal_tx,
            pal_rx,
            pal_seq: 0,
            fs_pending: Arc::default(),
            fs_changed_at: None,
            index_again: false,
            show_project: true,
            show_bottom: true,
            show_about: false,
            show_settings: false,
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
            tx,
            rx,
            started: Instant::now(),
            scripted: std::env::var_os("LIGHTDROID_SHOT").is_some(),
            shot: std::env::var_os("LIGHTDROID_SHOT").map(PathBuf::from),
            demo: std::env::var("LIGHTDROID_DEMO").ok(),
        };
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
        self.find_rows.clear();
        self.log.clear();
        self.task_choices = None;
        self.files.clear();
        self.recent.clear();
        self.back.clear();
        self.forward.clear();
        self.find = None;
        self.revealed = None;
        self.tree = Some(Tree::new(&root));
        self.branch = read_branch(&root);
        self.db_path = Some(std::env::var_os("LIGHTDROID_DB").map_or_else(|| root.join(DEFAULT_DB), PathBuf::from));
        if self.sdk.is_none() {
            self.sdk = Sdk::find(&root);
            if let Some(sdk) = self.sdk.clone() {
                android::watch_devices(sdk, self.tx.clone(), ctx.clone());
            }
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
            "{} — {APP_NAME}",
            root.file_name().unwrap_or_default().to_string_lossy()
        )));
        self.watcher = watch(&root, self.fs_pending.clone(), self.tx.clone(), ctx.clone());
        self.root = Some(root);
        self.start_index(ctx);
    }

    fn start_index(&mut self, ctx: &egui::Context) {
        let (Some(root), Some(db)) = (self.root.clone(), self.db_path.clone()) else { return };
        if self.indexing {
            self.index_again = true;
            return;
        }
        self.indexing = true;
        self.index_status = "Indexing…".to_string();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Files(list_files(&root)));
            ctx.request_repaint();
            let progress_tx = tx.clone();
            let progress_ctx = ctx.clone();
            let result = index::index(&root, &db, move |done, total| {
                let _ = progress_tx.send(Msg::IndexProgress(done, total));
                progress_ctx.request_repaint();
            });
            let msg = match result {
                Ok(s) => Ok(format!("{} files · {} modules", s.files_seen, s.modules)),
                Err(e) => Err(format!("{e:#}")),
            };
            let _ = tx.send(Msg::IndexFinished(msg));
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
        let text = match std::fs::read(path) {
            Ok(bytes) if bytes.len() > 8 * 1024 * 1024 => {
                self.push_log(format!("{} is too large to open", path.display()));
                return;
            }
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
        self.fetch_base(path);
        self.tabs.push(Buffer {
            name: path.file_name().unwrap_or_default().to_string_lossy().to_string(),
            id: egui::Id::unique(("buffer", path)),
            path: path.to_path_buf(),
            rel,
            syntax: Syntax::from_path(path),
            saved_hash: hash_of(&text),
            text,
            galley: None,
            jump: pos,
            recenter: true,
            select: None,
            mark: None,
            cursor: (0, 1, 1),
            base,
            changes: None,
            preview: is_markdown(path),
            rendered: None,
        });
        self.active = self.tabs.len() - 1;
    }

    fn open_rel(&mut self, rel: &str, pos: Option<(u32, u32)>) {
        if let Some(root) = &self.root {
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
        self.push_log(line);
    }

    fn push_log(&mut self, line: String) {
        if self.log.len() >= MAX_LOG_LINES {
            self.log.drain(..MAX_LOG_LINES / 10);
        }
        self.log.push(line);
    }

    fn save_active(&mut self, ctx: &egui::Context) {
        let Some(buf) = self.tabs.get_mut(self.active) else { return };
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
        self.tabs.remove(i);
        if self.active >= i && self.active > 0 {
            self.active -= 1;
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((seq, outcome)) = self.nav_rx.try_recv() {
            if seq == self.nav_seq {
                self.nav_busy = None;
                self.apply_nav(outcome);
            }
        }
        while let Ok((seq, query, items)) = self.pal_rx.try_recv() {
            if let Some(p) = self.palette.as_mut().filter(|p| seq == self.pal_seq && p.query.trim() == query) {
                p.items.extend(items);
                p.pending = false;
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
                }
                Msg::Base(path, base) => {
                    if let Some(buf) = self.tabs.iter_mut().find(|b| b.path == path) {
                        buf.base = base;
                        buf.changes = None;
                    }
                }
                Msg::Files(files) => {
                    self.files = files;
                    if let Some(p) = &mut self.palette {
                        p.searched = None;
                    }
                }
                Msg::TextResults(query, hits, capped) => {
                    let more = if capped { " (first 5000)" } else { "" };
                    self.find_title = format!("“{query}” in files — {} found{more}", hits.len());
                    self.find_rows = hits
                        .into_iter()
                        .map(|h| FindRow { rel: h.rel, line: h.line, col: h.col, tag: String::new(), text: h.text })
                        .collect();
                    self.show_tool(BottomTab::Find);
                }
                Msg::IndexProgress(done, total) => self.index_status = format!("Indexing {done}/{total}"),
                Msg::FsChanged => {
                    self.fs_changed_at.get_or_insert_with(Instant::now);
                }
                Msg::IndexFinished(result) => {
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
        let mut line = testrun::command(template, root, &buf.path, &buf.text);
        let here = root.to_string_lossy();
        for (_, asked, task) in self.task_aliases.iter().filter(|(project, ..)| *project == here) {
            line = line.replace(asked.as_str(), task);
        }
        Some(line)
    }

    fn start_tests(&mut self, ctx: &egui::Context) {
        let (Some(project), Some(line)) = (self.root.clone(), self.test_command()) else { return };
        if self.run.is_some() {
            return;
        }
        self.save_all();
        self.log.clear();
        self.task_choices = None;
        self.show_tool(BottomTab::Build);
        self.last_run_ok = None;
        let handle = RunHandle::default();
        self.run = Some(handle.clone());
        // The per-test results come from the reports the build writes.
        let results = self.tabs.get(self.active).map(|buf| {
            let module = project.join(testrun::module_dir(&project, &buf.path));
            (module, testrun::class_name(&buf.path, &buf.text), std::time::SystemTime::now())
        });
        // `./gradlew` and friends run from the file's Gradle build, which is
        // not always the project folder; other commands from the project.
        let run_in = match self.tabs.get(self.active) {
            Some(buf) if line.starts_with("./") => testrun::gradle_root(&project, &buf.path),
            _ => project.clone(),
        };
        android::run_command(
            RunRequest { project: run_in, sdk: self.sdk.clone(), serial: self.serial.clone(), gradle_args: line },
            ("Tests passed", "Tests failed"),
            move || results.map(|(module, class, since)| testrun::report(&module, &class, since)).unwrap_or_default(),
            handle,
            self.tx.clone(),
            ctx.clone(),
        );
    }

    fn settings_ui(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let modal = egui::Modal::new(egui::Id::unique("settings")).show(ctx, |ui| {
            ui.set_width(640.0);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            ui.label(RichText::new("Settings").size(18.0).strong());
            ui.add_space(8.0);
            ui.label(RichText::new("Theme").strong());
            ui.horizontal(|ui| {
                for t in theme::ALL {
                    if ui.selectable_label(theme::key() == t.key, t.name).clicked() {
                        theme::select(t.key, ctx);
                    }
                }
            });
            ui.add_space(10.0);
            ui.label(RichText::new("Install").strong());
            ui.add(
                egui::TextEdit::singleline(&mut self.gradle_args)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace)
                    .hint_text(":app:installDebug"),
            );
            ui.label(
                RichText::new(
                    "Gradle tasks are run with the project's ./gradlew and the app is started afterwards. \
                     Anything else is run as a whole command, for example:  bazel mobile-install //app:app --start_app",
                )
                .color(theme().dim)
                .small(),
            );
            ui.add_space(10.0);
            ui.label(RichText::new("Tests").strong());
            ui.checkbox(&mut self.tests_enabled, "Show the Test button when a test file is open");
            ui.add_space(6.0);
            ui.add_enabled_ui(self.tests_enabled, |ui| {
                for (label, value) in [
                    ("Unit tests", &mut self.test_cmd),
                    ("Tests on a device (androidTest)", &mut self.android_test_cmd),
                ] {
                    ui.label(RichText::new(label).color(theme().dim).small());
                    ui.add(
                        egui::TextEdit::singleline(value).desired_width(f32::INFINITY).font(egui::TextStyle::Monospace),
                    );
                    ui.add_space(4.0);
                }
            });
            ui.label(
                RichText::new(
                    "{module} is the Gradle path of the file's module (:feature:login), {test} its unit test task, \
                     {class} the test class with its package, {dir} the module folder and {file} the file. \
                     For Bazel, something like:  bazel test //{dir}:all",
                )
                .color(theme().dim)
                .small(),
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Gradle defaults").clicked() {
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
        self.log.clear();
        self.task_choices = None;
        self.show_tool(BottomTab::Build);
        self.last_run_ok = None;
        let installs = self.gradle_args.contains("install");
        if installs && !self.devices.iter().any(|d| d.state == "device") {
            self.push_log(
                "No device connected. Start an emulator from the device menu, or plug in a phone.".to_string(),
            );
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
                self.find_rows.clear();
                self.show_tool(BottomTab::Find);
            }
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

    /// The same lookup, waited for. Only the scripted checks use it.
    fn navigate_now(&mut self, nav: Nav) {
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
        }
    }

    fn search_palette(&mut self) {
        let Some(p) = self.palette.as_mut() else { return };
        if p.searched.as_deref() == Some(p.query.as_str()) {
            return;
        }
        let first_search = p.searched.is_none();
        p.searched = Some(p.query.clone());
        p.items.clear();
        p.selected = 0;
        p.pending = false;
        let q = p.query.trim().to_string();
        let ql = q.to_lowercase();
        let file_item = |rel: &String| PaletteItem {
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
                        .filter(|r| ql.is_empty() || r.rsplit('/').next().unwrap_or(r).to_lowercase().contains(&ql))
                        .map(file_item),
                );
                // Like Android Studio: Enter goes straight to the previous file.
                if first_search && p.items.len() > 1 {
                    p.selected = 1;
                }
            }
            PaletteMode::Structure => {
                if let (Some(index), Some(buf)) = (&self.index, self.tabs.get(self.active)) {
                    for h in index.outline(&buf.rel).unwrap_or_default() {
                        if !ql.is_empty() && !h.name.to_lowercase().contains(&ql) {
                            continue;
                        }
                        let depth = if h.container.is_empty() { 0 } else { h.container.split('.').count() };
                        p.items.push(PaletteItem {
                            title: format!("{}{} {}", "    ".repeat(depth), h.kind, h.name),
                            detail: format!("line {}", h.line),
                            rel: h.path,
                            pos: Some((h.line, h.col)),
                        });
                    }
                }
            }
            PaletteMode::Symbols | PaletteMode::All => {
                if p.mode == PaletteMode::All {
                    p.items.extend(match_files(&self.files, &q, 10).into_iter().map(file_item));
                }
                let (Some(db), true) = (self.db_path.clone(), self.index.is_some()) else { return };
                if q.chars().count() < 2 {
                    return;
                }
                // Matching names across a huge index takes a moment: files show
                // at once, symbols follow from another thread.
                p.pending = true;
                self.pal_seq += 1;
                let (seq, tx, ctx) = (self.pal_seq, self.pal_tx.clone(), self.ctx.clone());
                std::thread::spawn(move || {
                    let mut hits = Index::open(&db)
                        .and_then(|index| index.defs(&format!("*{q}*"), None, None, 400))
                        .unwrap_or_default();
                    hits.sort_by_key(|h| {
                        let name = h.name.to_lowercase();
                        let kind = match h.kind.as_str() {
                            "fun" => 1,
                            "property" | "enum entry" => 2,
                            _ => 0,
                        };
                        (name != ql, !name.starts_with(&ql), kind, h.name.len(), h.path.len())
                    });
                    let items = hits
                        .into_iter()
                        .take(40)
                        .map(|h| PaletteItem {
                            title: format!("{} {}", h.kind, h.qualified()),
                            detail: format!("{}:{}", h.path, h.line),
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
        let n = self.tabs.len() as isize;
        if n > 0 {
            self.active = (self.active as isize + step).rem_euclid(n) as usize;
        }
    }

    fn show_tool(&mut self, tab: BottomTab) {
        self.bottom = tab;
        self.show_bottom = true;
    }

    fn toggle_tool(&mut self, tab: BottomTab) {
        if self.show_bottom && self.bottom == tab {
            self.show_bottom = false;
        } else {
            self.show_tool(tab);
        }
    }

    // ---------------------------------------------------------------- editing

    fn edit_line(&mut self, op: LineOp) {
        let Some(buf) = self.tabs.get_mut(self.active) else { return };
        let (line, col) = (buf.cursor.1.max(1), buf.cursor.2.max(1));
        let target = match op {
            LineOp::Comment => {
                if !matches!(buf.syntax, Syntax::Kotlin | Syntax::Java | Syntax::Groovy) {
                    return;
                }
                edit::toggle_comment(&mut buf.text, line).then_some((line + 1, col))
            }
            LineOp::Duplicate => edit::duplicate_line(&mut buf.text, line).then_some((line + 1, col)),
            LineOp::Delete => edit::delete_line(&mut buf.text, line).then_some((line, 1)),
        };
        if let Some(target) = target {
            buf.jump = Some(target);
            buf.recenter = false;
            buf.mark = None;
        }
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
        let active = self.tabs.get(self.active).map(|b| b.path.clone());
        // A deleted file with unsaved edits stays open, so nothing is lost.
        self.tabs.retain(|b| b.path.exists() || b.dirty());
        self.active = active
            .and_then(|p| self.tabs.iter().position(|b| b.path == p))
            .unwrap_or(self.active.min(self.tabs.len().saturating_sub(1)));
        self.branch = self.root.as_deref().map(read_branch).unwrap_or_default();
        // The committed versions only change when HEAD moves.
        let head = self.root.as_deref().map(head_id).unwrap_or_default();
        if head != self.head {
            self.head = head;
            for path in self.tabs.iter().map(|b| b.path.clone()).collect::<Vec<_>>() {
                self.fetch_base(&path);
            }
        }
        self.files_changed(ctx);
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
        let active = self.tabs.get(self.active).map(|b| b.path.clone());
        let (mut n, mut saved) = (0, false);
        self.tabs.retain_mut(|b| {
            let gone = close(n);
            n += 1;
            if gone {
                saved |= matches!(b.save(), Ok(true));
            }
            !gone
        });
        self.active = active
            .and_then(|p| self.tabs.iter().position(|b| b.path == p))
            .unwrap_or(self.active.min(self.tabs.len().saturating_sub(1)));
        if saved {
            self.start_index(ctx);
        }
    }

    /// Shows tab `i` in a second pane, beside or below another open file.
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
        self.split = Some(Split { other: self.tabs[partner].path.clone(), active_second: true, down });
        self.active = i;
        self.shown = Some(self.tabs[i].path.clone());
    }

    /// Keeps the two panes in step with the active tab: the pane with the
    /// keyboard is the active one, and activating the file of the other pane
    /// moves to that pane instead of showing the file twice.
    fn sync_split(&mut self, ctx: &egui::Context) {
        if let Some(split) = &mut self.split {
            let mut keep = false;
            if let Some(o) = self.tabs.iter().position(|b| b.path == split.other) {
                keep = true;
                let jumping = self.tabs.get(self.active).is_some_and(|b| b.jump.is_some());
                if o != self.active && !jumping && ctx.memory(|m| m.has_focus(self.tabs[o].id)) {
                    self.active = o;
                }
                if o == self.active {
                    let prev =
                        self.shown.take().filter(|p| *p != split.other && self.tabs.iter().any(|b| &b.path == p));
                    match prev {
                        Some(p) => {
                            split.other = p;
                            split.active_second = !split.active_second;
                        }
                        None => keep = false,
                    }
                }
            }
            if !keep {
                self.split = None;
            }
        }
        self.shown = self.tabs.get(self.active).map(|b| b.path.clone());
    }

    fn tab_cmd(&mut self, cmd: TabCmd, ctx: &egui::Context) {
        match cmd {
            TabCmd::Close(i) => self.close_tab(i, ctx),
            TabCmd::CloseOthers(i) => self.close_where(|n| n != i, ctx),
            TabCmd::CloseAll => self.close_where(|_| true, ctx),
            TabCmd::CloseLeft(i) => self.close_where(|n| n < i, ctx),
            TabCmd::CloseRight(i) => self.close_where(|n| n > i, ctx),
            TabCmd::Split(i, down) => self.split_tab(i, down),
            TabCmd::Unsplit => self.split = None,
            TabCmd::Tree(action) => self.tree_action(action, ctx),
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
            } else {
                nav = show_buffer(ui, buf, size);
            }
        }
        if link.is_some() || nav.is_some() {
            self.active = i;
        }
        if let Some(url) = link {
            self.follow_link(&url, ui.ctx());
        }
        if let Some(nav) = nav {
            self.navigate(nav);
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

    fn open_files_search(&mut self, replace: bool, dir: Option<&Path>) {
        let prev = self.last_search.clone().unwrap_or_default();
        let dir = dir.map(|d| self.rel(d)).filter(|d| !d.is_empty() && !Path::new(d).is_absolute());
        // Start from the word under the cursor, as Android Studio does.
        let word = self.tabs.get(self.active).and_then(|b| word_at(&b.text, b.cursor.0));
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
            let (hits, capped) = edit::search_files(&root, &files, &query, opts, 5000);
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
            TreeAction::FindIn(dir) => self.open_files_search(false, Some(&dir)),
            TreeAction::ReplaceIn(dir) => self.open_files_search(true, Some(&dir)),
            TreeAction::RevealInFinder(path) => open_with(&["-R".as_ref(), path.as_os_str()]),
            TreeAction::OpenInTerminal(dir) => open_with(&["-a".as_ref(), "Terminal".as_ref(), dir.as_os_str()]),
            TreeAction::OpenInAndroidStudio(path) => {
                open_with(&["-a".as_ref(), "Android Studio".as_ref(), path.as_os_str()])
            }
            TreeAction::Reload => self.files_changed(ctx),
        }
    }

    fn create_new(&mut self, kind: NewKind, dir: &Path, name: &str, ctx: &egui::Context) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a name".to_string());
        }
        if kind == NewKind::Directory {
            // `a.b.c` under a source root is a package: nested folders.
            let nested = if fileops::package_of(dir).is_some() { name.replace('.', "/") } else { name.to_string() };
            let target = dir.join(nested);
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

    fn files_search_ui(&mut self, ctx: &egui::Context) {
        let Some(spec) = self.files_search.as_mut() else { return };
        let (enter, esc) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        let (mut go, mut close) = (false, esc);
        let have_files = !self.files.is_empty();
        let modal = egui::Modal::new(egui::Id::unique("files-search")).show(ctx, |ui| {
            ui.set_width(620.0);
            let replacing = spec.replace.is_some();
            ui.label(RichText::new(if replacing { "Replace in Files" } else { "Find in Files" }).strong());
            ui.add_space(4.0);
            let field = ui.add(
                egui::TextEdit::singleline(&mut spec.query)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("Text to find"),
            );
            if std::mem::take(&mut spec.focus) {
                field.request_focus();
            }
            if let Some(with) = spec.replace.as_mut() {
                ui.add(
                    egui::TextEdit::singleline(with)
                        .desired_width(f32::INFINITY)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("Replace with"),
                );
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.toggle_value(&mut spec.opts.case, "Cc").on_hover_text("Match case");
                ui.toggle_value(&mut spec.opts.words, "W").on_hover_text("Whole words");
                ui.separator();
                ui.label(RichText::new("File mask").color(theme().dim));
                ui.add(egui::TextEdit::singleline(&mut spec.mask).desired_width(130.0).hint_text("*.kt, *.xml"));
            });
            ui.horizontal(|ui| {
                ui.radio_value(&mut spec.in_dir, false, "In project");
                if !spec.dir.is_empty() {
                    ui.radio_value(&mut spec.in_dir, true, format!("In folder  {}", spec.dir));
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let label = if replacing { "Find, then review" } else { "Find" };
                if ui.add_enabled(have_files && !spec.query.is_empty(), egui::Button::new(label)).clicked() {
                    go = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
                let note = if !have_files {
                    "Still listing files"
                } else if replacing {
                    "Nothing changes until you press Replace all in the results"
                } else {
                    "Enter to search"
                };
                ui.label(RichText::new(note).color(theme().dim).small());
            });
        });
        if enter && have_files && !spec.query.is_empty() {
            go = true;
        }
        if go {
            let spec = self.files_search.take().unwrap();
            self.start_text_search(spec, ctx);
        } else if close || modal.should_close() {
            self.files_search = None;
        }
    }

    fn dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.dialog.as_mut() else { return };
        let (enter, esc) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        let (mut ok, mut close) = (false, esc);
        let root = self.root.clone().unwrap_or_default();
        let shown = |p: &Path| p.strip_prefix(&root).unwrap_or(p).display().to_string();
        let modal = egui::Modal::new(egui::Id::unique("dialog")).show(ctx, |ui| {
            ui.set_width(460.0);
            let name_field = |ui: &mut egui::Ui, name: &mut String, focus: &mut bool, hint: &str| {
                let field = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY).hint_text(hint));
                if std::mem::take(focus) {
                    field.request_focus();
                }
            };
            let confirm = match dialog {
                Dialog::New { kind, dir, name, focus, error } => {
                    ui.label(RichText::new(format!("New {}", fileops::label(*kind))).strong());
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
                    other => other,
                });
            }
        } else if close || modal.should_close() {
            self.dialog = None;
        }
    }

    // -------------------------------------------------------------------- ui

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
        } else if hit(Modifiers::ALT, Key::F7) {
            if let Some(w) = word {
                self.navigate(Nav::Usages(w));
            }
        }

        // Search.
        if hit(cmd_shift, Key::O) {
            self.open_palette(PaletteMode::Files);
        } else if hit(cmd, Key::O) {
            self.open_palette(PaletteMode::Symbols);
        }
        if hit(cmd_shift, Key::F) {
            self.open_files_search(false, None);
        } else if hit(cmd_shift, Key::R) {
            self.open_files_search(true, None);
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
            self.toggle_tool(BottomTab::Find);
        }
        if hit(cmd, Key::Num4) {
            self.toggle_tool(BottomTab::Build);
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

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(6.0);
            let name = self
                .root
                .as_ref()
                .and_then(|r| r.file_name())
                .map_or("Open project…".to_string(), |n| n.to_string_lossy().to_string());
            if ui.button(RichText::new(name).strong()).on_hover_text("Open another project folder").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.open_project(&dir, ui.ctx());
                }
            }
            if !self.branch.is_empty() {
                ui.label(RichText::new(format!("⑂ {}", self.branch)).color(theme().dim));
            }

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(6.0);
                if ui.button("⚙").on_hover_text("Settings").clicked() {
                    self.show_settings = true;
                }
                if ui.button("🔍").on_hover_text("Search everywhere (double ⇧)").clicked() {
                    self.open_palette(PaletteMode::All);
                }
                let index_label = if self.indexing { "Indexing…" } else { "Index" };
                if ui
                    .add_enabled(!self.indexing && self.root.is_some(), egui::Button::new(index_label))
                    .on_hover_text("Update the code index (also runs on open and on save)")
                    .clicked()
                {
                    self.start_index(ui.ctx());
                }
                ui.separator();
                if let Some(run) = &self.run {
                    if ui.button(RichText::new("■ Stop").color(theme().red)).clicked() {
                        run.stop();
                    }
                    ui.spinner();
                } else if ui
                    .add_enabled(
                        self.root.is_some(),
                        egui::Button::new(RichText::new("▶ Install").color(theme().green)),
                    )
                    .on_hover_text("Build, install and start the app (⌃R)")
                    .clicked()
                {
                    self.start_run(ui.ctx());
                }
                // Only there while a test file is open.
                if self.run.is_none() {
                    if let Some(line) = self.test_command() {
                        let name = self.tabs.get(self.active).map(|b| b.name.clone()).unwrap_or_default();
                        if ui
                            .button(RichText::new("▶ Test").color(theme().green))
                            .on_hover_text(format!("Run the tests in {name} (⌃⇧R)\n{line}"))
                            .clicked()
                        {
                            self.start_tests(ui.ctx());
                        }
                    }
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.gradle_args)
                        .desired_width(190.0)
                        .font(egui::TextStyle::Monospace)
                        .hint_text(":app:installDebug"),
                )
                .on_hover_text(
                    "What Install runs: Gradle tasks for ./gradlew (:app:installDebug),\n\
                     or a whole command for another build tool (bazel mobile-install //app:app)",
                );
                self.device_menu(ui);
            });
        });
    }

    fn device_menu(&mut self, ui: &mut egui::Ui) {
        let selected = self
            .serial
            .as_ref()
            .and_then(|s| self.devices.iter().find(|d| &d.serial == s))
            .map_or("No device".to_string(), Device::label);
        let mut start: Option<String> = None;
        egui::ComboBox::from_id_salt("device").width(170.0).selected_text(format!("📱 {selected}")).show_ui(ui, |ui| {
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
            if !stopped.is_empty() {
                ui.separator();
                ui.label(RichText::new("Start emulator").color(theme().dim).small());
                for avd in stopped {
                    if ui.button(format!("▶ {}", avd.replace('_', " "))).clicked() {
                        start = Some(avd.clone());
                    }
                }
            }
        });
        if let (Some(avd), Some(sdk)) = (start, &self.sdk) {
            let line = match sdk.start_avd(&avd) {
                Ok(()) => format!("Starting emulator {avd}… it appears in the device menu once it has booted."),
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
        let mut reload = false;
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new("Project").strong());
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("⟳").on_hover_text("Reload files from disk").clicked() {
                    reload = true;
                }
            });
        });
        ui.add_space(2.0);
        let selected = self.tabs.get(self.active).map(|b| b.path.clone());
        // Follow the editor: show the open file in the tree.
        if selected != self.revealed {
            if let (Some(path), Some(tree)) = (&selected, &mut self.tree) {
                tree.reveal(path);
            }
            self.revealed = selected.clone();
        }
        let mut clicked = None;
        egui::ScrollArea::vertical().id_salt("tree").auto_shrink(false).show(ui, |ui| match &mut self.tree {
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
            ui.selectable_value(&mut self.bottom, BottomTab::Find, "Find");
            if self.bottom == BottomTab::Build && !self.log.is_empty() {
                let copy = egui::Button::new(RichText::new("Copy").color(theme().dim)).frame(false);
                if ui.add(copy).on_hover_text("Copy all build output").clicked() {
                    ui.ctx().copy_text(self.log.join("\n"));
                }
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
                let pending = self.last_search.as_ref().filter(|s| s.replace.is_some() && !self.find_rows.is_empty());
                if let Some(spec) = pending {
                    let with = spec.replace.as_deref().unwrap_or_default();
                    if ui.button(format!("Replace all with “{with}”")).clicked() {
                        self.dialog = Some(Dialog::ReplaceAll { spec: spec.clone(), lines: self.find_rows.len() });
                    }
                }
            }
        });
        ui.separator();
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace);
        match self.bottom {
            BottomTab::Build => {
                let mut copy = None;
                egui::ScrollArea::both().id_salt("log").auto_shrink(false).stick_to_bottom(true).show_rows(
                    ui,
                    row_h,
                    self.log.len(),
                    |ui, range| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        for line in &self.log[range] {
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
                            ui.label(RichText::new(line).monospace().color(color)).context_menu(|ui| {
                                if ui.button("Copy Line").clicked() {
                                    copy = Some(line.clone());
                                    ui.close();
                                }
                                if ui.button("Copy All Output").clicked() {
                                    copy = Some(self.log.join("\n"));
                                    ui.close();
                                }
                            });
                        }
                    },
                );
                if let Some(text) = copy {
                    ui.ctx().copy_text(text);
                }
            }
            BottomTab::Find => {
                let mut open = None;
                egui::ScrollArea::both().id_salt("find").auto_shrink(false).show_rows(
                    ui,
                    row_h,
                    self.find_rows.len(),
                    |ui, range| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        for row in &self.find_rows[range] {
                            ui.horizontal(|ui| {
                                let file = row.rel.rsplit('/').next().unwrap_or(&row.rel);
                                let link = ui
                                    .selectable_label(false, RichText::new(format!("{file}:{}", row.line)).monospace())
                                    .on_hover_text(&row.rel);
                                if link.clicked() {
                                    open = Some((row.rel.clone(), (row.line, row.col)));
                                }
                                ui.label(RichText::new(&row.tag).monospace().color(theme().dim));
                                ui.label(RichText::new(&row.text).monospace().color(theme().text));
                            });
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
            ui.centered_and_justified(|ui| {
                let hint = if self.root.is_some() {
                    "⇧⇧  Search everywhere      ⌘O  Class      ⌘⇧O  File      ⌘⇧F  Find in files      ⌘⇧R  Replace in files\n\
                     ⌘B  Declaration      ⌥F7  Usages      ⌘⌥B  Implementations      ⌘E  Recent files\n\
                     ⌃R  Install      ⌘1  Project      ⌘[  Back      ⌘]  Forward"
                } else {
                    "Open a project with File → Open Project…, or the button at the top left"
                };
                ui.label(RichText::new(hint).color(theme().dim));
            });
            return;
        }
        self.sync_split(ui.ctx());
        let mut cmd = None;
        let count = self.tabs.len();
        let split = self.split.is_some();
        // No scroll bar: it would cover the tabs. The bar scrolls with the
        // trackpad or wheel, and follows the active tab.
        let reveal = self.tab_revealed != (self.active, count);
        self.tab_revealed = (self.active, count);
        let hidden = egui::scroll_area::ScrollBarVisibility::AlwaysHidden;
        egui::ScrollArea::horizontal().id_salt("tabs").scroll_bar_visibility(hidden).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                for (i, buf) in self.tabs.iter().enumerate() {
                    let title = if buf.dirty() { format!("{} ●", buf.name) } else { buf.name.clone() };
                    let resp = ui.selectable_label(i == self.active, title).on_hover_text(&buf.rel);
                    if resp.clicked() {
                        self.active = i;
                    }
                    if reveal && i == self.active {
                        resp.scroll_to_me(None);
                    }
                    resp.context_menu(|ui| {
                        let mut item = |ui: &mut egui::Ui, on: bool, label: &str, c: TabCmd| {
                            if ui.add_enabled(on, egui::Button::new(label)).clicked() {
                                cmd = Some(c);
                                ui.close();
                            }
                        };
                        item(ui, true, "Close   ⌘W", TabCmd::Close(i));
                        item(ui, count > 1, "Close Other Tabs", TabCmd::CloseOthers(i));
                        item(ui, true, "Close All Tabs", TabCmd::CloseAll);
                        item(ui, i > 0, "Close Tabs to the Left", TabCmd::CloseLeft(i));
                        item(ui, i + 1 < count, "Close Tabs to the Right", TabCmd::CloseRight(i));
                        ui.separator();
                        item(ui, count > 1, "Split Right", TabCmd::Split(i, false));
                        item(ui, count > 1, "Split Down", TabCmd::Split(i, true));
                        item(ui, split, "Unsplit", TabCmd::Unsplit);
                        ui.separator();
                        item(ui, true, "Copy Path", TabCmd::Tree(TreeAction::CopyPath(buf.path.clone(), true)));
                        item(
                            ui,
                            true,
                            "Copy Path From Project",
                            TabCmd::Tree(TreeAction::CopyPath(buf.path.clone(), false)),
                        );
                        item(ui, true, "Reveal in Finder", TabCmd::Tree(TreeAction::RevealInFinder(buf.path.clone())));
                        item(ui, true, "Rename File…", TabCmd::Tree(TreeAction::Rename(buf.path.clone())));
                    });
                    if ui.add(egui::Button::new(RichText::new("×").color(theme().dim)).frame(false)).clicked() {
                        cmd = Some(TabCmd::Close(i));
                    }
                    ui.add_space(6.0);
                }
            });
        });
        if let Some(cmd) = cmd {
            self.tab_cmd(cmd, ui.ctx());
        }
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), (1.0, theme().line));
        ui.add_space(2.0);
        self.find_bar(ui);

        let area = ui.available_rect_before_wrap();
        let size = (self.code_size * 2.0).round() / 2.0;
        let active = self.active;
        let other = self
            .split
            .as_ref()
            .and_then(|s| self.tabs.iter().position(|b| b.path == s.other).map(|o| (o, s.down, s.active_second)))
            .filter(|(o, ..)| *o != active);
        if let Some((o, down, second)) = other {
            let (a, b) = if down {
                let (a, b) = area.split_top_bottom_at_fraction(0.5);
                (a.with_max_y(a.max.y - 1.0), b.with_min_y(b.min.y + 1.0))
            } else {
                let (a, b) = area.split_left_right_at_fraction(0.5);
                (a.with_max_x(a.max.x - 1.0), b.with_min_x(b.min.x + 1.0))
            };
            let order = if second { [(a, o), (b, active)] } else { [(a, active), (b, o)] };
            let pressed = ui.input(|i| i.pointer.primary_pressed().then(|| i.pointer.interact_pos()).flatten());
            let mut unsplit = false;
            for (rect, i) in order {
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
                    // Which file this half shows; the lit one has the keyboard.
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        let name = self.tabs.get(i).map(|b| b.name.clone()).unwrap_or_default();
                        ui.label(RichText::new(name).small().color(if i == active {
                            theme().text
                        } else {
                            theme().dim
                        }));
                        if ui
                            .add(egui::Button::new(RichText::new("×").color(theme().dim)).frame(false))
                            .on_hover_text("Unsplit")
                            .clicked()
                        {
                            unsplit = true;
                        }
                    });
                    self.pane(ui, i, size);
                });
                if i != active && pressed.is_some_and(|p| rect.contains(p)) {
                    self.active = i;
                }
            }
            if down {
                ui.painter().hline(area.x_range(), a.max.y + 0.5, (1.0, theme().line));
            } else {
                ui.painter().vline(a.max.x + 0.5, area.y_range(), (1.0, theme().line));
            }
            if unsplit {
                self.split = None;
            }
        } else {
            self.pane(ui, active, size);
        }
        // ⌘ + scroll wheel (or a pinch) over the code changes its size.
        if ui.rect_contains_pointer(area) {
            let zoom = ui.input(|i| i.zoom_delta());
            if (zoom - 1.0).abs() > 0.001 {
                self.code_size = (self.code_size * zoom).clamp(8.0, 40.0);
            }
        }
    }

    /// A link clicked in a Markdown document: a web address opens in the
    /// browser, a path opens the file it names.
    fn follow_link(&mut self, url: &str, ctx: &egui::Context) {
        if url.contains("://") || url.starts_with("mailto:") {
            ctx.open_url(egui::OpenUrl::new_tab(url));
            return;
        }
        let file = url.split('#').next().unwrap_or(url);
        let Some(here) = self.tabs.get(self.active).and_then(|b| b.path.parent().map(Path::to_path_buf)) else {
            return;
        };
        if !file.is_empty() {
            let target = here.join(file);
            if target.is_file() {
                self.open_file(&target, None);
            }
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
            if std::mem::take(&mut bar.focus) {
                field.request_focus();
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
        let modal = egui::Modal::new(egui::Id::unique("about")).show(ctx, |ui| {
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
                "A web link clicked in a Markdown file opens in your browser. Nothing else \
                 leaves the app.",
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
                fact("License", "MIT".to_string());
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
                _ if !p.items.is_empty() => chosen = Some(p.selected),
                _ => {}
            }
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
        };
        let needs_index = matches!(mode, PaletteMode::Symbols | PaletteMode::All | PaletteMode::Structure);
        let needs_files = matches!(mode, PaletteMode::Files | PaletteMode::All);
        let modal = egui::Modal::new(egui::Id::unique("palette")).show(ctx, |ui| {
            ui.set_width(720.0);
            ui.label(RichText::new(title).color(theme().dim).small());
            let edit = ui.add(egui::TextEdit::singleline(&mut p.query).desired_width(f32::INFINITY).hint_text(hint));
            if std::mem::take(&mut p.focus) {
                edit.request_focus();
            }
            ui.add_space(4.0);
            if p.pending {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Searching names…").color(theme().dim).small());
                });
            }
            if needs_files && !have_files {
                ui.label(RichText::new("Still listing files").color(theme().dim));
            } else if needs_index && !have_index {
                ui.label(RichText::new("The index is still being built").color(theme().dim));
            } else if p.items.is_empty() && p.query.trim().chars().count() >= min_chars {
                ui.label(RichText::new("Nothing found").color(theme().dim));
            }
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                for (i, item) in p.items.iter().enumerate() {
                    let text = format!("{}    {}", item.title, item.detail);
                    let resp = ui.selectable_label(i == p.selected, text);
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
        if self.demo.is_some() && elapsed > 2.0 && !self.indexing {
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
                Some(("files", q)) => {
                    self.palette = Some(Palette {
                        mode: PaletteMode::Files,
                        query: q.to_string(),
                        focus: true,
                        ..Default::default()
                    })
                }
                Some(("open", rel)) => self.open_at(rel),
                Some(("theme", key)) => theme::select(key, ctx),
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
                Some(("findfiles", q)) => {
                    self.open_files_search(true, None);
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
                            eprintln!("{} | now at {at:?}", self.find_title);
                            for r in &self.find_rows {
                                eprintln!("  {}:{} [{}] {}", r.rel, r.line, r.tag, r.text);
                            }
                        }
                    }
                }
                _ => {}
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
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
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
        self.poll(&ctx);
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
                _ => {}
            }
        }
        if self.palette.is_none() && self.files_search.is_none() && self.dialog.is_none() {
            self.shortcuts(&ctx);
        }
        // Most recently used files, newest first, for ⌘E.
        if let Some(rel) = self.tabs.get(self.active).map(|b| b.rel.clone()) {
            if self.recent.first() != Some(&rel) {
                self.recent.retain(|r| r != &rel);
                self.recent.insert(0, rel);
                self.recent.truncate(50);
            }
        }
        let bar = egui::Frame::new().fill(theme().bg_panel).inner_margin(egui::Margin::symmetric(4, 4));
        egui::Panel::top("toolbar").frame(bar).show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status").frame(bar).show(ui, |ui| self.status_bar(ui));
        if self.show_project {
            egui::Panel::left("project")
                .frame(egui::Frame::new().fill(theme().bg_panel).inner_margin(egui::Margin::symmetric(2, 6)))
                .resizable(true)
                .default_size(300.0)
                .min_size(140.0)
                .show(ui, |ui| self.project_panel(ui));
        }
        if self.show_bottom {
            egui::Panel::bottom("tools")
                .frame(egui::Frame::new().fill(theme().bg_panel).inner_margin(egui::Margin::symmetric(2, 4)))
                .resizable(true)
                .default_size(230.0)
                .min_size(60.0)
                .show(ui, |ui| self.bottom_panel(ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme().bg_editor).inner_margin(egui::Margin::symmetric(0, 4)))
            .show(ui, |ui| self.editor_panel(ui));
        self.palette_ui(&ctx);
        self.about_ui(&ctx);
        self.settings_ui(&ctx);
        self.files_search_ui(&ctx);
        self.dialog_ui(&ctx);
        self.demo_hooks(&ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.scripted {
            return;
        }
        if let Some(root) = &self.root {
            storage.set_string("root", root.to_string_lossy().to_string());
        }
        self.remember_install_task();
        let tasks: Vec<String> = self.install_tasks.iter().map(|(p, t)| format!("{p}\t{t}")).collect();
        storage.set_string("install_tasks", tasks.join("\n"));
        let aliases: Vec<String> = self.task_aliases.iter().map(|(p, a, t)| format!("{p}\t{a}\t{t}")).collect();
        storage.set_string("task_aliases", aliases.join("\n"));
        storage.set_string("tests_enabled", self.tests_enabled.to_string());
        storage.set_string("test_cmd", self.test_cmd.clone());
        storage.set_string("android_test_cmd", self.android_test_cmd.clone());
        storage.set_string("code_size", self.code_size.to_string());
        storage.set_string("theme", theme::key().to_string());
        // Edits are kept on quit, as in IntelliJ.
        for buf in &mut self.tabs {
            let _ = buf.save();
        }
    }
}

fn show_buffer(ui: &mut egui::Ui, buf: &mut Buffer, size: f32) -> Option<Nav> {
    let font = FontId::monospace(size);
    let line_count = buf.text.bytes().filter(|b| *b == b'\n').count() + 1;
    let gutter_w = line_count.to_string().len().max(3) as f32 * size * 0.62 + 30.0;
    let mut nav = None;
    let Buffer { text, galley, syntax, jump, select, mark, recenter, cursor, id, base, changes, .. } = buf;
    let (id, syntax) = (*id, *syntax);

    // Enter keeps the indentation of the line it leaves.
    if ui.memory(|m| m.has_focus(id)) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
        let state = egui::TextEdit::load_state(ui.ctx(), id);
        if let Some(range) = state.and_then(|s| s.cursor.char_range()) {
            let (p, q) = (usize::from(range.primary.index), usize::from(range.secondary.index));
            let (a, b) = (p.min(q), p.max(q));
            let (s, e) = (edit::byte_of_char(text, a), edit::byte_of_char(text, b));
            let insert = edit::newline_indent(text, s);
            text.replace_range(s..e, &insert);
            // The cursor goes after the indentation, scrolled into view.
            *jump = Some(line_col(text, a + insert.chars().count()));
            *recenter = false;
            *mark = None;
        }
    }

    let text_hash = hash_of(text);
    if changes.as_ref().is_none_or(|(h, _)| *h != text_hash) {
        let marks = base.as_deref().map(|b| edit::line_changes(b, text)).unwrap_or_default();
        *changes = Some((text_hash, marks));
    }

    egui::ScrollArea::both().id_salt(id).auto_shrink(false).show(ui, |ui| {
        let visible_rows = (ui.available_height() / (size * highlight::LINE_HEIGHT)) as usize;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (gutter, _) = ui.allocate_exact_size(egui::vec2(gutter_w, 1.0), Sense::hover());
            // Reserved now so these are drawn under the text.
            let line_band = ui.painter().add(egui::Shape::Noop);
            let match_band = ui.painter().add(egui::Shape::Noop);
            let mut layouter = |ui: &egui::Ui, text: &dyn TextBuffer, _wrap: f32| {
                let hash = hash_of(text.as_str()) ^ u64::from(size.to_bits()) ^ (theme::generation() << 40);
                if let Some((h, g)) = galley.as_ref() {
                    if *h == hash {
                        return g.clone();
                    }
                }
                let mut job = highlight::highlight(text.as_str(), syntax, &font);
                job.wrap.max_width = f32::INFINITY;
                let g = ui.fonts_mut(|f| f.layout_job(job));
                *galley = Some((hash, g.clone()));
                g
            };
            let out = egui::TextEdit::multiline(text)
                .id(id)
                .code_editor()
                .frame(egui::Frame::NONE)
                .desired_width(f32::INFINITY)
                .desired_rows(visible_rows.max(1))
                .lock_focus(true)
                .layouter(&mut layouter)
                .show(ui);

            let rows = out.galley.rows.len().max(1);
            let row_h = out.galley.size().y / rows as f32;
            let top = out.galley_pos.y;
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

            // Line numbers for the rows on screen.
            let first = ((clip.top() - top) / row_h).floor().max(0.0) as usize;
            let last = (((clip.bottom() - top) / row_h).ceil().max(0.0) as usize).min(line_count);
            let number_offset = (row_h - size * 1.2).max(0.0) / 2.0;
            for i in first..last {
                let current = i as u32 + 1 == cursor.1;
                ui.painter().text(
                    egui::pos2(gutter.right() - 16.0, top + i as f32 * row_h + number_offset),
                    Align2::RIGHT_TOP,
                    (i + 1).to_string(),
                    FontId::monospace(size * 0.92),
                    if current { theme().text } else { theme().line_number },
                );
                // What changed since the last commit: green for new lines,
                // orange for edited ones and where lines were removed.
                let y = top + i as f32 * row_h;
                let bar = |from: f32, to: f32, color: Color32| {
                    let rect = egui::Rect::from_min_max(
                        egui::pos2(gutter.right() - 9.0, from),
                        egui::pos2(gutter.right() - 6.0, to),
                    );
                    ui.painter().rect_filled(rect, 1.0, color);
                };
                match changes.as_ref().and_then(|(_, marks)| marks.get(i)) {
                    Some(edit::Change::Added) => bar(y, y + row_h, theme().added),
                    Some(edit::Change::Modified) => bar(y, y + row_h, theme().modified),
                    Some(edit::Change::RemovedAbove) => bar(y - 3.0, y + 4.0, theme().modified),
                    _ => {}
                }
            }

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
                ui.scroll_to_rect(row_rect(line), align);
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
                ui.scroll_to_rect(row_rect(l), Some(Align::Center));
            }

            let word = word_at(text, cursor.0);
            if out.response.response.clicked() && ui.input(|i| i.modifiers.command) {
                nav = word.clone().map(Nav::Definition);
            }
            out.response.response.context_menu(|ui| {
                let Some(word) = &word else {
                    ui.label(RichText::new("Put the cursor on a name").color(theme().dim));
                    return;
                };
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
            });
        });
    });
    nav
}

/// What a lookup found: one place to jump to, or a list for the Find panel.
enum NavOutcome {
    Jump(String, (u32, u32)),
    List { title: String, rows: Vec<FindRow> },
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
            .or_insert_with(|| std::fs::read_to_string(root.join(rel)).unwrap_or_default())
            .clone()
    };
    let line_of = |text: &str, line: u32| -> String {
        text.lines().nth(line.saturating_sub(1) as usize).unwrap_or_default().to_string()
    };
    let is_type = |d: &SymbolHit| {
        ["class", "interface", "object", "enum", "typealias", "record"].iter().any(|k| d.kind.contains(k))
    };
    // The class a member sits in; a companion's members belong to its class.
    let last = |container: &str| {
        let container = container.strip_suffix(".Companion").unwrap_or(container);
        container.rsplit('.').next().unwrap_or_default().to_string()
    };

    if let Nav::Implementations(_) = nav {
        let rows: Vec<FindRow> = index
            .impls_transitive(&name, None)
            .unwrap_or_default()
            .into_iter()
            .map(|(_, h)| FindRow { tag: h.kind, text: h.signature, rel: h.path, line: h.line, col: h.col })
            .collect();
        return NavOutcome::List { title: format!("Implementations of {name} — {} found", rows.len()), rows };
    }

    let defs = index.defs(&name, None, None, 2000).unwrap_or_default();
    let on_decl = here.as_ref().and_then(|(rel, line, _)| defs.iter().find(|d| d.path == *rel && d.line == *line));
    // On a declaration there is nowhere to go, so ⌘B lists its usages,
    // as Android Studio does.
    let want_usages = matches!(nav, Nav::Usages(_)) || on_decl.is_some();

    // The class the member belongs to.
    let owner: Option<String> = match (on_decl, &here) {
        (Some(d), _) => (!d.container.is_empty() && !is_type(d)).then(|| last(&d.container)),
        (None, Some((rel, line, col))) => {
            let text = text_of(rel);
            let line_text = line_of(&text, *line);
            match scope::name_offset(&line_text, &name, *col).map(|at| scope::receiver(&line_text, at)) {
                Some(scope::Receiver::Name(x)) => scope::declared_type(&text, &x),
                Some(scope::Receiver::None | scope::Receiver::This) => {
                    // A member of the class this file declares, if it has one by that name.
                    let mut own: Vec<String> = defs
                        .iter()
                        .filter(|d| d.path == *rel && !d.container.is_empty() && !is_type(d))
                        .map(|d| last(&d.container))
                        .collect();
                    own.dedup();
                    (own.len() == 1).then(|| own.remove(0))
                }
                _ => None,
            }
        }
        _ => None,
    };
    let family = owner.as_ref().map(|o| index.family(o).unwrap_or_else(|_| vec![o.clone()])).unwrap_or_default();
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
        let hits: Vec<&SymbolHit> = match &owner {
            Some(_) if !exact.is_empty() => exact,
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

    let row = |h: &lightdroid_core::query::RefHit, tag: &str, text: &str| FindRow {
        tag: tag.to_string(),
        text: text.trim().to_string(),
        rel: h.path.clone(),
        line: h.line,
        col: h.col,
    };
    let (rows, title) = if owner.is_some() {
        // Files where a call with no receiver is a call on this class.
        let mut inside: HashSet<String> = members.iter().map(|d| d.path.clone()).collect();
        for ty in &family {
            for d in index.defs(ty, None, None, 200).unwrap_or_default() {
                if is_type(&d) {
                    inside.insert(d.path);
                }
            }
        }
        let (mut sure, mut maybe) = (Vec::new(), Vec::new());
        for h in index.refs_near(&name, &family, 20_000).unwrap_or_default() {
            let text = text_of(&h.path);
            let line_text = line_of(&text, h.line);
            if h.kind == RefKind::Import {
                if family.iter().any(|ty| scope::mentions(&line_text, ty)) {
                    sure.push(row(&h, h.kind.label(), &line_text));
                }
                continue;
            }
            match scope::name_offset(&line_text, &name, h.col).map(|at| scope::receiver(&line_text, at)) {
                Some(scope::Receiver::Name(x)) => match scope::declared_type(&text, &x) {
                    Some(ty) if family.contains(&ty) => sure.push(row(&h, h.kind.label(), &line_text)),
                    Some(_) => {}
                    // The receiver's type is not written in this file.
                    None => maybe.push(row(&h, "maybe", &line_text)),
                },
                Some(scope::Receiver::None | scope::Receiver::This) => {
                    if inside.contains(&h.path) {
                        sure.push(row(&h, h.kind.label(), &line_text));
                    }
                }
                _ => maybe.push(row(&h, "maybe", &line_text)),
            }
        }
        let title = if maybe.is_empty() {
            format!("Usages of {shown_name} — {} found", sure.len())
        } else {
            format!("Usages of {shown_name} — {} found, {} possible", sure.len(), maybe.len())
        };
        sure.extend(maybe);
        (sure, title)
    } else {
        let (hits, total) = index.refs(&name, None, None, 2000).unwrap_or_default();
        let rows: Vec<FindRow> = hits
            .iter()
            .map(|h| {
                let text = text_of(&h.path);
                row(h, h.kind.label(), &line_of(&text, h.line))
            })
            .collect();
        let title = if total as usize > rows.len() {
            format!("Usages of {name} — first {} of {total}", rows.len())
        } else {
            format!("Usages of {name} — {} found", rows.len())
        };
        (rows, title)
    };
    NavOutcome::List { title, rows }
}

/// The file as last committed, if it is tracked by git.
fn committed(path: &Path) -> Option<String> {
    let (dir, name) = (path.parent()?, path.file_name()?.to_str()?);
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["show", &format!("HEAD:./{name}")])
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
    let mut builder = ignore::WalkBuilder::new(root);
    builder.hidden(true).follow_links(false).filter_entry(|e| {
        if !e.file_type().is_some_and(|t| t.is_dir()) {
            return true;
        }
        match e.file_name().to_string_lossy().as_ref() {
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

/// Files whose name matches `query`, best first. A query containing `/`
/// matches against the whole path. Falls back to letters-in-order matching
/// (`upvm` finds `UserProfileViewModel.kt`).
fn match_files<'a>(files: &'a [String], query: &str, limit: usize) -> Vec<&'a String> {
    let q = query.to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let by_path = q.contains('/');
    let mut scored: Vec<(u8, usize, usize, &String)> = files
        .iter()
        .filter_map(|rel| {
            let name = rel.rsplit('/').next().unwrap_or(rel);
            let hay = if by_path { rel.to_lowercase() } else { name.to_lowercase() };
            let stem = hay.rsplit_once('.').map_or(hay.as_str(), |(s, _)| s);
            let rank = if hay == q || stem == q {
                0
            } else if hay.starts_with(&q) {
                1
            } else if hay.contains(&q) {
                2
            } else if !by_path && is_subsequence(&q, &hay) {
                3
            } else {
                return None;
            };
            Some((rank, name.len(), rel.len(), rel))
        })
        .collect();
    scored.sort();
    scored.into_iter().take(limit).map(|s| s.3).collect()
}

fn is_subsequence(needle: &str, hay: &str) -> bool {
    let mut hay = hay.chars();
    needle.chars().all(|c| hay.any(|h| h == c))
}

/// Whether a change to this path (relative to the project) matters to the
/// editor. Build output, caches and git's own bookkeeping do not; a commit or
/// a checkout does, and shows as a change to HEAD or a branch.
fn worth_watching(rel: &Path) -> bool {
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

/// Watches the project folder. The first change after a quiet spell sends one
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
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        if matches!(event.kind, notify::EventKind::Access(_)) {
            return;
        }
        let relevant = event.paths.iter().any(|p| p.strip_prefix(&base).is_ok_and(worth_watching));
        if relevant && !pending.swap(true, Ordering::Relaxed) {
            let _ = tx.send(Msg::FsChanged);
            ctx.request_repaint();
        }
    })
    .ok()?;
    watcher.watch(root, notify::RecursiveMode::Recursive).ok()?;
    Some(watcher)
}

/// The `.git` directory of the repository `root` is in; the project may be
/// a folder inside a bigger repository.
fn git_dir(root: &Path) -> Option<PathBuf> {
    root.ancestors().map(|d| d.join(".git")).find(|g| g.is_dir())
}

fn read_branch(root: &Path) -> String {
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
    let head = std::fs::read_to_string(git.join("HEAD")).unwrap_or_default();
    let target = head.trim().strip_prefix("ref: ").map(|r| {
        std::fs::read_to_string(git.join(r)).unwrap_or_else(|_| {
            format!("{:?}", std::fs::metadata(git.join("packed-refs")).and_then(|m| m.modified()).ok())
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
fn setup_fonts(ctx: &egui::Context) {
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
    ctx.set_fonts(fonts);
}

fn setup_style(ctx: &egui::Context, saved: Option<String>) {
    setup_fonts(ctx);
    let saved = std::env::var("LIGHTDROID_THEME").ok().or(saved);
    theme::select(saved.as_deref().unwrap_or(""), ctx);
    ctx.all_styles_mut(|s| {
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
mod tests {
    use super::*;

    #[test]
    fn shift_twice_opens_search() {
        let shift = |down: bool| {
            let mods = Modifiers { shift: down, ..Default::default() };
            let key = egui::Event::Key {
                key: Key::ShiftLeft,
                physical_key: None,
                pressed: down,
                repeat: false,
                modifiers: mods,
            };
            [key, egui::Event::ModifiersChanged(mods)]
        };
        let tap = || [shift(true), shift(false)].concat();
        let (mut down, mut last) = (false, None);
        assert!(!double_shift(&tap(), &mut down, &mut last));
        assert!(double_shift(&tap(), &mut down, &mut last));
        // Both taps arriving in one frame count too.
        assert!(double_shift(&[tap(), tap()].concat(), &mut down, &mut last));
        // Shift, a letter, Shift is typing, not a double tap.
        let (mut down, mut last) = (false, None);
        double_shift(&tap(), &mut down, &mut last);
        double_shift(&[egui::Event::Text("a".into())], &mut down, &mut last);
        assert!(!double_shift(&tap(), &mut down, &mut last));
    }

    #[test]
    fn ligatures_are_renamed() {
        // One table, GSUB at 28, whose feature list at 28 + 10 has three features.
        let mut font = vec![0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        font.extend_from_slice(b"GSUB");
        font.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 28, 0, 0, 0, 40]);
        font.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 10, 0, 0]);
        font.extend_from_slice(&[0, 3]);
        for tag in [b"calt", b"case", b"liga"] {
            font.extend_from_slice(tag);
            font.extend_from_slice(&[0, 0]);
        }
        without_ligatures(&mut font);
        assert_eq!(&font[40..44], b"cal0");
        assert_eq!(&font[46..50], b"case");
        assert_eq!(&font[52..56], b"lig0");
        // Too short to be a font: left alone, no panic.
        without_ligatures(&mut [0, 1, 0, 0, 0, 9]);
    }

    #[test]
    fn watched_paths() {
        let yes = [
            "app/src/main/java/a/Foo.kt",
            "build.gradle.kts",
            ".git/HEAD",
            ".git/refs/heads/main",
            "app/src/main/java/a/build/Foo.kt",
        ];
        let no = [
            "app/build/tmp/x.class",
            ".lightdroid/index.db-wal",
            ".git/index.lock",
            ".git/objects/ab/cd",
            ".gradle/8.0/x",
            "bazel-out/k8/x",
        ];
        for path in yes {
            assert!(worth_watching(Path::new(path)), "{path}");
        }
        for path in no {
            assert!(!worth_watching(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn cursor_maths() {
        let text = "ab\ncdé f\n\nxyz";
        assert_eq!(line_col(text, 0), (1, 1));
        assert_eq!(line_col(text, 3), (2, 1));
        assert_eq!(line_col(text, 6), (2, 4));
        assert_eq!(char_index(text, 2, 1), 3);
        assert_eq!(char_index(text, 2, 99), 8);
        assert_eq!(char_index(text, 4, 2), 11);
        assert_eq!(char_index(text, 99, 1), text.chars().count());
        for i in 0..text.chars().count() {
            let (l, c) = line_col(text, i);
            assert_eq!(char_index(text, l, c), i);
        }
        assert_eq!(word_at(text, 4).as_deref(), Some("cdé"));
        assert_eq!(word_at(text, 6).as_deref(), Some("cdé"));
        assert_eq!(word_at(text, 9), None);
        assert_eq!(word_at("foo.bar_baz(1)", 5).as_deref(), Some("bar_baz"));
        assert_eq!(word_at("x = 42", 5), None);
    }

    #[test]
    fn file_matching() {
        let files: Vec<String> = [
            "app/src/main/java/a/UserProfileViewModel.kt",
            "app/src/test/java/a/UserProfileViewModelTest.kt",
            "app/src/main/res/layout/fragment_settings.xml",
            "app/build.gradle",
            "settings.gradle",
            "feature/pay/build.gradle",
        ]
        .map(String::from)
        .to_vec();
        let found = |q: &str| -> Vec<&str> {
            match_files(&files, q, 10).into_iter().map(|s| s.rsplit('/').next().unwrap()).collect()
        };
        assert_eq!(found("userprofileviewmodel"), ["UserProfileViewModel.kt", "UserProfileViewModelTest.kt"]);
        assert_eq!(found("fragment_s"), ["fragment_settings.xml"]);
        assert_eq!(found("upvm")[0], "UserProfileViewModel.kt");
        assert_eq!(found("build.gradle").len(), 2);
        assert_eq!(match_files(&files, "pay/build", 10), [&files[5]]);
        assert!(found("zzz").is_empty() && found("").is_empty());
    }
}

//! Lazy project tree. Directories are read when first expanded, and chains of
//! single-child directories (`java/com/example/app`) are shown as one row.

use crate::theme::theme;
use eframe::egui::{self, Color32};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Whether the tree lists what it otherwise leaves out: names starting with a
/// dot, and build output.
pub static SHOW_HIDDEN: AtomicBool = AtomicBool::new(false);

/// What "New" can create.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum NewKind {
    KotlinClass,
    KotlinInterface,
    KotlinDataClass,
    KotlinEnum,
    KotlinObject,
    KotlinFile,
    JavaClass,
    JavaInterface,
    JavaEnum,
    XmlResource,
    File,
    Directory,
}

impl NewKind {
    pub const ALL: [NewKind; 12] = [
        NewKind::KotlinClass,
        NewKind::KotlinInterface,
        NewKind::KotlinDataClass,
        NewKind::KotlinEnum,
        NewKind::KotlinObject,
        NewKind::KotlinFile,
        NewKind::JavaClass,
        NewKind::JavaInterface,
        NewKind::JavaEnum,
        NewKind::XmlResource,
        NewKind::File,
        NewKind::Directory,
    ];
}

/// What the user asked for in the tree.
#[derive(Clone, PartialEq, Debug)]
pub enum TreeAction {
    Open(PathBuf),
    /// Create something in this directory.
    New(NewKind, PathBuf),
    Rename(PathBuf),
    Delete(PathBuf),
    /// Copy the path: absolute, or relative to the project.
    CopyPath(PathBuf, bool),
    FindUsages(PathBuf),
    FindIn(PathBuf),
    ReplaceIn(PathBuf),
    RevealInFinder(PathBuf),
    OpenInTerminal(PathBuf),
    OpenInAndroidStudio(PathBuf),
    /// List what differs from another branch, in the whole project.
    CompareBranch,
    Reload,
}

/// What a row's icon shows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    Folder,
    /// A folder with a Gradle build file.
    Module,
    /// `java` or `kotlin`: where the source packages start.
    Sources,
    /// `test` or `androidTest`.
    Tests,
    Class,
    Interface,
    Object,
    Enum,
    /// A Kotlin or Java file not named after a type it declares.
    Kotlin,
    Java,
    Other,
}

pub struct Node {
    pub icon: Icon,
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub open: bool,
    pub children: Option<Vec<Node>>,
}

fn hidden(dir: &Path, name: &str, is_dir: bool) -> bool {
    // Never of use in a tree, whatever the setting: git's own folder, the
    // Finder's notes and this editor's index (`.adx` under its first name).
    if matches!(name, ".git" | ".DS_Store" | ".lightdroid" | ".adx") {
        return true;
    }
    if SHOW_HIDDEN.load(Ordering::Relaxed) {
        return false;
    }
    // Git says what else is not the project's own, a moment after the tree
    // is read; these are known at once, so they never show and then go.
    if !is_dir {
        return false;
    }
    match name {
        ".gradle" | ".idea" | ".kotlin" | "node_modules" => true,
        "build" => dir.join("build.gradle.kts").exists() || dir.join("build.gradle").exists(),
        _ => false,
    }
}

/// Whether anything under `dir` is a file the tree would show. Stops at the
/// first one, so it is cheap except for trees of empty folders.
fn has_files(dir: &Path) -> bool {
    let Ok(read) = std::fs::read_dir(dir) else { return false };
    let mut subdirs = Vec::new();
    for e in read.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Ok(kind) = e.file_type() else { continue };
        if hidden(dir, &name, kind.is_dir()) {
            continue;
        }
        if !kind.is_dir() {
            return true;
        }
        subdirs.push(e.path());
    }
    subdirs.iter().any(|d| has_files(d))
}

/// Visible entries of `dir`, folders first. Folders with no files anywhere
/// below them (leftovers of a package rename, say) are left out.
fn entries(dir: &Path, pinned: &[PathBuf]) -> Vec<(String, PathBuf, bool)> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<(String, PathBuf, bool)> = read
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let is_dir = e.file_type().ok()?.is_dir();
            let path = e.path();
            let keep = !is_dir || has_files(&path) || pinned.iter().any(|p| p.starts_with(&path));
            (!hidden(dir, &name, is_dir) && keep).then_some((name, path, is_dir))
        })
        .collect();
    out.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    out
}

fn folder_icon(name: &str, path: &Path) -> Icon {
    if path.join("build.gradle.kts").exists() || path.join("build.gradle").exists() {
        return Icon::Module;
    }
    match name.split('/').next().unwrap_or("") {
        "java" | "kotlin" => Icon::Sources,
        first if first == "test" || first.starts_with("androidTest") || first.starts_with("test") => Icon::Tests,
        _ => Icon::Folder,
    }
}

/// What a source file named after its type declares, read from its text.
fn declared(text: &str, stem: &str, fallback: Icon) -> Icon {
    for line in text.lines() {
        let mut before = ["", ""];
        for word in line.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()) {
            if word == stem {
                match before {
                    [_, "interface"] => return Icon::Interface,
                    ["enum", "class"] | [_, "enum"] => return Icon::Enum,
                    [_, "class"] | [_, "record"] => return Icon::Class,
                    [_, "object"] => return Icon::Object,
                    _ => {}
                }
            }
            before = [before[1], word];
        }
    }
    fallback
}

fn file_icon(path: &Path) -> Icon {
    let fallback = match path.extension().and_then(|e| e.to_str()) {
        Some("kt") => Icon::Kotlin,
        Some("java") => Icon::Java,
        _ => return Icon::Other,
    };
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { return fallback };
    // The declaration sits near the top, after the imports.
    let mut head = Vec::new();
    use std::io::Read as _;
    let Ok(file) = std::fs::File::open(path) else { return fallback };
    if file.take(16 * 1024).read_to_end(&mut head).is_err() {
        return fallback;
    }
    declared(&String::from_utf8_lossy(&head), stem, fallback)
}

fn load(dir: &Path, pinned: &[PathBuf]) -> Vec<Node> {
    entries(dir, pinned)
        .into_iter()
        .map(|(mut name, mut path, is_dir)| {
            if is_dir {
                // Fold `a/b/c` while each level holds exactly one directory.
                for _ in 0..32 {
                    let inner = entries(&path, pinned);
                    match inner.as_slice() {
                        [(child, child_path, true)] => {
                            name = format!("{name}/{child}");
                            path = child_path.clone();
                        }
                        _ => break,
                    }
                }
            }
            let icon = if is_dir { folder_icon(&name, &path) } else { file_icon(&path) };
            Node { icon, name, path, is_dir, open: false, children: None }
        })
        .collect()
}

pub struct Tree {
    pub root: PathBuf,
    pub nodes: Vec<Node>,
    scroll_to_selected: bool,
    /// Folders made here this session: shown even while they are empty.
    pinned: Vec<PathBuf>,
    /// Whether the project's own row hides everything below it.
    collapsed: bool,
    /// What git ignores, of the rows asked about so far. Git is asked off
    /// the interface thread, a batch at a time.
    ignored: Arc<Mutex<HashSet<PathBuf>>>,
    asked: HashSet<PathBuf>,
    asking: Arc<AtomicBool>,
}

/// How many rows git is asked about at once: what it is sent and what it
/// answers both fit in a pipe.
const IGNORE_BATCH: usize = 300;

/// The rows not yet asked about, leaving out what is inside an ignored folder.
fn unasked(nodes: &[Node], asked: &HashSet<PathBuf>, ignored: &HashSet<PathBuf>, out: &mut Vec<PathBuf>) {
    for node in nodes {
        if out.len() >= IGNORE_BATCH {
            return;
        }
        if !asked.contains(&node.path) {
            out.push(node.path.clone());
        }
        if let (Some(children), false) = (&node.children, ignored.contains(&node.path)) {
            unasked(children, asked, ignored, out);
        }
    }
}

/// `~/…` for a path in the home folder.
fn from_home(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.and_then(|h| path.strip_prefix(h).ok().map(Path::to_path_buf)) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

impl Tree {
    pub fn new(root: &Path) -> Tree {
        Tree {
            root: root.to_path_buf(),
            nodes: load(root, &[]),
            scroll_to_selected: false,
            pinned: Vec::new(),
            collapsed: false,
            ignored: Default::default(),
            asked: HashSet::new(),
            asking: Default::default(),
        }
    }

    /// Closes every folder.
    pub fn collapse_all(&mut self) {
        fn close(nodes: &mut [Node]) {
            for node in nodes {
                node.open = false;
                close(node.children.as_deref_mut().unwrap_or_default());
            }
        }
        close(&mut self.nodes);
    }

    /// Forgets what git said, so it is asked again: after a reload.
    pub fn forget_ignored(&mut self) {
        self.asked.clear();
        if let Ok(mut ignored) = self.ignored.lock() {
            ignored.clear();
        }
    }

    /// Asks git, in the background, which of the rows it has not been asked
    /// about it ignores.
    fn ask_ignored(&mut self, ctx: &egui::Context) {
        if self.asking.load(Ordering::Relaxed) {
            return;
        }
        let mut batch = Vec::new();
        if let Ok(ignored) = self.ignored.lock() {
            unasked(&self.nodes, &self.asked, &ignored, &mut batch);
        }
        if batch.is_empty() {
            return;
        }
        self.asked.extend(batch.iter().cloned());
        self.asking.store(true, Ordering::Relaxed);
        let (root, ignored, asking, ctx) = (self.root.clone(), self.ignored.clone(), self.asking.clone(), ctx.clone());
        std::thread::spawn(move || {
            use std::io::Write as _;
            use std::process::{Command, Stdio};
            let child = Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["check-ignore", "--stdin", "-z"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            if let Ok(mut child) = child {
                if let Some(mut stdin) = child.stdin.take() {
                    for path in &batch {
                        let _ = stdin.write_all(path.as_os_str().as_encoded_bytes());
                        let _ = stdin.write_all(&[0]);
                    }
                }
                if let (Ok(out), Ok(mut ignored)) = (child.wait_with_output(), ignored.lock()) {
                    let said = out.stdout.split(|b| *b == 0).filter(|p| !p.is_empty());
                    ignored.extend(said.map(|p| PathBuf::from(String::from_utf8_lossy(p).to_string())));
                }
            }
            asking.store(false, Ordering::Relaxed);
            ctx.request_repaint();
        });
    }

    /// Re-reads every expanded directory, keeping what is open.
    pub fn refresh(&mut self) {
        fn merge(dir: &Path, old: &mut Vec<Node>, pinned: &[PathBuf]) {
            let mut fresh = load(dir, pinned);
            for node in &mut fresh {
                if let Some(prev) = old.iter_mut().find(|o| o.path == node.path) {
                    if prev.open && node.is_dir {
                        node.open = true;
                        let mut children = prev.children.take().unwrap_or_default();
                        merge(&node.path, &mut children, pinned);
                        node.children = Some(children);
                    }
                }
            }
            *old = fresh;
        }
        let root = self.root.clone();
        let pinned = self.pinned.clone();
        merge(&root, &mut self.nodes, &pinned);
    }

    /// Expands every folder on the way to `path` and scrolls to it on the
    /// next frame.
    pub fn reveal(&mut self, path: &Path) {
        fn open_to(nodes: &mut [Node], path: &Path, pinned: &[PathBuf]) {
            for node in nodes {
                if node.is_dir && path.starts_with(&node.path) {
                    node.open = true;
                    let children = node.children.get_or_insert_with(|| load(&node.path, pinned));
                    open_to(children, path, pinned);
                    return;
                }
            }
        }
        let pinned = self.pinned.clone();
        open_to(&mut self.nodes, path, &pinned);
        self.scroll_to_selected = true;
    }

    /// Keeps a new, still empty folder visible, and shows it.
    pub fn pin(&mut self, dir: &Path) {
        self.pinned.push(dir.to_path_buf());
        self.refresh();
        self.reveal(dir);
    }

    /// Draws the tree; returns what the user asked for.
    pub fn show(&mut self, ui: &mut egui::Ui, selected: Option<&Path>) -> Option<TreeAction> {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut clicked = None;
        let mut scroll = std::mem::take(&mut self.scroll_to_selected);
        let pinned = self.pinned.clone();
        self.ask_ignored(ui.ctx());
        self.root_row(ui, &mut clicked);
        if !self.collapsed {
            let ignored = self.ignored.lock().map(|i| i.clone()).unwrap_or_default();
            let look = Look {
                selected,
                pinned: &pinned,
                ignored: &ignored,
                show_ignored: SHOW_HIDDEN.load(Ordering::Relaxed),
            };
            show_nodes(ui, &mut self.nodes, 1, false, &look, &mut clicked, &mut scroll);
        }
        clicked
    }

    /// The project itself, above its contents: its name, and where it is.
    fn root_row(&mut self, ui: &mut egui::Ui, clicked: &mut Option<TreeAction>) {
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW), egui::Sense::click());
        let name = self.root.file_name().unwrap_or_default().to_string_lossy().to_string();
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            if resp.hovered() {
                painter.rect_filled(rect.shrink2(egui::vec2(4.0, 0.5)), 5.0, theme().row_hover);
            }
            let (x, cy) = (rect.left() + 10.0, rect.center().y);
            paint_arrow(painter, x, cy, !self.collapsed);
            paint_icon(painter, egui::pos2(x + 22.0, cy), Icon::Module, theme().icon_grey);
            let font = egui::TextStyle::Body.resolve(ui.style());
            let mut job = egui::text::LayoutJob::default();
            job.append(&name, 0.0, egui::TextFormat::simple(font.clone(), theme().strong));
            let parent = self.root.parent().map(from_home).unwrap_or_default();
            job.append(&parent, 10.0, egui::TextFormat::simple(font, theme().dim));
            job.wrap = egui::text::TextWrapping::truncate_at_width((rect.right() - 8.0 - (x + 36.0)).max(24.0));
            job.wrap.max_rows = 1;
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            painter.galley(egui::pos2(x + 36.0, cy - galley.size().y / 2.0), galley, theme().strong);
        }
        if resp.clicked() {
            self.collapsed = !self.collapsed;
        }
        let root = Node { icon: Icon::Module, name, path: self.root.clone(), is_dir: true, open: true, children: None };
        resp.on_hover_text(from_home(&self.root)).context_menu(|ui| {
            if let Some(action) = menu(ui, &root, true) {
                *clicked = Some(action);
                ui.close();
            }
        });
    }
}

fn file_color(name: &str) -> Color32 {
    match name.rsplit('.').next().unwrap_or("") {
        "kt" | "kts" => theme().icon_purple,
        "java" => theme().icon_orange,
        "gradle" | "properties" | "toml" => theme().icon_green,
        "xml" | "json" => theme().icon_yellow,
        _ => theme().icon_grey,
    }
}

const ROW: f32 = 23.0;

/// Draws a row's icon around `c`: a folder, a letter in a ring for what a
/// source file declares, or a small page.
fn paint_icon(painter: &egui::Painter, c: egui::Pos2, icon: Icon, file: Color32) {
    let p = |dx: f32, dy: f32| egui::pos2(c.x + dx, c.y + dy);
    let letter = |ch: char, color: Color32| {
        painter.circle_stroke(c, 7.0, egui::Stroke::new(1.2, color));
        painter.text(p(0.0, 0.0), egui::Align2::CENTER_CENTER, ch, egui::FontId::proportional(9.5), color);
    };
    let folder = |color: Color32| {
        let outline =
            vec![p(-7.0, -3.5), p(-7.0, -6.0), p(-2.5, -6.0), p(-0.5, -3.5), p(7.0, -3.5), p(7.0, 5.5), p(-7.0, 5.5)];
        painter.add(egui::Shape::closed_line(outline, egui::Stroke::new(1.2, color)));
    };
    match icon {
        Icon::Folder => folder(theme().icon_grey),
        Icon::Sources => folder(theme().icon_blue),
        Icon::Tests => folder(theme().icon_green),
        Icon::Module => {
            folder(theme().icon_grey);
            painter.rect_filled(egui::Rect::from_min_max(p(2.0, 1.0), p(9.0, 8.0)), 2.0, theme().icon_blue);
        }
        Icon::Class => letter('C', theme().icon_blue),
        Icon::Interface => letter('I', theme().icon_green),
        Icon::Object => letter('O', theme().icon_orange),
        Icon::Enum => letter('E', theme().icon_orange),
        Icon::Kotlin => letter('K', theme().icon_purple),
        Icon::Java => letter('J', theme().icon_orange),
        Icon::Other => {
            let page = vec![p(-4.5, -6.5), p(1.5, -6.5), p(4.5, -3.5), p(4.5, 6.5), p(-4.5, 6.5)];
            painter.add(egui::Shape::closed_line(page, egui::Stroke::new(1.2, file)));
            for dy in [-0.5, 2.5] {
                painter.line_segment([p(-2.0, dy), p(2.0, dy)], egui::Stroke::new(1.0, file));
            }
        }
    }
}

/// The arrow of a folder's row: down when it is open.
fn paint_arrow(painter: &egui::Painter, x: f32, cy: f32, open: bool) {
    let points = if open {
        vec![egui::pos2(x, cy - 2.0), egui::pos2(x + 4.0, cy + 2.0), egui::pos2(x + 8.0, cy - 2.0)]
    } else {
        vec![egui::pos2(x + 2.0, cy - 4.0), egui::pos2(x + 6.0, cy), egui::pos2(x + 2.0, cy + 4.0)]
    };
    painter.add(egui::Shape::line(points, egui::Stroke::new(1.3, theme().icon_grey)));
}

/// What every row is drawn with.
struct Look<'a> {
    selected: Option<&'a Path>,
    pinned: &'a [PathBuf],
    ignored: &'a HashSet<PathBuf>,
    show_ignored: bool,
}

fn show_nodes(
    ui: &mut egui::Ui,
    nodes: &mut [Node],
    depth: usize,
    // Inside a folder git ignores.
    within_ignored: bool,
    look: &Look,
    clicked: &mut Option<TreeAction>,
    scroll: &mut bool,
) {
    let (selected, pinned) = (look.selected, look.pinned);
    for node in nodes {
        let is_selected = selected == Some(node.path.as_path());
        let is_ignored = within_ignored || look.ignored.contains(&node.path);
        // Build output and what else git ignores is listed only when asked for.
        if is_ignored && !look.show_ignored && !is_selected {
            continue;
        }
        // What git ignores stands back: it is not part of the project's source.
        let color = match (is_selected, is_ignored, node.icon) {
            (true, ..) => theme().strong,
            (_, true, _) => theme().dim,
            (.., Icon::Module) => theme().strong,
            _ => ui.visuals().text_color(),
        };
        // A row is as wide as its name needs: a narrow panel scrolls sideways
        // and cuts nothing short.
        let font = egui::TextStyle::Body.resolve(ui.style());
        let galley = ui.fonts_mut(|f| f.layout_no_wrap(node.name.clone(), font, color));
        let indent = 10.0 + depth as f32 * 14.0;
        let width = (indent + 36.0 + galley.size().x + 12.0).max(ui.available_width());
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, ROW), egui::Sense::click());
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            let row = rect.shrink2(egui::vec2(4.0, 0.5));
            if is_selected {
                painter.rect_filled(row, 5.0, ui.visuals().selection.bg_fill);
            } else if resp.hovered() {
                painter.rect_filled(row, 5.0, theme().row_hover);
            }
            let x = rect.left() + indent;
            let cy = rect.center().y;
            if node.is_dir {
                paint_arrow(painter, x, cy, node.open);
            }
            paint_icon(painter, egui::pos2(x + 22.0, cy), node.icon, file_color(&node.name));
            painter.galley(egui::pos2(x + 36.0, cy - galley.size().y / 2.0), galley, color);
        }
        if is_selected && std::mem::take(scroll) {
            // Up or down to the row, and not sideways: a row is as wide as
            // its name, and centring that would push the tree off to the left.
            let row = egui::Rect::from_x_y_ranges(ui.clip_rect().x_range(), rect.y_range());
            ui.scroll_to_rect(row, Some(egui::Align::Center));
        }
        if resp.clicked() {
            if node.is_dir {
                node.open = !node.open;
                if node.open && node.children.is_none() {
                    node.children = Some(load(&node.path, pinned));
                }
            } else {
                *clicked = Some(TreeAction::Open(node.path.clone()));
            }
        }
        resp.context_menu(|ui| {
            if let Some(action) = menu(ui, node, false) {
                *clicked = Some(action);
                ui.close();
            }
        });
        if node.is_dir && node.open {
            if let Some(children) = node.children.as_mut() {
                show_nodes(ui, children, depth + 1, is_ignored, look, clicked, scroll);
            }
        }
    }
}

/// The right-click menu of a file or folder.
fn menu(ui: &mut egui::Ui, node: &Node, is_project: bool) -> Option<TreeAction> {
    let path = node.path.clone();
    let dir = if node.is_dir { path.clone() } else { path.parent().unwrap_or(&path).to_path_buf() };
    let mut action = None;
    ui.set_min_width(220.0);
    ui.menu_button("New", |ui| {
        ui.set_min_width(190.0);
        let in_res = dir.components().any(|c| c.as_os_str() == "res");
        let groups: [&[(&str, NewKind)]; 3] = [
            &[
                ("Kotlin Class", NewKind::KotlinClass),
                ("Kotlin Interface", NewKind::KotlinInterface),
                ("Kotlin Data Class", NewKind::KotlinDataClass),
                ("Kotlin Enum Class", NewKind::KotlinEnum),
                ("Kotlin Object", NewKind::KotlinObject),
                ("Kotlin File", NewKind::KotlinFile),
            ],
            &[
                ("Java Class", NewKind::JavaClass),
                ("Java Interface", NewKind::JavaInterface),
                ("Java Enum", NewKind::JavaEnum),
            ],
            &[
                (if in_res { "Android Resource File" } else { "XML File" }, NewKind::XmlResource),
                ("File", NewKind::File),
                ("Package / Directory", NewKind::Directory),
            ],
        ];
        for (i, group) in groups.iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            for (label, kind) in group.iter() {
                if ui.button(*label).clicked() {
                    action = Some(TreeAction::New(*kind, dir.clone()));
                }
            }
        }
    });
    ui.separator();
    ui.menu_button("Copy Path", |ui| {
        if ui.button("Absolute Path").clicked() {
            action = Some(TreeAction::CopyPath(path.clone(), true));
        }
        if ui.button("Path From Project Root").clicked() {
            action = Some(TreeAction::CopyPath(path.clone(), false));
        }
    });
    ui.separator();
    let code = matches!(path.extension().and_then(|e| e.to_str()), Some("kt" | "java"));
    if code && ui.button("Find Usages").clicked() {
        action = Some(TreeAction::FindUsages(path.clone()));
    }
    if ui.button("Find in Files…        ⌘⇧F").clicked() {
        action = Some(TreeAction::FindIn(dir.clone()));
    }
    if ui.button("Replace in Files…   ⌘⇧R").clicked() {
        action = Some(TreeAction::ReplaceIn(dir.clone()));
    }
    // The project folder itself is not renamed or deleted from here.
    if !is_project {
        ui.separator();
        if ui.button("Rename…").clicked() {
            action = Some(TreeAction::Rename(path.clone()));
        }
        if ui.button("Delete…").clicked() {
            action = Some(TreeAction::Delete(path.clone()));
        }
    }
    ui.separator();
    ui.menu_button("Open In", |ui| {
        if ui.button("Finder").clicked() {
            action = Some(TreeAction::RevealInFinder(path.clone()));
        }
        if ui.button("Terminal").clicked() {
            action = Some(TreeAction::OpenInTerminal(dir.clone()));
        }
        if ui.button("Android Studio").clicked() {
            action = Some(TreeAction::OpenInAndroidStudio(path.clone()));
        }
    });
    if is_project {
        ui.menu_button("Git", |ui| {
            if ui.button("Compare with Branch…").clicked() {
                action = Some(TreeAction::CompareBranch);
            }
        });
    }
    if ui.button("Reload from Disk").clicked() {
        action = Some(TreeAction::Reload);
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_follow_the_declaration() {
        assert_eq!(declared("package a\n\ninterface Repo {\n}", "Repo", Icon::Kotlin), Icon::Interface);
        assert_eq!(declared("data class Item(val id: Int)", "Item", Icon::Kotlin), Icon::Class);
        assert_eq!(declared("enum class Mode { A }", "Mode", Icon::Kotlin), Icon::Enum);
        assert_eq!(declared("public enum Mode { A }", "Mode", Icon::Java), Icon::Enum);
        assert_eq!(declared("internal object Registry", "Registry", Icon::Kotlin), Icon::Object);
        assert_eq!(declared("import a.b.Theme\nfun AppTheme() {}", "Theme", Icon::Kotlin), Icon::Kotlin);
        assert_eq!(folder_icon("java/com/app", Path::new("/nowhere")), Icon::Sources);
        assert_eq!(folder_icon("androidTest/java", Path::new("/nowhere")), Icon::Tests);
        assert_eq!(folder_icon("res", Path::new("/nowhere")), Icon::Folder);
    }

    #[test]
    fn folders_without_files_are_left_out() {
        let root = std::env::temp_dir().join(format!("lightdroid-tree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("java/com/app/core/dsp")).unwrap();
        std::fs::create_dir_all(root.join("java/dev/app/core")).unwrap();
        std::fs::write(root.join("java/dev/app/core/Fft.kt"), "").unwrap();
        // A hidden file does not make a folder worth showing.
        std::fs::write(root.join("java/com/app/.DS_Store"), "").unwrap();
        let nodes = load(&root, &[]);
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].name, "java/dev/app/core");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A directory of this test's own, empty, under the system's temporary one.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lightdroid-tree-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(root: &Path, rel: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }

    fn names(nodes: &[Node]) -> Vec<&str> {
        nodes.iter().map(|n| n.name.as_str()).collect()
    }

    #[test]
    fn folders_first_then_by_name_whatever_the_case() {
        let root = scratch("order");
        for file in
            ["zeta.kt", "Alpha.kt", "beta.KT", "_x", "10.txt", "9.txt", "émile.txt", "src/A.kt", "Docs/a.md", "app/a"]
        {
            touch(&root, file);
        }
        let listed = entries(&root, &[]);
        let shown: Vec<(&str, bool)> = listed.iter().map(|(name, _, is_dir)| (name.as_str(), *is_dir)).collect();
        assert_eq!(
            shown,
            [
                ("app", true),
                ("Docs", true),
                ("src", true),
                ("10.txt", false),
                ("9.txt", false),
                ("_x", false),
                ("Alpha.kt", false),
                ("beta.KT", false),
                ("zeta.kt", false),
                ("émile.txt", false),
            ]
        );
        assert!(listed.iter().all(|(name, path, _)| *path == root.join(name)));
        assert_eq!(entries(&root.join("missing"), &[]), [], "a folder that is not there has nothing in it");
        assert_eq!(entries(&root.join("zeta.kt"), &[]), [], "nor has a file");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn hidden_always_or_only_until_asked_for() {
        // The one test that changes the setting: the others list nothing it decides on.
        struct Restore;
        impl Drop for Restore {
            fn drop(&mut self) {
                SHOW_HIDDEN.store(false, Ordering::Relaxed);
            }
        }
        let _restore = Restore;
        let root = scratch("hidden");
        let always = [".git/HEAD", ".DS_Store", ".lightdroid/index.db", ".adx/index.db", "sub/.DS_Store", "sub/.git"];
        let until_asked =
            [".gradle/8.0/x", ".idea/misc.xml", ".kotlin/sessions/x", "node_modules/a/index.js", "build/out.apk"];
        let never = [
            ".gitignore",
            ".github/workflows/ci.yml",
            ".editorconfig",
            "build.gradle.kts",
            "sub/build/Notes.kt",
            "sub/keep.txt",
            "gradle/wrapper/gradle-wrapper.properties",
        ];
        for file in always.iter().chain(&until_asked).chain(&never) {
            touch(&root, file);
        }
        // Files with the names of the folders that are left out are just files.
        for file in ["files/build", "files/node_modules", "files/.gradle", "files/.idea"] {
            touch(&root, file);
        }
        touch(&root, "files/build.gradle");

        SHOW_HIDDEN.store(false, Ordering::Relaxed);
        let top: Vec<String> = entries(&root, &[]).into_iter().map(|e| e.0).collect();
        assert_eq!(top, [".github", "files", "gradle", "sub", ".editorconfig", ".gitignore", "build.gradle.kts"]);
        let files: Vec<String> = entries(&root.join("files"), &[]).into_iter().map(|e| e.0).collect();
        assert_eq!(files, [".gradle", ".idea", "build", "build.gradle", "node_modules"]);
        // `build` is build output only beside a build file.
        let sub: Vec<String> = entries(&root.join("sub"), &[]).into_iter().map(|e| e.0).collect();
        assert_eq!(sub, ["build", "keep.txt"]);
        assert!(
            hidden(&root, "build", true) && !hidden(&root, "build", false) && !hidden(&root.join("sub"), "build", true)
        );
        assert!(!hidden(&root, "Build", true) && !hidden(&root, "builds", true) && !hidden(&root, ".gradlew", true));

        SHOW_HIDDEN.store(true, Ordering::Relaxed);
        let top: Vec<String> = entries(&root, &[]).into_iter().map(|e| e.0).collect();
        assert_eq!(
            top,
            [
                ".github",
                ".gradle",
                ".idea",
                ".kotlin",
                "build",
                "files",
                "gradle",
                "node_modules",
                "sub",
                ".editorconfig",
                ".gitignore",
                "build.gradle.kts"
            ]
        );
        for name in [".git", ".DS_Store", ".lightdroid", ".adx"] {
            assert!(hidden(&root, name, true) && hidden(&root, name, false), "{name} is never listed");
        }
        // A folder holding only what is never listed is as good as empty.
        let sub: Vec<String> = entries(&root.join("sub"), &[]).into_iter().map(|e| e.0).collect();
        assert_eq!(sub, ["build", "keep.txt"]);
        std::fs::remove_file(root.join(".adx/index.db")).unwrap();
        touch(&root, "only/.git/config");
        touch(&root, "only/.DS_Store");
        assert!(!has_files(&root.join("only")));
        assert!(!entries(&root, &[]).iter().any(|e| e.0 == "only"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn single_folders_fold_into_one_row() {
        let root = scratch("fold");
        touch(&root, "src/main/java/com/example/app/Main.kt");
        touch(&root, "src/main/java/com/example/app/ui/Screen.kt");
        touch(&root, "src/main/res/values/strings.xml");
        touch(&root, "lib/build.gradle.kts");
        touch(&root, "lib/src/test/kotlin/a/FooTest.kt");
        touch(&root, "docs/guide/intro.md");
        touch(&root, "docs/guide/empty/deeper/.DS_Store");
        let top = load(&root, &[]);
        assert_eq!(
            names(&top),
            ["docs/guide", "lib", "src/main"],
            "a folder with a file beside its folder stops the chain"
        );
        assert_eq!(top[0].path, root.join("docs/guide"));
        assert_eq!(top.iter().map(|n| n.icon).collect::<Vec<_>>(), [Icon::Folder, Icon::Module, Icon::Folder]);
        assert!(top.iter().all(|n| n.is_dir && !n.open && n.children.is_none()), "nothing is read before it is opened");
        let main = load(&root.join("src/main"), &[]);
        assert_eq!(names(&main), ["java/com/example/app", "res/values"]);
        assert_eq!((main[0].icon, main[1].icon), (Icon::Sources, Icon::Folder));
        let app = load(&main[0].path, &[]);
        assert_eq!(names(&app), ["ui", "Main.kt"]);
        let lib = load(&root.join("lib"), &[]);
        assert_eq!(names(&lib), ["src/test/kotlin/a", "build.gradle.kts"]);
        assert_eq!(lib[0].icon, Icon::Folder, "named for where the chain starts");
        assert_eq!(folder_icon("test/kotlin/a", &root), Icon::Tests);
        assert_eq!(folder_icon("testDebug", &root), Icon::Tests);
        assert_eq!(folder_icon("kotlin", &root), Icon::Sources);
        assert_eq!(folder_icon("javascript", &root), Icon::Folder);
        assert_eq!(folder_icon("anything", &root.join("lib")), Icon::Module);
        // A new, empty folder shows only while it is pinned, and does not fold what is above it away.
        let fresh = root.join("docs/guide/empty/deeper/new");
        std::fs::create_dir_all(&fresh).unwrap();
        assert_eq!(names(&load(&root.join("docs/guide"), &[])), ["intro.md"]);
        let pinned = load(&root.join("docs/guide"), std::slice::from_ref(&fresh));
        assert_eq!(names(&pinned), ["empty/deeper/new", "intro.md"]);
        assert_eq!(pinned[0].path, fresh);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn file_icons_read_the_top_of_the_file() {
        let root = scratch("icons");
        let write = |name: &str, text: &str| {
            std::fs::write(root.join(name), text).unwrap();
            file_icon(&root.join(name))
        };
        assert_eq!(write("Repo.kt", "package a\n\nimport b.C\n\n/** Docs. */\ninterface Repo\n"), Icon::Interface);
        assert_eq!(write("Mode.java", "package a;\npublic enum Mode { A }\n"), Icon::Enum);
        assert_eq!(write("Point.java", "public record Point(int x) {}\n"), Icon::Class);
        assert_eq!(write("Utils.kt", "fun helper() = 1\n"), Icon::Kotlin);
        assert_eq!(write("Main.java", ""), Icon::Java);
        assert_eq!(write("日本.kt", "sealed class 日本\n"), Icon::Class);
        assert_eq!(write("notes.md", "class notes"), Icon::Other);
        assert_eq!(write("Makefile", "class Makefile"), Icon::Other);
        assert_eq!(write("Raw.kt", "\u{feff}object Raw"), Icon::Object);
        std::fs::write(
            root.join("Bytes.kt"),
            [0xff, 0xfe, b'\n', b'c', b'l', b'a', b's', b's', b' ', b'B', b'y', b't', b'e', b's'],
        )
        .unwrap();
        assert_eq!(file_icon(&root.join("Bytes.kt")), Icon::Class, "bytes that are not text do not stop the reading");
        // Only the start is read: a declaration far down is not found.
        assert_eq!(write("Late.kt", &format!("{}\nclass Late", "// x\n".repeat(4000))), Icon::Kotlin);
        assert_eq!(file_icon(&root.join("Missing.kt")), Icon::Kotlin);
        // The name has to be the declared one, as a whole word.
        assert_eq!(declared("class RepoImpl : Repo", "Repo", Icon::Kotlin), Icon::Kotlin);
        assert_eq!(declared("class Outer { interface Repo }", "Repo", Icon::Kotlin), Icon::Interface);
        assert_eq!(declared("annotation class Tag", "Tag", Icon::Kotlin), Icon::Class);
        assert_eq!(declared("@interface Tag", "Tag", Icon::Java), Icon::Interface);
        assert_eq!(declared("companion object Tag", "Tag", Icon::Kotlin), Icon::Object);
        assert_eq!(declared("", "", Icon::Java), Icon::Java);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn open_folders_survive_a_refresh() {
        let root = scratch("refresh");
        touch(&root, "app/src/Main.kt");
        touch(&root, "app/build.gradle");
        touch(&root, "lib/a/One.kt");
        touch(&root, "lib/b/Two.kt");
        touch(&root, "README.md");
        let mut tree = Tree::new(&root);
        assert_eq!(names(&tree.nodes), ["app", "lib", "README.md"]);
        // Revealing a file opens every folder on the way and nothing else.
        tree.reveal(&root.join("lib/b/Two.kt"));
        assert!(tree.scroll_to_selected);
        assert!(!tree.nodes[0].open && tree.nodes[0].children.is_none());
        let lib = &tree.nodes[1];
        assert!(lib.open);
        let inside = lib.children.as_ref().unwrap();
        assert_eq!(names(inside), ["a", "b"]);
        assert!(!inside[0].open && inside[1].open);
        assert_eq!(names(inside[1].children.as_ref().unwrap()), ["Two.kt"]);
        // A path that is not in the project, or not there, opens nothing more.
        tree.reveal(Path::new("/nowhere/at/all.kt"));
        tree.reveal(&root.join("app2/x.kt"));
        assert!(!tree.nodes[0].open, "app2 is not inside app");

        // Files come and go on disk; what was open stays open.
        touch(&root, "lib/b/Three.kt");
        touch(&root, "lib/c/Four.kt");
        std::fs::remove_file(root.join("README.md")).unwrap();
        std::fs::remove_dir_all(root.join("lib/a")).unwrap();
        tree.refresh();
        assert_eq!(names(&tree.nodes), ["app", "lib"]);
        let lib = &tree.nodes[1];
        assert!(lib.open);
        let inside = lib.children.as_ref().unwrap();
        assert_eq!(names(inside), ["b", "c"]);
        assert!(inside[0].open && !inside[1].open);
        assert_eq!(names(inside[0].children.as_ref().unwrap()), ["Three.kt", "Two.kt"]);

        // A new empty folder is shown at once, and stays through a refresh.
        let fresh = root.join("app/src/data");
        std::fs::create_dir_all(&fresh).unwrap();
        tree.pin(&fresh);
        let app = &tree.nodes[0];
        assert!(app.open && app.icon == Icon::Module);
        let src = &app.children.as_ref().unwrap()[0];
        assert_eq!((src.name.as_str(), src.open), ("src", true));
        assert_eq!(names(src.children.as_ref().unwrap()), ["data", "Main.kt"]);
        tree.refresh();
        assert_eq!(names(tree.nodes[0].children.as_ref().unwrap()[0].children.as_ref().unwrap()), ["data", "Main.kt"]);

        tree.collapse_all();
        fn all_closed(nodes: &[Node]) -> bool {
            nodes.iter().all(|n| !n.open && all_closed(n.children.as_deref().unwrap_or_default()))
        }
        assert!(all_closed(&tree.nodes));
        // The project folder going away leaves an empty tree, not a crash.
        std::fs::remove_dir_all(&root).unwrap();
        tree.refresh();
        assert!(tree.nodes.is_empty());
        tree.reveal(&root.join("lib/b/Two.kt"));
        assert!(Tree::new(&root).nodes.is_empty());
    }

    #[test]
    fn git_is_asked_about_each_row_once() {
        let node = |path: &str, children: Option<Vec<Node>>| Node {
            icon: Icon::Folder,
            name: path.rsplit('/').next().unwrap().to_string(),
            path: PathBuf::from(path),
            is_dir: children.is_some(),
            open: children.is_some(),
            children,
        };
        let nodes = vec![
            node(
                "/p/app",
                Some(vec![
                    node("/p/app/build", Some(vec![node("/p/app/build/out.apk", None)])),
                    node("/p/app/A.kt", None),
                ]),
            ),
            node("/p/local.properties", None),
        ];
        let paths = |asked: &[&str], ignored: &[&str]| {
            let asked: HashSet<PathBuf> = asked.iter().map(PathBuf::from).collect();
            let ignored: HashSet<PathBuf> = ignored.iter().map(PathBuf::from).collect();
            let mut out = Vec::new();
            unasked(&nodes, &asked, &ignored, &mut out);
            out.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(
            paths(&[], &[]),
            ["/p/app", "/p/app/build", "/p/app/build/out.apk", "/p/app/A.kt", "/p/local.properties"]
        );
        // What is inside an ignored folder is ignored with it: no need to ask.
        assert_eq!(paths(&["/p/app", "/p/app/build"], &["/p/app/build"]), ["/p/app/A.kt", "/p/local.properties"]);
        assert_eq!(paths(&[], &["/p/app"]), ["/p/app", "/p/local.properties"]);
        assert_eq!(
            paths(&["/p/app", "/p/app/build", "/p/app/build/out.apk", "/p/app/A.kt", "/p/local.properties"], &[]),
            [""; 0]
        );
        // No more than a batch at a time, however many rows there are.
        let many: Vec<Node> = (0..IGNORE_BATCH + 50).map(|i| node(&format!("/p/f{i}"), None)).collect();
        let wide = vec![node("/p/dir", Some(many)), node("/p/last", None)];
        let mut out = Vec::new();
        unasked(&wide, &HashSet::new(), &HashSet::new(), &mut out);
        assert_eq!(out.len(), IGNORE_BATCH);
        assert_eq!((out[0].as_path(), out[IGNORE_BATCH - 1].as_path()), (Path::new("/p/dir"), Path::new("/p/f298")));
        // The next batch carries on where that one stopped.
        let asked: HashSet<PathBuf> = out.drain(..).collect();
        unasked(&wide, &asked, &HashSet::new(), &mut out);
        assert_eq!(out.len(), 52);
        assert_eq!((out[0].as_path(), out[51].as_path()), (Path::new("/p/f299"), Path::new("/p/last")));
    }

    #[test]
    fn asking_again_after_a_reload() {
        let root = scratch("forget");
        touch(&root, "a.txt");
        let mut tree = Tree::new(&root);
        tree.asked.insert(root.join("a.txt"));
        tree.ignored.lock().unwrap().insert(root.join("a.txt"));
        tree.forget_ignored();
        assert!(tree.asked.is_empty() && tree.ignored.lock().unwrap().is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn paths_are_shown_from_home() {
        assert_eq!(from_home(Path::new("/nowhere-at-all/x y/é")), "/nowhere-at-all/x y/é");
        assert_eq!(from_home(Path::new("")), "");
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute()) {
            assert_eq!(from_home(&home.join("dev/app")), "~/dev/app");
            // A folder that only starts with the same letters is not inside it.
            let beside = PathBuf::from(format!("{}-old/app", home.display()));
            assert_eq!(from_home(&beside), beside.display().to_string());
        }
    }

    #[test]
    fn colours_follow_the_extension() {
        assert_eq!(file_color("Main.kt"), theme().icon_purple);
        assert_eq!(file_color("build.gradle.kts"), theme().icon_purple);
        assert_eq!(file_color("Old.java"), theme().icon_orange);
        assert_eq!(file_color("gradle.properties"), theme().icon_green);
        assert_eq!(file_color("strings.xml"), theme().icon_yellow);
        assert_eq!(file_color("README"), theme().icon_grey);
        assert_eq!(file_color("Main.KT"), theme().icon_grey);
        assert_eq!(file_color(""), theme().icon_grey);
    }
}

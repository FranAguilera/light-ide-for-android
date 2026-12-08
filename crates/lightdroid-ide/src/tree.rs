//! Lazy project tree. Directories are read when first expanded, and chains of
//! single-child directories (`java/com/example/app`) are shown as one row.

use crate::theme::theme;
use eframe::egui::{self, Color32};
use std::path::{Path, PathBuf};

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
    if name.starts_with('.') {
        return true;
    }
    if !is_dir {
        return false;
    }
    match name {
        "node_modules" => true,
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
}

impl Tree {
    pub fn new(root: &Path) -> Tree {
        Tree { root: root.to_path_buf(), nodes: load(root, &[]), scroll_to_selected: false, pinned: Vec::new() }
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
        show_nodes(ui, &mut self.nodes, 0, selected, &mut clicked, &mut scroll, &pinned);
        clicked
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

fn show_nodes(
    ui: &mut egui::Ui,
    nodes: &mut [Node],
    depth: usize,
    selected: Option<&Path>,
    clicked: &mut Option<TreeAction>,
    scroll: &mut bool,
    pinned: &[PathBuf],
) {
    for node in nodes {
        let is_selected = selected == Some(node.path.as_path());
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW), egui::Sense::click());
        let mut resp = resp;
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            let row = rect.shrink2(egui::vec2(4.0, 0.5));
            if is_selected {
                painter.rect_filled(row, 5.0, ui.visuals().selection.bg_fill);
            } else if resp.hovered() {
                painter.rect_filled(row, 5.0, theme().row_hover);
            }
            let x = rect.left() + 10.0 + depth as f32 * 14.0;
            let cy = rect.center().y;
            if node.is_dir {
                let points = if node.open {
                    vec![egui::pos2(x, cy - 2.0), egui::pos2(x + 4.0, cy + 2.0), egui::pos2(x + 8.0, cy - 2.0)]
                } else {
                    vec![egui::pos2(x + 2.0, cy - 4.0), egui::pos2(x + 6.0, cy), egui::pos2(x + 2.0, cy + 4.0)]
                };
                painter.add(egui::Shape::line(points, egui::Stroke::new(1.3, theme().icon_grey)));
            }
            paint_icon(painter, egui::pos2(x + 22.0, cy), node.icon, file_color(&node.name));
            let text_x = x + 36.0;
            let color = match (is_selected, node.icon) {
                (true, _) | (_, Icon::Module) => theme().strong,
                _ => ui.visuals().text_color(),
            };
            let font = egui::TextStyle::Body.resolve(ui.style());
            let mut job = egui::text::LayoutJob::simple_singleline(node.name.clone(), font, color);
            job.wrap = egui::text::TextWrapping::truncate_at_width((rect.right() - 8.0 - text_x).max(24.0));
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            let cut = galley.elided;
            painter.galley(egui::pos2(text_x, cy - galley.size().y / 2.0), galley, color);
            if cut {
                resp = resp.on_hover_text(node.name.as_str());
            }
        }
        if is_selected && std::mem::take(scroll) {
            resp.scroll_to_me(Some(egui::Align::Center));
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
            if let Some(action) = menu(ui, node) {
                *clicked = Some(action);
                ui.close();
            }
        });
        if node.is_dir && node.open {
            if let Some(children) = node.children.as_mut() {
                show_nodes(ui, children, depth + 1, selected, clicked, scroll, pinned);
            }
        }
    }
}

/// The right-click menu of a file or folder.
fn menu(ui: &mut egui::Ui, node: &Node) -> Option<TreeAction> {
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
    ui.separator();
    if ui.button("Rename…").clicked() {
        action = Some(TreeAction::Rename(path.clone()));
    }
    if ui.button("Delete…").clicked() {
        action = Some(TreeAction::Delete(path.clone()));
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
}

//! Deleting files, after checking nothing still uses them.

use super::*;

pub(super) struct Deletion {
    pub(super) path: PathBuf,
    /// How the dialog names it, like `class "Demo"`.
    pub(super) what: String,
    /// Look for uses before deleting.
    pub(super) safe: bool,
    pub(super) also: safe_delete::Also,
    pub(super) step: DeleteStep,
}

pub(super) enum DeleteStep {
    Ask,
    Searching {
        seq: u64,
        stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    },
    /// Still used here, or why that couldn't be checked.
    Used(Vec<safe_delete::Use>, String),
}

pub(crate) struct DeleteLookup<'a> {
    pub index: &'a Index,
    pub root: &'a Path,
}

impl safe_delete::Lookup for DeleteLookup<'_> {
    fn uses(&self, of: &safe_delete::Declared) -> Vec<safe_delete::Use> {
        let here = Some((of.rel.clone(), of.line, of.col));
        let nav = Nav::Rename(of.name.clone());
        let NavOutcome::Rename { rows, .. } = resolve_nav(self.index, self.root, &nav, here, HashMap::new()) else {
            return Vec::new();
        };
        rows.into_iter()
            .filter(|(row, _)| row.tag != "declaration")
            .map(|(r, _)| safe_delete::Use { rel: r.rel, line: r.line, col: r.col, tag: r.tag, text: r.text })
            .collect()
    }

    fn lines(&self, name: &str) -> HashSet<(String, u32)> {
        let refs = self.index.refs(name, None, None, 200_000).map(|r| r.0).unwrap_or_default();
        let defs = self.index.defs(name, None, None, 10_000).unwrap_or_default();
        refs.into_iter().map(|r| (r.path, r.line)).chain(defs.into_iter().map(|d| (d.path, d.line))).collect()
    }
}

impl App {
    /// The file or folder ⌘⌫ deletes, when it's not deleting a line: the one hovered in the tree,
    /// else the one clicked there last. `Some(None)` means the tree is active but no file is
    /// picked.
    pub(super) fn tree_target(&self) -> Option<Option<PathBuf>> {
        let tree = self.tree.as_ref().filter(|_| self.show_project && self.changes.is_none())?;
        match &tree.hovered {
            Some(path) if self.pointer_moved_last => Some(Some(path.clone())),
            _ => self.last_click_in_tree.then(|| tree.picked.clone()),
        }
    }

    pub(super) fn ask_delete(&mut self, path: PathBuf) {
        // Search and trash what's in the editor, so save first.
        self.save_all();
        let rel = self.rel(&path);
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let what = if path.is_dir() {
            let within = format!("{rel}/");
            let n = self.files.iter().filter(|f| f.starts_with(&within)).count();
            format!("folder “{name}” and the {n} file{} in it", if n == 1 { "" } else { "s" })
        } else {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            match safe_delete::declared(&mut lightdroid_core::extract::Parsers::new(), &rel, &text).as_slice() {
                [only] if path.file_stem().is_some_and(|s| s == only.name.as_str()) => {
                    format!("{} “{}”", only.kind, only.name)
                }
                _ => format!("file “{name}”"),
            }
        };
        let (safe, also) = (true, safe_delete::Also::default());
        self.dialog = Some(Dialog::Delete(Deletion { path, what, safe, also, step: DeleteStep::Ask }));
    }

    pub(super) fn go_on_deleting(&mut self, mut asked: Deletion, ctx: &egui::Context) {
        if !asked.safe || matches!(asked.step, DeleteStep::Used(..)) {
            self.delete_path(&asked.path, ctx);
            return;
        }
        let (Some(root), Some(db), false) = (self.root.clone(), self.db_path.clone(), self.index.is_none()) else {
            asked.step = DeleteStep::Used(Vec::new(), "There is no index yet, so uses can't be looked for.".into());
            self.dialog = Some(Dialog::Delete(asked));
            return;
        };
        self.delete_seq += 1;
        let (seq, stop) = (self.delete_seq, std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
        asked.step = DeleteStep::Searching { seq, stop: stop.clone() };
        let (rel, also, files) = (self.rel(&asked.path), asked.also, self.files.clone());
        self.dialog = Some(Dialog::Delete(asked));
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            // Without the index the dialog stays open and nothing is deleted.
            let Ok(index) = Index::open(&db) else { return };
            let lookup = DeleteLookup { index: &index, root: &root };
            let uses = safe_delete::uses(&root, &files, &rel, also, &lookup, &stop);
            let _ = tx.send(Msg::DeleteUses(seq, uses));
            ctx.request_repaint();
        });
    }

    pub(super) fn delete_answer(&mut self, answers: u64, uses: Vec<safe_delete::Use>, ctx: &egui::Context) {
        let Some(Dialog::Delete(asked)) = &mut self.dialog else { return };
        if !matches!(&asked.step, DeleteStep::Searching { seq, .. } if *seq == answers) {
            return;
        }
        let unsure = if self.indexing { "The index is still being built, so uses may be missing." } else { "" };
        if uses.is_empty() && unsure.is_empty() {
            let path = asked.path.clone();
            self.dialog = None;
            self.delete_path(&path, ctx);
        } else {
            asked.step = DeleteStep::Used(uses, unsure.to_string());
        }
    }

    pub(super) fn show_delete_uses(&mut self, path: &Path, what: &str, uses: Vec<safe_delete::Use>) {
        let more = if uses.len() >= safe_delete::LIMIT { "first " } else { "" };
        self.find_title = format!("Still using {what} — {more}{} found", uses.len());
        self.find_needle = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        self.last_search = None;
        self.find_rows = uses
            .into_iter()
            .map(|u| FindRow { rel: u.rel, line: u.line, col: u.col, tag: u.tag, text: u.text })
            .collect();
        self.show_tool(BottomTab::Find);
    }

    pub(super) fn delete_path(&mut self, path: &Path, ctx: &egui::Context) {
        match trash::delete(path) {
            Ok(()) => {
                // Not `close_tab`, which would save the file again.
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
}

/// The delete dialog: the question, the uses found, and the button. Returns the button's label when
/// clicked.
pub(super) fn delete_ui(ui: &mut egui::Ui, asked: &mut Deletion, shown: &str) -> &'static str {
    let dim = |text: &str| RichText::new(text).color(theme().dim);
    match &asked.step {
        DeleteStep::Used(uses, unsure) => {
            if !uses.is_empty() {
                let more = if uses.len() >= safe_delete::LIMIT { "At least " } else { "" };
                let n = uses.len();
                let title = format!("{more}{n} usage{} of {}", if n == 1 { "" } else { "s" }, asked.what);
                ui.label(RichText::new(title).strong());
                ui.add_space(4.0);
                for u in uses.iter().take(6) {
                    let name = u.rel.rsplit('/').next().unwrap_or(&u.rel);
                    ui.horizontal(|ui| {
                        ui.label(format!("{name}:{}", u.line)).on_hover_text(&u.rel);
                        ui.add(egui::Label::new(dim(&u.text).monospace().small()).truncate());
                    });
                }
                if n > 6 {
                    ui.label(dim(&format!("and {} more", n - 6)));
                }
            } else {
                ui.label(RichText::new(format!("Delete {}?", asked.what)).strong());
            }
            if !unsure.is_empty() {
                ui.label(dim(unsure));
            }
            "Delete Anyway"
        }
        step => {
            let searching = matches!(step, DeleteStep::Searching { .. });
            ui.label(RichText::new(format!("Delete {}?", asked.what)).strong());
            ui.label(dim(shown).small());
            ui.add_space(4.0);
            ui.add_enabled_ui(!searching, |ui| {
                ui.checkbox(&mut asked.safe, "Safe delete (with usage search)");
                ui.add_enabled_ui(asked.safe, |ui| {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut asked.also.comments, "Search in comments and strings");
                        ui.add_space(16.0);
                        ui.checkbox(&mut asked.also.text, "Search for text occurrences")
                            .on_hover_text("In every other file: Markdown, build files and so on");
                    });
                });
            });
            ui.add_space(4.0);
            if searching {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(dim("Searching for usages…"));
                });
            } else {
                if asked.safe && safe_delete::holds_values(shown) {
                    ui.label(dim("Uses of the values in this file are not looked for.").small());
                }
                ui.label(dim("It goes to the Trash, so it can be put back.").small());
            }
            "Delete"
        }
    }
}

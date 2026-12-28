//! Renaming a name across the project.

use super::*;

/// A rename in progress: first the new name, then the list of places to review and check, then the
/// change.
pub(super) struct Rename {
    pub(super) old: String,
    pub(super) new: String,
    pub(super) focus: bool,
    /// The places found, and whether each will change. `None` until the lookup is done.
    pub(super) rows: Option<Vec<(FindRow, bool)>>,
    pub(super) note: String,
    pub(super) finding: bool,
}

impl App {
    /// Asks for the new name for `old`.
    pub(super) fn ask_rename(&mut self, old: String) {
        self.rename =
            Some(Rename { new: old.clone(), old, focus: true, rows: None, note: String::new(), finding: false });
    }

    pub(super) fn rename_ui(&mut self, ctx: &egui::Context) {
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

    /// Renames at the checked places only. Keeps the original files so the rename can be undone.
    pub(super) fn apply_rename(&mut self, rename: &Rename, ctx: &egui::Context) {
        let Some(root) = self.root.clone() else { return };
        // Places are positions in the editor's text, so save first to make the files match.
        self.save_all();
        let mut by_file: Vec<(&str, Vec<(u32, u32)>)> = Vec::new();
        for (found, _) in rename.rows.iter().flatten().filter(|(_, on)| *on) {
            match by_file.last_mut() {
                Some((rel, spots)) if *rel == found.rel => spots.push((found.line, found.col)),
                _ => by_file.push((&found.rel, vec![(found.line, found.col)])),
            }
        }
        let (mut places, mut failed, mut before) = (0, Vec::new(), Vec::new());
        for (rel, spots) in &by_file {
            // Paths come from the index, which is a file in the project. Never write outside the
            // project.
            if !in_project(rel) {
                failed.push(rel.to_string());
                continue;
            }
            let path = root.join(rel);
            let Ok(text) = std::fs::read_to_string(&path) else {
                failed.push(rel.to_string());
                continue;
            };
            let (renamed, count) = edit::rename_at(&text, spots, &rename.old, &rename.new);
            if count == 0 {
                continue;
            }
            match std::fs::write(&path, renamed) {
                Ok(()) => {
                    places += count;
                    before.push((path, text));
                }
                Err(_) => failed.push(rel.to_string()),
            }
        }
        let files = before.len();
        self.find_rows.clear();
        self.find_title = format!(
            "Renamed {} to {} in {places} place{} in {files} file{}",
            rename.old,
            rename.new,
            if places == 1 { "" } else { "s" },
            if files == 1 { "" } else { "s" }
        );
        if !failed.is_empty() {
            self.find_title.push_str(&format!(" — could not change {}", failed.join(", ")));
        }
        self.rename_undo = (!before.is_empty()).then(|| (format!("{} → {}", rename.old, rename.new), before));
        self.show_tool(BottomTab::Find);
        self.files_changed(ctx);
    }

    pub(super) fn undo_rename(&mut self, ctx: &egui::Context) {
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
}

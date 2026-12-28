//! The Build, Find and Logcat panel.

use super::*;

#[derive(PartialEq, Clone, Copy)]
pub(super) enum BottomTab {
    Build,
    Find,
    Logcat,
}

pub(super) struct FindRow {
    pub(super) rel: String,
    pub(super) line: u32,
    pub(super) col: u32,
    pub(super) tag: String,
    pub(super) text: String,
}

impl App {
    pub(super) fn show_tool(&mut self, tab: BottomTab) {
        self.bottom = tab;
        self.show_bottom = true;
    }

    /// Whether the Find panel has anything to show: a search done or running, or the result of a
    /// rename or replace. If not, there's no Find tab.
    pub(super) fn has_found(&self) -> bool {
        !self.find_title.is_empty()
    }

    pub(super) fn toggle_find(&mut self, ctx: &egui::Context) {
        if self.has_found() {
            self.toggle_tool(BottomTab::Find);
        } else if self.root.is_some() {
            self.open_files_search(ctx, false, None);
        }
    }

    pub(super) fn clear_found(&mut self) {
        self.find_rows.clear();
        self.find_title.clear();
        self.find_needle.clear();
    }

    pub(super) fn toggle_tool(&mut self, tab: BottomTab) {
        if self.show_bottom && self.bottom == tab {
            self.show_bottom = false;
        } else {
            self.show_tool(tab);
        }
    }

    pub(super) fn build_rows(&mut self, ui: &mut egui::Ui) {
        // An error about a project file opens that file at the error.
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

    pub(super) fn bottom_panel(&mut self, ui: &mut egui::Ui) {
        clicked_in(ui, ui.max_rect(), &mut self.last_click_in_panel);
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
                    if self.install_command.contains(&asked) {
                        // For Install, the field shows the command that runs from now on.
                        self.install_command = self.install_command.replace(&asked, &task);
                        self.start_run(&ctx);
                    } else {
                        // For Test, remember the choice for this project.
                        self.remember_task_alias(asked, task);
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
        // Panel lines use the code font, at the panel's own size.
        let lines = ui.available_rect_before_wrap();
        pinch_text(ui, lines, &mut self.panel_size);
        let size = (self.panel_size * 2.0).round() / 2.0;
        ui.style_mut().text_styles.insert(egui::TextStyle::Monospace, highlight::code_font(size));
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace);
        match self.bottom {
            BottomTab::Build => self.build_rows(ui),
            BottomTab::Logcat => self.logcat_rows(ui),
            BottomTab::Find => {
                let mut open = None;
                // Results grouped by file: a heading for each file, then its lines.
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
                        // Whether the file's heading is visible above its lines.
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
                            // Tooltip text: why a result is marked "maybe", and the file name when
                            // its heading is scrolled away.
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
}

pub(super) fn find_heading(rel: &str, hits: usize, font: &FontId) -> egui::text::LayoutJob {
    let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    let plain = FontId::proportional(font.size);
    let mut job = egui::text::LayoutJob::default();
    job.append(name, 4.0, egui::TextFormat::simple(plain.clone(), theme().strong));
    job.append(dir, 10.0, egui::TextFormat::simple(plain.clone(), theme().dim));
    let count = if hits == 1 { "1 result".to_string() } else { format!("{hits} results") };
    job.append(&count, 10.0, egui::TextFormat::simple(plain, theme().dim));
    job
}

pub(super) fn find_line(row: &FindRow, digits: usize, needle: &str, font: &FontId) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.append(&format!("{:>digits$}", row.line), 22.0, egui::TextFormat::simple(font.clone(), theme().line_number));
    // Skip "name", the plain use, and "import", which the line already shows.
    if !row.tag.is_empty() && row.tag != "name" && !row.text.trim_start().starts_with(&row.tag) {
        job.append(&row.tag, 14.0, egui::TextFormat::simple(font.clone(), theme().dim));
    }
    append_code(&mut job, &row.text, Syntax::from_path(Path::new(&row.rel)), font, needle, 14.0);
    job
}

/// The selection items of the Build and Logcat right-click menus. Returns the text to copy.
pub(super) fn selection_menu(
    ui: &mut egui::Ui,
    selection: &mut console::Selection,
    lines: &console::Lines,
) -> Option<String> {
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

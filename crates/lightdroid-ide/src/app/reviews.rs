//! Comparing with branches and commits, and the Changes and History window.

use super::*;

pub(super) struct CompareWindow {
    pub(super) view: Compare,
    pub(super) buf: Buffer,
    pub(super) start: Option<egui::Rect>,
    pub(super) shot: Option<PathBuf>,
}

pub(super) struct ChangeSet {
    pub(super) branch: String,
    /// Status (`A` added, `D` deleted, `M` modified) and path.
    pub(super) files: Vec<(char, String)>,
    pub(super) busy: bool,
    pub(super) error: Option<String>,
    pub(super) then_open: Option<usize>,
}

pub(super) struct BranchPicker {
    pub(super) path: PathBuf,
    /// Compare the whole project instead of one file.
    pub(super) whole: bool,
    pub(super) query: String,
    /// Every branch, local ones first. True for a remote branch.
    pub(super) branches: Vec<(String, bool)>,
    /// Commits listed so far. For a file, only those that changed it.
    pub(super) commits: Vec<Commit>,
    /// Text typed that isn't a branch, commit or revision.
    pub(super) unknown: Option<String>,
    pub(super) selected: usize,
    pub(super) focus: bool,
}

/// A commit to compare with: short id, age, and first line of the message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Commit {
    pub(super) id: String,
    pub(super) when: String,
    pub(super) subject: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Target {
    Branch(String, bool),
    Commit(Commit),
    /// The typed text, when nothing in the list matches: any revision git accepts (a commit id, a
    /// tag, `HEAD~2`).
    Typed(String),
}

impl App {
    pub(super) fn pick_branch(&mut self) {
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

    pub(super) fn open_git(&mut self, ctx: &egui::Context) {
        match (&mut self.git, &self.root) {
            (Some(git), _) => {
                git.show_list();
                ctx.send_viewport_cmd_to(gitwin::id(), egui::ViewportCommand::Focus);
            }
            (None, Some(root)) => self.git = Some(GitWindow::new(root, self.git_place, ctx)),
            (None, None) => {}
        }
    }

    pub(super) fn show_commit(&mut self, id: &str) {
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

    pub(super) fn git_ui(&mut self, ctx: &egui::Context) {
        let Some(git) = self.git.as_mut() else { return };
        let mut size = self.review_size;
        let builder = git.builder();
        let own = self.review_theme.clone();
        git.theme.clone_from(&own);
        let action = theme::within(&own, ctx, || {
            ctx.show_viewport_immediate(gitwin::id(), builder, |ui, _| git.ui(ui, &mut size))
        });
        if size != self.review_size {
            self.review_size = size;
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

    pub(super) fn show_in_window(&mut self, mut view: Compare) {
        let Some(tab) = self.tabs.iter().find(|b| b.path == view.path) else { return };
        view.windowed = true;
        self.compare_windowed = true;
        let mut buf = Buffer::new(&tab.path, tab.rel.clone(), tab.text.clone());
        // Its own cursor and scroll position, separate from the tab's.
        buf.id = egui::Id::unique(("compare window", &tab.path));
        buf.preview = false;
        buf.scroll_to = Some(tab.view.scrolled);
        buf.base.clone_from(&tab.base);
        let start = self.compare_window.as_ref().map_or(self.compare_place, |w| w.start);
        self.compare_window = Some(CompareWindow { view, buf, start, shot: None });
        self.ctx.send_viewport_cmd_to(compare_window_id(), egui::ViewportCommand::Focus);
    }

    pub(super) fn compare_window_ui(&mut self, ctx: &egui::Context) {
        let Some(mut win) = self.compare_window.take() else { return };
        // Close it when its file's tab is closed.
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
        let (mut size, mut colours) = (self.review_size, self.review_theme.clone());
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
        if size != self.review_size || colours != self.review_theme {
            (self.review_size, self.review_theme) = (size, colours);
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
            // Show the result in the main window.
            self.active = tab;
            self.go(nav);
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        }
    }

    pub(super) fn pick_project_branch(&mut self) {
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

    pub(super) fn list_commits(&self) {
        let Some(p) = &self.branch_picker else { return };
        let (tx, ctx, path, whole) = (self.tx.clone(), self.ctx.clone(), p.path.clone(), p.whole);
        std::thread::spawn(move || {
            let found = commits(&path, whole);
            let _ = tx.send(Msg::Commits(path, found));
            ctx.request_repaint();
        });
    }

    /// Finds the files that differ from `branch` on a background thread. The Project panel lists
    /// them when they arrive.
    pub(super) fn list_changes(&mut self, branch: &str) {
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

    pub(super) fn open_change(&mut self, i: usize) {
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

    pub(super) fn step_change(&mut self, forward: bool) {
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

    pub(super) fn changes_ui(&mut self, ui: &mut egui::Ui) {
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

    /// Reads the file from `branch` on a background thread. The comparison opens when it arrives.
    pub(super) fn compare_with(&self, path: &Path, branch: &str) {
        let (tx, ctx, path, branch) = (self.tx.clone(), self.ctx.clone(), path.to_path_buf(), branch.to_string());
        std::thread::spawn(move || {
            let base = file_at(&path, &branch);
            let _ = tx.send(Msg::Compared(path, branch, base));
            ctx.request_repaint();
        });
    }

    pub(super) fn branch_picker_ui(&mut self, ctx: &egui::Context) {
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
            // Commits arrive after the first layout, so the list may grow.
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
        // The typed text has to be something git can resolve in this clone.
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
}

pub(super) fn compare_window_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("comparison")
}

/// Draws the header and both sides of a comparison. The local side is a real editor, and `fill`
/// answers its lookups. Returns the header action and any navigation asked for in the editor.
pub(super) fn compare_sides(
    ui: &mut egui::Ui,
    view: &mut Compare,
    buf: &mut Buffer,
    size: f32,
    keys: bool,
    colours: &mut String,
    fill: impl FnOnce(&mut Buffer, &egui::Context),
) -> (compare::Action, Option<Nav>) {
    view.sync(&buf.text);
    // Esc closes suggestions first, then the comparison.
    let mut action = view.header(ui, keys && buf.complete.list.is_none(), colours);
    let right = view.layout(ui, size);
    buf.tinted_lines = view.bands();
    let row_h = if buf.view.row_height > 0.0 { buf.view.row_height } else { size * highlight::line_height() };
    if let Some(line) = view.take_reveal() {
        buf.scroll_to = Some((line as f32 * row_h - right.height() / 3.0).max(0.0));
    }
    // The local side is the editor itself, so it can be edited.
    let nav = ui
        .scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
            ui.set_clip_rect(right.intersect(ui.clip_rect()));
            show_buffer(ui, buf, size)
        })
        .inner;
    fill(buf, ui.ctx());
    let TextView { top, row_height: row_h, scrolled: down } = buf.view;
    if let compare::Action::Edited(text) = view.show_left(ui, size, top, row_h, &buf.text) {
        action = compare::Action::Edited(text);
    }
    if view.wheel != 0.0 {
        buf.scroll_to = Some((down - view.wheel).max(0.0));
        ui.ctx().request_repaint();
    }
    (action, nav)
}

pub(super) fn targets(branches: &[(String, bool)], commits: &[Commit], query: &str) -> Vec<Target> {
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

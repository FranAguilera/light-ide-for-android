//! Find and Replace in Files.

use super::*;

pub(super) const LIVE_HITS: usize = 300;

#[derive(Default, Clone)]
pub(super) struct FilesSearch {
    pub(super) query: String,
    pub(super) replace: Option<String>,
    pub(super) opts: edit::Opts,
    pub(super) dir: String,
    pub(super) in_dir: bool,
    /// File name patterns, like `*.kt, *.xml`. Empty for all files.
    pub(super) mask: String,
    pub(super) focus: bool,
}

/// Find in Files while its window is open: results so far, and a preview of the selected one's
/// file.
#[derive(Default)]
pub(super) struct LiveSearch {
    pub(super) hits: Vec<edit::TextHit>,
    pub(super) capped: bool,
    pub(super) selected: usize,
    /// The query the results are for: text, options, folder and file mask.
    pub(super) wanted: Option<(String, edit::Opts, String, String)>,
    /// When to start the search, a moment after the last change.
    pub(super) due: Option<Instant>,
    /// Increments with each search, so results from an outdated one are ignored.
    pub(super) seq: u64,
    pub(super) stop: Arc<std::sync::atomic::AtomicBool>,
    pub(super) busy: bool,
    /// The file of the selected result, and where the preview last scrolled to.
    pub(super) preview: Option<(String, compare::Side)>,
    pub(super) previewed: Option<(String, u32)>,
    pub(super) list_to: Option<f32>,
}

impl App {
    pub(super) fn open_files_search(&mut self, ctx: &egui::Context, replace: bool, dir: Option<&Path>) {
        let prev = self.last_search.clone().unwrap_or_default();
        let dir = dir.map(|d| self.rel(d)).filter(|d| !d.is_empty() && !Path::new(d).is_absolute());
        // Start from the selection or the word under the cursor, like Android Studio.
        let word = self.tabs.get(self.active).and_then(|b| {
            let picked = egui::TextEdit::load_state(ctx, b.id)
                .and_then(|s| s.cursor.char_range())
                .map(|r| (usize::from(r.primary.index), usize::from(r.secondary.index)))
                .filter(|(p, q)| p != q)
                .map(|(p, q)| b.text.chars().skip(p.min(q)).take(p.abs_diff(q)).collect::<String>())
                .filter(|t| !t.contains('\n'));
            picked.or_else(|| word_at(&b.text, b.cursor.index))
        });
        // The search reads files from disk, so save the editor's changes first.
        self.save_all();
        self.live_search.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        self.live_search = LiveSearch::default();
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

    pub(super) fn scoped_files(&self, spec: &FilesSearch) -> Vec<String> {
        let dir = if spec.in_dir { spec.dir.as_str() } else { "" };
        self.files.iter().filter(|f| edit::in_scope(f, dir, &spec.mask)).cloned().collect()
    }

    pub(super) fn start_text_search(&mut self, spec: FilesSearch, ctx: &egui::Context) {
        let Some(root) = self.root.clone() else { return };
        // Search what's in the editor, not what was last saved.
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

    pub(super) fn replace_in_files(&mut self, spec: &FilesSearch, ctx: &egui::Context) {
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

    /// Searches for what the Find in Files window holds on a background thread, and stops a search
    /// still running for older text.
    pub(super) fn start_live_search(&mut self, spec: &FilesSearch, ctx: &egui::Context) {
        use std::sync::atomic::{AtomicBool, Ordering};
        self.live_search.stop.store(true, Ordering::Relaxed);
        self.live_search.stop = Arc::new(AtomicBool::new(false));
        self.live_search.seq += 1;
        self.live_search.busy = false;
        let Some(root) = self.root.clone() else { return };
        if spec.query.chars().count() < 2 {
            // A single letter matches nearly every line.
            self.live_search.hits.clear();
            self.live_search.capped = false;
            return;
        }
        self.live_search.busy = true;
        let files = self.scoped_files(spec);
        let (tx, ctx, seq, stop) = (self.tx.clone(), ctx.clone(), self.live_search.seq, self.live_search.stop.clone());
        let (query, opts) = (spec.query.clone(), spec.opts);
        std::thread::spawn(move || {
            let (hits, capped) = edit::search_files(&root, &files, &query, opts, LIVE_HITS, &stop);
            if !stop.load(Ordering::Relaxed) {
                let _ = tx.send(Msg::LiveResults(seq, hits, capped));
                ctx.request_repaint();
            }
        });
    }

    pub(super) fn files_search_ui(&mut self, ctx: &egui::Context) {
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

        // Search a moment after the query last changed.
        let wanted = (
            spec.query.clone(),
            spec.opts,
            spec.mask.clone(),
            if spec.in_dir { spec.dir.clone() } else { String::new() },
        );
        if self.live_search.wanted.as_ref() != Some(&wanted) {
            self.live_search.wanted = Some(wanted);
            self.live_search.due = Some(Instant::now() + std::time::Duration::from_millis(180));
        }
        if let Some(due) = self.live_search.due.filter(|_| have_files) {
            if Instant::now() >= due {
                self.live_search.due = None;
                self.start_live_search(&spec, ctx);
            } else {
                ctx.request_repaint_after(due - Instant::now());
            }
        }

        let live = &mut self.live_search;
        let moved = (up || down) && !live.hits.is_empty();
        if down {
            live.selected += 1;
        }
        if up {
            live.selected = live.selected.saturating_sub(1);
        }
        live.selected = live.selected.min(live.hits.len().saturating_sub(1));

        // The selected result's file, from its tab if it's open.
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

            // Results: the line on the left, the location on the right.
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
                let (top, seen) = (live.selected as f32 * row_h, out.inner_rect.height());
                if top < out.state.clamped_offset().y {
                    live.list_to = Some(top);
                } else if top + row_h > out.state.clamped_offset().y + seen {
                    live.list_to = Some(top + row_h - seen);
                }
                ui.ctx().request_repaint();
            }

            // Preview of the selected result's file.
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
            } else if !self.live_search.hits.is_empty() {
                open = Some(self.live_search.selected);
            }
        }
        let hit = open.and_then(|i| self.live_search.hits.get(i)).map(|h| (h.rel.clone(), (h.line, h.col)));
        if to_panel || hit.is_some() || close || modal.should_close() {
            self.live_search.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            self.live_search = LiveSearch::default();
        }
        if to_panel {
            self.start_text_search(spec, ctx);
        } else if let Some((rel, pos)) = hit {
            // Remembered, so the next search starts with the same settings.
            self.last_search = Some(spec);
            self.open_rel(&rel, Some(pos));
        } else if !(close || modal.should_close()) {
            self.files_search = Some(spec);
        }
    }
}

/// Adds a line of code to `job` with editor colors, highlighting every `needle`. `lead` is the
/// space before it.
pub(super) fn append_code(
    job: &mut egui::text::LayoutJob,
    text: &str,
    syntax: Syntax,
    font: &FontId,
    needle: &str,
    lead: f32,
) {
    use egui::text::{ByteIndex, LayoutSection};
    // ASCII lowercasing keeps byte offsets the same.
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
            // Split the section where a match starts or ends inside it.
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

/// Focuses a search field with its text selected, so typing or pasting replaces it. Returns true
/// when done. The field has to take focus first (which places the cursor) before the selection can
/// be set.
pub(super) fn focus_selected(ui: &egui::Ui, field: &egui::Response, text: &str) -> bool {
    // A window in the background can't focus a field, so wait without redrawing.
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

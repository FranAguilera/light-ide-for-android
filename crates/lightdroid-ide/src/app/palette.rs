//! The search popups: Search Everywhere, classes, files, recent files and more.

use super::*;

#[derive(Clone)]
pub(super) struct PaletteItem {
    pub(super) rank: u8,
    pub(super) icon: tree::Icon,
    pub(super) title: String,
    /// Where it is, shown dimmed after the name.
    pub(super) detail: String,
    pub(super) rel: String,
    pub(super) pos: Option<(u32, u32)>,
}

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum PaletteMode {
    /// Classes, functions and properties from the index (⌘O).
    #[default]
    Symbols,
    /// Project files by name (⌘⇧O).
    Files,
    /// Files and symbols together (double Shift).
    All,
    /// Recently opened files (⌘E).
    Recent,
    /// Go to line (⌘L).
    Line,
    /// Declarations in the current file (⌘F12).
    Structure,
    /// Tests for the open file, or the class the open test is for, when there are several (⌘⇧T).
    Tests,
}

#[derive(Default)]
pub(super) struct Palette {
    pub(super) mode: PaletteMode,
    pub(super) query: String,
    pub(super) searched: Option<String>,
    pub(super) items: Vec<PaletteItem>,
    pub(super) selected: usize,
    pub(super) focus: bool,
    /// When the symbol lookup started, while it's still running.
    pub(super) pending: Option<Instant>,
    /// `items` are still from the previous query, so the list doesn't flicker on each key. The new
    /// file matches wait here.
    pub(super) stale: bool,
    pub(super) waiting: Vec<PaletteItem>,
    /// Enter was pressed before the results came in.
    pub(super) open_first: bool,
    pub(super) choices: Vec<PaletteItem>,
    pub(super) icons: HashMap<String, tree::Icon>,
}

impl Palette {
    /// After this long, show what's there and say the lookup is still running.
    pub(super) const SLOW: std::time::Duration = std::time::Duration::from_millis(300);

    pub(super) fn show_waiting(&mut self) {
        if std::mem::take(&mut self.stale) {
            self.items = std::mem::take(&mut self.waiting);
            self.selected = 0;
        }
    }

    pub(super) fn arrived(&mut self, symbols: Vec<PaletteItem>) {
        self.show_waiting();
        // Keep the file the arrow keys were on selected.
        let kept = (self.selected > 0).then(|| self.items.get(self.selected).map(|i| i.rel.clone())).flatten();
        // Hide a file when a class named after it is listed.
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

impl PaletteItem {
    pub(super) fn is_member(&self) -> bool {
        use tree::Icon::{Function, Method, Property};
        self.pos.is_some() && matches!(self.icon, Function | Method | Property)
    }

    /// Sort by match quality, then classes and files (shortest name first) before functions and
    /// properties, which are already in order.
    pub(super) fn order(&self) -> (u8, bool, usize) {
        let member = self.is_member();
        (self.rank, member, if member { 0 } else { self.title.len() })
    }
}

impl App {
    pub(super) fn search_palette(&mut self) {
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
                // Like Android Studio, Enter goes straight to the previous file.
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
                // Matching symbols in a large index takes a moment, so it runs on another thread.
                // File results wait so both appear together.
                p.pending = Some(Instant::now());
                p.waiting = std::mem::replace(&mut p.items, shown);
                p.stale = true;
                self.palette_seq += 1;
                let (seq, tx, ctx) = (self.palette_seq, self.palette_tx.clone(), self.ctx.clone());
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

    pub(super) fn open_palette(&mut self, mode: PaletteMode) {
        self.palette = Some(Palette { mode, focus: true, ..Default::default() });
    }

    pub(super) fn switch_search(&mut self, ctx: &egui::Context) {
        let hit = |mods: Modifiers, key: Key| ctx.input_mut(|i| i.consume_key(mods, key));
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let events = ctx.input(|i| i.events.clone());
        let everywhere = double_shift(&events, &mut self.shift_was_down, &mut self.last_shift_tap);
        // Check combinations with more modifiers first, because ⌘O also matches ⌘⇧O.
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
                self.live_search.stop.store(true, std::sync::atomic::Ordering::Relaxed);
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

    pub(super) fn palette_ui(&mut self, ctx: &egui::Context) {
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
        // Fixed position and height, so nothing jumps around while typing.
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
            // Set the minimum height too. The window remembers its size from when the query was
            // empty and would keep the list that small.
            let mut height = (screen * 0.86 - 90.0).clamp(80.0, 640.0);
            if mode == PaletteMode::Tests {
                // A short fixed list is only as tall as it needs to be.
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
                                // Draw the rest on the next frame.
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
}

/// The part of the query that matches the name itself: the member in `Owner.member`, the file in
/// `folder/file`.
pub(super) fn typed_name<'a>(query: &'a str, item: &PaletteItem) -> &'a str {
    let query = query.trim().trim_end_matches('.');
    let mark = if item.pos.is_some() { '.' } else { '/' };
    query.rsplit(mark).next().unwrap_or(query)
}

pub(super) fn palette_row(ui: &egui::Ui, rect: egui::Rect, item: &PaletteItem, icon: tree::Icon, query: &str) {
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

/// A declaration's name as listed: `load()`, `Foo`.
pub(super) fn shown_name(hit: &SymbolHit) -> String {
    match hit.kind.as_str() {
        "fun" => format!("{}()", hit.name),
        _ => hit.name.clone(),
    }
}

/// Declarations matching `query`, best first, with their rank (see `uses::name_rank`).
/// `Owner.member` looks for a member of that class.
pub(super) fn match_symbols(index: &Index, query: &str, limit: usize) -> Vec<(u8, SymbolHit)> {
    // A trailing dot still means the name before it.
    let query = query.trim_end_matches('.');
    let (owner, name) = query.rsplit_once('.').map_or((None, query), |(owner, name)| (Some(owner), name));
    let find = |pattern: String| {
        let pattern = owner.map_or(pattern.clone(), |owner| format!("{owner}.{pattern}"));
        index.defs(&pattern, None, None, 400).unwrap_or_default()
    };
    // Ask for names starting with the query separately. In a large project the other matches alone
    // can fill the limit.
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

/// Files whose name matches `query`, best first, with their rank (see `uses::name_rank`). `upvm`
/// finds `UserProfileViewModel.kt`. A query with `/` matches the whole path.
pub(super) fn match_files<'a>(files: &'a [String], query: &str, limit: usize) -> Vec<(u8, &'a String)> {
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

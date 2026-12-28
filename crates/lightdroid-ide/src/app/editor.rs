//! The editor area: the open file, a split, or a list of shortcuts when nothing is open.

use super::*;

impl App {
    /// One editor pane: the code of tab `i`, or its Markdown preview.
    pub(super) fn pane(&mut self, ui: &mut egui::Ui, i: usize, size: f32) {
        let (mut link, mut nav) = (None, None);
        if let Some(buf) = self.tabs.get_mut(i) {
            // Markdown: the preview, or the source to edit.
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
            } else if buf.is_picture {
                if let Some(picture) = buf.bitmap.take() {
                    let size = format!("{} × {} px", picture.width, picture.height);
                    buf.drawable = Some((0, Some((texture_of(ui.ctx(), "picture", &picture), size))));
                }
                let area = ui.available_rect_before_wrap();
                picture_side(ui, buf, area, false);
                ui.allocate_rect(area, Sense::hover());
            } else if draw_file(ui.ctx(), buf) {
                // Code and its drawing side by side, with a draggable divider.
                let area = ui.available_rect_before_wrap();
                let x = (area.left() + area.width() * self.code_width_share).round();
                let (left, right) = (area.with_max_x(x - 3.0), area.with_min_x(x + 3.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
                    ui.set_clip_rect(left.intersect(ui.clip_rect()));
                    nav = show_buffer(ui, buf, size);
                });
                let handle = egui::Rect::from_x_y_ranges((x - 4.0)..=(x + 4.0), area.y_range());
                let drag = ui.interact(handle, buf.id.with("divider"), Sense::drag());
                if drag.hovered() || drag.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                }
                if let Some(pointer) = drag.interact_pointer_pos().filter(|_| drag.dragged()) {
                    self.code_width_share = ((pointer.x - area.left()) / area.width().max(1.0)).clamp(0.15, 0.85);
                }
                let line = if drag.hovered() || drag.dragged() { theme().dim } else { theme().line };
                ui.painter().vline(x, area.y_range(), egui::Stroke::new(1.0, line));
                picture_side(ui, buf, right, true);
                ui.allocate_rect(area, Sense::hover());
                fill_hover(&mut self.hover_jobs, self.db_path.as_ref(), self.root.as_deref(), buf, ui.ctx());
                fill_blame(&self.tx, buf, ui.ctx());
                fill_completion(&mut self.complete_jobs, self.db_path.as_ref(), buf, ui.ctx());
            } else {
                nav = show_buffer(ui, buf, size);
                fill_hover(&mut self.hover_jobs, self.db_path.as_ref(), self.root.as_deref(), buf, ui.ctx());
                fill_blame(&self.tx, buf, ui.ctx());
                fill_completion(&mut self.complete_jobs, self.db_path.as_ref(), buf, ui.ctx());
            }
        }
        if link.is_some() || nav.is_some() {
            self.active = i;
        }
        if let Some(url) = link {
            self.follow_link(&url, ui.ctx());
        }
        match nav {
            Some(Nav::CompareBranch) => self.pick_branch(),
            Some(Nav::Members(overriding)) => self.ask_members(overriding),
            Some(Nav::ShowCommit(id)) => self.show_commit(&id),
            Some(Nav::Rename(name)) => self.ask_rename(name),
            Some(nav) => self.navigate(nav),
            None => {}
        }
    }

    pub(super) fn editor_panel(&mut self, ui: &mut egui::Ui) {
        if self.tabs.is_empty() {
            if self.root.is_none() {
                ui.centered_and_justified(|ui| {
                    let hint = "Open a project with File → Open Project…, or the button at the top left";
                    ui.label(RichText::new(hint).color(theme().dim));
                });
                return;
            }
            // The useful shortcuts in two columns: action on the left, keys on the right.
            const FIND: [(&str, &str); 6] = [
                ("Search everywhere", "⇧⇧"),
                ("Go to class", "⌘O"),
                ("Go to file", "⌘⇧O"),
                ("Recent files", "⌘E"),
                ("Find in files", "⌘⇧F"),
                ("Replace in files", "⌘⇧R"),
            ];
            const CODE: [(&str, &str); 6] = [
                ("Go to declaration", "⌘B"),
                ("Find usages", "⌥F7"),
                ("Find implementations", "⌘⌥B"),
                ("Rename", "⇧F6"),
                ("Back / Forward", "⌘[  ⌘]"),
                ("Install and run", "Control+R"),
            ];
            let (gap, row) = (64.0, 26.0);
            let room = ui.available_rect_before_wrap();
            let list = row * FIND.len() as f32;
            // If there's no width for both columns, stack them. If there's no height for that
            // either, show only the first.
            let column = 250.0_f32.min(room.width() - 40.0);
            let beside = room.width() >= column * 2.0 + gap + 40.0;
            let shown = if beside || room.height() >= list * 2.0 + row + 20.0 { 2 } else { 1 };
            if column < 190.0 || room.height() < list {
                return;
            }
            let size = match (beside, shown) {
                (true, _) => egui::vec2(column * 2.0 + gap, list),
                (_, 2) => egui::vec2(column, list * 2.0 + row),
                _ => egui::vec2(column, list),
            };
            let area = egui::Rect::from_center_size(room.center(), size);
            let font = egui::TextStyle::Body.resolve(ui.style());
            let painter = ui.painter();
            for (c, list) in [FIND, CODE].iter().enumerate().take(shown) {
                let (across, down) = if beside { (c as f32, 0.0) } else { (0.0, c as f32) };
                let left = area.left() + across * (column + gap);
                let top = area.top() + down * (list.len() as f32 + 1.0) * row;
                for (r, (what, keys)) in list.iter().enumerate() {
                    let y = top + (r as f32 + 0.5) * row;
                    painter.text(egui::pos2(left, y), Align2::LEFT_CENTER, what, font.clone(), theme().dim);
                    painter.text(egui::pos2(left + column, y), Align2::RIGHT_CENTER, keys, font.clone(), theme().text);
                }
            }
            return;
        }
        self.sync_split(ui.ctx());
        let halves = self.split.as_ref().filter(|_| !self.comparing).and_then(|s| {
            let other = self.tabs.iter().position(|b| b.path == s.other)?;
            Some((other, s.down))
        });
        if let Some((other, down)) = halves {
            self.split_ui(ui, other, down);
            return;
        }
        // A comparison takes the full width, split or not.
        let mut did = TabClicks::default();
        self.tab_strip(ui, None, &mut did);
        self.after_tabs(did, ui.ctx());
        pinch_text(ui, ui.available_rect_before_wrap(), &mut self.code_size);
        let size = (self.code_size * 2.0).round() / 2.0;
        // A comparison stays in its own tab until it or its file is closed.
        if self.compare.as_ref().is_some_and(|c| self.tabs.iter().all(|b| b.path != c.path)) {
            self.compare = None;
        }
        let on_its_file =
            self.compare.as_ref().is_some_and(|c| self.tabs.get(self.active).is_some_and(|b| b.path == c.path));
        self.comparing &= on_its_file;
        let shown = if self.comparing { self.compare.take() } else { None };
        if let Some(mut view) = shown {
            let keys = self.palette.is_none()
                && self.dialog.is_none()
                && self.files_search.is_none()
                && self.branch_picker.is_none();
            let active = self.active;
            let (mut nav, mut close, mut step, mut to_window) = (None, false, None, false);
            // Use the review theme, including for the file being edited.
            let (ctx, mut colours) = (ui.ctx().clone(), self.review_theme.clone());
            let own = colours.clone();
            theme::within(&own, &ctx, || {
                ui.scope(|ui| {
                    ui.set_style(ctx.global_style());
                    // No scroll fade: it would show the background color over the differences, on
                    // one side only.
                    ui.spacing_mut().scroll.fade.strength = 0.0;
                    if theme::known(&own).is_some() {
                        // Fill the editor's background, down to its rounded corners.
                        let ground = ui.available_rect_before_wrap();
                        let ground = ground.with_min_y(ground.top() - 2.0).with_max_y(ground.bottom() + 6.0);
                        let round = egui::CornerRadius { nw: 0, ne: 0, sw: 10, se: 10 };
                        ui.painter().rect_filled(ground, round, theme().bg_editor);
                    }
                    if let Some(buf) = self.tabs.get_mut(active) {
                        let action;
                        (action, nav) = compare_sides(ui, &mut view, buf, size, keys, &mut colours, |buf, ctx| {
                            fill_hover(&mut self.hover_jobs, self.db_path.as_ref(), self.root.as_deref(), buf, ctx);
                            fill_blame(&self.tx, buf, ctx);
                            fill_completion(&mut self.complete_jobs, self.db_path.as_ref(), buf, ctx);
                        });
                        match action {
                            compare::Action::None => {}
                            compare::Action::Close => close = true,
                            compare::Action::Move => (close, to_window) = (true, true),
                            compare::Action::File(forward) => step = Some(forward),
                            // Unsaved like any edit: the tab shows it and ⌘S saves it.
                            compare::Action::Edited(text) => buf.text = text,
                        }
                    }
                })
            });
            if colours != self.review_theme {
                self.review_theme = colours;
                ctx.request_repaint();
            }
            if to_window {
                self.show_in_window(view);
            } else if !close {
                self.compare = Some(view);
            }
            self.comparing = !close;
            if let Some(forward) = step {
                self.step_change(forward);
            }
            if let Some(nav) = nav {
                self.go(nav);
            }
            return;
        }
        self.find_bar(ui);

        self.pane(ui, self.active, size);
    }

    pub(super) fn split_ui(&mut self, ui: &mut egui::Ui, other: usize, down: bool) {
        let area = ui.available_rect_before_wrap();
        pinch_text(ui, area, &mut self.code_size);
        let size = (self.code_size * 2.0).round() / 2.0;
        let active = self.active;
        let (a, b) = if down {
            let (a, b) = area.split_top_bottom_at_fraction(0.5);
            (a.with_max_y(a.max.y - 1.0), b.with_min_y(b.min.y + 1.0))
        } else {
            let (a, b) = area.split_left_right_at_fraction(0.5);
            (a.with_max_x(a.max.x - 1.0), b.with_min_x(b.min.x + 1.0))
        };
        let mut did = TabClicks::default();
        let pressed = ui.input(|i| i.pointer.primary_pressed().then(|| i.pointer.interact_pos()).flatten());
        let mut to_other = false;
        for (rect, second) in [(a, false), (b, true)] {
            let i = if self.tabs[active].second == second { active } else { other };
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.set_clip_rect(rect.intersect(ui.clip_rect()));
                self.tab_strip(ui, Some(second), &mut did);
                // Below the tabs, which handle their own clicks.
                let below = ui.available_rect_before_wrap();
                to_other |= i != active && pressed.is_some_and(|p| below.contains(p));
                if i == active {
                    self.find_bar(ui);
                }
                self.pane(ui, i, size);
            });
        }
        if down {
            ui.painter().hline(area.x_range(), a.max.y + 0.5, (1.0, theme().line));
        } else {
            ui.painter().vline(a.max.x + 0.5, area.y_range(), (1.0, theme().line));
        }
        if to_other && self.active == active {
            self.active = other;
        }
        self.after_tabs(did, ui.ctx());
    }

    /// Handles a link clicked in a Markdown file: a web address is copied, a path opens that file.
    pub(super) fn follow_link(&mut self, url: &str, ctx: &egui::Context) {
        if url.contains("://") || url.starts_with("mailto:") {
            // A document can't start a browser or any other program, so the link is copied instead.
            ctx.copy_text(url.to_string());
            self.push_log(format!("Link copied, not opened: {url}"));
            return;
        }
        let file = url.split('#').next().unwrap_or(url);
        let Some(here) = self.tabs.get(self.active).and_then(|b| b.path.parent().map(Path::to_path_buf)) else {
            return;
        };
        // A document can only open files in its own project.
        let within = self.root.clone().unwrap_or_else(|| here.clone());
        match link_target(&within, &here, file) {
            Some(target) if target.is_file() => self.open_file(&target, None),
            Some(_) => {}
            None if file.is_empty() => {}
            None => self.push_log(format!("Link not followed, it leaves the project: {url}")),
        }
    }
}

/// Where a link in a document in `here` leads, if inside `within`. Worked out from the path only:
/// `..` can go up, but not out of `within`.
pub(super) fn link_target(within: &Path, here: &Path, link: &str) -> Option<PathBuf> {
    use std::path::Component;
    if link.is_empty() {
        return None;
    }
    let mut target = PathBuf::new();
    for part in here.join(link).components() {
        match part {
            Component::ParentDir => {
                if !target.pop() {
                    return None;
                }
            }
            Component::CurDir => {}
            other => target.push(other),
        }
    }
    target.starts_with(within).then_some(target)
}

pub(super) fn is_markdown(path: &Path) -> bool {
    matches!(path.extension().and_then(|e| e.to_str()), Some("md" | "markdown"))
}

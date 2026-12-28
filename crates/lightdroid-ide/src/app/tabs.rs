//! Editor tabs, and the split editor.

use super::*;

/// The editor split in two, each side with its own tabs ([`Buffer::second`]). The active file shows
/// on its side, and `other` on the opposite one.
pub(super) struct Split {
    pub(super) other: PathBuf,
    pub(super) down: bool,
}

#[derive(Default)]
pub(super) struct TabClicks {
    pub(super) cmd: Option<TabCmd>,
    pub(super) front: Option<(usize, bool)>,
    pub(super) close_compare: bool,
}

pub(super) enum TabCmd {
    Close(usize),
    CloseOthers(usize),
    CloseAll,
    CloseLeft(usize),
    CloseRight(usize),
    Split(usize, bool),
    Move(usize),
    Unsplit,
    Tree(TreeAction),
}

impl App {
    pub(super) fn sides(&self) -> Vec<bool> {
        self.tabs.iter().map(|b| b.second).collect()
    }

    /// The tab to show when tab `i` is closed: one on the same side, while it has any.
    pub(super) fn beside(&self, i: usize, second: bool) -> usize {
        let same = nearest_tab(&self.sides(), i, second);
        same.unwrap_or(i.saturating_sub(1).min(self.tabs.len().saturating_sub(1)))
    }

    /// Makes `was` the active tab again after tabs were closed, or the nearest one if it was closed
    /// too.
    pub(super) fn settle(&mut self, was: Option<(PathBuf, bool)>) {
        let (at, second) = (self.active, was.as_ref().is_some_and(|(_, second)| *second));
        let still = was.and_then(|(path, _)| self.tabs.iter().position(|b| b.path == path));
        self.active = still.unwrap_or_else(|| self.beside(at, second));
    }

    pub(super) fn switch_tab(&mut self, step: isize) {
        if let Some(next) = next_tab(&self.sides(), self.active, step) {
            self.active = next;
        }
    }

    /// Saves and closes every tab `close` picks.
    pub(super) fn close_where(&mut self, close: impl Fn(usize) -> bool, ctx: &egui::Context) {
        let active = self.tabs.get(self.active).map(|b| (b.path.clone(), b.second));
        let (mut n, mut saved) = (0, false);
        self.tabs.retain_mut(|b| {
            let gone = close(n);
            n += 1;
            if gone {
                saved |= matches!(b.save(), Ok(true));
            }
            !gone
        });
        self.settle(active);
        if saved {
            self.start_index(ctx);
        }
    }

    /// Splits the editor and moves tab `i` to the right (or bottom). The side it leaves shows
    /// another open file.
    pub(super) fn split_tab(&mut self, i: usize, down: bool) {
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
        for (n, buf) in self.tabs.iter_mut().enumerate() {
            buf.second = n == i;
        }
        self.split = Some(Split { other: self.tabs[partner].path.clone(), down });
        self.active = i;
        self.last_active_file = Some(self.tabs[i].path.clone());
    }

    /// Moves tab `i` to the other side and focuses it. The side it leaves shows its neighbor.
    pub(super) fn move_tab(&mut self, i: usize) {
        let (Some(buf), Some(split)) = (self.tabs.get(i), &self.split) else { return };
        let side = buf.second;
        let mut sides = self.sides();
        sides[i] = !side;
        let Some(left) = nearest_tab(&sides, i, side) else { return };
        // The side it leaves keeps showing the same file, unless it was this one.
        let showing = [Some(self.active), self.tabs.iter().position(|b| b.path == split.other)];
        let stays = showing.into_iter().flatten().find(|n| *n != i && sides[*n] == side).unwrap_or(left);
        let other = self.tabs[stays].path.clone();
        self.tabs[i].second = !side;
        self.active = i;
        self.last_active_file = Some(self.tabs[i].path.clone());
        if let Some(split) = &mut self.split {
            split.other = other;
        }
    }

    pub(super) fn sync_split(&mut self, ctx: &egui::Context) {
        if let Some(split) = &mut self.split {
            let at = |path: &Path| self.tabs.iter().position(|b| b.path == path);
            let jumping = self.tabs.get(self.active).is_some_and(|b| b.jump.is_some());
            // Clicked into, so it's already focused.
            let focused = at(&split.other).filter(|o| !jumping && ctx.memory(|m| m.has_focus(self.tabs[*o].id)));
            if let Some(o) = focused.filter(|o| self.tabs[*o].second != self.tabs[self.active].second) {
                self.active = o;
            }
            let second = self.tabs.get(self.active).is_some_and(|b| b.second);
            let opposite = |i: &usize| self.tabs[*i].second != second;
            let sides: Vec<bool> = self.tabs.iter().map(|b| b.second).collect();
            let still = at(&split.other).filter(opposite);
            // The active tab changed sides, so the previous one becomes the other side's.
            let was = self.last_active_file.as_deref().and_then(at).filter(opposite);
            match still.or(was).or_else(|| nearest_tab(&sides, self.active, !second)) {
                Some(o) => {
                    if still.is_none() && focused.is_none() && ctx.memory(|m| m.has_focus(self.tabs[o].id)) {
                        ctx.memory_mut(|m| m.request_focus(self.tabs[self.active].id));
                    }
                    split.other = self.tabs[o].path.clone();
                }
                None => self.split = None,
            }
        }
        if self.split.is_none() {
            self.tabs.iter_mut().for_each(|b| b.second = false);
        }
        self.last_active_file = self.tabs.get(self.active).map(|b| b.path.clone());
    }

    pub(super) fn tab_cmd(&mut self, cmd: TabCmd, ctx: &egui::Context) {
        match cmd {
            TabCmd::Close(i) => self.close_tab(i, ctx),
            // In a split editor, only tabs on the same side.
            TabCmd::CloseOthers(i) => {
                let sides = self.sides();
                self.close_where(|n| n != i && sides[n] == sides[i], ctx);
            }
            TabCmd::CloseAll => self.close_where(|_| true, ctx),
            TabCmd::CloseLeft(i) => {
                let sides = self.sides();
                self.close_where(|n| n < i && sides[n] == sides[i], ctx);
            }
            TabCmd::CloseRight(i) => {
                let sides = self.sides();
                self.close_where(|n| n > i && sides[n] == sides[i], ctx);
            }
            TabCmd::Move(i) => self.move_tab(i),
            TabCmd::Split(i, down) => self.split_tab(i, down),
            TabCmd::Unsplit => self.split = None,
            TabCmd::Tree(action) => self.tree_action(action, ctx),
        }
    }

    /// The row of tabs: every open file, or one side's when split. Clicks are recorded in `did` and
    /// handled after drawing.
    pub(super) fn tab_strip(&mut self, ui: &mut egui::Ui, side: Option<bool>, did: &mut TabClicks) {
        let TabClicks { cmd, front, close_compare } = did;
        let in_front = self.comparing;
        let split = self.split.is_some();
        let own: Vec<usize> = (0..self.tabs.len()).filter(|i| side.is_none_or(|s| self.tabs[*i].second == s)).collect();
        let count = own.len();
        // The file this side shows.
        let shows = match &self.split {
            Some(split) if own.iter().all(|i| *i != self.active) => {
                self.tabs.iter().position(|b| b.path == split.other).unwrap_or(self.active)
            }
            _ => self.active,
        };
        let slot = usize::from(side == Some(true));
        // No scroll bar, since it would cover the tabs. The strip scrolls with the trackpad or
        // wheel, and follows the active tab.
        let reveal = self.tab_scrolled_to[slot] != (shows, count);
        self.tab_scrolled_to[slot] = (shows, count);
        let hidden = egui::scroll_area::ScrollBarVisibility::AlwaysHidden;
        egui::ScrollArea::horizontal().id_salt(("tabs", slot)).scroll_bar_visibility(hidden).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                ui.spacing_mut().item_spacing.x = 0.0;
                let font = egui::TextStyle::Body.resolve(ui.style());
                for (nth, &i) in own.iter().enumerate() {
                    let buf = &self.tabs[i];
                    // A comparison gets its own tab after its file's tab.
                    let compared = self.compare.as_ref().filter(|c| c.path == buf.path).map(|c| c.title());
                    for of_compare in [false, true] {
                        if of_compare && compared.is_none() {
                            continue;
                        }
                        let mut title = if buf.dirty() { format!("{} ●", buf.name) } else { buf.name.clone() };
                        if of_compare {
                            title = format!("⇄ {title}");
                        }
                        let hover = match &compared {
                            Some(with) if of_compare => format!("{}\n{with}", buf.rel),
                            _ => buf.rel.clone(),
                        };
                        // The active tab is brighter. The others are dim until hovered.
                        let active = i == shows && of_compare == (in_front && compared.is_some());
                        let ink = if active { theme().strong } else { theme().dim };
                        let text = ui.painter().layout_no_wrap(title, font.clone(), ink);
                        let (lead, icon, close, height) = (10.0, 24.0, 28.0, 34.0);
                        let width = lead + icon + text.size().x + close;
                        let (rect, tab) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
                        let resp = tab.on_hover_text(hover);
                        let pointed = ui.rect_contains_pointer(rect);
                        // Rounded tab: tinted on the focused side, gray on the other side of a
                        // split.
                        let pill = rect.shrink2(egui::vec2(2.0, 3.0));
                        if active && i == self.active {
                            let accent = theme().accent;
                            let edge = egui::Stroke::new(1.0, accent.gamma_multiply(0.55));
                            ui.painter().rect(pill, 6.0, accent.gamma_multiply(0.22), edge, egui::StrokeKind::Inside);
                        } else if active || pointed {
                            ui.painter().rect_filled(pill, 6.0, theme().row_hover);
                        }
                        let mid = rect.center().y;
                        let at = egui::pos2(rect.left() + lead + 8.0, mid);
                        crate::tree::paint_icon(ui.painter(), at, buf.icon, crate::tree::file_color(&buf.name));
                        let text_at = egui::pos2(rect.left() + lead + icon, mid - text.size().y / 2.0);
                        ui.painter().galley(text_at, text, ink);
                        // The close button shows on the active tab and the hovered one.
                        let cross =
                            egui::Rect::from_center_size(egui::pos2(rect.right() - 14.0, mid), egui::vec2(18.0, 18.0));
                        let closing = ui.interact(cross, resp.id.with("close"), Sense::click());
                        if active || pointed {
                            if closing.hovered() {
                                ui.painter().rect_filled(cross, 4.0, theme().widget_hover);
                            }
                            let ink = if closing.hovered() { theme().strong } else { theme().dim };
                            ui.painter().text(cross.center(), Align2::CENTER_CENTER, "×", font.clone(), ink);
                        }
                        if of_compare && (closing.clicked() || resp.middle_clicked()) {
                            *close_compare = true;
                        } else if closing.clicked() || resp.middle_clicked() {
                            *cmd = Some(TabCmd::Close(i));
                        } else if resp.clicked() {
                            *front = Some((i, of_compare));
                        }
                        if reveal && active {
                            resp.scroll_to_me(None);
                        }
                        if of_compare {
                            continue;
                        }
                        resp.context_menu(|ui| {
                            let mut item = |ui: &mut egui::Ui, on: bool, label: &str, c: TabCmd| {
                                if ui.add_enabled(on, egui::Button::new(label)).clicked() {
                                    *cmd = Some(c);
                                    ui.close();
                                }
                            };
                            item(ui, true, "Close   ⌘W", TabCmd::Close(i));
                            item(ui, count > 1, "Close Other Tabs", TabCmd::CloseOthers(i));
                            item(ui, true, "Close All Tabs", TabCmd::CloseAll);
                            item(ui, nth > 0, "Close Tabs to the Left", TabCmd::CloseLeft(i));
                            item(ui, nth + 1 < count, "Close Tabs to the Right", TabCmd::CloseRight(i));
                            ui.separator();
                            if split {
                                item(ui, count > 1, "Move to the Other Side", TabCmd::Move(i));
                                item(ui, true, "Unsplit", TabCmd::Unsplit);
                            } else {
                                item(ui, count > 1, "Split Right", TabCmd::Split(i, false));
                                item(ui, count > 1, "Split Down", TabCmd::Split(i, true));
                            }
                            ui.separator();
                            item(ui, true, "Copy Path", TabCmd::Tree(TreeAction::CopyPath(buf.path.clone(), true)));
                            item(
                                ui,
                                true,
                                "Copy Path From Project",
                                TabCmd::Tree(TreeAction::CopyPath(buf.path.clone(), false)),
                            );
                            item(
                                ui,
                                true,
                                "Reveal in Finder",
                                TabCmd::Tree(TreeAction::RevealInFinder(buf.path.clone())),
                            );
                            item(ui, true, "Rename File…", TabCmd::Tree(TreeAction::Rename(buf.path.clone())));
                        });
                    }
                }
            });
        });
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), (1.0, theme().line));
        ui.add_space(2.0);
    }

    pub(super) fn after_tabs(&mut self, did: TabClicks, ctx: &egui::Context) {
        if let Some((i, of_compare)) = did.front {
            (self.active, self.comparing) = (i, of_compare);
        }
        if did.close_compare {
            (self.compare, self.comparing) = (None, false);
        }
        if let Some(cmd) = did.cmd {
            self.tab_cmd(cmd, ctx);
        }
    }
}

/// The tab to show on side `second` instead of the one at `i`: the nearest before it, else the
/// nearest after. `None` when that side is empty.
pub(super) fn nearest_tab(sides: &[bool], i: usize, second: bool) -> Option<usize> {
    let before = (0..i.min(sides.len())).rev().find(|n| sides[*n] == second);
    before.or_else(|| (i.min(sides.len())..sides.len()).find(|n| sides[*n] == second))
}

/// The tab `step` places after `active` on the same side, wrapping around.
pub(super) fn next_tab(sides: &[bool], active: usize, step: isize) -> Option<usize> {
    let side = *sides.get(active)?;
    let same: Vec<usize> = (0..sides.len()).filter(|n| sides[*n] == side).collect();
    let at = same.iter().position(|n| *n == active)? as isize;
    Some(same[(at + step).rem_euclid(same.len() as isize) as usize])
}

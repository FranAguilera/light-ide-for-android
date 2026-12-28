//! The project tree, and the icon strip next to it.

use super::*;

pub(super) const STRIP: f32 = 42.0;

impl App {
    pub(super) fn strip(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.vertical_centered(|ui| {
            if strip_button(ui, Glyph::Folder, self.show_project, "Project (⌘1)").clicked() {
                self.show_project = !self.show_project;
            }
            let open = self.git.is_some();
            let changes = ui.add_enabled_ui(self.root.is_some(), |ui| {
                strip_button(ui, Glyph::Changes, open, "Changes and History (⌘0)").clicked()
            });
            if changes.inner {
                if open {
                    self.git = None;
                } else {
                    let ctx = ui.ctx().clone();
                    self.open_git(&ctx);
                }
            }
        });
        // Icons for the bottom panels, at the bottom.
        ui.with_layout(egui::Layout::bottom_up(Align::Center), |ui| {
            for (tab, glyph, about) in [
                (BottomTab::Logcat, Glyph::Log, "Logcat (⌘6)"),
                (BottomTab::Find, Glyph::Results, "Find (⌘3)"),
                (BottomTab::Build, Glyph::Hammer, "Build (⌘4)"),
            ] {
                if tab == BottomTab::Find && !self.has_found() {
                    continue;
                }
                if strip_button(ui, glyph, self.show_bottom && self.bottom == tab, about).clicked() {
                    self.toggle_tool(tab);
                }
            }
        });
    }

    pub(super) fn project_panel(&mut self, ui: &mut egui::Ui) {
        clicked_in(ui, ui.max_rect(), &mut self.last_click_in_tree);
        let (mut reload, mut compare) = (false, false);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new("Project").strong());
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(2.0);
                let dots = egui::Button::new(RichText::new("•••").color(theme().icon_grey).small()).frame(false);
                egui::containers::menu::MenuButton::from_button(dots).ui(ui, |ui| {
                    ui.set_min_width(200.0);
                    let open = self.tabs.get(self.active).map(|b| b.path.clone());
                    if ui.add_enabled(open.is_some(), egui::Button::new("Select Open File")).clicked() {
                        if let (Some(path), Some(tree)) = (&open, &mut self.tree) {
                            tree.reveal(path);
                        }
                    }
                    if ui.button("Compare with Branch or Commit…").clicked() {
                        compare = true;
                    }
                    if ui.button("Collapse All").clicked() {
                        if let Some(tree) = &mut self.tree {
                            tree.collapse_all();
                        }
                    }
                    ui.separator();
                    let mut hidden = crate::tree::SHOW_HIDDEN.load(std::sync::atomic::Ordering::Relaxed);
                    let shows = "Also lists build output, IDE folders and whatever else git ignores";
                    if ui.checkbox(&mut hidden, "Show Ignored Files").on_hover_text(shows).changed() {
                        crate::tree::SHOW_HIDDEN.store(hidden, std::sync::atomic::Ordering::Relaxed);
                        reload = true;
                    }
                    // The tree updates by itself. This is for when it didn't.
                    if ui.button("Reload from Disk").clicked() {
                        reload = true;
                    }
                });
            });
        });
        if compare {
            self.pick_project_branch();
        }
        ui.add_space(2.0);
        if self.changes.is_some() {
            self.changes_ui(ui);
            return;
        }
        let selected = self.tabs.get(self.active).map(|b| b.path.clone());
        // Select the open file in the tree.
        if selected != self.tree_scrolled_to {
            if let (Some(path), Some(tree)) = (&selected, &mut self.tree) {
                tree.reveal(path);
            }
            self.tree_scrolled_to = selected.clone();
        }
        let mut clicked = None;
        egui::ScrollArea::both().id_salt("tree").auto_shrink(false).show(ui, |ui| match &mut self.tree {
            Some(tree) => clicked = tree.show(ui, selected.as_deref()),
            None => {
                ui.add_space(12.0);
                ui.label(RichText::new("  No project open").color(theme().dim));
            }
        });
        if reload {
            clicked = Some(TreeAction::Reload);
        }
        if let Some(action) = clicked {
            self.tree_action(action, ui.ctx());
        }
    }
}

pub(super) fn strip_button(ui: &mut egui::Ui, glyph: Glyph, open: bool, about: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(30.0), Sense::click());
    let color = if open {
        ui.painter().rect_filled(rect, 7.0, theme().accent);
        Color32::WHITE
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 7.0, theme().widget_hover);
        theme().strong
    } else {
        theme().icon_grey
    };
    paint_glyph(ui.painter(), rect.center(), glyph, color);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, about));
    response.on_hover_text(about)
}

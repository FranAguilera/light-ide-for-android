//! The menu of recent projects.

use super::*;

pub(super) const PROJECT_MENU: f32 = 580.0;

pub(super) const PROJECT_ROW: f32 = 52.0;

impl App {
    pub(super) fn refresh_projects(&self) {
        let paths: Vec<PathBuf> = self.projects.iter().map(|p| p.path.clone()).collect();
        for path in paths {
            // One thread each, so a project on a sleeping disk doesn't hold up the rest.
            let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::Projects(vec![Project::read(&path)]));
                ctx.request_repaint();
            });
        }
    }

    pub(super) fn project_menu(&mut self, button: &egui::Response) {
        let ctx = button.ctx.clone();
        if button.clicked() {
            egui::Popup::toggle_id(&ctx, project_menu_id());
            self.project_at = None;
            if project_menu_open(&ctx) {
                if !self.scripted {
                    self.take_projects(settings_on_disk().get("projects").map(String::as_str));
                }
                self.refresh_projects();
            }
        }
        if !project_menu_open(&ctx) {
            return;
        }
        let home = std::env::var("HOME").unwrap_or_default();
        let listed: Vec<Project> = self.projects.iter().filter(|p| !p.missing).cloned().collect();
        // The first row opens a folder. The projects follow.
        let rows = listed.len() + 1;
        let take = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let (down, up, enter) = (take(Key::ArrowDown), take(Key::ArrowUp), take(Key::Enter));
        if down || up {
            self.project_at = Some(match self.project_at {
                None => usize::from(rows > 1),
                Some(at) if down => (at + 1) % rows,
                Some(at) => (at + rows - 1) % rows,
            });
        }
        let at = self.project_at;
        let mut chosen = at.filter(|_| enter);
        let mut forget = None;
        // Set the height explicitly, or the menu keeps the height it had with fewer rows.
        let height = (listed.len() as f32 * (PROJECT_ROW + 1.0)).min(ctx.content_rect().height() * 0.75);
        egui::Popup::menu(button)
            .id(project_menu_id())
            .open_memory(None)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .gap(6.0)
            .width(PROJECT_MENU)
            .show(|ui| {
                ui.set_width(PROJECT_MENU);
                ui.spacing_mut().item_spacing.y = 1.0;
                if open_folder_row(ui, at == Some(0)).clicked() {
                    chosen = Some(0);
                }
                if listed.is_empty() {
                    return;
                }
                ui.add_space(3.0);
                ui.separator();
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new("Recent Projects").small().color(theme().dim));
                });
                ui.add_space(2.0);
                let list = egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height);
                list.show(ui, |ui| {
                    for (i, project) in listed.iter().enumerate() {
                        let here = self.root.as_ref() == Some(&project.path);
                        let (row, remove) = project_row(ui, project, &home, at == Some(i + 1), here);
                        if at == Some(i + 1) && (down || up) {
                            row.scroll_to_me(None);
                        }
                        if remove {
                            forget = Some(project.path.clone());
                        } else if row.clicked() {
                            chosen = Some(i + 1);
                        }
                    }
                });
            });
        if let Some(path) = forget {
            self.projects.retain(|p| p.path != path);
            self.save_soon = true;
            self.project_at = None;
        }
        let Some(i) = chosen else { return };
        egui::Popup::close_id(&ctx, project_menu_id());
        match i.checked_sub(1).and_then(|i| listed.get(i)) {
            None => {
                if let Some(dir) = rfd::FileDialog::new().set_title("Open Project").pick_folder() {
                    self.open_project(&dir, &ctx);
                }
            }
            Some(project) if self.root.as_ref() == Some(&project.path) => {}
            Some(project) => self.open_project(&project.path, &ctx),
        }
    }
}

/// One or two letters for a project: `JT` for JamTuner or jam-tuner.
pub(super) fn initials(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let starts = |i: usize| {
        let before = i.checked_sub(1).map(|b| chars[b]);
        chars[i].is_alphanumeric()
            && before.is_none_or(|b| !b.is_alphanumeric() || (b.is_lowercase() && chars[i].is_uppercase()))
    };
    (0..chars.len()).filter(|i| starts(*i)).take(2).flat_map(|i| chars[i].to_uppercase()).collect()
}

/// The open project's badge and name. The badge color is derived from the name, so it's always the
/// same.
pub(super) fn project_button(ui: &mut egui::Ui, name: &str, shown: &str, open: bool) -> egui::Response {
    let font = egui::FontId::new(egui::TextStyle::Body.resolve(ui.style()).size, egui::FontFamily::Proportional);
    let text = ui.painter().layout_no_wrap(shown.to_string(), font, theme().strong);
    let (pad, badge) = (6.0, if open { 20.0 } else { 0.0 });
    let gap = if open { 8.0 } else { 0.0 };
    let size = egui::vec2(pad * 2.0 + badge + gap + text.size().x + 16.0, TOOLBAR_ITEM);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() || project_menu_open(ui.ctx()) {
        ui.painter().rect_filled(rect, 6.0, theme().widget_hover);
    } else if !open {
        ui.painter().rect_filled(rect, 6.0, theme().widget);
    }
    if open {
        project_badge(ui.painter(), egui::pos2(rect.left() + pad + badge / 2.0, rect.center().y), name);
    }
    let at = egui::pos2(rect.left() + pad + badge + gap, rect.center().y - text.size().y / 2.0);
    ui.painter().galley(at, text, theme().strong);
    chevron(ui.painter(), egui::pos2(rect.right() - pad - 4.5, rect.center().y));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn project_badge(painter: &egui::Painter, centre: egui::Pos2, name: &str) {
    const COLOURS: [(u8, u8, u8); 6] =
        [(196, 98, 62), (58, 118, 196), (62, 138, 92), (138, 92, 184), (176, 76, 112), (40, 132, 142)];
    let sum = name.bytes().fold(0usize, |sum, b| sum.wrapping_mul(31).wrapping_add(b.into()));
    let (r, g, b) = COLOURS[sum % COLOURS.len()];
    painter.rect_filled(egui::Rect::from_center_size(centre, egui::Vec2::splat(20.0)), 5.0, Color32::from_rgb(r, g, b));
    painter.text(centre, Align2::CENTER_CENTER, initials(name), FontId::proportional(10.5), Color32::WHITE);
}

pub(super) fn project_menu_id() -> egui::Id {
    egui::Id::unique("project menu")
}

pub(super) fn project_menu_open(ctx: &egui::Context) -> bool {
    egui::Popup::is_id_open(ctx, project_menu_id())
}

pub(super) fn menu_row(ui: &mut egui::Ui, height: f32, lit: bool, name: &str) -> (egui::Rect, egui::Response) {
    let (rect, row) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::click());
    if lit || row.contains_pointer() {
        ui.painter().rect_filled(rect, 6.0, if lit { theme().selection } else { theme().widget_hover });
    }
    row.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, name));
    (rect, row)
}

pub(super) fn open_folder_row(ui: &mut egui::Ui, lit: bool) -> egui::Response {
    let (rect, row) = menu_row(ui, 36.0, lit, "Open…");
    let icon = egui::pos2(rect.left() + 20.0, rect.center().y);
    tree::paint_icon(ui.painter(), icon, tree::Icon::Folder, theme().icon_grey);
    let at = egui::pos2(rect.left() + 40.0, rect.center().y);
    ui.painter().text(at, Align2::LEFT_CENTER, "Open…", FontId::proportional(14.0), theme().strong);
    row
}

/// A project in the menu: badge, name, branch, and folder below. Returns true when it should be
/// removed from the list.
pub(super) fn project_row(
    ui: &mut egui::Ui,
    project: &Project,
    home: &str,
    lit: bool,
    here: bool,
) -> (egui::Response, bool) {
    let (rect, row) = menu_row(ui, PROJECT_ROW, lit, &project.name);
    if !ui.is_rect_visible(rect) {
        return (row, false);
    }
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    project_badge(&painter, egui::pos2(rect.left() + 20.0, rect.center().y), &project.name);
    let (left, right) = (rect.left() + 40.0, rect.right() - 30.0);
    let (first, second) = (rect.top() + 17.0, rect.top() + 36.0);
    let line = |text: &str, size: f32, color: Color32, width: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), FontId::proportional(size), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let put = |x: f32, y: f32, text: Arc<egui::Galley>| {
        let end = x + text.size().x;
        painter.galley(egui::pos2(x, y - text.size().y / 2.0), text, theme().strong);
        end
    };
    let end = put(left, first, line(&project.name, 14.0, theme().strong, (right - left) * 0.6));
    if !project.branch.is_empty() {
        paint_glyph(&painter, egui::pos2(end + 16.0, first), Glyph::Branch, theme().dim);
        put(end + 26.0, first, line(&project.branch, 12.5, theme().dim, right - end - 26.0));
    }
    // For a long path, the end is the useful part.
    let folder = projects::shown(&project.path, home);
    let fits = |text: &str| line(text, 12.0, theme().dim, f32::INFINITY).size().x <= right - left;
    put(left, second, line(&gitwin::shortened(&folder, fits), 12.0, theme().dim, right - left));

    let mark = egui::pos2(rect.right() - 16.0, rect.center().y);
    if here {
        let tick = [(-4.0, 0.0), (-1.0, 3.0), (4.5, -3.5)].map(|(x, y)| mark + egui::vec2(x, y));
        painter.add(egui::Shape::line(tick.to_vec(), egui::Stroke::new(1.6, theme().accent)));
        return (row, false);
    }
    if !row.contains_pointer() {
        return (row, false);
    }
    let button = egui::Rect::from_center_size(mark, egui::Vec2::splat(18.0));
    let remove = ui.interact(button, ui.scope_id().with(("forget", &project.path)), Sense::click());
    let color = if remove.hovered() { theme().strong } else { theme().dim };
    for (x, y) in [(3.5, 3.5), (3.5, -3.5)] {
        painter.line_segment([mark - egui::vec2(x, y), mark + egui::vec2(x, y)], egui::Stroke::new(1.3, color));
    }
    let gone = remove.on_hover_text("Remove from this list. The project itself is not touched.").clicked();
    (row, gone)
}

//! The toolbar, and the status bar.

use super::*;

pub(super) const TOOLBAR: f32 = 44.0;

pub(super) const TOOLBAR_ITEM: f32 = 28.0;

pub(super) const TOOLBAR_GROUPS: f32 = 24.0;

impl App {
    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui) {
        // The toolbar is the title bar: dragging an empty part moves the window, and
        // double-clicking it zooms.
        let bar = ui.interact(ui.max_rect(), ui.scope_id().with("title bar"), Sense::click_and_drag());
        if bar.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        } else if bar.double_clicked() {
            let filled = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!filled));
        }
        ui.spacing_mut().interact_size.y = TOOLBAR_ITEM;
        ui.spacing_mut().button_padding.x = 8.0;
        // No button borders until hovered.
        let idle = &mut ui.visuals_mut().widgets.inactive;
        (idle.weak_bg_fill, idle.bg_stroke) = (Color32::TRANSPARENT, egui::Stroke::NONE);
        // The labels share whatever width the buttons leave.
        let bar = ui.max_rect();
        let device = self.device_label();
        let name = if self.root.is_some() { self.project_name.clone() } else { "Open project…".to_string() };
        let test = self.test_command().filter(|_| self.run.is_none()).map(|line| {
            let file = self.tabs.get(self.active).map(|b| b.name.clone()).unwrap_or_default();
            let class = file.rsplit_once('.').map_or(file.as_str(), |(stem, _)| stem).to_string();
            (line, file, class)
        });
        let class = test.as_ref().map_or("", |(.., class)| class.as_str());
        let install = self.install_label(ui, f32::INFINITY);
        let wants = [&name, &self.branch, &device, &install, class].map(|text| text_width(ui, text));
        // Cap the longer labels so they don't take over a wide window.
        let wants = [wants[0], wants[1].min(240.0), wants[2], wants[3].min(320.0), wants[4].min(220.0)];
        let given = toolbar_shares(bar.width() - self.toolbar_fixed_width, wants);
        let install = self.install_label(ui, given[3]);
        let branch = cut(ui, &self.branch, given[1]);
        let (name_shown, device, class_shown) =
            (cut(ui, &name, given[0]), cut(ui, &device, given[2]), cut(ui, class, given[4]));
        let drawn = [&name_shown, &branch, &device, &install, &class_shown].map(|text| text_width(ui, text));
        ui.horizontal_centered(|ui| {
            ui.add_space(window_buttons(ui.ctx()));
            let folder = self.root.as_ref().map(|r| r.display().to_string());
            let about = folder.map_or(String::new(), |folder| format!("{folder}\n")) + "Click to go to another project";
            let button = project_button(ui, &name, &name_shown, self.root.is_some());
            self.project_menu(&button);
            if !project_menu_open(ui.ctx()) {
                button.on_hover_text(about);
            }
            if !self.branch.is_empty() {
                ui.add_space(TOOLBAR_GROUPS - 6.0);
                if self.mark_branch {
                    branch_mark(ui, &self.branch, &branch).on_hover_text(&self.branch);
                } else {
                    glyph(ui, Glyph::Branch, theme().dim);
                    ui.label(RichText::new(&branch).color(theme().dim)).on_hover_text(&self.branch);
                }
            }
            let left = ui.min_rect().right();

            let right = ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, Glyph::Settings).on_hover_text("Settings").clicked() {
                    self.show_settings = true;
                }
                if icon_button(ui, Glyph::Search).on_hover_text("Search everywhere (double ⇧)").clicked() {
                    self.open_palette(PaletteMode::All);
                }
                ui.add_space(TOOLBAR_GROUPS - 6.0);
                if let Some(run) = &self.run {
                    if action_button(ui, Glyph::Stop, theme().red, "Stop").on_hover_text("Stop").clicked() {
                        run.stop();
                    }
                    // Keep the hammer's space while a build runs.
                    let (place, _) = ui.allocate_exact_size(egui::Vec2::splat(TOOLBAR_ITEM), Sense::hover());
                    egui::Spinner::new().color(theme().icon_grey).paint_at(ui, place.shrink(7.0));
                } else {
                    let install = ui.add_enabled_ui(self.root.is_some(), |ui| {
                        action_button(ui, Glyph::Play, theme().green, "Install")
                            .on_hover_text("Build, install and start the app (Control+R)")
                            .clicked()
                    });
                    if install.inner {
                        self.start_run(ui.ctx());
                    }
                }
                // Build without installing: the same task with `assemble` instead of `install`.
                let build = android::gradle_args_of(&self.install_command)
                    .filter(|tasks| self.run.is_none() && self.root.is_some() && tasks.contains("install"))
                    .map(|_| self.install_command.replace("install", "assemble"));
                if let Some(tasks) = build {
                    if action_button(ui, Glyph::Hammer, theme().icon_grey, "Build")
                        .on_hover_text(format!("Build without installing\n{}", tasks.trim()))
                        .clicked()
                    {
                        // Keep the install command in the field.
                        let install = std::mem::replace(&mut self.install_command, tasks);
                        self.start_run(ui.ctx());
                        self.install_command = install;
                    }
                }
                self.install_menu(ui, install);
                ui.add_space(TOOLBAR_GROUPS - 14.0);
                // The device picker sits with Install, since that's where the app goes.
                self.device_menu(ui, &device);
                ui.add_space(-4.0);
                glyph(ui, Glyph::Phone, theme().icon_grey);
                // Only shown while a test file is open, and named after it, since it's not related
                // to the install task beside it.
                if let Some((line, file, class)) = &test {
                    ui.add_space(TOOLBAR_GROUPS - 6.0);
                    // Laid out right to left, so the menu ends up after the button.
                    self.tests_menu(ui, class);
                    // Button and menu look like one control.
                    ui.add_space(2.0 - ui.spacing().item_spacing.x);
                    let label = format!("▶ Test {}", class_shown);
                    if ui
                        .button(RichText::new(label.trim_end()).color(theme().green))
                        .on_hover_text(format!("Run the tests in {file} (Control+Shift+R)\n{line}"))
                        .clicked()
                    {
                        self.start_tests(ui.ctx());
                    }
                }
                ui.min_rect().left()
            });
            // Remember the width taken by everything but the labels, for the next frame. It changes
            // when a button appears or disappears. Keep a small gap.
            let free = right.inner - left - 16.0;
            let rest = bar.width() - drawn.iter().sum::<f32>() - free;
            if (rest - self.toolbar_fixed_width).abs() > 1.0 {
                self.toolbar_fixed_width = rest;
                ui.ctx().request_repaint();
            }
        });
    }

    /// The install label to fit `width`. When short on room, show the variant without its module or
    /// the rest of the command.
    pub(super) fn install_label(&self, ui: &egui::Ui, width: f32) -> String {
        let now = self.install_command.trim();
        if now.is_empty() {
            return "Install…".to_string();
        }
        let short = self.install_choices.iter().find(|c| c.command == now).map_or(now, |c| c.name.as_str());
        cut(ui, if text_width(ui, now) <= width + 0.5 { now } else { short }, width)
    }

    /// The install menu: every app of the project in each variant. Typing a command is under Edit…
    /// in Settings, so a stray key can't change it.
    pub(super) fn install_menu(&mut self, ui: &mut egui::Ui, shown: String) {
        let now = self.install_command.trim().to_string();
        let mut picked = None;
        let mut edit = false;
        let choices = &self.install_choices;
        let several = choices.iter().any(|c| c.app != choices[0].app);
        let menu = egui::ComboBox::from_id_salt("install")
            .width(0.0)
            .height(ui.ctx().content_rect().height() * 0.7)
            .wrap_mode(egui::TextWrapMode::Extend)
            .selected_text(shown);
        let menu = menu.icon(|ui, rect, _, _| chevron(ui.painter(), rect.center())).show_ui(ui, |ui| {
            ui.set_width(280.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            let mut app = None;
            // Add a typed command to the list so it shows as selected.
            if !now.is_empty() && !choices.iter().any(|c| c.command == now) {
                install_row(ui, &now, "", true);
            }
            for choice in choices {
                if several && app != Some(&choice.app) {
                    ui.add_space(if app.is_some() { 6.0 } else { 0.0 });
                    ui.label(RichText::new(&choice.app).color(theme().dim).small());
                    app = Some(&choice.app);
                }
                let note = if choice.unsigned { "no signing found" } else { "" };
                let row = install_row(ui, &choice.name, note, choice.command == now);
                if row.on_hover_text(&choice.command).clicked() {
                    picked = Some(choice.command.clone());
                }
            }
            ui.separator();
            edit =
                install_row(ui, "Edit…", "", false).on_hover_text("Type a command of your own, in Settings").clicked();
        });
        if std::mem::take(&mut self.demo_installs) {
            egui::Popup::open_id(ui.ctx(), menu.response.id.with("popup"));
        }
        menu.response.on_hover_text(format!("What Install runs\n{now}"));
        if let Some(command) = picked {
            self.install_command = command;
        }
        if edit {
            self.show_settings = true;
            self.edit_install = true;
            self.settings_completion = false;
        }
    }

    pub(super) fn tests_menu(&mut self, ui: &mut egui::Ui, class: &str) {
        let (Some(root), Some(path)) = (self.root.clone(), self.tabs.get(self.active).map(|b| b.path.clone())) else {
            return;
        };
        let mut run: Option<Option<PathBuf>> = None;
        ui.menu_button(RichText::new("⏷").color(theme().green), |ui| {
            if ui.add(egui::Button::new(format!("Tests in {class}")).shortcut_text("Control+Shift+R")).clicked() {
                run = Some(None);
                ui.close();
            }
            let template = match testrun::kind(&self.rel(&path)) {
                Some(testrun::Kind::Instrumented) => &self.android_test_cmd,
                _ => &self.test_cmd,
            };
            for (label, dir) in testrun::wider(&root, &path) {
                // A command without a class runs as is.
                let Some((line, _)) = testrun::folder_command(template, &root, &dir) else { continue };
                if ui.button(label).on_hover_text(self.with_known_tasks(line)).clicked() {
                    run = Some(Some(dir));
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text("Run more tests: the package's, or all of the module's");
        match run {
            Some(None) => self.start_tests(ui.ctx()),
            Some(Some(dir)) => self.start_tests_in(&dir, ui.ctx()),
            None => {}
        }
    }

    pub(super) fn device_label(&self) -> String {
        let selected = self.serial.as_ref().and_then(|s| self.devices.iter().find(|d| &d.serial == s));
        selected.map_or("No device".to_string(), Device::label)
    }

    pub(super) fn device_menu(&mut self, ui: &mut egui::Ui, selected: &str) {
        let mut start: Option<String> = None;
        let menu = egui::ComboBox::from_id_salt("device")
            .width(0.0)
            .wrap_mode(egui::TextWrapMode::Extend)
            .selected_text(selected);
        let shown = menu.icon(|ui, rect, _, _| chevron(ui.painter(), rect.center())).show_ui(ui, |ui| {
            if self.sdk.is_none() {
                ui.label("Android SDK not found");
                return;
            }
            if self.devices.is_empty() {
                ui.label(RichText::new("No connected devices").color(theme().dim));
            }
            for d in &self.devices {
                let label = format!("{}   {}", d.label(), d.serial);
                ui.selectable_value(&mut self.serial, Some(d.serial.clone()), label);
            }
            let stopped: Vec<&String> =
                self.avds.iter().filter(|a| !self.devices.iter().any(|d| d.avd.as_ref() == Some(a))).collect();
            ui.separator();
            ui.label(RichText::new("Start emulator").color(theme().dim).small());
            for avd in &stopped {
                if ui.button(format!("▶ {}", avd.replace('_', " "))).clicked() {
                    start = Some((*avd).clone());
                }
            }
            if stopped.is_empty() {
                // Explain an empty list instead of hiding the section.
                let why = if self.avds.is_empty() {
                    "No emulators yet. Create one in Android Studio's Device Manager."
                } else {
                    "Every emulator is already running"
                };
                ui.label(RichText::new(why).color(theme().dim));
            }
        });
        let open = shown.inner.is_some();
        if open && !self.device_menu_open {
            // Check devices now instead of using a list up to half a minute old.
            self.device_watch.ask();
        }
        self.device_menu_open = open;
        if let (Some(avd), Some(sdk)) = (start, &self.sdk) {
            let line = match sdk.start_avd(&avd) {
                Ok(()) => {
                    self.emulator_started = Some(Instant::now());
                    format!("Starting emulator {avd}… it appears in the device menu once it has booted.")
                }
                Err(e) => format!("could not start emulator {avd}: {e}"),
            };
            self.push_log(line);
            self.show_tool(BottomTab::Build);
        }
    }

    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(6.0);
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(8.0);
                let about = ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("{APP_NAME} {APP_VERSION}")).color(theme().dim).small(),
                        )
                        .frame(false),
                    )
                    .on_hover_text("About");
                if about.clicked() {
                    self.show_about = true;
                }
                ui.separator();
                ui.label(RichText::new(&self.index_status).color(theme().dim).small());
                if let Some(busy) = &self.nav_busy {
                    ui.separator();
                    ui.label(RichText::new(busy).color(theme().dim).small());
                    ui.spinner();
                }
                if let Some(buf) = self.tabs.get(self.active) {
                    ui.separator();
                    ui.label(
                        RichText::new(format!("{}:{}", buf.cursor.line, buf.cursor.column)).color(theme().dim).small(),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(format!("{} pt", (self.code_size * 2.0).round() / 2.0))
                            .color(theme().dim)
                            .small(),
                    )
                    .on_hover_text("Code size: ⌘ + scroll wheel over the editor");
                }
                // The path gets the rest of the width. For a long path, the end is the useful part.
                if let Some(buf) = self.tabs.get(self.active) {
                    let width = ui.available_width() - 24.0;
                    let font = egui::TextStyle::Small.resolve(ui.style());
                    let steps = |path: &str| path.replace('/', "  ›  ");
                    let wide =
                        |path: &str| ui.painter().layout_no_wrap(steps(path), font.clone(), theme().dim).size().x;
                    let shown = gitwin::shortened(&buf.rel, |path| wide(path) <= width);
                    if wide(&shown) <= width {
                        ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                            ui.add_space(6.0);
                            ui.label(RichText::new(steps(&shown)).color(theme().dim).small()).on_hover_text(&buf.rel);
                        });
                    }
                }
            });
        });
    }
}

/// An icon button, with no background until hovered.
pub(super) fn icon_button(ui: &mut egui::Ui, glyph: Glyph) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(TOOLBAR_ITEM), egui::Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 6.0, theme().widget_hover);
    }
    let color = if response.hovered() { theme().strong } else { theme().icon_grey };
    paint_glyph(ui.painter(), rect.center(), glyph, color);
    response
}

pub(super) fn action_button(ui: &mut egui::Ui, glyph: Glyph, color: Color32, name: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(TOOLBAR_ITEM), egui::Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 6.0, theme().widget_hover);
    }
    paint_glyph(ui.painter(), rect.center(), glyph, if ui.is_enabled() { color } else { theme().dim });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    response
}

/// Width the window buttons take at the left of the toolbar. Zero in full screen, where macOS hides
/// them.
pub(super) fn window_buttons(ctx: &egui::Context) -> f32 {
    let hidden = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
    if cfg!(target_os = "macos") && !hidden {
        86.0 / ctx.zoom_factor()
    } else {
        0.0
    }
}

/// Splits the width left for the toolbar labels: project, branch, device, install task and test
/// class. Labels that say least when cut shrink first.
pub(super) fn toolbar_shares(left: f32, wants: [f32; 5]) -> [f32; 5] {
    const NAME: usize = 0;
    const BRANCH: usize = 1;
    const DEVICE: usize = 2;
    const INSTALL: usize = 3;
    const CLASS: usize = 4;
    let steps = [
        (CLASS, 60.0),
        (INSTALL, 110.0),
        (DEVICE, 70.0),
        (BRANCH, 70.0),
        (CLASS, 0.0),
        (NAME, 80.0),
        (DEVICE, 0.0),
        (BRANCH, 0.0),
        (INSTALL, 50.0),
        (NAME, 0.0),
        (INSTALL, 0.0),
    ];
    let mut given = wants;
    for (which, least) in steps {
        let over = given.iter().sum::<f32>() - left;
        given[which] -= over.min(given[which] - least).max(0.0);
    }
    given
}

pub(super) fn branch_mark(ui: &mut egui::Ui, branch: &str, shown: &str) -> egui::Response {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let text = ui.painter().layout_no_wrap(shown.to_string(), font, Color32::WHITE);
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(text.size().x + if text.is_empty() { 28.0 } else { 34.0 }, 22.0),
        Sense::hover(),
    );
    let (r, g, b) = badge::colour(branch);
    ui.painter().rect_filled(rect, 6.0, Color32::from_rgb(r, g, b));
    paint_glyph(ui.painter(), egui::pos2(rect.left() + 14.0, rect.center().y), Glyph::Branch, Color32::WHITE);
    ui.painter().galley(egui::pos2(rect.left() + 25.0, rect.center().y - text.size().y / 2.0), text, Color32::WHITE);
    resp
}

pub(super) fn install_row(ui: &mut egui::Ui, name: &str, note: &str, here: bool) -> egui::Response {
    let (rect, row) = menu_row(ui, 28.0, false, name);
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let y = rect.center().y;
    if here {
        let mark = egui::pos2(rect.left() + 14.0, y);
        let tick = [(-4.0, 0.0), (-1.0, 3.0), (4.5, -3.5)].map(|(x, y)| mark + egui::vec2(x, y));
        painter.add(egui::Shape::line(tick.to_vec(), egui::Stroke::new(1.6, theme().accent)));
    }
    let color = if note.is_empty() { theme().strong } else { theme().dim };
    painter.text(egui::pos2(rect.left() + 28.0, y), Align2::LEFT_CENTER, name, FontId::proportional(13.5), color);
    let at = egui::pos2(rect.right() - 8.0, y);
    painter.text(at, Align2::RIGHT_CENTER, note, FontId::proportional(11.5), theme().dim);
    row
}

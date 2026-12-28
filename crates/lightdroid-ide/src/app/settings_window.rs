//! The Settings and About windows.

use super::*;

impl App {
    pub(super) fn settings_ui(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let modal = dialog_box("settings").show(ctx, |ui| {
            ui.set_width(640.0);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            ui.label(RichText::new("Settings").size(18.0).strong());
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.settings_completion, false, "General");
                ui.selectable_value(&mut self.settings_completion, true, "Completion");
            });
            let help = |ui: &mut egui::Ui, text: &str| {
                ui.add_space(2.0);
                ui.label(RichText::new(text).color(theme().dim).small());
            };
            // The title and buttons stay put. The rest scrolls when the window is too short.
            let tall = (ui.ctx().content_rect().height() - 200.0).max(200.0);
            ui.add_space(4.0);
            egui::ScrollArea::vertical().id_salt("settings").max_height(tall).auto_shrink([false, true]).show(
                ui,
                |ui| {
                    ui.set_width(ui.available_width() - 14.0);
                    if !self.settings_completion {
                        section(ui, "Theme");
                        ui.horizontal(|ui| {
                            for t in theme::ALL {
                                if ui.selectable_label(theme::key() == t.key, t.name).clicked() {
                                    theme::select(t.key, ctx);
                                    setup_fonts(ctx, &self.review_theme);
                                }
                            }
                        });
                        // Color schemes imported from JetBrains IDEs.
                        let themes = themes_dir();
                        for t in theme::custom() {
                            ui.horizontal(|ui| {
                                if ui.selectable_label(theme::key() == t.key, t.name).clicked() {
                                    theme::select(t.key, ctx);
                                    setup_fonts(ctx, &self.review_theme);
                                }
                                if ui
                                    .small_button("Remove")
                                    .on_hover_text("Forget this imported colour scheme")
                                    .clicked()
                                {
                                    theme::remove(&themes, t.key, ctx);
                                    setup_fonts(ctx, &self.review_theme);
                                }
                            });
                        }
                        let mut import = None;
                        ui.horizontal(|ui| {
                            ui.menu_button("Import Colour Scheme…", |ui| {
                                for (name, file) in theme::schemes_in_ides() {
                                    if ui.button(name).on_hover_text(file.to_string_lossy()).clicked() {
                                        import = Some(file);
                                        ui.close();
                                    }
                                }
                                ui.separator();
                                if ui.button("From a File…").clicked() {
                                    import = rfd::FileDialog::new().add_filter("Colour scheme", &["icls"]).pick_file();
                                    ui.close();
                                }
                            });
                            ui.label(RichText::new(&self.theme_note).color(theme().red).small());
                        });
                        if let Some(file) = import {
                            match theme::import(&themes, &file) {
                                Ok(key) => {
                                    theme::select(key, ctx);
                                    setup_fonts(ctx, &self.review_theme);
                                    self.theme_note.clear();
                                }
                                Err(why) => self.theme_note = why,
                            }
                        }
                        help(
                ui,
                "An .icls editor colour scheme from Android Studio or IntelliJ IDEA: its colours, font and line \
                 spacing for the code. What is around the code stays IDE Dark or IDE Light.",
            );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label("Reviews");
                            theme::picker(ui, "Same as Editor", &mut self.review_theme);
                        });
                        help(ui, "The theme of the Changes and History window, and of comparing a file with a branch.");
                        section(ui, "Install");
                        let field = ui.add(setting_field(&mut self.install_command).hint_text(":app:installDebug"));
                        if std::mem::take(&mut self.edit_install) {
                            field.request_focus();
                            field.scroll_to_me(Some(egui::Align::Center));
                        }
                        help(
                            ui,
                            "Gradle tasks are run with the project's ./gradlew and the app is started afterwards. \
                 Anything else is run as a whole command, for example:  bazel mobile-install //app:app --start_app",
                        );
                        section(ui, "Windows");
                        ui.checkbox(&mut self.mark_branch, "Show the branch on the Dock icon");
                        help(
                            ui,
                            "A colour and a short name for the branch, on the icon and in the toolbar. It tells the \
                 windows apart when several clones or worktrees of a project are open.",
                        );
                        section(ui, "Tests");
                        ui.checkbox(&mut self.tests_enabled, "Show the Test button when a test file is open");
                        ui.add_space(8.0);
                        ui.add_enabled_ui(self.tests_enabled, |ui| {
                            for (label, value) in [
                                ("Unit tests", &mut self.test_cmd),
                                ("Tests on a device (androidTest)", &mut self.android_test_cmd),
                            ] {
                                ui.label(RichText::new(label).color(theme().dim).small());
                                ui.add(setting_field(value));
                                ui.add_space(8.0);
                            }
                        });
                        help(
                ui,
                "{module} is the Gradle path of the file's module (:feature:login), {test} its unit test task, \
                 {class} the test class with its package, {dir} the module folder and {file} the file. \
                 For Bazel, something like:  bazel test //{dir}:all",
            );
                    } else {
                        section(ui, "Suggestions (experimental)");
                        let mut suggests = complete::ENABLED.load(std::sync::atomic::Ordering::Relaxed);
                        if ui.checkbox(&mut suggests, "Suggest names while typing").changed() {
                            complete::ENABLED.store(suggests, std::sync::atomic::Ordering::Relaxed);
                        }
                        help(
                        ui,
                        "Names from the file, keywords and the project's classes and top-level functions, with their \
                 import, then those of common libraries in Kotlin. There is no compiler behind it: after a dot \
                 it offers a library type's members when the file shows the type, and otherwise the names \
                 this file already uses after a dot.",
                    );
                        if ui.checkbox(&mut self.library_detect, "Library names").changed() {
                            self.detect_library_versions();
                        }
                        help(
                ui,
                "The names of the libraries below and the Android SDK, at the versions the Gradle or Bazel \
                 files name, and a mark on a name newer than the minSdk with the API level it needs (API 26+). \
                 The versions are a guess from the files, not the build; pick one below when it is wrong, or \
                 None for a library you don't want.",
            );
                        section(ui, "Library versions");
                        let mut changed = false;
                        ui.add_enabled_ui(self.library_detect, |ui| {
                            egui::Grid::new("library_versions").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                                for family in library::pack().families() {
                                    let found = self
                                        .library_found
                                        .iter()
                                        .find(|(f, _)| *f == family.id)
                                        .map(|(_, v)| v.clone());
                                    let at = self.library_set.iter().position(|(f, _)| f == family.id);
                                    let mut choice = at.map(|i| self.library_set[i].1.clone());
                                    let min_sdk = self.library_found.iter().find(|(f, _)| *f == versions::MIN_SDK);
                                    let found = match (found, min_sdk) {
                                        (Some(v), Some((_, min))) if family.id == "android" => {
                                            Some(format!("{v}, minSdk {min}"))
                                        }
                                        (found, _) => found,
                                    };
                                    let project = match &found {
                                        Some(v) => format!("From the project ({v})"),
                                        None if self.library_detect => {
                                            "From the project (not found: newest)".to_string()
                                        }
                                        None => "None (library names are off)".to_string(),
                                    };
                                    ui.add(egui::Label::new(family.shown).wrap_mode(egui::TextWrapMode::Extend));
                                    let shown = match &choice {
                                        Some(v) if v == library::NONE => "None".to_string(),
                                        Some(v) => v.clone(),
                                        None => project.clone(),
                                    };
                                    egui::ComboBox::from_id_salt(family.id).selected_text(shown).width(300.0).show_ui(
                                        ui,
                                        |ui| {
                                            changed |= ui.selectable_value(&mut choice, None, project).changed();
                                            for v in family.versions.iter().rev() {
                                                changed |=
                                                    ui.selectable_value(&mut choice, Some(v.to_string()), *v).changed();
                                            }
                                            ui.separator();
                                            let none = Some(library::NONE.to_string());
                                            changed |= ui
                                                .selectable_value(&mut choice, none, "None: offer no names")
                                                .changed();
                                        },
                                    );
                                    ui.end_row();
                                    match (at, choice) {
                                        (Some(i), Some(v)) => self.library_set[i].1 = v,
                                        (Some(i), None) => {
                                            self.library_set.remove(i);
                                        }
                                        (None, Some(v)) => self.library_set.push((family.id.to_string(), v)),
                                        (None, None) => {}
                                    }
                                }
                            });
                        });
                        if changed {
                            self.apply_library_versions();
                        }
                        help(
                            ui,
                            "Which version's names Kotlin completion offers. From the project reads the versions in \
                 gradle/*.versions.toml and the build scripts at the top and one folder down, a Compose BOM \
                 included, or for Bazel MODULE.bazel, WORKSPACE, .bzl files and maven_install.json, when the \
                 folder is opened; for the Android SDK, the compileSdk or api_level. A version between two of \
                 these counts as the older one.",
                        );
                    }
                },
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if !self.settings_completion && ui.button("Project defaults").clicked() {
                    self.install_command = self.install_guess.clone();
                    self.test_cmd = testrun::UNIT.to_string();
                    self.android_test_cmd = testrun::INSTRUMENTED.to_string();
                }
                ui.button("Close").clicked()
            })
            .inner
        });
        if modal.inner || modal.should_close() {
            self.show_settings = false;
        }
    }

    pub(super) fn about_ui(&mut self, ctx: &egui::Context) {
        if !self.show_about {
            return;
        }
        let modal = dialog_box("about").show(ctx, |ui| {
            ui.set_width(560.0);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            ui.add_space(6.0);
            ui.label(RichText::new(APP_NAME).size(22.0).strong());
            ui.label(RichText::new(format!("Version {APP_VERSION}")).color(theme().dim));
            ui.add_space(10.0);
            ui.label(
                "A small, fast editor for Android projects: project tree, code \
                 navigation, search, and build, install and run on a device or emulator.",
            );
            ui.add_space(10.0);
            ui.label(RichText::new("Why use it").strong());
            ui.add_space(2.0);
            for point in [
                "It reads the source files directly, so there is no Gradle sync, no Bazel \
                 query and no build to wait for before you can navigate.",
                "Indexing takes seconds, even on thousands of files, and only changed \
                 files are read again.",
                "Go to declaration, find usages, find implementations and search work \
                 the same whatever builds the project: Gradle, Bazel, Buck or nothing.",
                "It stays light: one native window, no background daemons.",
            ] {
                ui.label(format!("•  {point}"));
                ui.add_space(2.0);
            }
            ui.add_space(2.0);
            ui.label(
                RichText::new(
                    "The trade-off: names are matched from the text, without type inference, \
                     and the Install button currently drives the Gradle wrapper.",
                )
                .color(theme().dim)
                .small(),
            );
            ui.add_space(10.0);
            ui.label(RichText::new("Private and local").strong());
            ui.add_space(2.0);
            for point in [
                "Everything stays on this computer. The app has no network code: no \
                 account, no telemetry, no update checks, and your code is never uploaded.",
                "It reads the project you open and writes only your edits, its index in \
                 the project's .lightdroid folder (hidden from git, safe to delete) and its \
                 window settings.",
                "The only other programs it starts are the project's Gradle wrapper or your \
                 test command when you press Install or Test, adb and the emulator from the \
                 Android SDK, and git to read the committed version of a file you open. \
                 Those use the network as they normally do.",
                "It also starts Finder, Terminal or Android Studio when you choose one \
                 under Open In. It never opens a browser: a web link clicked in a Markdown \
                 file is copied instead.",
            ] {
                ui.label(format!("•  {point}"));
                ui.add_space(2.0);
            }
            ui.add_space(8.0);
            egui::Grid::new("about-facts").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                let mut fact = |name: &str, value: String| {
                    ui.add(egui::Label::new(RichText::new(name).color(theme().dim)).extend());
                    ui.label(value);
                    ui.end_row();
                };
                fact("Built for", format!("{} {}", std::env::consts::OS, std::env::consts::ARCH));
                if let Some(jdk) = android::gradle_java_home() {
                    fact("Gradle JDK", jdk.display().to_string());
                }
                fact("Commands", "lightdroid-ide (this window), lightdroid (command line)".to_string());
                fact("Source", "Open source: every line can be read and built locally".to_string());
                fact("License", "Apache 2.0".to_string());
            });
            ui.add_space(8.0);
            ui.label(RichText::new("Copyright © 2026 Fran Aguilera").color(theme().dim).small());
            ui.label(
                RichText::new("Not affiliated with Google. Android is a trademark of Google LLC.")
                    .color(theme().dim)
                    .small(),
            );
            ui.add_space(10.0);
            ui.vertical_centered(|ui| ui.button("Close").clicked()).inner
        });
        if modal.inner || modal.should_close() {
            self.show_about = false;
        }
    }
}

pub(super) fn setting_field(text: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text)
        .desired_width(f32::INFINITY)
        .margin(egui::Margin::symmetric(8, 6))
        .font(egui::TextStyle::Monospace)
}

/// A form section heading, with a line after it.
pub(super) fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(18.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).strong());
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().hline(rect.x_range(), rect.center().y, egui::Stroke::new(1.0, theme().line));
    });
    ui.add_space(8.0);
}

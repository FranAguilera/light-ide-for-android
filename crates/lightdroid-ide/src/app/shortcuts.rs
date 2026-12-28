//! Keyboard shortcuts and the menu bar.

use super::*;

pub(super) const TEXT_SIZES: std::ops::RangeInclusive<f32> = 8.0..=40.0;

pub(super) const MODIFIER_KEYS: [Key; 8] = [
    Key::ShiftLeft,
    Key::ShiftRight,
    Key::ControlLeft,
    Key::ControlRight,
    Key::AltLeft,
    Key::AltRight,
    Key::SuperLeft,
    Key::SuperRight,
];

impl App {
    pub(super) fn menu_action(&mut self, id: &str, ctx: &egui::Context) {
        // An open dialog has to be answered first.
        if self.dialog.is_some() || self.rename.is_some() {
            return;
        }
        // Close any open search.
        self.palette = None;
        if self.files_search.take().is_some() {
            self.live_search.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let word = self.tabs.get(self.active).and_then(|b| word_at(&b.text, b.cursor.index));
        let open_file = !self.tabs.is_empty();
        match id {
            "new" => self.ask_new(),
            "save_all" => {
                self.save_all();
                self.start_index(ctx);
            }
            "reload" => self.tree_action(TreeAction::Reload, ctx),
            "close_tab" => self.close_tab(self.active, ctx),
            "cut" => ctx.send_viewport_cmd(egui::ViewportCommand::RequestCut),
            "copy" => ctx.send_viewport_cmd(egui::ViewportCommand::RequestCopy),
            "paste" => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
            "find" | "replace" if open_file => {
                let old = self.find.take().unwrap_or_default();
                let replace = (id == "replace").then(|| old.replace.unwrap_or_default());
                self.find = Some(FindBar { query: old.query, opts: old.opts, replace, focus: true, count: None });
            }
            "find_in_files" => self.open_files_search(ctx, false, None),
            "replace_in_files" => self.open_files_search(ctx, true, None),
            "usages" => self.navigate_to(word.map(Nav::Usages)),
            "declaration" => self.navigate_to(word.map(Nav::Definition)),
            "implementations" => self.navigate_to(word.map(Nav::Implementations)),
            "test" => self.go_to_test(),
            "rename" => {
                if let Some(word) = word {
                    self.ask_rename(word);
                }
            }
            "tool_project" => self.show_project = !self.show_project,
            "tool_find" => self.toggle_find(ctx),
            "tool_build" => self.toggle_tool(BottomTab::Build),
            "tool_logcat" => self.toggle_tool(BottomTab::Logcat),
            "recent" => self.open_palette(PaletteMode::Recent),
            "structure" if open_file => self.open_palette(PaletteMode::Structure),
            "everywhere" => self.open_palette(PaletteMode::All),
            "class" => self.open_palette(PaletteMode::Symbols),
            "file" => self.open_palette(PaletteMode::Files),
            "line" if open_file => self.open_palette(PaletteMode::Line),
            "back" => self.go_back(),
            "forward" => self.go_forward(),
            "comment" => self.edit_line(LineOp::Comment),
            "reformat" => self.reformat_code(),
            "implement" => self.ask_members(false),
            "override" => self.ask_members(true),
            "index" if !self.indexing && self.root.is_some() => self.start_index(ctx),
            "build" => {
                let tasks = android::gradle_args_of(&self.install_command)
                    .filter(|tasks| self.run.is_none() && self.root.is_some() && tasks.contains("install"))
                    .map(|_| self.install_command.replace("install", "assemble"));
                if let Some(tasks) = tasks {
                    // Keep the install command in the field.
                    let install = std::mem::replace(&mut self.install_command, tasks);
                    self.start_run(ctx);
                    self.install_command = install;
                }
            }
            "run" if self.run.is_none() && self.root.is_some() => self.start_run(ctx),
            "tests" if self.run.is_none() => self.start_tests(ctx),
            "stop" => {
                if let Some(run) = &self.run {
                    run.stop();
                }
            }
            "compare" if open_file => self.pick_branch(),
            "compare_project" => self.pick_project_branch(),
            "git_window" | "tool_git" => self.open_git(ctx),
            _ => {}
        }
    }

    pub(super) fn shortcuts(&mut self, ctx: &egui::Context) {
        if let Some(pointing) = ctx.input(|i| pointed_last(&i.events)) {
            self.pointer_moved_last = pointing;
            self.last_click_in_tree &= pointing;
        }
        // Check combinations with more modifiers first, because ⌘O also matches ⌘⇧O.
        let hit = |mods: Modifiers, key: Key| {
            ctx.input_mut(|i| {
                let hit = i.consume_key(mods, key);
                if hit && mods.alt {
                    // On macOS ⌥ plus a letter also types a symbol, so drop that.
                    i.events.retain(|e| !matches!(e, egui::Event::Text(_)));
                }
                hit
            })
        };
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let cmd_alt = Modifiers::COMMAND | Modifiers::ALT;
        let word = self.tabs.get(self.active).and_then(|b| word_at(&b.text, b.cursor.index));

        // Navigation.
        if hit(cmd_alt, Key::B) {
            if let Some(w) = word {
                self.navigate(Nav::Implementations(w));
            }
        } else if hit(cmd, Key::B) {
            if let Some(w) = word {
                self.navigate(Nav::Definition(w));
            }
        } else if hit(Modifiers::SHIFT, Key::F6) {
            if let Some(word) = self.tabs.get(self.active).and_then(|b| word_at(&b.text, b.cursor.index)) {
                self.ask_rename(word);
            }
        } else if hit(Modifiers::ALT, Key::F7) {
            if let Some(w) = word {
                self.navigate(Nav::Usages(w));
            }
        }

        if hit(cmd_shift, Key::T) {
            self.go_to_test();
        }

        if hit(cmd, Key::N) {
            self.ask_new();
        }

        // Search.
        if hit(cmd_shift, Key::O) {
            self.open_palette(PaletteMode::Files);
        } else if hit(cmd, Key::O) {
            self.open_palette(PaletteMode::Symbols);
        }
        if hit(cmd_shift, Key::F) {
            self.open_files_search(ctx, false, None);
        } else if hit(cmd_shift, Key::R) {
            self.open_files_search(ctx, true, None);
        } else if hit(cmd, Key::F) || hit(cmd, Key::R) {
            // ⌘F opens find, ⌘R opens find and replace: the same bar with an extra row.
            let replacing = ctx.input(|i| i.key_down(Key::R));
            if !self.tabs.is_empty() {
                let old = self.find.take().unwrap_or_default();
                let replace = replacing.then(|| old.replace.unwrap_or_default());
                self.find = Some(FindBar { query: old.query, opts: old.opts, replace, focus: true, count: None });
            }
        }
        if hit(cmd, Key::E) {
            self.open_palette(PaletteMode::Recent);
        }
        // ⌘⌥L like Android Studio, and ⌘⇧L. Checked before ⌘L, which also matches them.
        if hit(cmd_alt, Key::L) || hit(cmd_shift, Key::L) {
            self.reformat_code();
        }
        // Same keys as Android Studio.
        if hit(Modifiers::CTRL, Key::I) {
            self.ask_members(false);
        } else if hit(Modifiers::CTRL, Key::O) {
            self.ask_members(true);
        }
        if hit(cmd, Key::L) && !self.tabs.is_empty() {
            self.open_palette(PaletteMode::Line);
        }
        if hit(cmd, Key::F12) && !self.tabs.is_empty() {
            self.open_palette(PaletteMode::Structure);
        }

        // Moving around.
        if hit(cmd_shift, Key::OpenBracket) || hit(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab) {
            self.switch_tab(-1);
        } else if hit(cmd_shift, Key::CloseBracket) || hit(Modifiers::CTRL, Key::Tab) {
            self.switch_tab(1);
        } else if hit(cmd, Key::OpenBracket) || hit(cmd_alt, Key::ArrowLeft) {
            self.go_back();
        } else if hit(cmd, Key::CloseBracket) || hit(cmd_alt, Key::ArrowRight) {
            self.go_forward();
        }

        // Tool windows.
        if hit(cmd, Key::Num1) {
            self.show_project = !self.show_project;
        }
        if hit(cmd, Key::Num3) {
            self.toggle_find(ctx);
        }
        if hit(cmd, Key::Num4) {
            self.toggle_tool(BottomTab::Build);
        }
        if hit(cmd, Key::Num6) {
            self.toggle_tool(BottomTab::Logcat);
        }
        let typing = ctx.memory(|m| m.focused()).is_some_and(|id| self.tabs.iter().any(|b| b.id == id));
        let panel = self.last_click_in_panel && self.show_bottom && !typing;
        text_keys(ctx, if panel { &mut self.panel_size } else { &mut self.code_size });
        if hit(cmd, Key::Num0) {
            if self.git.is_some() {
                self.git = None;
            } else {
                self.open_git(ctx);
            }
        }
        if hit(Modifiers::SHIFT, Key::Escape) {
            self.show_bottom = false;
        }

        // Run.
        if hit(Modifiers::CTRL | Modifiers::SHIFT, Key::R) {
            self.start_tests(ctx);
        } else if hit(Modifiers::CTRL, Key::R) || hit(Modifiers::SHIFT, Key::F10) {
            self.start_run(ctx);
        }
        if hit(cmd, Key::F2) {
            if let Some(run) = &self.run {
                run.stop();
            }
        }

        // Files and editing.
        if hit(cmd, Key::S) {
            self.save_active(ctx);
        }
        if hit(cmd, Key::W) {
            self.close_tab(self.active, ctx);
        }
        if hit(cmd, Key::Slash) {
            self.edit_line(LineOp::Comment);
        }
        if hit(cmd, Key::D) {
            self.edit_line(LineOp::Duplicate);
        }
        if hit(cmd, Key::Backspace) {
            match self.tree_target() {
                Some(Some(path)) => self.ask_delete(path),
                Some(None) => {}
                None => self.edit_line(LineOp::Delete),
            }
        }

        // Shift pressed twice with nothing in between: Search Everywhere.
        let events = ctx.input(|i| i.events.clone());
        let open = double_shift(&events, &mut self.shift_was_down, &mut self.last_shift_tap);
        if open {
            self.open_palette(PaletteMode::All);
        }
    }
}

/// ⌘ + scroll wheel, or a pinch, over `area` changes the text size.
pub(crate) fn pinch_text(ui: &egui::Ui, area: egui::Rect, size: &mut f32) {
    let zoom = ui.input(|i| i.zoom_delta());
    if (zoom - 1.0).abs() > 0.001 && ui.rect_contains_pointer(area) {
        *size = (*size * zoom).clamp(*TEXT_SIZES.start(), *TEXT_SIZES.end());
    }
}

/// Whether the mouse was used after the last key press. `None` when neither was. ⌘ shortcuts don't
/// count, since they're what this is checked for.
pub(super) fn pointed_last(events: &[egui::Event]) -> Option<bool> {
    events.iter().rev().find_map(|e| match e {
        egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. } => Some(true),
        egui::Event::Text(_) | egui::Event::Paste(_) => Some(false),
        // The ⌘ key arrives on its own first.
        egui::Event::Key { key, .. } if MODIFIER_KEYS.contains(key) => None,
        egui::Event::Key { pressed: true, modifiers, .. } if !modifiers.command => Some(false),
        _ => None,
    })
}

/// Updates whether the last click was inside `area`.
pub(super) fn clicked_in(ui: &egui::Ui, area: egui::Rect, last: &mut bool) {
    if ui.input(|i| i.pointer.any_pressed()) {
        *last = ui.rect_contains_pointer(area);
    }
}

pub(crate) fn text_keys(ctx: &egui::Context, size: &mut f32) {
    let by = ctx.input_mut(|i| {
        let up = i.consume_key(Modifiers::COMMAND, Key::Plus) || i.consume_key(Modifiers::COMMAND, Key::Equals);
        f32::from(up) - f32::from(i.consume_key(Modifiers::COMMAND, Key::Minus))
    });
    if by != 0.0 {
        *size = (size.round() + by).clamp(*TEXT_SIZES.start(), *TEXT_SIZES.end());
    }
}

/// Whether these events complete a double tap of Shift. Read from the events instead of the key
/// state, because a quick tap can go down and up between two frames. Any other key in between
/// cancels it. Shift itself also arrives as a key press, which doesn't.
pub(super) fn double_shift(events: &[egui::Event], was_down: &mut bool, last_tap: &mut Option<Instant>) -> bool {
    let mut hit = false;
    for event in events {
        match event {
            egui::Event::ModifiersChanged(mods) => {
                if mods.shift && !*was_down {
                    match *last_tap {
                        _ if !mods.shift_only() => *last_tap = None,
                        Some(t) if t.elapsed().as_millis() < 500 => {
                            *last_tap = None;
                            hit = true;
                        }
                        _ => *last_tap = Some(Instant::now()),
                    }
                } else if mods.any() && !mods.shift_only() {
                    *last_tap = None;
                }
                *was_down = mods.shift;
            }
            egui::Event::Key { key: Key::ShiftLeft | Key::ShiftRight, .. } => {}
            egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::PointerButton { .. } => *last_tap = None,
            _ => {}
        }
    }
    hit
}

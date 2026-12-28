//! Scripted runs, for screenshots and recordings.

use super::*;

impl App {
    /// Steps for scripted runs, set with `LIGHTDROID_DEMO`, like `usages:Name` or `palette:text`.
    pub(super) fn demo_hooks(&mut self, ctx: &egui::Context) {
        let elapsed = self.started.elapsed().as_secs_f32();
        if self.demo.is_some() && elapsed > self.demo_from && !self.indexing {
            // Steps are separated by `;` and run one per frame.
            let mut demo = self.demo.take().unwrap();
            if let Some((first, rest)) = demo.clone().split_once(';') {
                demo = first.to_string();
                self.demo = Some(rest.to_string());
                ctx.request_repaint();
            }
            match demo.split_once(':') {
                Some(("usages", name)) => self.navigate(Nav::Usages(name.to_string())),
                Some(("split", rels)) => {
                    for rel in rels.split('|') {
                        self.open_at(rel);
                    }
                    self.split_tab(self.active, false);
                }
                Some(("impls", name)) => self.navigate(Nav::Implementations(name.to_string())),
                Some(("run", args)) => {
                    self.install_command = args.to_string();
                    self.start_run(ctx);
                }
                Some(("palette", q)) => {
                    self.palette = Some(Palette { query: q.to_string(), focus: true, ..Default::default() })
                }
                Some(("everywhere", q)) => {
                    self.palette = Some(Palette {
                        mode: PaletteMode::All,
                        query: q.to_string(),
                        focus: true,
                        ..Default::default()
                    })
                }
                Some(("closefind", _)) => self.clear_found(),
                // `members:implement` or `members:override` opens the dialog. `members:write`
                // writes the checked ones.
                Some(("members", "write")) => {
                    if let Some(Dialog::Members { path, hash, offer, chosen, .. }) = self.dialog.take() {
                        let _ = self.write_members(&path, hash, &offer, &chosen);
                    }
                }
                // Opens the install command in Settings.
                Some(("installs", "edit")) => (self.show_settings, self.edit_install) = (true, true),
                Some(("installs", _)) => self.demo_installs = true,
                // `point:x,y` moves the mouse there, `click:x,y` also clicks.
                Some((what @ ("point" | "click"), at)) => {
                    if let Some((Ok(x), Ok(y))) = at.split_once(',').map(|(x, y)| (x.parse(), y.parse())) {
                        let pos = egui::pos2(x, y);
                        self.demo_input = true;
                        self.demo_events.push(egui::Event::PointerMoved(pos));
                        for pressed in [true, false].into_iter().filter(|_| what == "click") {
                            let (button, modifiers) = (egui::PointerButton::Primary, Modifiers::NONE);
                            self.demo_events.push(egui::Event::PointerButton { pos, button, pressed, modifiers });
                        }
                    }
                }
                Some(("press", "cmd-delete")) => self.demo_events.extend(command_delete()),
                // `delete:PATH` opens the delete dialog. `delete-go:` presses its button.
                Some(("delete", rel)) => {
                    if let Some(root) = &self.root {
                        self.ask_delete(root.join(rel));
                    }
                }
                Some(("delete-go", _)) => {
                    if let Some(Dialog::Delete(asked)) = self.dialog.take() {
                        self.go_on_deleting(asked, ctx);
                    }
                }
                Some(("members", what)) => self.ask_members(what == "override"),
                Some(("files", q)) => {
                    self.palette = Some(Palette {
                        mode: PaletteMode::Files,
                        query: q.to_string(),
                        focus: true,
                        ..Default::default()
                    })
                }
                Some(("open", rel)) => self.open_at(rel),
                // `git:STEP` drives the Changes and History window. `git:open` opens it. Each step
                // waits for git.
                Some(("git", "open")) => self.open_git(ctx),
                Some(("git", step)) => match &mut self.git {
                    Some(git) if !git.settled() => {
                        self.demo = Some(format!("git:{step};{}", self.demo.take().unwrap_or_default()));
                        self.demo_from = elapsed + 0.2;
                    }
                    Some(git) => match step.strip_prefix("shot:") {
                        Some(path) => git.shot = Some(PathBuf::from(path)),
                        None => git.demo(step),
                    },
                    None => {}
                },
                // `wait:SECONDS` before the next step.
                Some(("wait", seconds)) => self.demo_from = elapsed + seconds.parse().unwrap_or(1.0),
                // Imports a color scheme file and switches to it.
                Some(("scheme", file)) => {
                    let imported = theme::import(&themes_dir(), Path::new(file));
                    eprintln!("scheme: {imported:?}");
                    if let Ok(key) = imported {
                        theme::select(key, ctx);
                        setup_fonts(ctx, &self.review_theme);
                    }
                }
                Some(("theme", key)) => {
                    theme::select(key, ctx);
                    setup_fonts(ctx, &self.review_theme);
                }
                // `rename:Old>New@LINE:COL` runs a rename up to the list of places and prints it.
                // With a position, it starts from the name there.
                Some(("rename", spec)) => {
                    let (names, at) = spec.split_once('@').unwrap_or((spec, ""));
                    if let Some((old, new)) = names.split_once('>') {
                        let place = at.split_once(':').and_then(|(l, c)| Some((l.parse().ok()?, c.parse().ok()?)));
                        if let (Some((line, col)), Some(buf)) = (place, self.tabs.get_mut(self.active)) {
                            buf.jump = Some((line, col));
                            buf.cursor = Cursor::at_line(&buf.text, (line, col));
                        }
                        self.ask_rename(old.to_string());
                        if let Some(r) = &mut self.rename {
                            r.new = new.to_string();
                        }
                        let clock = std::time::Instant::now();
                        self.navigate_now(Nav::Rename(old.to_string()));
                        eprintln!("timing | rename lookup {:.1?}", clock.elapsed());
                        if let Some(r) = &self.rename {
                            eprintln!("rename {} -> {} | {}", r.old, r.new, r.note);
                            for (f, on) in r.rows.iter().flatten() {
                                eprintln!(
                                    "  [{}] {}:{}:{} [{}] {}",
                                    if *on { "x" } else { " " },
                                    f.rel,
                                    f.line,
                                    f.col,
                                    f.tag,
                                    f.text
                                );
                            }
                        }
                    }
                }
                // `hover:LINE:COL` shows the hover card for the name there and puts the cursor on
                // it.
                Some(("hover", place)) => {
                    let place = place.split_once(':').and_then(|(l, c)| Some((l.parse().ok()?, c.parse().ok()?)));
                    if let (Some((line, col)), Some(buf)) = (place, self.tabs.get_mut(self.active)) {
                        buf.jump = Some((line, col));
                        buf.cursor = Cursor::at_line(&buf.text, (line, col));
                        buf.hover.ask = word_range(&buf.text, buf.cursor.index);
                        // Times each part of the editor's work on this file, for measuring large
                        // projects.
                        let clock = std::time::Instant::now();
                        // Wait for the card here and keep it on screen.
                        if let Some((a, b)) = buf.hover.ask.take() {
                            let file = (buf.rel.as_str(), buf.text.as_str(), buf.syntax);
                            let card = hover_card(self.index.as_ref(), self.root.as_deref(), file, a, b);
                            buf.hover.card = card.map(|card| HoverCard { pinned: true, ..card });
                        }
                        let card = clock.elapsed();
                        let byte = edit::byte_of_char(&buf.text, buf.cursor.index);
                        let clock = std::time::Instant::now();
                        let same = highlight::same_name(&buf.text, buf.syntax, byte).0.len();
                        let (same_took, clock) = (clock.elapsed(), std::time::Instant::now());
                        let job = highlight::highlight(&buf.text, buf.syntax, &FontId::monospace(13.0));
                        eprintln!(
                            "timing | {} lines | card {card:.1?} | same name ({same} places) {same_took:.1?} | colouring ({} spans) {:.1?}",
                            buf.text.lines().count(),
                            job.sections.len(),
                            clock.elapsed()
                        );
                        if let Some(card) = &buf.hover.card {
                            for (line, _) in &card.code {
                                eprintln!("hover | {line}");
                            }
                            for note in &card.notes {
                                eprintln!("hover   {note}");
                            }
                            if let Some(p) = &card.image {
                                eprintln!("hover   picture {} x {}", p.width, p.height);
                            }
                        }
                    }
                }
                Some(("compare", branch)) => {
                    if let Some(buf) = self.tabs.get(self.active) {
                        self.compare_with(&buf.path.clone(), branch);
                    }
                }
                // `comparewindow:PATH` moves the comparison to its own window and takes a
                // screenshot.
                Some(("comparewindow", path)) => {
                    if let Some(view) = self.compare.take() {
                        self.comparing = false;
                        self.show_in_window(view);
                    } else if let Some(win) = &mut self.compare_window {
                        win.shot = Some(PathBuf::from(path));
                    }
                }
                Some(("changes", branch)) => self.list_changes(branch),
                Some(("change", i)) => {
                    if let Some(set) = &mut self.changes {
                        set.then_open = i.parse().ok();
                    }
                }
                Some(("branches", q)) => {
                    self.pick_branch();
                    if let Some(p) = &mut self.branch_picker {
                        p.query = q.to_string();
                    }
                }
                Some(("logcat", filter)) => {
                    self.logcat.filter = filter.to_string();
                    self.show_tool(BottomTab::Logcat);
                }
                Some(("log", line)) => {
                    self.show_tool(BottomTab::Build);
                    self.on_log(line.to_string());
                }
                Some(("zoom-panel", v)) => self.panel_size = v.parse().unwrap_or(DEFAULT_CODE_SIZE),
                Some(("zoom", v)) => self.code_size = v.parse().unwrap_or(DEFAULT_CODE_SIZE),
                Some(("text", q)) => {
                    self.start_text_search(FilesSearch { query: q.to_string(), ..Default::default() }, ctx)
                }
                // `replace:FIND:WITH` runs Replace in Files up to the review step.
                Some(("replace", spec)) => {
                    let (find, with) = spec.split_once(':').unwrap_or((spec, ""));
                    let spec =
                        FilesSearch { query: find.to_string(), replace: Some(with.to_string()), ..Default::default() };
                    self.start_text_search(spec, ctx);
                }
                Some(("live", q)) => {
                    self.open_files_search(ctx, false, None);
                    if let Some(f) = &mut self.files_search {
                        f.query = q.to_string();
                    }
                }
                Some(("findfiles", q)) => {
                    self.open_files_search(ctx, true, None);
                    if let Some(f) = &mut self.files_search {
                        f.query = q.to_string();
                    }
                }
                Some(("new", name)) => {
                    let dir = self.tabs.get(self.active).and_then(|b| b.path.parent().map(Path::to_path_buf));
                    if let Some(dir) = dir {
                        self.dialog = Some(Dialog::New {
                            kind: NewKind::KotlinDataClass,
                            dir,
                            name: name.to_string(),
                            focus: true,
                            error: String::new(),
                        });
                    }
                }
                Some(("replacebar", q)) => {
                    self.find = Some(FindBar {
                        query: q.to_string(),
                        replace: Some(String::new()),
                        focus: true,
                        ..Default::default()
                    });
                    self.find_step(true);
                }
                Some(("find", q)) => {
                    self.find = Some(FindBar { query: q.to_string(), focus: true, ..Default::default() });
                    self.find_step(true);
                }
                Some(("structure", _)) => self.open_palette(PaletteMode::Structure),
                Some(("gotest", _)) => self.go_to_test(),
                Some(("createtest", _)) => {
                    if let Some(Dialog::NewTest { test, .. }) = self.dialog.take() {
                        eprintln!("create test: {:?}", self.create_test(&test, ctx));
                    }
                }
                Some(("move", _)) => self.move_tab(self.active),
                Some(("projects", _)) => {
                    egui::Popup::open_id(ctx, project_menu_id());
                    self.refresh_projects();
                }
                Some(("project", dir)) => self.open_project(Path::new(dir), ctx),
                Some(("about", _)) => self.show_about = true,
                Some(("settings", rel)) => {
                    self.open_rel(rel, None);
                    self.show_settings = true;
                }
                Some(("test", rel)) => {
                    self.open_rel(rel, None);
                    eprintln!("test command: {:?}", self.test_command());
                    self.start_tests(ctx);
                }
                Some(("reviewtheme", key)) => self.review_theme = key.to_string(),
                // `lines:A-B:ACTION` selects lines and comments, duplicates or deletes them.
                Some(("lines", what)) => {
                    let (op, range) = what.split_once('@').unwrap_or((what, ""));
                    let range = range.split_once('-').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
                    if let (Some(range), Some(buf)) = (range, self.tabs.get_mut(self.active)) {
                        buf.selection = edit::range_of_lines(&buf.text, range).unwrap_or_default();
                    }
                    self.edit_line(match op {
                        "duplicate" => LineOp::Duplicate,
                        "delete" => LineOp::Delete,
                        _ => LineOp::Comment,
                    });
                }
                // Selects part of the build output.
                Some(("selectlog", _)) => {
                    let first = self.log_dropped;
                    self.log_selection = console::Selection::between((first, 4), (first + 2, 9));
                }
                // Runs tests for a file or folder, like the tree's menu.
                Some(("testsin", rel)) => {
                    if let Some(path) = self.root.as_ref().map(|root| root.join(rel)) {
                        self.start_tests_in(&path, ctx);
                    }
                }
                // Runs the file operations directly, without their dialogs.
                Some(("do", what)) => {
                    let active = self.tabs.get(self.active).map(|b| b.path.clone());
                    let dir = active.as_ref().and_then(|p| p.parent().map(Path::to_path_buf));
                    let result = match (what.split_once(':'), active, dir) {
                        (Some(("new", name)), _, Some(dir)) => {
                            self.create_new(NewKind::KotlinDataClass, &dir, name, ctx)
                        }
                        (Some(("package", name)), _, Some(dir)) => self.create_new(NewKind::Directory, &dir, name, ctx),
                        (Some(("rename", name)), Some(path), _) => {
                            let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
                            self.rename_path(&path, name, Some(&stem), ctx)
                        }
                        (Some(("replace", spec)), ..) => {
                            let (find, with) = spec.split_once(':').unwrap_or((spec, ""));
                            let spec = FilesSearch {
                                query: find.to_string(),
                                replace: Some(with.to_string()),
                                opts: edit::Opts { case: true, words: true },
                                ..Default::default()
                            };
                            self.replace_in_files(&spec, ctx);
                            Ok(())
                        }
                        _ => Err("unknown".to_string()),
                    };
                    eprintln!("{what}: {result:?} | {}", self.find_title);
                }
                // `enter:LINE:COL` puts the cursor there and presses Enter.
                Some(("enter", at)) => {
                    let (line, col) = at.split_once(':').unwrap_or((at, "1"));
                    if let Some(buf) = self.tabs.get_mut(self.active) {
                        buf.jump = Some((line.parse().unwrap_or(1), col.parse().unwrap_or(1)));
                        self.demo_enter = Some(elapsed + 0.6);
                    }
                }
                // `type:LINE:COL:text` puts the cursor there and types the text.
                // `press:Down|Up|Tab|Enter|Escape` then presses that key.
                Some(("type", spec)) => {
                    let mut parts = spec.splitn(3, ':');
                    let line = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
                    let col = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
                    if let Some(buf) = self.tabs.get_mut(self.active) {
                        buf.jump = Some((line, col));
                        let text = parts.next().unwrap_or("").to_string();
                        self.demo_keys.push((elapsed + 0.6, egui::Event::Text(text)));
                    }
                }
                Some(("press", name)) => {
                    let last = self.demo_keys.last().map_or(elapsed, |(at, _)| *at);
                    if let Some(key) = Key::from_name(name) {
                        let (physical_key, pressed, repeat, modifiers) = (None, true, false, Modifiers::NONE);
                        let event = egui::Event::Key { key, physical_key, pressed, repeat, modifiers };
                        self.demo_keys.push((last + 0.5, event));
                    }
                }
                // `at:LINE:COL:decl|usages` runs that lookup like the shortcut would, and prints
                // what the Find panel lists.
                Some(("at", spec)) => {
                    let mut parts = spec.split(':');
                    let line = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
                    let col = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
                    let usages = parts.next() == Some("usages");
                    if let Some(buf) = self.tabs.get_mut(self.active) {
                        buf.jump = Some((line, col));
                        buf.cursor = Cursor::at_line(&buf.text, (line, col));
                        if let Some(word) = word_at(&buf.text, buf.cursor.index) {
                            self.find_title.clear();
                            self.navigate_now(if usages { Nav::Usages(word) } else { Nav::Definition(word) });
                            let at = self.tabs.get(self.active).map(|b| (b.rel.clone(), b.jump));
                            let said =
                                self.tabs.get(self.active).and_then(|b| b.note.as_ref()).map(|n| n.text.as_str());
                            eprintln!("{} | now at {at:?} | note {said:?}", self.find_title);
                            for r in &self.find_rows {
                                eprintln!("  {}:{} [{}] {}", r.rel, r.line, r.tag, r.text);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(dir) = self.record.clone() {
            ctx.request_repaint();
            let until = std::env::var("LIGHTDROID_SHOT_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(10.0);
            if elapsed > until {
                self.record = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if elapsed >= self.record_next {
                self.record_next = elapsed + 1.0 / 15.0;
                let path = dir.join(format!("{:06}.png", (elapsed * 1000.0) as u32));
                ctx.request_screenshot(move |image| {
                    let (raw, width, height) = (image.as_raw().to_vec(), image.width(), image.height());
                    // Encode on a background thread so recording doesn't slow down what it records.
                    std::thread::spawn(move || {
                        let _ = image::save_buffer(&path, &raw, width as u32, height as u32, image::ColorType::Rgba8);
                    });
                });
            }
        }
        if self.shot.is_some() {
            ctx.request_repaint();
            let at = std::env::var("LIGHTDROID_SHOT_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(4.0);
            if elapsed > at {
                let path = self.shot.take().unwrap();
                let ctx2 = ctx.clone();
                ctx.request_screenshot(move |image| {
                    let _ = image::save_buffer(
                        &path,
                        image.as_raw(),
                        image.width() as u32,
                        image.height() as u32,
                        image::ColorType::Rgba8,
                    );
                    ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
                });
            }
        }
    }
}

/// ⌘⌫ as the keyboard sends it: the ⌘ key on its own first, then ⌫ with ⌘ held.
pub(super) fn command_delete() -> Vec<egui::Event> {
    let command = Modifiers { command: true, mac_cmd: true, ..Default::default() };
    let key =
        |key, pressed, modifiers| egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers };
    vec![
        key(Key::SuperLeft, true, Modifiers::NONE),
        egui::Event::ModifiersChanged(command),
        key(Key::Backspace, true, command),
        key(Key::Backspace, false, command),
        key(Key::SuperLeft, false, command),
        egui::Event::ModifiersChanged(Modifiers::NONE),
    ]
}

//! Handling results sent back by background threads.

use super::*;

impl App {
    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((id, asked, hits)) = self.complete_jobs.rx.try_recv() {
            self.complete_jobs.busy = false;
            let window = self.compare_window.as_mut().map(|w| &mut w.buf);
            if let Some(buf) = self.tabs.iter_mut().chain(window).find(|b| b.id == id) {
                // Fewer results than asked for means these are all of them, whatever is typed next.
                let all = hits.len() < complete::ASKED;
                buf.complete.hits = Some((asked, hits, all));
                // Update the list if it's still for this text and cursor.
                if let Some(at) = buf.complete.list.as_ref().filter(|l| l.hash == hash_of(&buf.text)).map(|l| l.at) {
                    suggest(&mut buf.complete, &buf.text, buf.syntax, at, 1, true);
                }
            }
        }
        while let Ok((id, range, card)) = self.hover_jobs.rx.try_recv() {
            self.hover_jobs.busy = false;
            let window = self.compare_window.as_mut().map(|w| &mut w.buf);
            if let Some(buf) = self.tabs.iter_mut().chain(window).find(|b| b.id == id) {
                // Show the card only if the text hasn't changed. The editor drops it if the mouse
                // moved away.
                match card.filter(|c| c.hash == hash_of(&buf.text)) {
                    Some(card) => buf.hover.card = Some(card),
                    None => buf.hover.none = Some(range),
                }
            }
        }
        while let Ok((seq, outcome)) = self.nav_rx.try_recv() {
            if seq == self.nav_seq {
                self.nav_busy = None;
                self.apply_nav(outcome);
            }
        }
        while let Ok((seq, query, items)) = self.palette_rx.try_recv() {
            if let Some(p) = self.palette.as_mut().filter(|p| seq == self.palette_seq && p.query.trim() == query) {
                p.arrived(items);
            }
        }
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Log(line) => self.on_log(line),
                Msg::RunFinished(ok) => {
                    self.run = None;
                    self.last_run_ok = Some(ok);
                    if !ok {
                        self.retry_tests_in_install_variant(ctx);
                    }
                }
                Msg::Devices(devices, avds) => {
                    self.devices = devices;
                    self.avds = avds;
                    let still_there = self.serial.as_ref().is_some_and(|s| self.devices.iter().any(|d| &d.serial == s));
                    if !still_there {
                        self.serial = self.devices.iter().find(|d| d.state == "device").map(|d| d.serial.clone());
                    }
                    if self.run_waiting.take().is_some() {
                        self.devices_checked = true;
                    }
                }
                Msg::LiveResults(seq, hits, capped) => {
                    if seq == self.live_search.seq {
                        self.live_search.hits = hits;
                        self.live_search.capped = capped;
                        self.live_search.selected = 0;
                        self.live_search.busy = false;
                        self.live_search.list_to = Some(0.0);
                    }
                }
                Msg::Compared(path, branch, base) => {
                    // Compare with the text in the editor, saved or not.
                    if let Some(buf) = self.tabs.iter().find(|b| b.path == path) {
                        let mut view = Compare::new(path.clone(), buf.syntax, &branch, &self.branch, base, &buf.text);
                        // Part of a whole-project comparison, so it can step to the other files.
                        if let Some(set) = self.changes.as_ref().filter(|set| set.branch == branch) {
                            let files: Vec<&String> =
                                set.files.iter().filter(|(status, _)| *status != 'D').map(|(_, rel)| rel).collect();
                            view.file_of = files.iter().position(|rel| **rel == buf.rel).map(|i| (i, files.len()));
                        }
                        if self.compare_windowed {
                            self.show_in_window(view);
                            continue;
                        }
                        self.compare = Some(view);
                        // In its own tab, next to the file's.
                        if let Some(i) = self.tabs.iter().position(|b| b.path == path) {
                            self.active = i;
                        }
                        self.comparing = true;
                    }
                }
                Msg::Commits(path, found) => {
                    if let Some(p) = self.branch_picker.as_mut().filter(|p| p.path == path) {
                        p.commits = found.into_iter().map(|(id, when, subject)| Commit { id, when, subject }).collect();
                    }
                }
                Msg::Changes(branch, found) => {
                    if let Some(set) = self.changes.as_mut().filter(|set| set.branch == branch) {
                        set.busy = false;
                        match found {
                            Ok(files) => set.files = files,
                            Err(error) => set.error = Some(error),
                        }
                        if let Some(i) = set.then_open.take() {
                            self.open_change(i);
                        }
                    }
                }
                Msg::Logcat(serial, lines) => {
                    if self.logcat.stream.as_ref().is_some_and(|s| s.serial == serial) {
                        self.logcat.push(lines);
                    }
                }
                Msg::Processes(serial, found) => {
                    if self.logcat.serial.as_ref() == Some(&serial) {
                        self.logcat.name_processes(found);
                    }
                }
                Msg::LogcatEnded(serial) => {
                    if self.logcat.stream.as_ref().is_some_and(|s| s.serial == serial) {
                        self.logcat.stream = None;
                        self.logcat.paused = true;
                        self.logcat.note = Some("The log stopped. Resume once the device is back.".to_string());
                    }
                }
                Msg::Versions(root, found) => {
                    // Unless the project or the setting changed in the meantime.
                    if self.root.as_ref() == Some(&root) && self.library_detect {
                        self.library_found = found;
                        self.apply_library_versions();
                    }
                }
                Msg::Missing(path, hash, marks) => {
                    for buf in self.tabs.iter_mut().filter(|b| b.path == path && hash_of(&b.text) == hash) {
                        buf.problems.missing = Some((hash, underlines(&buf.text, marks.clone())));
                    }
                }
                Msg::DeleteUses(seq, uses) => self.delete_answer(seq, uses, ctx),
                Msg::Install(root, choices) => {
                    if self.root.as_ref() == Some(&root) {
                        let command = choices[0].command.clone();
                        self.install_choices = choices;
                        // Don't replace a command the user chose or is typing.
                        if self.install_command == self.install_guess {
                            self.install_command = command.clone();
                        }
                        self.install_guess = command;
                    }
                }
                Msg::Blame(path, hash, found) => {
                    // The file can be open in a tab and in the comparison window. The answer goes
                    // to the one that asked.
                    let window = self.compare_window.as_mut().map(|w| &mut w.buf);
                    if let Some(buf) = self.tabs.iter_mut().chain(window).find(|b| b.path == path && b.blame.busy) {
                        let blame = &mut buf.blame;
                        (blame.busy, blame.hash) = (false, (!blame.again).then_some(hash));
                        blame.again = false;
                        match found {
                            Ok(shown) => (blame.shown, blame.trouble) = (Some(shown), None),
                            Err(e) => (blame.shown, blame.trouble) = (None, Some(e)),
                        }
                    }
                }
                Msg::Base(path, base) => {
                    if let Some(buf) = self.tabs.iter_mut().find(|b| b.path == path) {
                        buf.problems.parser_trusted =
                            Some(base.as_deref().is_none_or(|b| !problems::faulted(b, buf.syntax)));
                        buf.problems.syntax = None;
                        buf.base = base;
                        buf.changes = None;
                    }
                }
                // Ignore messages about a project that has since been closed.
                Msg::Files(root, _) | Msg::IndexProgress(root, ..) if self.root.as_ref() != Some(&root) => {}
                Msg::IndexFinished(root, _) if self.root.as_ref() != Some(&root) => {
                    self.indexing_left.retain(|left| *left != root);
                }
                Msg::Projects(found) => projects::refreshed(&mut self.projects, found),
                Msg::Files(_, files) => {
                    self.files = files;
                    if let Some(p) = &mut self.palette {
                        p.searched = None;
                    }
                }
                // Ignore results of a search in a project that has since been closed.
                Msg::TextResults(query, ..) if self.last_search.as_ref().is_none_or(|s| s.query != query) => {}
                // The Find panel was closed before the search finished.
                Msg::TextResults(..) if !self.has_found() => {}
                Msg::TextResults(query, hits, capped) => {
                    let more = if capped { " (first 5000)" } else { "" };
                    self.find_title = format!("“{query}” in files — {} found{more}", hits.len());
                    self.find_needle = query;
                    self.find_rows = hits
                        .into_iter()
                        .map(|h| FindRow { rel: h.rel, line: h.line, col: h.col, tag: String::new(), text: h.text })
                        .collect();
                    self.show_tool(BottomTab::Find);
                }
                Msg::IndexProgress(_, done, total) => self.index_status = format!("Indexing {done}/{total}"),
                Msg::FsChanged => {
                    self.disk_changed_at.get_or_insert_with(Instant::now);
                }
                Msg::IndexFinished(_, result) => {
                    self.indexing = false;
                    if std::mem::take(&mut self.index_again) {
                        self.start_index(ctx);
                    }
                    match result {
                        Ok(summary) => {
                            self.index_status = summary;
                            self.index = self.db_path.as_deref().and_then(|p| Index::open(p).ok());
                            self.hierarchy_version.0 += 1;
                        }
                        Err(e) => {
                            self.index_status = "Index failed".to_string();
                            self.push_log(format!("index: {e}"));
                        }
                    }
                }
            }
        }
        let _ = ctx;
    }
}

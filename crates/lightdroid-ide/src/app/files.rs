//! Opening, saving and closing files.

use super::*;

impl App {
    /// Opens a file as a navigation step, so ⌘[ goes back.
    pub(super) fn open_file(&mut self, path: &Path, pos: Option<(u32, u32)>) {
        self.record();
        self.open_file_raw(path, pos);
    }

    pub(super) fn open_file_raw(&mut self, path: &Path, pos: Option<(u32, u32)>) {
        if let Some(i) = self.tabs.iter().position(|b| b.path == path) {
            self.active = i;
            if pos.is_some() {
                self.tabs[i].jump = pos;
            }
            return;
        }
        if self.root.as_deref().is_some_and(|root| leads_outside(root, path)) {
            self.push_log(format!("{} is a link that leads outside the project: not opened", path.display()));
            return;
        }
        // Check before reading, since a recording can be gigabytes.
        let picture = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
        if !picture && std::fs::metadata(path).is_ok_and(|m| m.len() > LARGEST_OPEN) {
            self.push_log(format!("{} is too large to open", path.display()));
            return;
        }
        // A PNG gets a tab like any file, showing the image instead of text.
        let mut bitmap = None;
        if picture {
            let small = std::fs::metadata(path).is_ok_and(|m| m.len() <= 30 * 1024 * 1024);
            bitmap = small.then(|| std::fs::read(path).ok()).flatten().and_then(|bytes| preview::png(&bytes));
            if bitmap.is_none() {
                self.push_log(format!("{} cannot be shown", path.display()));
                return;
            }
        }
        let is_picture = bitmap.is_some();
        let text = match std::fs::read(path) {
            Ok(_) if is_picture => String::new(),
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(t) => t,
                Err(_) => {
                    self.push_log(format!("{} is not a text file", path.display()));
                    return;
                }
            },
            Err(e) => {
                self.push_log(format!("cannot open {}: {e}", path.display()));
                return;
            }
        };
        let rel = self.rel(path);
        // Git can be slow in a big repository, so the committed version is read in the background.
        let base = None;
        // With no position given, show a source file from its first declaration, past the license
        // and imports.
        let start = Some(edit::first_declaration_line(&text))
            .filter(|line| *line > 1 && matches!(Syntax::from_path(path), Syntax::Kotlin | Syntax::Java))
            .map(|line| (line, 1));
        let mut problems = Problems {
            build: self.build_errors.iter().filter(|e| e.path == path).cloned().collect(),
            ..Default::default()
        };
        for error in &mut problems.build {
            error.text = problems::line_text(&text, error.line);
        }
        if !is_picture {
            self.fetch_base(path);
        }
        let second = self.split.is_some() && self.tabs.get(self.active).is_some_and(|b| b.second);
        self.tabs.push(Buffer {
            second,
            jump: pos.or(start),
            to_top: pos.is_none() && start.is_some(),
            base,
            is_picture,
            bitmap,
            problems,
            ..Buffer::new(path, rel, text)
        });
        self.active = self.tabs.len() - 1;
    }

    pub(super) fn open_rel(&mut self, rel: &str, pos: Option<(u32, u32)>) {
        if let Some(root) = self.root.as_ref().filter(|_| in_project(rel)) {
            let path = root.join(rel);
            self.open_file(&path, pos);
        }
    }

    /// Opens `path` or `path@line`, for scripted runs.
    pub(super) fn open_at(&mut self, spec: &str) {
        match spec.rsplit_once('@').and_then(|(rel, line)| Some((rel, line.parse::<u32>().ok()?))) {
            Some((rel, line)) => self.open_rel(rel, Some((line, 1))),
            None => self.open_rel(spec, None),
        }
    }

    pub(super) fn save_active(&mut self, ctx: &egui::Context) {
        self.save_tab(self.active, ctx);
    }

    pub(super) fn save_tab(&mut self, i: usize, ctx: &egui::Context) {
        let Some(buf) = self.tabs.get_mut(i) else { return };
        match buf.save() {
            Ok(true) => self.start_index(ctx),
            Ok(false) => {}
            Err(e) => {
                let line = format!("cannot save {}: {e}", buf.path.display());
                self.push_log(line);
                self.show_tool(BottomTab::Build);
            }
        }
    }

    pub(super) fn close_tab(&mut self, i: usize, ctx: &egui::Context) {
        if i >= self.tabs.len() {
            return;
        }
        // Like IntelliJ, closing a tab saves its edits.
        if matches!(self.tabs[i].save(), Ok(true)) {
            self.start_index(ctx);
        }
        let second = self.tabs.remove(i).second;
        if self.active == i {
            self.active = self.beside(i, second);
        } else if self.active > i {
            self.active -= 1;
        }
    }

    pub(super) fn unsaved(&self) -> HashMap<String, String> {
        let code = self.tabs.iter().filter(|b| matches!(b.syntax, Syntax::Kotlin | Syntax::Java));
        code.filter(|b| hash_of(&b.text) != b.saved_hash).map(|b| (b.rel.clone(), b.text.clone())).collect()
    }

    pub(super) fn save_all(&mut self) {
        for buf in &mut self.tabs {
            let _ = buf.save();
        }
    }
}

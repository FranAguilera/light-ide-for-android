//! Go to declaration, find usages and implementations, and back and forward.

use super::*;

pub(super) enum Nav {
    Definition(String),
    Usages(String),
    Implementations(String),
    CompareBranch,
    Members(bool),
    Rename(String),
    ShowCommit(String),
}

impl Nav {
    pub(super) fn name(&self) -> &str {
        match self {
            Nav::Definition(n) | Nav::Usages(n) | Nav::Implementations(n) | Nav::Rename(n) => n,
            Nav::CompareBranch | Nav::Members(_) | Nav::ShowCommit(_) => "",
        }
    }
}

/// A place to go back to: file, then line and column.
pub(super) type Loc = (PathBuf, (u32, u32));

pub(super) enum NavOutcome {
    Jump(String, (u32, u32)),
    List { title: String, rows: Vec<FindRow> },
    Rename { rows: Vec<(FindRow, bool)>, note: String },
    Note(String),
}

impl App {
    /// Go to declaration, find usages or find implementations of the name at the cursor. The lookup
    /// runs on a background thread, so a common name in a huge project doesn't freeze the window.
    pub(super) fn navigate(&mut self, nav: Nav) {
        let (Some(db), true) = (self.db_path.clone(), self.index.is_some()) else {
            self.index_status = "No index yet".to_string();
            return;
        };
        if self.open_without_index(&nav) {
            return;
        }
        let (root, here, texts) = self.nav_context(&nav);
        let name = nav.name().to_string();
        self.nav_seq += 1;
        let seq = self.nav_seq;
        match &nav {
            Nav::Definition(_) => self.nav_busy = Some(format!("Finding {name}…")),
            Nav::Usages(_) | Nav::Implementations(_) => {
                let what = if matches!(nav, Nav::Usages(_)) { "usages" } else { "implementations" };
                self.nav_busy = Some(format!("Finding {what} of {name}…"));
                self.find_title = format!("Finding {what} of {name}…");
                self.find_needle = name.clone();
                self.find_rows.clear();
                self.show_tool(BottomTab::Find);
            }
            Nav::CompareBranch => {
                self.pick_branch();
                return;
            }
            Nav::Members(overriding) => {
                self.ask_members(*overriding);
                return;
            }
            Nav::ShowCommit(id) => {
                self.show_commit(id);
                return;
            }
            Nav::Rename(_) => self.nav_busy = Some(format!("Finding every {name}…")),
        }
        let (tx, ctx) = (self.nav_tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let outcome = match Index::open(&db) {
                Ok(index) => resolve_nav(&index, &root, &nav, here, texts),
                Err(e) => NavOutcome::List { title: format!("Index unavailable: {e:#}"), rows: Vec::new() },
            };
            let _ = tx.send((seq, outcome));
            ctx.request_repaint();
        });
    }

    /// Opens what can be found without the index: an Android resource, or a version catalog entry.
    /// Returns whether it found one.
    pub(super) fn open_without_index(&mut self, nav: &Nav) -> bool {
        let (Nav::Definition(name), Some(buf)) = (nav, self.tabs.get(self.active)) else { return false };
        // `R.drawable.icon` and similar: the resource itself, from the code's module.
        let resource = android::resource_at(&buf.text, buf.cursor.index)
            .filter(|(_, named)| named == name)
            .and_then(|(kind, named)| android::find_resource(&buf.path, &kind, &named));
        // `libs.androidx.core` in a build script: its line in the version catalog.
        let in_catalog = || {
            let on_name = word_at(&buf.text, buf.cursor.index).as_deref() == Some(name.as_str());
            let (path, line) =
                catalog::find(self.root.as_deref()?, &self.files, &buf.path, &buf.text, buf.cursor.index)
                    .filter(|_| on_name)?;
            Some((path, Some(line)))
        };
        let Some((path, line)) = resource.or_else(in_catalog) else { return false };
        self.open_file(&path, line.map(|line| (line, 1)));
        true
    }

    /// The same lookup, run on this thread. Only used by scripted checks.
    pub(super) fn navigate_now(&mut self, nav: Nav) {
        if self.open_without_index(&nav) {
            return;
        }
        let (root, here, texts) = self.nav_context(&nav);
        if let Some(index) = &self.index {
            let outcome = resolve_nav(index, &root, &nav, here, texts);
            self.apply_nav(outcome);
        }
    }

    /// What a lookup needs from the editor: where it was asked, and the open files with any unsaved
    /// edits.
    #[allow(clippy::type_complexity)]
    pub(super) fn nav_context(&self, nav: &Nav) -> (PathBuf, Option<(String, u32, u32)>, HashMap<String, String>) {
        let name = nav.name();
        let here = self
            .tabs
            .get(self.active)
            .filter(|b| word_at(&b.text, b.cursor.index).as_deref() == Some(name))
            .map(|b| (b.rel.clone(), b.cursor.line, b.cursor.column));
        let texts = self.tabs.iter().map(|b| (b.rel.clone(), b.text.clone())).collect();
        (self.root.clone().unwrap_or_default(), here, texts)
    }

    pub(super) fn apply_nav(&mut self, outcome: NavOutcome) {
        match outcome {
            NavOutcome::Jump(rel, pos) => self.open_rel(&rel, Some(pos)),
            NavOutcome::List { title, rows } => {
                self.find_title = title;
                self.find_rows = rows;
                self.show_tool(BottomTab::Find);
            }
            NavOutcome::Note(mut text) => {
                if self.indexing {
                    text.push_str(" The index is still being built, so this may change.");
                }
                if let Some(buf) = self.tabs.get_mut(self.active) {
                    buf.say(text);
                }
            }
            NavOutcome::Rename { rows, note } => {
                if let Some(r) = &mut self.rename {
                    r.rows = Some(rows);
                    r.note = note;
                    r.finding = false;
                }
            }
        }
    }

    pub(super) fn location(&self) -> Option<Loc> {
        self.tabs.get(self.active).map(|b| (b.path.clone(), b.cursor.position()))
    }

    /// Saves the cursor position so ⌘[ can go back to it.
    pub(super) fn record(&mut self) {
        if let Some(loc) = self.location() {
            if self.back.last() != Some(&loc) {
                self.back.push(loc);
                if self.back.len() > 200 {
                    self.back.remove(0);
                }
            }
            self.forward.clear();
        }
    }

    pub(super) fn go_back(&mut self) {
        let Some(loc) = self.back.pop() else { return };
        if let Some(here) = self.location() {
            self.forward.push(here);
        }
        self.open_file_raw(&loc.0, Some(loc.1));
    }

    pub(super) fn go_forward(&mut self) {
        let Some(loc) = self.forward.pop() else { return };
        if let Some(here) = self.location() {
            self.back.push(here);
        }
        self.open_file_raw(&loc.0, Some(loc.1));
    }

    pub(super) fn go(&mut self, nav: Nav) {
        match nav {
            Nav::CompareBranch => self.pick_branch(),
            Nav::Members(overriding) => self.ask_members(overriding),
            Nav::ShowCommit(id) => self.show_commit(&id),
            Nav::Rename(name) => self.ask_rename(name),
            nav => self.navigate(nav),
        }
    }

    pub(super) fn navigate_to(&mut self, nav: Option<Nav>) {
        if let Some(nav) = nav {
            self.navigate(nav);
        }
    }
}

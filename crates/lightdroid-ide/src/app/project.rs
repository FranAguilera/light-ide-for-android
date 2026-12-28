//! Opening and indexing a project, and following changes to its files.

use super::*;

impl App {
    pub(super) fn remember_install_task(&mut self) {
        let Some(here) = self.root.as_ref().map(|r| r.to_string_lossy().to_string()) else { return };
        self.install_tasks.retain(|(project, _)| *project != here);
        if self.install_command.trim() != self.install_guess {
            self.install_tasks.push((here, self.install_command.trim().to_string()));
        }
    }

    pub(super) fn open_project(&mut self, path: &Path, ctx: &egui::Context) {
        let Ok(root) = path.canonicalize() else { return };
        // The install command belongs to the project. One with flavors or another build tool
        // shouldn't pass its command to the next.
        self.remember_install_task();
        let here = root.to_string_lossy();
        self.install_command = self
            .install_tasks
            .iter()
            .find(|(project, _)| *project == here)
            .map_or_else(|| DEFAULT_INSTALL.to_string(), |(_, task)| task.clone());
        self.install_guess = DEFAULT_INSTALL.to_string();
        self.install_choices.clear();
        for buf in &mut self.tabs {
            let _ = buf.save();
        }
        self.tabs.clear();
        self.active = 0;
        self.index = None;
        // Clear the previous project's search results and undo.
        self.clear_found();
        self.last_search = None;
        self.rename_undo = None;
        self.changes = None;
        self.split = None;
        self.nav_busy = None;
        if self.root.as_ref() != Some(&root) {
            self.git = None;
        }
        self.nav_seq += 1;
        self.clear_log();
        self.task_choices = None;
        self.files.clear();
        self.recent.clear();
        self.back.clear();
        self.forward.clear();
        self.find = None;
        self.tree_scrolled_to = None;
        self.tree = Some(Tree::new(&root));
        self.branch = read_branch(&root);
        self.project_name = project_name(&root);
        self.db_path = Some(std::env::var_os("LIGHTDROID_DB").map_or_else(|| root.join(DEFAULT_DB), PathBuf::from));
        // Use the previous index until the new one is ready.
        self.index = self.db_path.as_deref().and_then(|p| Index::open(p).ok()).filter(|i| i.is_current(&root));
        let known = Project {
            path: root.clone(),
            name: self.project_name.clone(),
            branch: self.branch.clone(),
            missing: false,
        };
        projects::opened(&mut self.projects, known);
        self.save_soon = true;
        if let Some(left) = self.root.take().filter(|left| self.indexing && *left != root) {
            // Let it finish in the background without waiting.
            self.indexing_left.push(left);
            self.indexing = false;
            self.index_again = false;
        }
        if self.sdk.is_none() {
            self.sdk = Sdk::find(&root);
            if let Some(sdk) = self.sdk.clone() {
                android::watch_devices(sdk, self.device_watch.clone(), self.tx.clone(), ctx.clone());
            }
        }
        self.watcher = watch(&root, self.disk_change_pending.clone(), self.tx.clone(), ctx.clone());
        self.root = Some(root.clone());
        self.detect_library_versions();
        self.guess_install(&root);
        self.start_index(ctx);
    }

    pub(super) fn guess_install(&self, root: &Path) {
        let (root, tx, ctx) = (root.to_path_buf(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let choices = install::choices(&root);
            if !choices.is_empty() {
                let _ = tx.send(Msg::Install(root, choices));
                ctx.request_repaint();
            }
        });
    }

    /// Reads the project's library versions and minSdk on a background thread, unless turned off in
    /// Settings. Lock files in a large repository can take a moment.
    pub(super) fn detect_library_versions(&mut self) {
        self.library_found.clear();
        self.apply_library_versions();
        let Some(root) = self.root.clone().filter(|_| self.library_detect) else { return };
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let files = versions::build_files(&root);
            let found = versions::detect(&files.iter().map(String::as_str).collect::<Vec<_>>(), library::pack());
            let _ = tx.send(Msg::Versions(root, found));
            ctx.request_repaint();
        });
    }

    /// Uses each library's version chosen in Settings, else the one the project uses, else the
    /// newest. Uses none when library completion is off.
    pub(super) fn apply_library_versions(&self) {
        let pack = library::pack();
        for family in pack.families() {
            let set = self.library_set.iter().find(|(f, _)| f == family.id).map(|(_, v)| v.as_str());
            let found = self.library_found.iter().find(|(f, _)| *f == family.id).map(|(_, v)| v.as_str());
            let chosen = if self.library_detect { set.or(found) } else { Some(library::NONE) };
            pack.choose(family.id, chosen);
        }
        let min_sdk = self.library_found.iter().find(|(f, _)| *f == versions::MIN_SDK).map(|(_, v)| v.as_str());
        pack.set_floor("android", min_sdk);
    }

    pub(super) fn start_index(&mut self, ctx: &egui::Context) {
        let (Some(root), Some(db)) = (self.root.clone(), self.db_path.clone()) else { return };
        if self.indexing {
            self.index_again = true;
            return;
        }
        self.indexing = true;
        self.index_status = "Indexing…".to_string();
        if let Some(i) = self.indexing_left.iter().position(|left| *left == root) {
            // Index again to pick up what changed during indexing.
            self.indexing_left.remove(i);
            self.index_again = true;
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let files = list_files(&root);
                let _ = tx.send(Msg::Files(root, files));
                ctx.request_repaint();
            });
            return;
        }
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Files(root.clone(), list_files(&root)));
            ctx.request_repaint();
            let progress_tx = tx.clone();
            let progress_ctx = ctx.clone();
            let of = root.clone();
            let result = index::index(&root, &db, move |done, total| {
                let _ = progress_tx.send(Msg::IndexProgress(of.clone(), done, total));
                progress_ctx.request_repaint();
            });
            let msg = match result {
                Ok(s) => Ok(format!("{} files · {} modules", s.files_seen, s.modules)),
                Err(e) => Err(format!("{e:#}")),
            };
            let _ = tx.send(Msg::IndexFinished(root, msg));
            ctx.request_repaint();
        });
    }

    pub(super) fn rel(&self, path: &Path) -> String {
        self.root.as_ref().and_then(|r| path.strip_prefix(r).ok()).unwrap_or(path).to_string_lossy().to_string()
    }

    /// Reloads open files that changed on disk. Unsaved edits are kept.
    pub(super) fn reload_buffers(&mut self) {
        for buf in &mut self.tabs {
            if buf.dirty() {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(&buf.path) {
                if hash_of(&text) != buf.saved_hash {
                    buf.saved_hash = hash_of(&text);
                    buf.text = text;
                    buf.galley = None;
                    buf.find_match = None;
                }
            }
        }
    }

    pub(super) fn sync_with_disk(&mut self, ctx: &egui::Context) {
        let active = self.tabs.get(self.active).map(|b| (b.path.clone(), b.second));
        // Keep a deleted file open if it has unsaved edits.
        self.tabs.retain(|b| b.path.exists() || b.dirty());
        self.settle(active);
        self.branch = self.root.as_deref().map(read_branch).unwrap_or_default();
        // Committed versions only change when HEAD moves.
        let head = self.root.as_deref().map(head_id).unwrap_or_default();
        if head != self.committed_head {
            self.committed_head = head;
            for path in self.tabs.iter().map(|b| b.path.clone()).collect::<Vec<_>>() {
                self.fetch_base(&path);
            }
            for buf in &mut self.tabs {
                buf.blame.hash = None;
                buf.blame.again = buf.blame.busy;
            }
        }
        self.files_changed(ctx);
        if let Some(git) = &mut self.git {
            git.refresh();
        }
    }

    pub(super) fn fetch_base(&self, path: &Path) {
        let (tx, ctx, path) = (self.tx.clone(), self.ctx.clone(), path.to_path_buf());
        std::thread::spawn(move || {
            let base = committed(&path);
            let _ = tx.send(Msg::Base(path, base));
            ctx.request_repaint();
        });
    }

    /// Updates the tree, file list and index after files were created, moved or deleted.
    pub(super) fn files_changed(&mut self, ctx: &egui::Context) {
        if let Some(tree) = &mut self.tree {
            tree.refresh();
        }
        self.reload_buffers();
        self.start_index(ctx);
    }

    pub(super) fn name_window(&mut self, ctx: &egui::Context) {
        // No project yet: use the plain icon.
        if self.root.is_none() {
            return;
        }
        if ctx.cumulative_frame_nr() < 3 {
            return ctx.request_repaint();
        }
        let marked = Some(&self.branch).filter(|branch| self.mark_branch && !branch.is_empty()).cloned();
        let project = match &marked {
            Some(branch) => format!("{} – {branch}", self.project_name),
            None => self.project_name.clone(),
        };
        let title = (format!("{project} — {APP_NAME}"), marked);
        if self.title == title {
            return;
        }
        if self.title.0 != title.0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.0.clone()));
        }
        if self.title.1 != title.1 {
            badge::show_on_dock(title.1.as_deref());
        }
        self.title = title;
    }
}

pub(crate) fn project_name(root: &Path) -> String {
    let named = ["settings.gradle.kts", "settings.gradle"].iter().find_map(|file| {
        let text = std::fs::read_to_string(root.join(file)).ok()?;
        let value = text.lines().find_map(|l| l.trim().strip_prefix("rootProject.name"))?;
        let value = value.trim_start().strip_prefix('=')?.trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let name = value[1..].split(quote).next()?.trim();
        // Skip names built from variables, like `"$prefix-app"`.
        (!name.is_empty() && !name.contains('$')).then(|| name.to_string())
    });
    named.unwrap_or_else(|| root.file_name().unwrap_or_default().to_string_lossy().to_string())
}

/// Whether a path from the index is inside the project: relative, with no `..`. The index file
/// lives in the project folder, so a cloned repository could ship one that points elsewhere.
pub(super) fn in_project(rel: &str) -> bool {
    use std::path::Component;
    !rel.is_empty() && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// Whether a project file is really somewhere else: a symlink, or inside a linked folder, that
/// points outside `root`. A cloned project could include one pointing at any file on the machine.
pub(super) fn leads_outside(root: &Path, path: &Path) -> bool {
    path.starts_with(root) && path.canonicalize().is_ok_and(|real| !real.starts_with(root))
}

/// Every file under `root` that the project tree shows, relative to it.
pub(super) fn list_files(root: &Path) -> Vec<String> {
    let others = inner_worktrees(root);
    let mut builder = ignore::WalkBuilder::new(root);
    builder.hidden(true).follow_links(false).filter_entry(move |e| {
        if !e.file_type().is_some_and(|t| t.is_dir()) {
            return true;
        }
        match e.file_name().to_string_lossy().as_ref() {
            _ if others.iter().any(|o| o == e.path()) => false,
            "node_modules" => false,
            "build" => !e
                .path()
                .parent()
                .is_some_and(|p| p.join("build.gradle.kts").exists() || p.join("build.gradle").exists()),
            _ => true,
        }
    });
    let mut out: Vec<String> = builder
        .build()
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .filter_map(|e| e.path().strip_prefix(root).ok().map(|p| p.to_string_lossy().replace('\\', "/")))
        .collect();
    out.sort();
    out
}

/// Whether a change to this path (relative to the project) matters to the editor. Build output,
/// caches and git internals don't. Commits and checkouts do, and show up as changes to HEAD or a
/// branch ref.
pub(crate) fn worth_watching(rel: &Path) -> bool {
    let parts: Vec<_> = rel.iter().map(|p| p.to_string_lossy()).collect();
    if parts.first().is_some_and(|p| p == ".git") {
        return parts.len() == 2 && parts[1] == "HEAD" || parts.get(1).is_some_and(|p| p == "refs");
    }
    let in_sources = parts.iter().any(|p| p == "src");
    !parts.iter().any(|p| {
        matches!(p.as_ref(), ".lightdroid" | ".gradle" | ".idea" | ".kotlin" | ".git" | "node_modules")
            || p.starts_with("bazel-")
            || (p == "build" && !in_sources)
    })
}

/// Watches the project folder, and the git folder when it's elsewhere (a worktree, or a project
/// inside a bigger repository). The first change after a quiet spell sends one `FsChanged`. Further
/// changes are held back until that one is handled.
pub(super) fn watch(
    root: &Path,
    pending: Arc<std::sync::atomic::AtomicBool>,
    tx: Sender<Msg>,
    ctx: egui::Context,
) -> Option<notify::RecommendedWatcher> {
    use notify::Watcher;
    use std::sync::atomic::Ordering;
    let base = root.to_path_buf();
    let git = git_dir(root).filter(|git| !git.starts_with(root)).map(|git| git.canonicalize().unwrap_or(git));
    let refs = git.as_deref().map(|git| common_dir(git).join("refs"));
    let (head, branches) = (git.as_deref().map(|git| git.join("HEAD")), refs.clone());
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        if matches!(event.kind, notify::EventKind::Access(_)) {
            return;
        }
        let relevant = event.paths.iter().any(|p| {
            p.strip_prefix(&base).is_ok_and(worth_watching)
                || head.as_ref() == Some(p)
                || branches.as_ref().is_some_and(|refs| p.starts_with(refs))
        });
        if relevant && !pending.swap(true, Ordering::Relaxed) {
            let _ = tx.send(Msg::FsChanged);
            ctx.request_repaint();
        }
    })
    .ok()?;
    watcher.watch(root, notify::RecursiveMode::Recursive).ok()?;
    // Without these the project still opens and watches its own files.
    if let (Some(git), Some(refs)) = (git, refs) {
        let _ = watcher.watch(&git, notify::RecursiveMode::NonRecursive);
        let _ = watcher.watch(&refs, notify::RecursiveMode::Recursive);
    }
    Some(watcher)
}

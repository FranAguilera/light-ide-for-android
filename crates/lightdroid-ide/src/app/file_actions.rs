//! Creating, renaming and moving files, and the project tree's menu.

use super::*;

pub(super) struct NewTest {
    pub(super) class: String,
    pub(super) name: String,
    pub(super) package: String,
    pub(super) java: bool,
    pub(super) places: Vec<testnav::Place>,
    pub(super) at: usize,
}

impl App {
    pub(super) fn tree_action(&mut self, action: TreeAction, ctx: &egui::Context) {
        let open_with = |args: &[&std::ffi::OsStr]| {
            let _ = std::process::Command::new("open").args(args).spawn();
        };
        match action {
            TreeAction::Open(path) => {
                self.open_file(&path, None);
                // It's already visible where it was clicked, so don't scroll.
                self.tree_scrolled_to = Some(path);
            }
            TreeAction::New(kind, dir) => {
                self.dialog = Some(Dialog::New { kind, dir, name: String::new(), focus: true, error: String::new() })
            }
            TreeAction::Rename(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                // A source file named after the class it declares.
                let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
                let code = matches!(path.extension().and_then(|e| e.to_str()), Some("kt" | "java"));
                let class = (code && std::fs::read_to_string(&path).is_ok_and(|text| scope::mentions(&text, &stem)))
                    .then_some(stem);
                self.dialog = Some(Dialog::Rename {
                    path,
                    name,
                    refs: class.is_some(),
                    class,
                    focus: true,
                    error: String::new(),
                });
            }
            TreeAction::Delete(path) => self.ask_delete(path),
            TreeAction::CopyPath(path, absolute) => {
                ctx.copy_text(if absolute { path.to_string_lossy().to_string() } else { self.rel(&path) });
            }
            TreeAction::FindUsages(path) => {
                let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
                self.navigate(Nav::Usages(stem));
            }
            TreeAction::FindIn(dir) => self.open_files_search(ctx, false, Some(&dir)),
            TreeAction::ReplaceIn(dir) => self.open_files_search(ctx, true, Some(&dir)),
            TreeAction::RevealInFinder(path) => open_with(&["-R".as_ref(), path.as_os_str()]),
            TreeAction::OpenInTerminal(dir) => open_with(&["-a".as_ref(), "Terminal".as_ref(), dir.as_os_str()]),
            TreeAction::OpenInAndroidStudio(path) => {
                open_with(&["-a".as_ref(), "Android Studio".as_ref(), path.as_os_str()])
            }
            TreeAction::CompareBranch => self.pick_project_branch(),
            TreeAction::RunTests(path) => self.start_tests_in(&path, ctx),
            TreeAction::Reload => {
                if let Some(tree) = &mut self.tree {
                    tree.forget_ignored();
                }
                self.files_changed(ctx)
            }
        }
    }

    pub(super) fn ask_new(&mut self) {
        let Some(root) = self.root.clone() else { return };
        let open = self.tabs.get(self.active).map(|b| b.path.clone());
        let dir = open.as_ref().and_then(|p| p.parent()).map_or(root, Path::to_path_buf);
        let in_res = dir.components().any(|c| c.as_os_str() == "res");
        let kind = match open.as_ref().and_then(|p| p.extension()).and_then(|e| e.to_str()) {
            Some("kt") => NewKind::KotlinClass,
            Some("java") => NewKind::JavaClass,
            Some("xml") if in_res => NewKind::XmlResource,
            _ => NewKind::File,
        };
        self.dialog = Some(Dialog::New { kind, dir, name: String::new(), focus: true, error: String::new() });
    }

    /// ⌘⇧T: from a class to its test, or from a test to its class. Asks which when there are
    /// several, and offers to create a test when there's none.
    pub(super) fn go_to_test(&mut self) {
        let (Some(root), Some(buf)) = (self.root.clone(), self.tabs.get(self.active)) else { return };
        let (rel, line) = (buf.rel.clone(), buf.cursor.line);
        let java = rel.ends_with(".java");
        if !java && !rel.ends_with(".kt") {
            return self.no_test_here(format!("{} is not a Kotlin or Java file: it has no test", testnav::stem(&rel)));
        }
        if self.files.is_empty() {
            return self.no_test_here("Still listing the project's files: try again in a moment".to_string());
        }
        let declared = |name: &str| {
            let hits = self.index.as_ref().and_then(|index| index.defs(name, None, None, 50).ok()).unwrap_or_default();
            let is_type = |h: &SymbolHit| h.container.is_empty() && !matches!(h.kind.as_str(), "fun" | "property");
            hits.into_iter().filter(is_type).map(|h| (h.path, (h.line, h.col))).collect::<Vec<_>>()
        };
        let mut found: Vec<(String, Option<(u32, u32)>)> = if testnav::is_test(&rel) {
            let found = testnav::classes_of(&self.files, &rel, declared);
            if found.is_empty() {
                return self.no_test_here(format!("No class found that {} is named after", testnav::stem(&rel)));
            }
            found
        } else {
            let names: Vec<String> = testnav::types(&buf.text).into_iter().map(|(_, name)| name).collect();
            let is_type = |name: &str| !declared(name).is_empty();
            testnav::tests_of(&self.files, &rel, &names, is_type).into_iter().map(|f| (f.clone(), None)).collect()
        };
        match found.len() {
            0 => {
                let class = testnav::class_at(&rel, &buf.text, line);
                let qualified = testrun::class_name(&buf.path, &buf.text);
                let test = NewTest {
                    name: format!("{class}Test"),
                    class,
                    package: qualified.rsplit_once('.').map_or(String::new(), |(package, _)| package.to_string()),
                    java,
                    places: testnav::places(&root, &rel),
                    at: 0,
                };
                self.dialog = Some(Dialog::NewTest { test, focus: true, error: String::new() });
            }
            1 => {
                let (rel, pos) = found.remove(0);
                self.open_rel(&rel, pos);
            }
            _ => {
                let item = |(rel, pos): (String, Option<(u32, u32)>)| PaletteItem {
                    rank: 0,
                    icon: tree::quick_file_icon(&rel),
                    title: rel.rsplit('/').next().unwrap_or(&rel).to_string(),
                    detail: rel.rsplit_once('/').map_or(String::new(), |(dir, _)| dir.to_string()),
                    rel,
                    pos,
                };
                let choices = found.into_iter().map(item).collect();
                self.palette = Some(Palette { mode: PaletteMode::Tests, focus: true, choices, ..Default::default() });
            }
        }
    }

    pub(super) fn no_test_here(&mut self, why: String) {
        self.find_rows.clear();
        self.find_title = why;
        self.show_tool(BottomTab::Find);
    }

    pub(super) fn create_test(&mut self, test: &NewTest, ctx: &egui::Context) -> Result<(), String> {
        let (Some(root), Some(place)) = (self.root.clone(), test.places.get(test.at)) else { return Ok(()) };
        let ext = if test.java { "java" } else { "kt" };
        let name = test.name.trim();
        let name = name.strip_suffix(&format!(".{ext}")).unwrap_or(name);
        fileops::identifier(name)?;
        let rel = format!("{}/{name}.{ext}", place.dir).trim_start_matches('/').to_string();
        let target = root.join(&rel);
        if target.exists() {
            return Err(format!("{name}.{ext} already exists there"));
        }
        if leads_outside(&root, &target) {
            return Err("That folder is a link that leads outside the project".to_string());
        }
        let annotation = testnav::annotation(&root, &self.files, &place.dir, test.java);
        let (text, at) = testnav::template(name, &test.package, annotation, place.on_device, test.java);
        std::fs::create_dir_all(root.join(&place.dir)).map_err(|e| e.to_string())?;
        std::fs::write(&target, text).map_err(|e| e.to_string())?;
        self.files_changed(ctx);
        // Add it to the file list right away, so ⌘⇧T works before indexing ends.
        if !self.files.contains(&rel) {
            self.files.push(rel);
        }
        self.open_file(&target, Some(at));
        Ok(())
    }

    pub(super) fn create_new(
        &mut self,
        kind: NewKind,
        dir: &Path,
        name: &str,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a name".to_string());
        }
        if kind == NewKind::Directory {
            // `a.b.c` under a source root is a package: nested folders.
            let target = dir.join(fileops::directory(name, fileops::package_of(dir).is_some())?);
            if target.exists() {
                return Err(format!("{} already exists", target.display()));
            }
            std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            if let Some(tree) = &mut self.tree {
                tree.pin(&target);
            }
            return Ok(());
        }
        let (file, content) = fileops::template(kind, name, dir)?;
        let target = dir.join(&file);
        if target.exists() {
            return Err(format!("{file} already exists"));
        }
        std::fs::write(&target, content).map_err(|e| e.to_string())?;
        self.files_changed(ctx);
        self.open_file(&target, None);
        Ok(())
    }

    pub(super) fn rename_path(
        &mut self,
        path: &Path,
        name: &str,
        class: Option<&str>,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.contains('/') {
            return Err("Enter a name without slashes".to_string());
        }
        let target = path.with_file_name(name);
        if target == path {
            return Ok(());
        }
        if target.exists() {
            return Err(format!("{name} already exists"));
        }
        self.save_all();
        std::fs::rename(path, &target).map_err(|e| e.to_string())?;
        let was_active = self.tabs.get(self.active).map(|b| b.path.clone());
        self.tabs.retain(|b| !b.path.starts_with(path));
        self.active = self.active.min(self.tabs.len().saturating_sub(1));

        let new_stem = target.file_stem().unwrap_or_default().to_string_lossy().to_string();
        if let (Some(old), Some(root)) = (class.filter(|old| *old != new_stem), self.root.clone()) {
            // By name, like everything else here: every whole-word use of the old class name in
            // source and resource files.
            let (old_rel, new_rel) = (self.rel(path), self.rel(&target));
            let files: Vec<String> = self
                .files
                .iter()
                .map(|f| if *f == old_rel { new_rel.clone() } else { f.clone() })
                .filter(|f| edit::in_scope(f, "", "*.kt *.kts *.java *.xml"))
                .collect();
            let opts = edit::Opts { case: true, words: true };
            let (changed, total, _) = edit::replace_in_files(&root, &files, old, &new_stem, opts);
            self.find_rows.clear();
            self.find_title = format!("Renamed {old} to {new_stem}: {total} uses in {changed} files");
            self.show_tool(BottomTab::Find);
        }
        self.files_changed(ctx);
        if was_active.as_deref() == Some(path) {
            self.open_file_raw(&target, None);
        }
        Ok(())
    }
}

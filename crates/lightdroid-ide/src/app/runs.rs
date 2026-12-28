//! Building, installing and testing.

use super::*;

pub(super) const MAX_LOG_LINES: usize = 20_000;

pub(super) const MOST_BUILD_ERRORS: usize = 500;

impl App {
    pub(super) fn on_log(&mut self, line: String) {
        if let Some(choices) = android::ambiguous_task(&line) {
            self.task_choices = Some(choices);
        }
        if let Some(mut error) = problems::build_error(&line).filter(|_| self.build_errors.len() < MOST_BUILD_ERRORS) {
            self.build_errors.push(error.clone());
            if let Some(buf) = self.tabs.iter_mut().find(|b| b.path == error.path) {
                error.text = problems::line_text(&buf.text, error.line);
                buf.problems.build.push(error);
                buf.problems.built = None;
            }
        }
        self.push_log(line);
    }

    pub(super) fn forget_build_errors(&mut self) {
        self.build_errors.clear();
        for buf in &mut self.tabs {
            buf.problems.build.clear();
            buf.problems.built = None;
        }
    }

    pub(super) fn push_log(&mut self, line: String) {
        if self.log.len() >= MAX_LOG_LINES {
            self.log.drain(..MAX_LOG_LINES / 10);
            self.log_dropped += (MAX_LOG_LINES / 10) as u64;
        }
        self.log.push(line);
    }

    pub(super) fn clear_log(&mut self) {
        self.log_dropped += self.log.len() as u64;
        self.log.clear();
    }

    pub(super) fn test_command(&self) -> Option<String> {
        let (root, buf) = (self.root.as_ref()?, self.tabs.get(self.active)?);
        if !self.tests_enabled {
            return None;
        }
        let template = match testrun::kind(&buf.rel)? {
            testrun::Kind::Unit => &self.test_cmd,
            testrun::Kind::Instrumented => &self.android_test_cmd,
        };
        if template.trim().is_empty() {
            return None;
        }
        Some(self.with_known_tasks(testrun::command(template, root, &buf.path, &buf.text)))
    }

    /// When a test task was ambiguous because the project has flavors, runs
    /// the tests again with the variant Install uses, and remembers that for
    /// the project.
    pub(super) fn retry_tests_in_install_variant(&mut self, ctx: &egui::Context) {
        let Some((asked, tasks)) = &self.task_choices else { return };
        let Some(path) = self.last_test_target.clone() else { return };
        let Some(task) = android::same_variant(&self.install_command, tasks) else { return };
        let asked = asked.clone();
        self.remember_task_alias(asked.clone(), task.clone());
        self.start_tests_in(&path, ctx);
        self.push_log(format!("{asked} is ambiguous, so running {task}, the variant Install uses."));
    }

    pub(super) fn remember_task_alias(&mut self, asked: String, task: String) {
        let here = self.root.as_ref().map(|r| r.to_string_lossy().to_string()).unwrap_or_default();
        self.task_aliases.retain(|(project, was, _)| !(*project == here && *was == asked));
        self.task_aliases.push((here, asked, task));
    }

    pub(super) fn with_known_tasks(&self, mut line: String) -> String {
        let here = self.root.as_ref().map(|root| root.to_string_lossy().to_string()).unwrap_or_default();
        for (_, asked, task) in self.task_aliases.iter().filter(|(project, ..)| *project == here) {
            line = line.replace(asked.as_str(), task);
        }
        line
    }

    pub(super) fn start_tests_in(&mut self, path: &Path, ctx: &egui::Context) {
        let Some(root) = self.root.clone().filter(|_| self.tests_enabled) else { return };
        let template = |kind| match kind {
            testrun::Kind::Unit => self.test_cmd.clone(),
            testrun::Kind::Instrumented => self.android_test_cmd.clone(),
        };
        let found = if path.is_dir() {
            testrun::folder(path).and_then(|(kind, _)| testrun::folder_command(&template(kind), &root, path))
        } else {
            let text = std::fs::read_to_string(path).unwrap_or_default();
            testrun::kind(&self.rel(path))
                .map(template)
                .filter(|template| !template.trim().is_empty())
                .map(|template| (testrun::command(&template, &root, path, &text), testrun::class_name(path, &text)))
        };
        match found {
            Some((line, tests)) => {
                let line = self.with_known_tasks(line);
                self.run_tests(line, path, tests, ctx);
            }
            None => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.push_log(format!(
                    "Cannot run the tests in {name}: the test command under Settings names no {{class}} to narrow it to"
                ));
                self.show_tool(BottomTab::Build);
            }
        }
    }

    pub(super) fn start_tests(&mut self, ctx: &egui::Context) {
        let (Some(line), Some(buf)) = (self.test_command(), self.tabs.get(self.active)) else { return };
        let (path, class) = (buf.path.clone(), testrun::class_name(&buf.path, &buf.text));
        self.run_tests(line, &path, class, ctx);
    }

    /// Runs a test command for the file or folder at `at`. `tests` is the class, or classes
    /// (`package.*`), to list results for afterwards.
    pub(super) fn run_tests(&mut self, line: String, at: &Path, tests: String, ctx: &egui::Context) {
        let Some(project) = self.root.clone() else { return };
        if self.run.is_some() {
            return;
        }
        self.save_all();
        self.clear_log();
        self.forget_build_errors();
        self.task_choices = None;
        self.show_tool(BottomTab::Build);
        self.last_run_ok = None;
        self.last_test_target = Some(at.to_path_buf());
        let handle = RunHandle::default();
        self.run = Some(handle.clone());
        // Per-test results come from the reports the build writes.
        let module = project.join(testrun::module_dir(&project, at));
        let since = std::time::SystemTime::now();
        // `./gradlew` and similar run from the file's Gradle build, which isn't always the project
        // folder. Other commands run from the project.
        let run_in = if line.starts_with("./") { testrun::gradle_root(&project, at) } else { project.clone() };
        android::run_command(
            RunRequest { project: run_in, sdk: self.sdk.clone(), serial: self.serial.clone(), gradle_args: line },
            ("Tests passed", "Tests failed"),
            move || testrun::report(&module, &tests, since),
            handle,
            self.tx.clone(),
            ctx.clone(),
        );
    }

    pub(super) fn start_run(&mut self, ctx: &egui::Context) {
        let Some(project) = self.root.clone() else { return };
        if self.run.is_some() {
            return;
        }
        for buf in &mut self.tabs {
            let _ = buf.save();
        }
        self.clear_log();
        self.forget_build_errors();
        self.task_choices = None;
        self.last_test_target = None;
        self.show_tool(BottomTab::Build);
        self.last_run_ok = None;
        let installs = self.install_command.contains("install");
        if installs && !self.devices.iter().any(|d| d.state == "device") {
            // The device list can be half a minute old, so check again before saying there's none.
            if self.sdk.is_some() && !std::mem::take(&mut self.devices_checked) {
                if self.run_waiting.is_none() {
                    self.run_waiting = Some(Instant::now());
                    self.device_watch.ask();
                }
                self.push_log("Looking for devices…".to_string());
                return;
            }
            let why = if self.sdk.is_some() {
                "No device connected. Start an emulator from the device menu, or plug in a phone."
            } else {
                // Without the SDK there's no adb to install with and no emulators to start.
                "Android SDK not found. Install Android Studio, or set sdk.dir in the project's \
                 local.properties or ANDROID_HOME, then open the project again."
            };
            self.push_log(why.to_string());
            self.last_run_ok = Some(false);
            return;
        }
        // Gradle tasks run from the project's Gradle build, which isn't always its top folder.
        let mut gradle_dir = project.clone();
        if let Some(tasks) = android::gradle_args_of(&self.install_command) {
            let open = self.tabs.get(self.active).map(|buf| buf.path.clone());
            match testrun::gradle_build_for(&project, open.as_deref(), &tasks) {
                Ok(dir) => {
                    if dir != project {
                        self.push_log(format!("Using the Gradle build in {}", self.rel(&dir)));
                    }
                    gradle_dir = dir;
                }
                Err(builds) if !builds.is_empty() => {
                    let names: Vec<String> = builds.iter().map(|b| self.rel(b)).collect();
                    self.push_log(format!(
                        "This project has no gradlew at the top, and several Gradle builds: {}.",
                        names.join(", ")
                    ));
                    self.push_log(
                        "Open a file from the one you mean, or name one of its modules beside Install.".to_string(),
                    );
                    self.last_run_ok = Some(false);
                    return;
                }
                // No wrapper at all: the run reports the missing gradlew.
                Err(_) => {}
            }
        }
        let handle = RunHandle::default();
        self.run = Some(handle.clone());
        let request = |gradle_args: String| RunRequest {
            project: gradle_dir.clone(),
            sdk: self.sdk.clone(),
            serial: self.serial.clone(),
            gradle_args,
        };
        match android::gradle_args_of(&self.install_command) {
            // Gradle tasks: build, install, then launch the installed app.
            Some(args) => android::run(request(args), handle, self.tx.clone(), ctx.clone()),
            // Another build tool: run its command as written.
            None => android::run_command(
                request(self.install_command.trim().to_string()),
                ("Finished", "Failed"),
                Vec::new,
                handle,
                self.tx.clone(),
                ctx.clone(),
            ),
        }
    }
}

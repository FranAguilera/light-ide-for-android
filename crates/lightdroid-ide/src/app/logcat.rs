//! Logcat: its lines, filter and devices.

use super::*;

/// The device log: `adb logcat` for the selected device, read only while the Logcat tab is visible.
#[derive(Default)]
pub(super) struct LogcatView {
    pub(super) stream: Option<android::Logcat>,
    pub(super) serial: Option<String>,
    pub(super) lines: Vec<LogLine>,
    /// Lines dropped from the start of `lines` to keep it under the limit.
    pub(super) dropped: u64,
    pub(super) selection: console::Selection,
    /// Indexes into `lines` of the lines that pass the filter.
    pub(super) shown: Vec<usize>,
    pub(super) filter: String,
    /// Lowest level to show, as an index into [`LOG_LEVELS`].
    pub(super) level: usize,
    /// Show lines from every app, not only the project's.
    pub(super) all_apps: bool,
    /// The filter, level and `all_apps` that `shown` was built for.
    pub(super) applied: (String, usize, bool),
    pub(super) paused: bool,
    pub(super) note: Option<String>,
    pub(super) app: Option<String>,
    /// Process names by pid. Empty for a process that ended before it was looked up.
    pub(super) procs: HashMap<u32, String>,
    pub(super) unknown: Vec<u32>,
    pub(super) asking: Vec<u32>,
    pub(super) asked: Option<Instant>,
}

pub(super) struct LogLine {
    /// `' '` for a line without a level.
    pub(super) level: char,
    pub(super) pid: u32,
    pub(super) text: String,
}

pub(super) const LOG_LEVELS: [(&str, &str); 5] =
    [("Verbose", "V"), ("Debug", "D"), ("Info", "I"), ("Warn", "W"), ("Error", "EFA")];

#[derive(Debug, PartialEq, Eq)]
pub(super) enum LogTerm {
    Text(String),
    Tag(String),
    Package(String),
    Message(String),
    Crash,
}

impl LogcatView {
    pub(super) fn process(&self, pid: u32) -> &str {
        self.procs.get(&pid).map_or("", String::as_str)
    }

    pub(super) fn passes(&self, line: &LogLine, terms: &[(bool, LogTerm)]) -> bool {
        let severe = LOG_LEVELS[self.level..].iter().any(|(_, letters)| letters.contains(line.level));
        if !(severe || (self.level == 0 && line.level == ' ')) {
            return false;
        }
        let process = self.process(line.pid);
        // A `package:` term in the filter decides which apps to show.
        let named = terms.iter().any(|(_, t)| matches!(t, LogTerm::Package(_)));
        if !self.all_apps && !named && self.app.as_ref().is_some_and(|app| !is_app(process, app)) {
            return false;
        }
        if terms.is_empty() {
            return true;
        }
        let parts = android::log_parts(&line.text);
        let (tag, message) = parts.as_ref().map_or(("", line.text.as_str()), |p| (p.tag, p.message));
        let (process, tag, message) = (process.to_lowercase(), tag.to_lowercase(), message.to_lowercase());
        terms.iter().all(|(not, term)| {
            let hit = match term {
                LogTerm::Text(t) => process.contains(t) || tag.contains(t) || message.contains(t),
                LogTerm::Tag(t) => tag.contains(t),
                // Compare with the name as the device reports it, since an id can have capitals.
                LogTerm::Package(t) if t == "mine" => {
                    self.app.as_ref().is_some_and(|app| is_app(self.process(line.pid), app))
                }
                LogTerm::Package(t) => process.contains(t),
                LogTerm::Message(t) => message.contains(t),
                LogTerm::Crash => android::is_crash(line.level, parts.as_ref().map_or("", |p| p.tag)),
            };
            hit != *not
        })
    }

    pub(super) fn refilter(&mut self) {
        let terms = log_terms(&self.filter);
        self.shown = (0..self.lines.len()).filter(|&i| self.passes(&self.lines[i], &terms)).collect();
        self.applied = (self.filter.clone(), self.level, self.all_apps);
    }

    pub(super) fn push(&mut self, new: Vec<String>) {
        let terms = log_terms(&self.filter);
        for (n, text) in new.into_iter().enumerate() {
            // Resuming from a timestamp repeats the line it came from.
            if n == 0 && self.lines.last().is_some_and(|last| last.text == text) {
                continue;
            }
            let parts = android::log_parts(&text);
            let (level, pid) = parts.as_ref().map_or((' ', 0), |p| (p.level, p.pid));
            if let Some((started, name)) = parts.as_ref().and_then(|p| android::started_process(p.message)) {
                self.procs.insert(started, name.to_string());
            }
            if pid != 0 && !self.procs.contains_key(&pid) && !self.unknown.contains(&pid) && !self.asking.contains(&pid)
            {
                self.unknown.push(pid);
            }
            let line = LogLine { level, pid, text };
            if self.passes(&line, &terms) {
                self.shown.push(self.lines.len());
            }
            self.lines.push(line);
        }
        if self.lines.len() > MAX_LOG_LINES {
            self.lines.drain(..MAX_LOG_LINES / 10);
            self.dropped += (MAX_LOG_LINES / 10) as u64;
            self.refilter();
        }
    }

    pub(super) fn name_processes(&mut self, found: Vec<(u32, String)>) {
        self.procs.extend(found);
        // A process that has ended keeps showing its pid.
        for pid in std::mem::take(&mut self.asking) {
            self.procs.entry(pid).or_default();
        }
        self.refilter();
    }

    pub(super) fn clear(&mut self) {
        self.dropped += self.lines.len() as u64;
        self.lines.clear();
        self.shown.clear();
    }

    pub(super) fn forget_device(&mut self) {
        self.clear();
        self.procs.clear();
        self.unknown.clear();
        self.asking.clear();
    }

    pub(super) fn text(&self) -> String {
        self.shown.iter().map(|&i| self.lines[i].text.as_str()).collect::<Vec<_>>().join("\n")
    }
}

impl App {
    /// Runs `adb logcat` for the selected device only while the Logcat tab is visible. A noisy
    /// device would otherwise keep the window repainting for a log nobody is reading.
    pub(super) fn sync_logcat(&mut self, ctx: &egui::Context) {
        let wanted = self.show_bottom && self.bottom == BottomTab::Logcat && !self.logcat.paused;
        let serial = self.serial.clone().filter(|_| wanted);
        if self.logcat.stream.as_ref().map(|s| &s.serial) == serial.as_ref() {
            self.ask_processes(ctx);
            return;
        }
        self.logcat.stream = None;
        let (Some(serial), Some(sdk)) = (serial, &self.sdk) else { return };
        if self.logcat.serial.as_ref() != Some(&serial) {
            self.logcat.forget_device();
            self.logcat.serial = Some(serial.clone());
        }
        let app = self.root.as_ref().and_then(|root| android::app_id(root, &self.install_command));
        if app != self.logcat.app {
            self.logcat.app = app;
            self.logcat.refilter();
        }
        self.logcat.asking.clear();
        // Resume from the last line shown, so nothing is missed while the tab was hidden.
        let since = self.logcat.lines.iter().rev().find_map(|l| android::log_stamp(&l.text)).map(str::to_string);
        match sdk.logcat(&serial, since.as_deref(), self.tx.clone(), ctx.clone()) {
            Ok(stream) => {
                self.logcat.stream = Some(stream);
                self.logcat.note = None;
            }
            Err(e) => {
                self.logcat.paused = true;
                self.logcat.note = Some(format!("could not start adb logcat: {e}"));
            }
        }
    }

    /// Checks the device list often only while it's visible or Install needs it, because each check
    /// starts `adb`. Install continues once the list is fresh.
    pub(super) fn watch_devices_keenly(&mut self, ctx: &egui::Context) {
        let booting = self.emulator_started.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(180));
        let watched = self.device_menu_open
            || booting
            || self.run.is_some()
            || self.run_waiting.is_some()
            || (self.show_bottom && self.bottom == BottomTab::Logcat);
        self.device_watch.set_watched(watched);
        if let Some(at) = self.run_waiting {
            // Don't let an unresponsive adb leave Install waiting.
            let wait = std::time::Duration::from_secs(3);
            if at.elapsed() >= wait {
                self.run_waiting = None;
                self.devices_checked = true;
            } else {
                ctx.request_repaint_after(wait - at.elapsed());
            }
        }
        if self.devices_checked && self.run.is_none() {
            self.start_run(ctx);
            self.devices_checked = false;
        }
    }

    /// Looks up the names of pids seen in the log, one request at a time and at most once a second.
    pub(super) fn ask_processes(&mut self, ctx: &egui::Context) {
        let log = &mut self.logcat;
        if log.stream.is_none() || log.unknown.is_empty() || !log.asking.is_empty() {
            return;
        }
        if let Some(wait) = log.asked.and_then(|at| std::time::Duration::from_secs(1).checked_sub(at.elapsed())) {
            ctx.request_repaint_after(wait);
            return;
        }
        let (Some(serial), Some(sdk)) = (&log.serial, &self.sdk) else { return };
        log.asking = std::mem::take(&mut log.unknown);
        log.asked = Some(Instant::now());
        sdk.processes(serial, self.tx.clone(), ctx.clone());
    }

    pub(super) fn logcat_bar(&mut self, ui: &mut egui::Ui) {
        let log = &mut self.logcat;
        ui.add(
            egui::TextEdit::singleline(&mut log.filter).desired_width(240.0).hint_text("Filter: words, -not, is:crash"),
        )
        .on_hover_text(
            "Words must all match, in the app name, tag or message.\n\
             -word leaves lines out.\n\
             tag:Name   package:name   package:mine   message:text   is:crash",
        );
        if let Some(app) = log.app.clone() {
            let mut only = !log.all_apps;
            ui.checkbox(&mut only, "Only this app").on_hover_text(format!("Only lines from {app}"));
            log.all_apps = !only;
        }
        egui::ComboBox::from_id_salt("log level").width(80.0).selected_text(LOG_LEVELS[log.level].0).show_ui(
            ui,
            |ui| {
                for (i, (name, _)) in LOG_LEVELS.iter().enumerate() {
                    ui.selectable_value(&mut log.level, i, *name);
                }
            },
        );
        if log.applied != (log.filter.clone(), log.level, log.all_apps) {
            log.refilter();
        }
        if self.serial.is_some() && ui.button(if log.paused { "Resume" } else { "Pause" }).clicked() {
            log.paused = !log.paused;
            log.note = None;
        }
        let quiet = |text: &str| egui::Button::new(RichText::new(text).color(theme().dim)).frame(false);
        if ui.add(quiet("Clear")).clicked() {
            log.clear();
        }
        let count = if log.shown.len() == log.lines.len() {
            format!("{} lines", log.lines.len())
        } else {
            format!("{} of {} lines", log.shown.len(), log.lines.len())
        };
        ui.label(RichText::new(count).color(theme().dim));
    }

    pub(super) fn logcat_rows(&mut self, ui: &mut egui::Ui) {
        let log = &self.logcat;
        let note = match (&log.note, &self.sdk, &self.serial) {
            (Some(note), _, _) => Some(note.as_str()),
            (_, None, _) => Some("Android SDK not found"),
            (_, _, None) => Some("No device. Connect one or start an emulator from the device menu."),
            _ => None,
        };
        if let Some(note) = note {
            ui.label(RichText::new(note).color(theme().dim));
        } else if let (true, false, false, Some(app)) =
            (log.shown.is_empty(), log.lines.is_empty(), log.all_apps, &log.app)
        {
            let why = format!("Nothing from {app} matches. Untick \"Only this app\" to see every app's lines.");
            ui.label(RichText::new(why).color(theme().dim));
        }
        let (mut copy, mut only) = (None, None);
        let mut selection = std::mem::take(&mut self.logcat.selection);
        let log = &self.logcat;
        let number = |row: usize| log.dropped + log.shown[row] as u64;
        let line = |row: usize| {
            let line = &log.lines[log.shown[row]];
            let color = match line.level {
                'E' | 'F' | 'A' => theme().red,
                'W' => theme().modified,
                'I' => theme().text,
                _ => theme().dim,
            };
            console::Line { text: log_row(&line.text, log.process(line.pid)), color, link: false }
        };
        let lines = console::Lines { count: log.shown.len(), number: &number, line: &line };
        let (area, _) = console::show(ui, "logcat", &lines, &mut selection);
        area.context_menu(|ui| {
            copy = selection_menu(ui, &mut selection, &lines);
            let clicked = selection.menu_row(&lines).map(|row| &log.lines[log.shown[row]]);
            if let Some(line) = clicked {
                if ui.button("Copy Line").clicked() {
                    copy = Some(line.text.clone());
                    ui.close();
                }
            }
            if ui.button("Copy Lines Shown").clicked() {
                copy = Some(log.text());
                ui.close();
            }
            let process = clicked.map_or("", |line| log.process(line.pid));
            if !process.is_empty() {
                ui.separator();
                if ui.button(format!("Show Only {process}")).clicked() {
                    only = Some(format!("package:{process}"));
                    ui.close();
                }
            }
        });
        self.logcat.selection = selection;
        if let Some(text) = copy {
            ui.ctx().copy_text(text);
        }
        if let Some(filter) = only {
            self.logcat.filter = filter;
        }
    }
}

/// Parses the filter: words that must all match, `-word` to exclude, and `tag:`, `package:`,
/// `message:` and `is:crash` like Android Studio. Each term comes with whether it excludes.
pub(super) fn log_terms(filter: &str) -> Vec<(bool, LogTerm)> {
    filter
        .split_whitespace()
        .filter_map(|word| {
            let (not, word) = word.strip_prefix('-').map_or((false, word), |w| (true, w));
            let low = word.to_lowercase();
            let term = match low.split_once(':') {
                Some(("is", "crash")) => LogTerm::Crash,
                Some(("tag", v)) if !v.is_empty() => LogTerm::Tag(v.to_string()),
                Some(("package", v)) if !v.is_empty() => LogTerm::Package(v.to_string()),
                Some(("message", v)) if !v.is_empty() => LogTerm::Message(v.to_string()),
                // Still being typed.
                Some(("is" | "tag" | "package" | "message", _)) => return None,
                _ if low.is_empty() => return None,
                _ => LogTerm::Text(low),
            };
            Some((not, term))
        })
        .collect()
}

/// Whether a process belongs to the app: same name, a suffixed build (`.debug`), or another of its
/// processes (`:sync`).
pub(super) fn is_app(process: &str, app: &str) -> bool {
    process.strip_prefix(app).is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', ':']))
}

/// A log line as shown: time, level, app (or pid when the app is unknown), tag and message.
pub(super) fn log_row(text: &str, process: &str) -> String {
    const WIDTH: usize = 28;
    let Some(p) = android::log_parts(text) else { return text.to_string() };
    let app = match process.chars().count() {
        0 => format!("pid {}", p.pid),
        n if n > WIDTH => format!("…{}", process.chars().skip(n - WIDTH + 1).collect::<String>()),
        _ => process.to_string(),
    };
    format!("{}  {}  {app:<WIDTH$}  {}: {}", p.stamp, p.level, p.tag, p.message)
}

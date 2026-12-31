//! The app's state. Each file in `app/` handles one part of it.

mod bottom_panel;
mod buffer;
pub(super) mod code_view;
mod completion;
mod deletion;
mod demo;
mod dialogs;
mod editing;
mod editor;
mod file_actions;
mod files;
mod find_bar;
mod git_info;
mod hover;
mod icons;
mod logcat;
mod lookup;
mod members;
mod messages;
mod navigation;
mod palette;
mod pictures;
mod project;
mod project_menu;
mod rename;
mod resources;
mod reviews;
mod runs;
mod saved_settings;
mod settings_window;
mod shortcuts;
mod side_panel;
mod startup;
mod tabs;
mod text;
mod text_search;
mod toolbar;
mod widgets;

#[cfg(test)]
pub(crate) use deletion::DeleteLookup;
pub(crate) use dialogs::dialog_box;
pub(crate) use git_info::read_branch;
pub(crate) use project::{project_name, worth_watching};
pub(crate) use shortcuts::{pinch_text, text_keys};

use crate::android::{self, Device, DeviceWatch, Msg, RunHandle, RunRequest, Sdk};
use crate::badge;
use crate::bazel;
use crate::catalog;
use crate::compare::{self, Compare};
use crate::complete;
use crate::console;
use crate::edit;
use crate::fileops;
use crate::format;
use crate::git;
use crate::gitwin::{self, GitWindow};
use crate::highlight::{self, Syntax};
use crate::implement;
use crate::install;
use crate::library;
use crate::markdown;
use crate::preview;
use crate::problems;
use crate::projects::{self, Project};
use crate::safe_delete;
use crate::scope;
use crate::shared;
use crate::theme::{self, theme};
use crate::tree::{self, NewKind, Tree, TreeAction};
use crate::uses;
use crate::versions;
use crate::{testnav, testrun};
use eframe::egui::{
    self, text::CCursor, text_selection::CCursorRange, Align, Align2, Color32, FontId, Galley, Key, Modifiers,
    RichText, Sense, TextBuffer,
};
use lightdroid_core::checkout::{common_dir, git_dir, inner_worktrees};
use lightdroid_core::extract::RefKind;
use lightdroid_core::index::{self, DEFAULT_DB};
use lightdroid_core::query::{Index, SymbolHit};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

// Each file in `app/` starts with `use super::*`, so it can see the others.
use bottom_panel::*;
use buffer::*;
use code_view::*;
use completion::*;
use deletion::*;
use dialogs::*;
use editing::*;
use editor::*;
use file_actions::*;
use find_bar::*;
use git_info::*;
use hover::*;
use icons::*;
use logcat::*;
use lookup::*;
use members::*;
use navigation::*;
use palette::*;
use pictures::*;
use project::*;
use project_menu::*;
use rename::*;
use resources::*;
use reviews::*;
use runs::*;
use saved_settings::*;
use shortcuts::*;
use side_panel::*;
use startup::*;
use tabs::*;
use text::*;
use text_search::*;
use toolbar::*;
use widgets::*;

pub const APP_NAME: &str = "Light IDE for Android";

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

const DEFAULT_CODE_SIZE: f32 = 13.0;

/// The install task used when the project doesn't name one.
const DEFAULT_INSTALL: &str = ":app:installDebug";

pub struct App {
    root: Option<PathBuf>,
    tree: Option<Tree>,
    branch: String,
    project_name: String,
    tabs: Vec<Buffer>,
    active: usize,

    index: Option<Index>,
    db_path: Option<PathBuf>,
    indexing: bool,
    index_status: String,

    bottom: BottomTab,
    log: Vec<String>,
    /// Lines dropped from the start of `log` to keep it under `MAX_LOG_LINES`.
    log_dropped: u64,
    log_selection: console::Selection,
    build_errors: Vec<problems::BuildError>,
    find_title: String,
    find_needle: String,
    find_rows: Vec<FindRow>,

    sdk: Option<Sdk>,
    devices: Vec<Device>,
    avds: Vec<String>,
    serial: Option<String>,
    install_command: String,
    /// The install task read from the build files, or `DEFAULT_INSTALL` until they've been read.
    install_guess: String,
    toolbar_fixed_width: f32,
    install_choices: Vec<install::Choice>,
    /// Bumped when class hierarchies may have changed (new index, or another file was edited), with
    /// the tab that was active then.
    hierarchy_version: (u64, usize),
    /// Install commands the user changed, per project folder. Other projects use `install_guess`.
    install_tasks: Vec<(String, String)>,
    /// Recent projects, newest first.
    projects: Vec<Project>,
    project_at: Option<usize>,
    /// When a task name was ambiguous: the name, and the tasks it could mean.
    task_choices: Option<(String, Vec<String>)>,
    /// The tab each split side last scrolled to, and the tab count, so it only scrolls again when
    /// those change.
    tab_scrolled_to: [(usize, usize); 2],
    /// Tasks the user picked for an ambiguous name in a command template (the Test button): project
    /// folder, name, task to run.
    task_aliases: Vec<(String, String, String)>,
    run: Option<RunHandle>,
    last_run_ok: Option<bool>,
    last_test_target: Option<PathBuf>,
    device_watch: DeviceWatch,
    device_menu_open: bool,
    emulator_started: Option<Instant>,
    run_waiting: Option<Instant>,
    devices_checked: bool,
    logcat: LogcatView,
    code_width_share: f32,

    palette: Option<Palette>,
    files: Vec<String>,
    tree_scrolled_to: Option<PathBuf>,
    recent: Vec<String>,
    back: Vec<Loc>,
    forward: Vec<Loc>,
    find: Option<FindBar>,
    files_search: Option<FilesSearch>,
    last_search: Option<FilesSearch>,
    dialog: Option<Dialog>,
    live_search: LiveSearch,
    branch_picker: Option<BranchPicker>,
    rename: Option<Rename>,
    /// What the last rename was, and the original contents of the files it changed.
    rename_undo: Option<(String, Vec<(PathBuf, String)>)>,
    /// A file compared with a branch, shown instead of the editor.
    compare: Option<Compare>,
    compare_window: Option<CompareWindow>,
    compare_place: Option<egui::Rect>,
    /// Open new comparisons in that window, because the user moved the last one there.
    compare_windowed: bool,
    theme_note: String,
    comparing: bool,
    changes: Option<ChangeSet>,
    show_project: bool,
    show_bottom: bool,
    show_about: bool,
    show_settings: bool,
    edit_install: bool,
    settings_completion: bool,
    library_found: Vec<(&'static str, String)>,
    library_detect: bool,
    library_set: Vec<(String, String)>,
    tests_enabled: bool,
    test_cmd: String,
    android_test_cmd: String,
    /// Text sizes for the editor, the bottom panel and the review windows.
    code_size: f32,
    panel_size: f32,
    review_size: f32,
    /// The last click was in the bottom panel, so ⌘+ and ⌘− zoom its text.
    last_click_in_panel: bool,
    /// ⌘⌫ deletes a file instead of a line when the last click was in the project tree and nothing
    /// was typed since, or when the mouse moved after the last key press.
    last_click_in_tree: bool,
    pointer_moved_last: bool,
    delete_seq: u64,
    demo_events: Vec<egui::Event>,
    demo_input: bool,
    shift_was_down: bool,
    last_shift_tap: Option<Instant>,
    menu: Option<crate::menu::AppMenu>,
    /// The Changes and History window, and where it was last, so it opens there again.
    git: Option<GitWindow>,
    git_place: Option<egui::Rect>,
    /// Theme for review windows and comparisons. Empty means the editor's theme.
    review_theme: String,
    review_font: String,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,

    started: Instant,
    scripted: bool,
    shot: Option<PathBuf>,
    /// Folder to save frames to for a demo recording, a few per second, named by milliseconds since
    /// start.
    record: Option<PathBuf>,
    record_next: f32,
    demo_from: f32,
    demo: Option<String>,
    demo_installs: bool,
    demo_enter: Option<f32>,
    was_focused: bool,
    split: Option<Split>,
    last_active_file: Option<PathBuf>,
    committed_head: String,
    ctx: egui::Context,
    watcher: Option<notify::RecommendedWatcher>,
    /// Navigation lookups run on other threads. Only the answer to the latest one is used.
    nav_tx: Sender<(u64, NavOutcome)>,
    hover_jobs: HoverJobs,
    complete_jobs: CompleteJobs,
    demo_keys: Vec<(f32, egui::Event)>,
    nav_rx: Receiver<(u64, NavOutcome)>,
    nav_seq: u64,
    nav_busy: Option<String>,
    palette_tx: Sender<(u64, String, Vec<PaletteItem>)>,
    palette_rx: Receiver<(u64, String, Vec<PaletteItem>)>,
    palette_seq: u64,
    /// Set by the file watcher until its report has been handled.
    disk_change_pending: Arc<std::sync::atomic::AtomicBool>,
    disk_changed_at: Option<Instant>,
    /// Files changed during indexing, so index again when it ends.
    index_again: bool,
    /// Projects closed while still being indexed.
    indexing_left: Vec<PathBuf>,
    /// Settings as last read from or written to disk. Anything different was changed in this
    /// window.
    saved_settings: HashMap<&'static str, String>,
    /// Save settings within a second instead of at the next autosave, so other windows see the
    /// change.
    save_soon: bool,
    mark_branch: bool,
    /// The window title and Dock icon branch last set, to avoid setting them every frame.
    title: (String, Option<String>),
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.name_window(&ctx);
        if self.demo_enter.is_some_and(|at| self.started.elapsed().as_secs_f32() > at) {
            self.demo_enter = None;
            ctx.input_mut(|i| {
                i.events.push(egui::Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
            });
        }
        let now = self.started.elapsed().as_secs_f32();
        // One key per frame, like a real keyboard.
        if self.demo_keys.first().is_some_and(|(at, _)| now > *at) {
            let (_, event) = self.demo_keys.remove(0);
            ctx.input_mut(|i| i.events.push(event));
            ctx.request_repaint();
        }
        if self.review_font != self.review_theme {
            self.review_font = self.review_theme.clone();
            setup_fonts(&ctx, &self.review_font);
            theme::fonts_changed();
        }
        testrun::ENABLED.store(self.tests_enabled, std::sync::atomic::Ordering::Relaxed);
        self.poll(&ctx);
        self.watch_devices_keenly(&ctx);
        // Handle changes from other programs once they've stopped for a moment.
        if let Some(at) = self.disk_changed_at {
            let wait = std::time::Duration::from_millis(400).saturating_sub(at.elapsed());
            if wait.is_zero() {
                self.disk_changed_at = None;
                self.disk_change_pending.store(false, std::sync::atomic::Ordering::Relaxed);
                self.sync_with_disk(&ctx);
            } else {
                ctx.request_repaint_after(wait);
            }
        }
        // Like IntelliJ: save when the window loses focus, and reload files changed by other tools
        // (a revert, a checkout, a delete) when it gets focus back.
        let focused = ctx.input(|i| i.focused);
        if focused != self.was_focused && !self.scripted {
            self.was_focused = focused;
            if focused {
                self.sync_with_disk(&ctx);
            } else {
                let mut saved = false;
                for buf in &mut self.tabs {
                    saved |= matches!(buf.save(), Ok(true));
                }
                if saved {
                    self.start_index(&ctx);
                }
            }
        }
        while let Some(id) = self.menu.as_ref().and_then(|m| m.poll()) {
            match id.as_str() {
                crate::menu::ABOUT => self.show_about = true,
                crate::menu::SETTINGS => self.show_settings = true,
                crate::menu::OPEN => {
                    if let Some(dir) = rfd::FileDialog::new().set_title("Open Project").pick_folder() {
                        self.open_project(&dir, &ctx);
                    }
                }
                crate::menu::QUIT => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                other => self.menu_action(other, &ctx),
            }
        }
        if self.palette.is_none() && self.files_search.is_none() && self.dialog.is_none() {
            self.shortcuts(&ctx);
        } else if self.dialog.is_none() {
            self.switch_search(&ctx);
        }
        // Recent files for ⌘E, newest first.
        if let Some(rel) = self.tabs.get(self.active).map(|b| b.rel.clone()) {
            if self.recent.first() != Some(&rel) {
                self.recent.retain(|r| r != &rel);
                self.recent.insert(0, rel);
                self.recent.truncate(50);
            }
        }
        // The toolbar and status bar are drawn on the window. The project panel, editor and bottom
        // panel are rounded panels on top of it.
        let margin = |left, right, top, bottom| egui::Margin { left, right, top, bottom };
        let back = egui::Frame::new().fill(theme().bg_window);
        let bar = back.inner_margin(egui::Margin::symmetric(6, 5));
        // macOS moves the window buttons back on every layout, so set their position every frame.
        frame.set_traffic_lights_position(&ctx, egui::Rangef::new(0.0, TOOLBAR), 14.0);
        egui::Panel::top("toolbar")
            .frame(back.inner_margin(margin(GAP, GAP, 0, 0)))
            .exact_size(TOOLBAR)
            .show_separator_line(false)
            .show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status").frame(bar).show_separator_line(false).show(ui, |ui| self.status_bar(ui));
        if self.bottom == BottomTab::Find && !self.has_found() {
            self.bottom = BottomTab::Build;
        }
        egui::Panel::left("strip")
            .frame(back)
            .show_separator_line(false)
            .resizable(false)
            .exact_size(STRIP)
            .show(ui, |ui| self.strip(ui));
        let (project, tools) = (self.show_project, self.show_bottom);
        if project {
            egui::Panel::left("project")
                .frame(back)
                .show_separator_line(false)
                .resizable(true)
                .default_size(300.0)
                .min_size(140.0)
                .show(ui, |ui| {
                    surface(ui, theme().bg_panel, margin(0, GAP / 2, 0, 0), margin(4, 4, 8, 6), |ui| {
                        self.project_panel(ui)
                    })
                });
        }
        self.sync_logcat(ui.ctx());
        let left = if project { GAP / 2 } else { 0 };
        if tools {
            egui::Panel::bottom("tools")
                .frame(back)
                .show_separator_line(false)
                .resizable(true)
                .default_size(230.0)
                .min_size(60.0)
                .show(ui, |ui| {
                    surface(ui, theme().bg_panel, margin(left, GAP, GAP / 2, 0), margin(4, 4, 6, 4), |ui| {
                        self.bottom_panel(ui)
                    })
                });
        }
        egui::CentralPanel::default().frame(back).show(ui, |ui| {
            let below = if tools { GAP / 2 } else { 0 };
            surface(ui, theme().bg_editor, margin(left, GAP, 0, below), margin(0, 0, 6, 6), |ui| self.editor_panel(ui))
        });
        self.palette_ui(&ctx);
        self.about_ui(&ctx);
        self.settings_ui(&ctx);
        self.files_search_ui(&ctx);
        self.check_members(&ctx);
        self.dialog_ui(&ctx);
        self.branch_picker_ui(&ctx);
        self.rename_ui(&ctx);
        self.git_ui(&ctx);
        self.compare_window_ui(&ctx);
        self.demo_hooks(&ctx);
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if self.demo_input {
            // Ignore the real mouse and keyboard during a scripted run, and send one event per
            // frame.
            raw.events.clear();
            if !self.demo_events.is_empty() {
                raw.events.push(self.demo_events.remove(0));
            }
            ctx.request_repaint();
        }
    }

    fn auto_save_interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(if self.save_soon && !self.scripted { 1 } else { 30 })
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.scripted {
            return;
        }
        self.save_soon = false;
        // The last window to save decides which project opens next time.
        if let Some(root) = &self.root {
            storage.set_string("root", root.to_string_lossy().to_string());
        }
        self.remember_install_task();
        let disk = settings_on_disk();
        self.take_projects(disk.get("projects").map(String::as_str));
        let mut ours = self.settings();
        for (key, now) in &disk {
            // Keep settings that only another window changed, such as its own position.
            if let Some(key) = PLACES.iter().find(|k| *k == key && !ours.iter().any(|(o, _)| o == *k)) {
                ours.push((key, now.clone()));
            }
        }
        for (key, value) in ours {
            let (last, now) = (self.saved_settings.get(key).map(String::as_str), disk.get(key).map(String::as_str));
            let written = match key {
                "projects" => value.clone(),
                "install_tasks" | "library_versions" => shared::lines(&value, last, now, 1),
                "task_aliases" => shared::lines(&value, last, now, 2),
                _ => shared::value(&value, last, now),
            };
            storage.set_string(key, written);
            self.saved_settings.insert(key, value);
        }
        // Unsaved edits are saved on quit, like IntelliJ.
        for buf in &mut self.tabs {
            let _ = buf.save();
        }
    }
}

#[cfg(test)]
#[path = "./app_test.rs"]
mod app_test;

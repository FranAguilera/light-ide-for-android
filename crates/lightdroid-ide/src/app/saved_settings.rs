//! Settings saved between runs, and shared between windows.

use super::*;

pub(super) const PLACES: [&str; 2] = ["git_window", "compare_window"];

impl App {
    pub(super) fn settings(&self) -> Vec<(&'static str, String)> {
        let tasks: Vec<String> = self.install_tasks.iter().map(|(p, t)| format!("{p}\t{t}")).collect();
        let aliases: Vec<String> = self.task_aliases.iter().map(|(p, a, t)| format!("{p}\t{a}\t{t}")).collect();
        let versions: Vec<String> = self.library_set.iter().map(|(f, v)| format!("{f}\t{v}")).collect();
        let on = |flag: &std::sync::atomic::AtomicBool| flag.load(std::sync::atomic::Ordering::Relaxed).to_string();
        let mut all = vec![
            ("install_tasks", tasks.join("\n")),
            ("projects", projects::to_text(&self.projects)),
            ("task_aliases", aliases.join("\n")),
            ("tests_enabled", self.tests_enabled.to_string()),
            ("test_cmd", self.test_cmd.clone()),
            ("android_test_cmd", self.android_test_cmd.clone()),
            ("code_size", self.code_size.to_string()),
            ("panel_size", self.panel_size.to_string()),
            ("review_size", self.review_size.to_string()),
            ("show_ignored", on(&crate::tree::SHOW_HIDDEN)),
            ("code_share", self.code_width_share.to_string()),
            ("library_detect", self.library_detect.to_string()),
            ("complete", on(&complete::ENABLED)),
            ("theme", theme::key().to_string()),
            ("review_theme", self.review_theme.clone()),
            ("library_versions", versions.join("\n")),
            ("compare_windowed", self.compare_windowed.to_string()),
            ("mark_branch", self.mark_branch.to_string()),
        ];
        for (key, place) in PLACES.into_iter().zip([self.git_place, self.compare_place]) {
            if let Some(r) = place {
                all.push((key, format!("{} {} {} {}", r.min.x, r.min.y, r.width(), r.height())));
            }
        }
        all
    }

    /// Picks up recent projects other windows added or removed. `disk` is the list in the settings
    /// file.
    pub(super) fn take_projects(&mut self, disk: Option<&str>) {
        let Some(disk) = disk else { return };
        let last = self.saved_settings.get("projects").map(String::as_str);
        let mut list = projects::from_text(&shared::lines(&projects::to_text(&self.projects), last, Some(disk), 1));
        for project in &mut list {
            project.missing = self.projects.iter().any(|p| p.path == project.path && p.missing);
        }
        self.projects = list;
        self.saved_settings.insert("projects", disk.to_string());
    }
}

pub(super) fn settings_on_disk() -> HashMap<String, String> {
    eframe::storage_dir("lightdroid-ide").and_then(|dir| shared::read(&dir.join("app.ron"))).unwrap_or_default()
}

pub(super) fn window_place(saved: &str) -> Option<egui::Rect> {
    let n: Vec<f32> = saved.split_whitespace().filter_map(|n| n.parse().ok()).collect();
    let ok = n.len() == 4 && n[2] >= 400.0 && n[3] >= 300.0 && n.iter().all(|v| v.is_finite());
    ok.then(|| egui::Rect::from_min_size(egui::pos2(n[0], n[1]), egui::vec2(n[2], n[3])))
}

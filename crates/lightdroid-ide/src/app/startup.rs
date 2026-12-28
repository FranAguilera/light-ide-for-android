//! Creating the app, and setting up fonts and style.

use super::*;

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, project: Option<PathBuf>, open: Option<String>) -> App {
        setup_style(&cc.egui_ctx, cc.storage.and_then(|s| s.get_string("theme")));
        let (tx, rx) = channel();
        let (nav_tx, nav_rx) = channel();
        let (hover_tx, hover_rx) = channel();
        let (complete_tx, complete_rx) = channel();
        let (pal_tx, pal_rx) = channel();
        let stored = |key: &str| cc.storage.and_then(|s| s.get_string(key));
        if stored("complete").as_deref() == Some("false") {
            complete::ENABLED.store(false, std::sync::atomic::Ordering::Relaxed);
        }
        if stored("show_ignored").as_deref() == Some("true") {
            crate::tree::SHOW_HIDDEN.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        // The bottom panel and review windows used to share the editor's size, so they start from
        // it.
        let text_size = |key: &str| {
            let size = stored(key).or_else(|| stored("code_size")).and_then(|v| v.parse::<f32>().ok());
            size.filter(|v| TEXT_SIZES.contains(v)).unwrap_or(DEFAULT_CODE_SIZE)
        };
        let mut app = App {
            root: None,
            tree: None,
            branch: String::new(),
            project_name: String::new(),
            tabs: Vec::new(),
            active: 0,
            index: None,
            db_path: None,
            indexing: false,
            index_status: String::new(),
            bottom: BottomTab::Build,
            log: Vec::new(),
            log_dropped: 0,
            log_selection: console::Selection::default(),
            build_errors: Vec::new(),
            find_title: String::new(),
            find_needle: String::new(),
            find_rows: Vec::new(),
            sdk: None,
            devices: Vec::new(),
            avds: Vec::new(),
            serial: None,
            install_command: DEFAULT_INSTALL.to_string(),
            install_guess: DEFAULT_INSTALL.to_string(),
            toolbar_fixed_width: 560.0,
            install_choices: Vec::new(),
            hierarchy_version: (1, 0),
            projects: projects::from_text(&stored("projects").unwrap_or_default()),
            project_at: None,
            install_tasks: stored("install_tasks")
                .map(|v| v.lines().filter_map(|l| l.split_once('\t')).map(|(p, t)| (p.into(), t.into())).collect())
                .unwrap_or_default(),
            task_choices: None,
            tab_scrolled_to: [(usize::MAX, 0); 2],
            task_aliases: stored("task_aliases")
                .map(|v| {
                    v.lines()
                        .filter_map(|l| {
                            let mut p = l.split('\t').map(str::to_string);
                            Some((p.next()?, p.next()?, p.next()?))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            run: None,
            last_run_ok: None,
            last_test_target: None,
            device_watch: DeviceWatch::default(),
            device_menu_open: false,
            emulator_started: None,
            run_waiting: None,
            devices_checked: false,
            logcat: LogcatView::default(),
            code_width_share: stored("code_share")
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| (0.1..=0.9).contains(v))
                .unwrap_or(0.5),
            palette: None,
            files: Vec::new(),
            tree_scrolled_to: None,
            recent: Vec::new(),
            back: Vec::new(),
            forward: Vec::new(),
            find: None,
            files_search: None,
            last_search: None,
            dialog: None,
            live_search: LiveSearch::default(),
            branch_picker: None,
            rename: None,
            rename_undo: None,
            compare: None,
            compare_window: None,
            compare_place: stored("compare_window").and_then(|v| window_place(&v)),
            compare_windowed: stored("compare_windowed").as_deref() == Some("true"),
            theme_note: String::new(),
            comparing: false,
            changes: None,
            demo_enter: None,
            was_focused: true,
            split: None,
            last_active_file: None,
            committed_head: String::new(),
            ctx: cc.egui_ctx.clone(),
            watcher: None,
            nav_tx,
            nav_rx,
            hover_jobs: HoverJobs { tx: hover_tx, rx: hover_rx, busy: false },
            complete_jobs: CompleteJobs { tx: complete_tx, rx: complete_rx, busy: false },
            demo_keys: Vec::new(),
            nav_seq: 0,
            nav_busy: None,
            palette_tx: pal_tx,
            palette_rx: pal_rx,
            palette_seq: 0,
            disk_change_pending: Arc::default(),
            disk_changed_at: None,
            index_again: false,
            indexing_left: Vec::new(),
            saved_settings: HashMap::new(),
            save_soon: false,
            mark_branch: stored("mark_branch").as_deref() == Some("true"),
            title: Default::default(),
            show_project: true,
            show_bottom: true,
            show_about: false,
            show_settings: false,
            edit_install: false,
            settings_completion: false,
            library_found: Vec::new(),
            library_detect: stored("library_detect").as_deref() != Some("false"),
            library_set: stored("library_versions")
                .unwrap_or_default()
                .lines()
                .filter_map(|l| l.split_once('\t'))
                .map(|(f, v)| (f.to_string(), v.to_string()))
                .collect(),
            tests_enabled: stored("tests_enabled").is_none_or(|v| v != "false"),
            test_cmd: stored("test_cmd").unwrap_or_else(|| testrun::UNIT.to_string()),
            android_test_cmd: stored("android_test_cmd").unwrap_or_else(|| testrun::INSTRUMENTED.to_string()),
            code_size: text_size("code_size"),
            panel_size: text_size("panel_size"),
            review_size: text_size("review_size"),
            last_click_in_panel: false,
            last_click_in_tree: false,
            pointer_moved_last: false,
            delete_seq: 0,
            demo_events: Vec::new(),
            demo_input: false,
            shift_was_down: false,
            last_shift_tap: None,
            menu: crate::menu::AppMenu::install(&cc.egui_ctx, APP_NAME),
            git: None,
            review_theme: stored("review_theme").unwrap_or_default(),
            review_font: String::new(),
            git_place: stored("git_window").and_then(|v| window_place(&v)),
            tx,
            rx,
            started: Instant::now(),
            scripted: std::env::var_os("LIGHTDROID_SHOT").is_some() || std::env::var_os("LIGHTDROID_RECORD").is_some(),
            record: std::env::var_os("LIGHTDROID_RECORD").map(PathBuf::from),
            record_next: 0.0,
            demo_from: 2.0,
            shot: std::env::var_os("LIGHTDROID_SHOT").map(PathBuf::from),
            demo: std::env::var("LIGHTDROID_DEMO").ok(),
            demo_installs: false,
        };
        app.saved_settings = app.settings().into_iter().collect();
        if app.scripted {
            // Screenshots show what the script opened, not the user's recent projects.
            app.projects.clear();
        } else if stored("projects").is_none() {
            // Projects saved before the list existed: those with their own install command.
            let known: Vec<PathBuf> = app.install_tasks.iter().map(|(path, _)| path.into()).collect();
            app.projects = known.iter().map(|path| Project::read(path)).filter(|p| !p.missing).collect();
        }
        let project = project.or_else(|| stored("root").map(PathBuf::from)).filter(|p| p.is_dir());
        if let Some(p) = project {
            app.open_project(&p, &cc.egui_ctx);
        }
        if let Some(spec) = open {
            let (file, line) = match spec.rsplit_once(':') {
                Some((f, l)) if l.parse::<u32>().is_ok() => (f.to_string(), l.parse().ok()),
                _ => (spec, None),
            };
            let path = app.root.as_ref().map_or_else(|| PathBuf::from(&file), |r| r.join(&file));
            app.open_file_raw(&path, line.map(|l| (l, 1)));
        }
        app
    }
}

/// Turns off a font's ligatures, so `!=` and `>=` show as typed. The text layout always applies the
/// `calt` and `liga` features, so they're renamed in the font's feature table. The new names sort
/// the same, so the table stays in order. Does nothing to a font collection or a font it can't
/// read.
pub(super) fn without_ligatures(font: &mut [u8]) {
    let u16_at = |d: &[u8], at: usize| d.get(at..at + 2).map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])));
    let u32_at = |d: &[u8], at: usize| d.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let Some(tables) = u16_at(font, 4) else { return };
    let gsub = (0..tables).map(|i| 12 + i * 16).find(|&rec| font.get(rec..rec + 4) == Some(b"GSUB"));
    let Some(gsub) = gsub.and_then(|rec| u32_at(font, rec + 8)) else { return };
    let Some(list) = u16_at(font, gsub + 6).map(|off| gsub + off) else { return };
    let Some(count) = u16_at(font, list) else { return };
    for i in 0..count {
        let at = list + 2 + i * 6;
        if let Some(tag) = font.get_mut(at..at + 4) {
            if tag == b"calt" || tag == b"liga" {
                tag[3] = b'0';
            }
        }
    }
}

/// The first font file that exists, as (bytes, index within the file).
pub(super) fn load_font(candidates: &[(&str, u32)]) -> Option<(Vec<u8>, u32)> {
    let home = std::env::var("HOME").unwrap_or_default();
    candidates.iter().find_map(|(path, index)| {
        let path = path.replace('~', &home);
        std::fs::read(path).ok().map(|bytes| (bytes, *index))
    })
}

/// Uses JetBrains Mono for code and Inter for the interface when they're installed (Android Studio
/// ships both), otherwise the system fonts. egui's built-in fonts stay as fallbacks for symbols.
/// `review` is the review theme's key.
pub(super) fn setup_fonts(ctx: &egui::Context, review: &str) {
    const JBR: &str = "/Applications/Android Studio.app/Contents/jbr/Contents/Home/lib/fonts";
    let code = load_font(&[
        ("~/Library/Fonts/JetBrainsMono-Regular.ttf", 0),
        ("/Library/Fonts/JetBrainsMono-Regular.ttf", 0),
        (&format!("{JBR}/JetBrainsMono-Regular.ttf"), 0),
        ("~/Applications/Android Studio.app/Contents/jbr/Contents/Home/lib/fonts/JetBrainsMono-Regular.ttf", 0),
        ("/System/Library/Fonts/SFNSMono.ttf", 0),
        ("/System/Library/Fonts/Menlo.ttc", 0),
    ]);
    let interface = load_font(&[
        ("~/Library/Fonts/Inter-Regular.otf", 0),
        ("~/Library/Fonts/Inter-Regular.ttf", 0),
        ("/Library/Fonts/Inter-Regular.otf", 0),
        (&format!("{JBR}/Inter-Regular.otf"), 0),
        ("/System/Library/Fonts/SFNS.ttf", 0),
        ("/System/Library/Fonts/HelveticaNeue.ttc", 0),
    ]);
    let mut fonts = egui::FontDefinitions::default();
    for (name, family, loaded) in [
        ("lightdroid-code", egui::FontFamily::Monospace, code),
        ("lightdroid-ui", egui::FontFamily::Proportional, interface),
    ] {
        if let Some((mut bytes, index)) = loaded {
            // The interface font too, which would turn the x in `Mapper0000x31` into a
            // multiplication sign.
            without_ligatures(&mut bytes);
            let mut data = egui::FontData::from_owned(bytes);
            data.index = index;
            fonts.font_data.insert(name.to_string(), Arc::new(data));
            fonts.families.entry(family).or_default().insert(0, name.to_string());
        }
    }
    // The editor's font family: the theme's code font if it has one, then the default code font.
    // Same for reviews, which can use another theme.
    let own = theme();
    let review = theme::known(review).unwrap_or(own);
    for (family, theme) in [(highlight::CODE_FAMILY, own), (highlight::REVIEW_FAMILY, review)] {
        let mut names = fonts.families.get(&egui::FontFamily::Monospace).cloned().unwrap_or_default();
        if let Some((mut bytes, _)) = load_font(&[(theme.code_font, 0)]) {
            without_ligatures(&mut bytes);
            let mut data = egui::FontData::from_owned(bytes);
            // The system code font defaults to a light weight, so pick regular.
            if data.variation_axes().iter().any(|axis| axis.tag == "wght") {
                data.tweak.coords.push(b"wght", 400.0);
            }
            fonts.font_data.insert(family.to_string(), Arc::new(data));
            names.insert(0, family.to_string());
        }
        fonts.families.insert(egui::FontFamily::Name(family.into()), names);
    }
    ctx.set_fonts(fonts);
}

pub(super) fn themes_dir() -> PathBuf {
    // Scripted runs use another folder, so the real one isn't touched.
    if let Some(dir) = std::env::var_os("LIGHTDROID_THEMES") {
        return PathBuf::from(dir);
    }
    eframe::storage_dir("lightdroid-ide").unwrap_or_else(std::env::temp_dir).join("themes")
}

pub(super) fn setup_style(ctx: &egui::Context, saved: Option<String>) {
    // ⌘+ and ⌘− zoom the text (`text_keys`), not the whole interface.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    theme::load_custom(&themes_dir());
    let saved = std::env::var("LIGHTDROID_THEME").ok().or(saved);
    theme::select(saved.as_deref().unwrap_or(""), ctx);
    setup_fonts(ctx, "");
    ctx.all_styles_mut(|s| {
        // Tooltips wait a second, and moving from one row to the next doesn't open one after
        // another.
        s.interaction.tooltip_delay = 1.0;
        s.interaction.tooltip_grace_time = 0.0;
        use egui::TextStyle::*;
        s.text_styles.insert(Body, FontId::proportional(13.0));
        s.text_styles.insert(Button, FontId::proportional(13.0));
        s.text_styles.insert(Small, FontId::proportional(11.5));
        s.text_styles.insert(Monospace, FontId::monospace(12.0));
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(8.0, 3.0);
    });
}

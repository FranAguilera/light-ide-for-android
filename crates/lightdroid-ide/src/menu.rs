//! The macOS menu bar. winit's default menu names its items after the
//! executable ("About lightdroid-ide") and carries a Services submenu that has no use
//! here, so the app installs its own.

use eframe::egui;
use std::sync::mpsc::{channel, Receiver};

pub const ABOUT: &str = "about";
pub const QUIT: &str = "quit";
pub const OPEN: &str = "open";
pub const SETTINGS: &str = "settings";

/// The menus after the app's own, each item an id and its title; an empty
/// id is a dividing line. They are laid out the way Android developers know
/// from their IDE, and hold only what this editor does.
///
/// Only Install and Run Tests carry their keys: the menu takes those first,
/// so they work from the Changes and History window too. The editor reads the
/// others itself, and a menu that also claimed them would get in its way.
pub const MENUS: &[(&str, &[(&str, &str)])] = &[
    (
        "File",
        &[
            ("new", "New…"),
            (OPEN, "Open Project…"),
            ("", ""),
            ("save_all", "Save All"),
            ("reload", "Reload All from Disk"),
            ("", ""),
            ("close_tab", "Close Tab"),
        ],
    ),
    (
        // Not quite "Edit": macOS adds AutoFill and Emoji & Symbols to a menu
        // of exactly that name, and has no setting that keeps both out. The
        // space at the end does not show.
        "Edit\u{a0}",
        &[
            ("cut", "Cut"),
            ("copy", "Copy"),
            ("paste", "Paste"),
            ("", ""),
            ("find", "Find…"),
            ("replace", "Replace…"),
            ("find_in_files", "Find in Files…"),
            ("replace_in_files", "Replace in Files…"),
            ("", ""),
            ("usages", "Find Usages"),
        ],
    ),
    (
        "View",
        &[
            ("tool_project", "Project"),
            ("tool_find", "Find"),
            ("tool_build", "Build"),
            ("tool_logcat", "Logcat"),
            ("tool_git", "Changes and History"),
            ("", ""),
            ("recent", "Recent Files"),
            ("structure", "File Structure"),
        ],
    ),
    (
        "Navigate",
        &[
            ("everywhere", "Search Everywhere"),
            ("class", "Class…"),
            ("file", "File…"),
            ("line", "Line…"),
            ("", ""),
            ("back", "Back"),
            ("forward", "Forward"),
            ("", ""),
            ("declaration", "Declaration"),
            ("implementations", "Implementations"),
            ("test", "Test"),
        ],
    ),
    (
        "Code",
        &[
            ("comment", "Comment with Line Comment"),
            ("reformat", "Reformat Code"),
            ("", ""),
            ("implement", "Implement Methods…"),
            ("override", "Override Methods…"),
            ("", ""),
            ("index", "Update Index"),
        ],
    ),
    ("Refactor", &[("rename", "Rename…")]),
    ("Build", &[("build", "Assemble Without Installing")]),
    ("Run", &[("run", "Install and Run"), ("tests", "Run Tests in Open File"), ("", ""), ("stop", "Stop")]),
    (
        "Git",
        &[
            ("git_window", "Changes and History"),
            ("", ""),
            ("compare", "Compare File with Branch or Commit…"),
            ("compare_project", "Compare Project with Branch or Commit…"),
        ],
    ),
];

/// Keeps the menu alive and hands over the ids of chosen items.
pub struct AppMenu {
    #[cfg(target_os = "macos")]
    _menu: muda::Menu,
    chosen: Receiver<String>,
}

impl AppMenu {
    #[cfg(target_os = "macos")]
    pub fn install(ctx: &egui::Context, name: &str) -> Option<AppMenu> {
        use muda::accelerator::{Accelerator, Code, Modifiers};
        use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

        // macOS adds AutoFill, Dictation and Emoji to any menu called Edit
        // unless the app says, before the menu exists, that it has no use
        // for them.
        let defaults = objc2_foundation::NSUserDefaults::standardUserDefaults();
        for (key, value) in [
            ("NSDisabledDictationMenuItem", true),
            ("NSDisabledCharacterPaletteMenuItem", true),
            ("NSAutoFillHeuristicControllerEnabled", false),
        ] {
            defaults.setBool_forKey(value, &objc2_foundation::NSString::from_str(key));
        }
        let menu = Menu::new();
        let app = Submenu::new(name, true);
        let quit_key = Accelerator::new(Some(Modifiers::SUPER), Code::KeyQ);
        app.append_items(&[
            &MenuItem::with_id(ABOUT, format!("About {name}"), true, None),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(
                SETTINGS,
                "Settings…",
                true,
                Some(Accelerator::new(Some(Modifiers::SUPER), Code::Comma)),
            ),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(Some(&format!("Hide {name}"))),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &PredefinedMenuItem::separator(),
            // Not the predefined Quit: that one ends the process without
            // giving the editor the chance to save open files.
            &MenuItem::with_id(QUIT, format!("Quit {name}"), true, Some(quit_key)),
        ])
        .ok()?;
        menu.append(&app).ok()?;
        for (title, items) in MENUS {
            let submenu = Submenu::new(*title, true);
            for (id, label) in items.iter() {
                if id.is_empty() {
                    submenu.append(&PredefinedMenuItem::separator()).ok()?;
                } else {
                    let keys = match *id {
                        "run" => Some(Accelerator::new(Some(Modifiers::CONTROL), Code::KeyR)),
                        "tests" => Some(Accelerator::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyR)),
                        _ => None,
                    };
                    submenu.append(&MenuItem::with_id(*id, *label, true, keys)).ok()?;
                }
            }
            menu.append(&submenu).ok()?;
        }
        let window = Submenu::new("Window", true);
        window.append_items(&[&PredefinedMenuItem::minimize(None), &PredefinedMenuItem::fullscreen(None)]).ok()?;
        menu.append(&window).ok()?;
        menu.init_for_nsapp();
        window.set_as_windows_menu_for_nsapp();

        let (tx, chosen) = channel();
        let ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let _ = tx.send(event.id.0);
            ctx.request_repaint();
        }));
        Some(AppMenu { _menu: menu, chosen })
    }

    #[cfg(not(target_os = "macos"))]
    pub fn install(_ctx: &egui::Context, _name: &str) -> Option<AppMenu> {
        let _ = channel::<String>;
        None
    }

    pub fn poll(&self) -> Option<String> {
        self.chosen.try_recv().ok()
    }
}

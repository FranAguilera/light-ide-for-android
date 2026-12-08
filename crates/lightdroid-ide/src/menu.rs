//! The macOS menu bar. winit's default menu names its items after the
//! executable ("About lightdroid-ide") and carries a Services submenu that has no use
//! here, so the app installs its own.

use eframe::egui;
use std::sync::mpsc::{channel, Receiver};

pub const ABOUT: &str = "about";
pub const QUIT: &str = "quit";
pub const OPEN: &str = "open";
pub const SETTINGS: &str = "settings";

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
        let file = Submenu::new("File", true);
        file.append_items(&[&MenuItem::with_id(OPEN, "Open Project…", true, None)]).ok()?;
        let window = Submenu::new("Window", true);
        window.append_items(&[&PredefinedMenuItem::minimize(None), &PredefinedMenuItem::fullscreen(None)]).ok()?;
        menu.append_items(&[&app, &file, &window]).ok()?;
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

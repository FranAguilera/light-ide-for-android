//! Light IDE for Android (`lightdroid-ide`): a small native editor for Android projects, built on the lightdroid index.
//!
//! Usage: `lightdroid-ide [PROJECT_DIR] [FILE[:LINE]]`

mod android;
mod app;
mod bazel;
mod catalog;
mod compare;
mod complete;
mod edit;
mod fileops;
mod format;
#[cfg(test)]
mod fuzz;
mod git;
mod gitwin;
mod highlight;
mod library;
mod markdown;
mod menu;
mod preview;
mod problems;
mod scheme;
mod scope;
mod testrun;
mod theme;
mod tree;
mod versions;

use eframe::egui;
use std::path::PathBuf;

fn main() -> eframe::Result {
    let mut args = std::env::args().skip(1).peekable();
    if matches!(args.peek().map(String::as_str), Some("--version" | "-V")) {
        println!("{} {}", app::APP_NAME, app::APP_VERSION);
        return Ok(());
    }
    let project = args.next().map(PathBuf::from);
    let open = args.next();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(app::APP_NAME)
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([720.0, 420.0])
            .with_icon(icon()),
        // The app builds its own menu bar (see `menu`).
        #[cfg(target_os = "macos")]
        event_loop_builder: Some(Box::new(|builder| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_default_menu(false);
        })),
        ..Default::default()
    };
    eframe::run_native("lightdroid-ide", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, project, open)))))
}

fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default()
}

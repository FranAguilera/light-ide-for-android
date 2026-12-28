//! Light IDE for Android (`lightdroid-ide`): a small native editor for Android projects, built on the lightdroid index.
//!
//! Usage: `lightdroid-ide [PROJECT_DIR] [FILE[:LINE]]`

mod android;
mod app;
mod badge;
mod bazel;
mod catalog;
mod compare;
mod complete;
mod console;
mod edit;
mod fileops;
mod format;
#[cfg(test)]
mod fuzz;
mod git;
mod gitwin;
mod highlight;
mod implement;
mod install;
mod library;
mod markdown;
mod menu;
mod preview;
mod problems;
mod projects;
mod safe_delete;
mod scheme;
mod scope;
mod shared;
mod testnav;
mod testrun;
mod theme;
mod tree;
mod uses;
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
    // `747x900`, for scripted runs.
    let size = std::env::var("LIGHTDROID_SIZE").ok();
    let size = size.and_then(|s| s.split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?])));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(app::APP_NAME)
            .with_inner_size(size.unwrap_or([1440.0, 900.0]))
            .with_min_inner_size([720.0, 420.0])
            .with_icon(icon())
            // The toolbar goes up into the title bar, beside the window's
            // buttons. On macOS only: elsewhere these say nothing.
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false),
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

//! The right-click menu in the code.

use super::*;

pub(super) fn show(buf: &mut Buffer, code: &CodeLayout, nav: &mut Option<Nav>) {
    let word = word_at(&buf.text, buf.cursor.index);
    code.response().context_menu(|ui| {
        clipboard_items(ui, buf);
        ui.separator();
        if let Some(word) = &word {
            word_items(ui, word, nav);
            ui.separator();
        }
        if matches!(buf.syntax, Syntax::Kotlin | Syntax::Java) {
            if menu_item(ui, "Implement Methods…   ⌃I") {
                *nav = Some(Nav::Members(false));
            }
            if menu_item(ui, "Override Methods…   ⌃O") {
                *nav = Some(Nav::Members(true));
            }
            ui.separator();
        }
        ui.menu_button("Git", |ui| git_items(ui, &mut buf.blame, nav));
    });
}

/// Sent to the text field, which handles these the same way as ⌘X, ⌘C and ⌘V.
fn clipboard_items(ui: &mut egui::Ui, buf: &Buffer) {
    let selected = buf.selection.0 < buf.selection.1;
    for (label, enabled, command) in [
        ("Cut   ⌘X", selected, egui::ViewportCommand::RequestCut),
        ("Copy   ⌘C", selected, egui::ViewportCommand::RequestCopy),
        ("Paste   ⌘V", true, egui::ViewportCommand::RequestPaste),
    ] {
        if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
            ui.memory_mut(|m| m.request_focus(buf.id));
            ui.ctx().send_viewport_cmd(command);
            ui.close();
        }
    }
}

type MakeNav = fn(String) -> Nav;

fn word_items(ui: &mut egui::Ui, word: &str, nav: &mut Option<Nav>) {
    let items: [(String, MakeNav); 4] = [
        (format!("Go to declaration of {word}   ⌘B"), Nav::Definition),
        (format!("Find usages of {word}   ⌥F7"), Nav::Usages),
        (format!("Find implementations of {word}   ⌘⌥B"), Nav::Implementations),
        (format!("Rename {word}…   ⇧F6"), Nav::Rename),
    ];
    for (label, action) in items {
        if menu_item(ui, &label) {
            *nav = Some(action(word.to_string()));
        }
    }
}

fn git_items(ui: &mut egui::Ui, blame: &mut BlameView, nav: &mut Option<Nav>) {
    if menu_item(ui, "Compare with Branch or Commit…") {
        *nav = Some(Nav::CompareBranch);
    }
    if menu_item(ui, if blame.on { "Hide Blame" } else { "Show Blame" }) {
        blame.on = !blame.on;
    }
}

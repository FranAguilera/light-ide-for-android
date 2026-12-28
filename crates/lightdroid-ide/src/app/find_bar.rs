//! Find and Replace in the open file.

use super::*;

#[derive(Default)]
pub(super) struct FindBar {
    pub(super) query: String,
    pub(super) focus: bool,
    pub(super) opts: edit::Opts,
    pub(super) replace: Option<String>,
    /// Match count for (query, text hash), so it isn't recounted every frame.
    pub(super) count: Option<(String, u64, usize)>,
}

impl App {
    pub(super) fn find_step(&mut self, forward: bool) {
        let (Some(bar), Some(buf)) = (&self.find, self.tabs.get_mut(self.active)) else { return };
        if bar.query.is_empty() {
            buf.find_match = None;
            return;
        }
        let from_char = match buf.find_match {
            Some((a, b)) => {
                if forward {
                    b
                } else {
                    a
                }
            }
            None => buf.cursor.index,
        };
        let from = edit::byte_of_char(&buf.text, from_char);
        buf.find_match = edit::find(&buf.text, &bar.query, from, forward, bar.opts)
            .map(|(s, e)| (edit::char_of_byte(&buf.text, s), edit::char_of_byte(&buf.text, e)));
        buf.select = buf.find_match;
    }

    pub(super) fn close_find(&mut self) {
        self.find = None;
        for buf in &mut self.tabs {
            buf.find_match = None;
        }
        if let Some(buf) = self.tabs.get_mut(self.active) {
            // Give focus back to the editor at the cursor.
            buf.jump = Some(buf.cursor.position());
            buf.recenter = false;
        }
    }

    pub(super) fn replace_current(&mut self) {
        let (Some(bar), Some(buf)) = (self.find.as_mut(), self.tabs.get_mut(self.active)) else { return };
        let Some(with) = bar.replace.clone() else { return };
        if let Some((a, b)) = buf.find_match.take() {
            let (s, e) = (edit::byte_of_char(&buf.text, a), edit::byte_of_char(&buf.text, b));
            buf.text.replace_range(s..e, &with);
            // Continue after the replacement.
            buf.cursor.index = a + with.chars().count();
            bar.count = None;
        }
        self.find_step(true);
    }

    pub(super) fn replace_all_in_file(&mut self) {
        let (Some(bar), Some(buf)) = (self.find.as_mut(), self.tabs.get_mut(self.active)) else { return };
        let Some(with) = bar.replace.clone() else { return };
        let (text, n) = edit::replace_all(&buf.text, &bar.query, &with, bar.opts);
        if n > 0 {
            buf.text = text;
            buf.find_match = None;
            bar.count = None;
        }
    }

    pub(super) fn find_bar(&mut self, ui: &mut egui::Ui) {
        let Some(bar) = self.find.as_mut() else { return };
        let before = (bar.query.clone(), bar.opts);
        let (mut step, mut close, mut replace_one, mut replace_every) = (None, false, false, false);
        let total = match self.tabs.get(self.active) {
            Some(buf) => {
                let hash = hash_of(&buf.text);
                match &bar.count {
                    Some((q, h, n)) if *q == bar.query && *h == hash => *n,
                    _ => {
                        let n = edit::count(&buf.text, &bar.query, bar.opts);
                        bar.count = Some((bar.query.clone(), hash, n));
                        n
                    }
                }
            }
            None => 0,
        };
        let (enter, shift, esc) =
            ui.input(|i| (i.key_pressed(Key::Enter), i.modifiers.shift, i.key_pressed(Key::Escape)));
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let field = ui.add(
                egui::TextEdit::singleline(&mut bar.query)
                    .desired_width(320.0)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("Find in this file"),
            );
            if bar.focus && focus_selected(ui, &field, &bar.query) {
                bar.focus = false;
            }
            if field.lost_focus() && enter {
                step = Some(!shift);
                field.request_focus();
            }
            if esc && (field.has_focus() || field.lost_focus()) {
                close = true;
            }
            ui.toggle_value(&mut bar.opts.case, "Cc").on_hover_text("Match case");
            ui.toggle_value(&mut bar.opts.words, "W").on_hover_text("Whole words");
            let label = match (bar.query.is_empty(), total) {
                (true, _) => String::new(),
                (false, 0) => "no matches".to_string(),
                (false, 1) => "1 match".to_string(),
                (false, n) => format!("{n} matches"),
            };
            ui.label(RichText::new(label).color(theme().dim).small());
            if ui.small_button("↑").on_hover_text("Previous (⇧Enter)").clicked() {
                step = Some(false);
            }
            if ui.small_button("↓").on_hover_text("Next (Enter)").clicked() {
                step = Some(true);
            }
            if ui.add(egui::Button::new(RichText::new("×").color(theme().dim)).frame(false)).clicked() {
                close = true;
            }
        });
        if let Some(with) = bar.replace.as_mut() {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let field = ui.add(
                    egui::TextEdit::singleline(with)
                        .desired_width(320.0)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("Replace with"),
                );
                if field.lost_focus() && enter {
                    replace_one = true;
                    field.request_focus();
                }
                if esc && (field.has_focus() || field.lost_focus()) {
                    close = true;
                }
                if ui.add_enabled(total > 0, egui::Button::new("Replace")).on_hover_text("Enter").clicked() {
                    replace_one = true;
                }
                if ui.add_enabled(total > 0, egui::Button::new("Replace all")).clicked() {
                    replace_every = true;
                }
            });
        }
        ui.add_space(2.0);
        let changed = self.find.as_ref().is_some_and(|b| (b.query.clone(), b.opts) != before);
        if close {
            self.close_find();
        } else if changed {
            // Search as you type, from the cursor.
            if let Some(bar) = self.find.as_mut() {
                bar.count = None;
            }
            if let Some(buf) = self.tabs.get_mut(self.active) {
                buf.find_match = None;
            }
            self.find_step(true);
        } else if replace_every {
            self.replace_all_in_file();
        } else if replace_one {
            self.replace_current();
        } else if let Some(forward) = step {
            self.find_step(forward);
        }
    }
}

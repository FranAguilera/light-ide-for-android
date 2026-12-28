//! Implement Methods and Override Methods.

use super::*;

impl App {
    /// Checks on a background thread for visible classes that don't implement everything they must.
    /// Runs once each time the text is left alone, and again when the rest of the project changes.
    pub(super) fn check_members(&mut self, ctx: &egui::Context) {
        if self.hierarchy_version.1 != self.active {
            self.hierarchy_version = (self.hierarchy_version.0 + 1, self.active);
        }
        let state = self.hierarchy_version.0;
        let (Some(root), Some(db)) = (self.root.clone(), self.db_path.clone()) else { return };
        let mut asked = Vec::new();
        for buf in &mut self.tabs {
            let Some(hash) = buf.problems.rested.take() else { continue };
            if buf.problems.asked != (hash, state) && matches!(buf.syntax, Syntax::Kotlin | Syntax::Java) {
                buf.problems.asked = (hash, state);
                asked.push((buf.path.clone(), buf.rel.clone(), buf.text.clone(), hash));
            }
        }
        if asked.is_empty() || self.index.is_none() {
            return;
        }
        let (open, tx, ctx) = (self.unsaved(), self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let Ok(index) = Index::open(&db) else { return };
            for (path, rel, text, hash) in asked {
                let marks = implement::marks(&mut implement::World::new(&root, &index, &open), &rel, &text);
                let _ = tx.send(Msg::Missing(path, hash, marks));
            }
            ctx.request_repaint();
        });
    }

    /// Asks which members to add to the class at the cursor: the ones it must implement, or with
    /// `overriding`, any it can override.
    pub(super) fn ask_members(&mut self, overriding: bool) {
        let open = self.unsaved();
        let (Some(buf), Some(root)) = (self.tabs.get_mut(self.active), self.root.as_ref()) else { return };
        let Some(index) = self.index.as_ref() else {
            buf.say("The project is still being indexed.");
            return;
        };
        let mut world = implement::World::new(root, index, &open);
        let mut ask = |at: usize| {
            let at = edit::byte_of_char(&buf.text, at);
            implement::offer(&mut world, &buf.rel, &buf.text, at, overriding)
        };
        // If the cursor is elsewhere, use the class marked in red.
        let marked = marks_of(&buf.problems.missing).first().filter(|_| !overriding).map(|m| m.range.0);
        let found = ask(buf.cursor.index).or_else(|e| marked.map_or(Err(e.clone()), |at| ask(at).map_err(|_| e)));
        match found {
            Err(message) => buf.say(message),
            Ok(offer) => {
                self.dialog = Some(Dialog::Members {
                    path: buf.path.clone(),
                    hash: hash_of(&buf.text),
                    overriding,
                    chosen: vec![!overriding; offer.choices.len()],
                    offer,
                    filter: String::new(),
                    at: 0,
                    focus: true,
                    scroll: false,
                });
            }
        }
    }

    pub(super) fn write_members(
        &mut self,
        path: &Path,
        hash: u64,
        offer: &implement::Offer,
        chosen: &[bool],
    ) -> Result<(), String> {
        let chosen: Vec<_> = offer.choices.iter().zip(chosen).filter(|(_, on)| **on).map(|(c, _)| c).collect();
        if chosen.is_empty() {
            return Err("Tick at least one.".to_string());
        }
        let buf = self.tabs.iter_mut().find(|b| b.path == path && hash_of(&b.text) == hash);
        let buf = buf.ok_or("The file changed meanwhile. Close this and ask again.")?;
        let (text, spot) = implement::write(&buf.text, buf.syntax, offer, &chosen);
        let start = edit::char_of_byte(&text, spot.start);
        let range = (start, start + text[spot].chars().count());
        buf.text = text;
        // Select the placeholder body, ready to type over.
        buf.select = Some(range);
        buf.selection = range;
        buf.find_match = None;
        Ok(())
    }
}

/// The list of members to add, with a checkbox each. Typing filters it, the arrow keys move, and
/// Space checks. Returns the button's label when clicked.
pub(super) fn members_ui(
    ui: &mut egui::Ui,
    overriding: bool,
    offer: &implement::Offer,
    chosen: &mut [bool],
    (filter, at): (&mut String, &mut usize),
    (focus, scroll): (&mut bool, &mut bool),
    enter: bool,
) -> &'static str {
    let (title, confirm) =
        if overriding { ("Override Methods", "Override") } else { ("Implement Methods", "Implement") };
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).strong());
        ui.label(RichText::new(format!("in {}", offer.class)).color(theme().dim));
    });
    ui.add_space(4.0);
    let (step, tick) = ui.input_mut(|i| {
        let step =
            i.consume_key(Modifiers::NONE, Key::ArrowDown) as i32 - i.consume_key(Modifiers::NONE, Key::ArrowUp) as i32;
        let tick = i.consume_key(Modifiers::NONE, Key::Space);
        // Names have no spaces, so Space isn't passed to the filter field.
        i.events.retain(|e| !(tick && matches!(e, egui::Event::Text(t) if t == " ")));
        (step, tick)
    });
    let field = ui.add(
        egui::TextEdit::singleline(filter)
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(8, 6))
            .hint_text("Type to filter"),
    );
    if std::mem::take(focus) {
        field.request_focus();
    }
    let needle = filter.trim().to_lowercase();
    let shown: Vec<usize> = (0..offer.choices.len())
        .filter(|i| {
            let choice = &offer.choices[*i];
            choice.label.to_lowercase().contains(&needle) || choice.owner.to_lowercase().contains(&needle)
        })
        .collect();
    if field.changed() {
        *at = 0;
        *scroll = true;
    }
    if step != 0 && !shown.is_empty() {
        *at = (*at as i32 + step).rem_euclid(shown.len() as i32) as usize;
        *scroll = true;
    }
    if let Some(on) = shown.get(*at).map(|i| &mut chosen[*i]) {
        *on ^= tick;
    }
    // With nothing checked, Enter takes the row the arrow keys are on.
    if let Some(row) = shown.get(*at).filter(|_| enter && !chosen.contains(&true)) {
        chosen[*row] = true;
    }
    ui.add_space(6.0);
    let height = (shown.len() as f32 * 24.0 + 60.0).clamp(80.0, 380.0);
    egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).auto_shrink([false, true]).show(
        ui,
        |ui| {
            let mut owner = "";
            for (row, i) in shown.iter().enumerate() {
                let choice = &offer.choices[*i];
                if owner != choice.owner {
                    owner = &choice.owner;
                    ui.label(RichText::new(owner).color(theme().dim).small());
                }
                let lit = if row == *at { theme().selection } else { Color32::TRANSPARENT };
                let line = egui::Frame::new()
                    .fill(lit)
                    .corner_radius(4)
                    .inner_margin(egui::Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let text = RichText::new(&choice.label).monospace().size(12.5);
                        ui.add(egui::Checkbox::new(&mut chosen[*i], text)).on_hover_text(&choice.label)
                    });
                if line.inner.changed() {
                    *at = row;
                }
                if row == *at && std::mem::take(scroll) {
                    line.response.scroll_to_me(None);
                }
            }
            if shown.is_empty() {
                ui.label(RichText::new("Nothing by that name.").color(theme().dim));
            }
        },
    );
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let on = chosen.iter().filter(|on| **on).count();
        ui.label(RichText::new(format!("{on} of {} ticked", chosen.len())).color(theme().dim).small());
        let all = on < chosen.len();
        if ui.small_button(if all { "Tick All" } else { "Tick None" }).clicked() {
            chosen.fill(all);
        }
        ui.label(RichText::new("↑ ↓ to move, Space to tick").color(theme().dim).small());
    });
    if !offer.unseen.is_empty() {
        let unseen = offer.unseen.join(", ");
        let note = format!("Without the methods of {unseen}: not in this project's code.");
        ui.label(RichText::new(note).color(theme().dim).small());
    }
    confirm
}

//! Modal dialogs.

use super::*;

/// A modal question that has to be answered before anything else.
pub(super) enum Dialog {
    New {
        kind: NewKind,
        dir: PathBuf,
        name: String,
        focus: bool,
        error: String,
    },
    Rename {
        path: PathBuf,
        name: String,
        class: Option<String>,
        refs: bool,
        focus: bool,
        error: String,
    },
    Delete(Deletion),
    ReplaceAll {
        spec: FilesSearch,
        lines: usize,
    },
    /// Members to add to a class in the file at `path`, whose text had this hash.
    Members {
        path: PathBuf,
        hash: u64,
        overriding: bool,
        offer: implement::Offer,
        chosen: Vec<bool>,
        filter: String,
        at: usize,
        focus: bool,
        scroll: bool,
    },
    /// Create a test for a class without one, in one of `places`.
    NewTest {
        test: NewTest,
        focus: bool,
        error: String,
    },
}

impl App {
    pub(super) fn dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.dialog.as_mut() else { return };
        let (enter, esc) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        let (mut ok, mut close) = (false, esc);
        // Delete state: searching, found uses, couldn't check, and whether to show the uses.
        let (mut searching, mut used, mut unsure, mut view) = (false, false, false, false);
        let root = self.root.clone().unwrap_or_default();
        let shown = |p: &Path| p.strip_prefix(&root).unwrap_or(p).display().to_string();
        // Wider for method signatures.
        let width = if matches!(dialog, Dialog::Members { .. }) { 640.0 } else { 460.0 };
        let modal = dialog_box("dialog").show(ctx, |ui| {
            ui.set_width(width);
            let name_field = |ui: &mut egui::Ui, name: &mut String, focus: &mut bool, hint: &str| {
                let field = ui.add(
                    egui::TextEdit::singleline(name)
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::symmetric(8, 6))
                        .hint_text(hint),
                );
                if std::mem::take(focus) {
                    field.request_focus();
                }
            };
            let confirm = match dialog {
                Dialog::New { kind, dir, name, focus, error } => {
                    // ↑ and ↓ change the file kind without leaving the name field.
                    let step = ui.input_mut(|i| {
                        i.consume_key(Modifiers::NONE, Key::ArrowDown) as i32
                            - i.consume_key(Modifiers::NONE, Key::ArrowUp) as i32
                    });
                    if step != 0 {
                        let all = NewKind::ALL;
                        let at = all.iter().position(|k| k == kind).unwrap_or(0) as i32;
                        *kind = all[(at + step).rem_euclid(all.len() as i32) as usize];
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("New").strong());
                        egui::ComboBox::from_id_salt("new kind")
                            .width(190.0)
                            .height(400.0)
                            .selected_text(fileops::label(*kind))
                            .show_ui(ui, |ui| {
                                for k in NewKind::ALL {
                                    if ui.selectable_value(kind, k, fileops::label(k)).clicked() {
                                        *focus = true;
                                    }
                                }
                            });
                        ui.label(RichText::new("↑ ↓ to change").color(theme().dim).small());
                    });
                    ui.label(RichText::new(format!("in {}", shown(dir))).color(theme().dim).small());
                    ui.add_space(4.0);
                    name_field(ui, name, focus, fileops::hint(*kind));
                    if !error.is_empty() {
                        ui.label(RichText::new(error.as_str()).color(theme().red).small());
                    }
                    "Create"
                }
                Dialog::Rename { path, name, class, refs, focus, error } => {
                    ui.label(RichText::new(format!("Rename {}", shown(path))).strong());
                    ui.add_space(4.0);
                    name_field(ui, name, focus, "New name");
                    if let Some(class) = class {
                        ui.checkbox(refs, format!("Also rename {class} where it is used"))
                            .on_hover_text("Replaces the whole word in Kotlin, Java and XML files, matched by name");
                    }
                    if !error.is_empty() {
                        ui.label(RichText::new(error.as_str()).color(theme().red).small());
                    }
                    "Rename"
                }
                Dialog::NewTest { test, focus, error } => {
                    ui.label(RichText::new(format!("{} has no test yet. Create one?", test.class)).strong());
                    ui.add_space(4.0);
                    name_field(ui, &mut test.name, focus, "Name of the test class");
                    ui.add_space(4.0);
                    for (i, place) in test.places.iter().enumerate() {
                        let what = if place.on_device { "Runs on a device" } else { "Runs on this computer" };
                        if test.places.len() > 1 {
                            ui.radio_value(&mut test.at, i, what);
                        }
                        ui.label(RichText::new(format!("in {}", place.dir)).color(theme().dim).small());
                    }
                    if !error.is_empty() {
                        ui.label(RichText::new(error.as_str()).color(theme().red).small());
                    }
                    "Create Test"
                }
                Dialog::Members { overriding, offer, chosen, filter, at, focus, scroll, .. } => {
                    members_ui(ui, *overriding, offer, chosen, (filter, at), (focus, scroll), enter)
                }
                Dialog::Delete(asked) => {
                    searching = matches!(asked.step, DeleteStep::Searching { .. });
                    used = matches!(&asked.step, DeleteStep::Used(uses, _) if !uses.is_empty());
                    unsure = matches!(asked.step, DeleteStep::Used(..)) && !used;
                    delete_ui(ui, asked, &shown(&asked.path))
                }
                Dialog::ReplaceAll { spec, lines } => {
                    let with = spec.replace.clone().unwrap_or_default();
                    ui.label(RichText::new(format!("Replace “{}” with “{with}”?", spec.query)).strong());
                    ui.label(
                        RichText::new(format!(
                            "{lines} matching line{} will change on disk. There is no undo for this \
                             apart from version control.",
                            if *lines == 1 { "" } else { "s" }
                        ))
                        .color(theme().dim),
                    );
                    "Replace all"
                }
            };
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if used && ui.button("View Usages").clicked() {
                    view = true;
                }
                if !searching && ui.button(confirm).clicked() {
                    ok = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });
        });
        // Enter never deletes something that is or may be in use.
        if enter && !unsure {
            (ok, view) = (ok || !searching && !used, view || used);
        }
        if view {
            if let Some(Dialog::Delete(Deletion { path, what, step: DeleteStep::Used(uses, _), .. })) =
                self.dialog.take()
            {
                self.show_delete_uses(&path, &what, uses);
            }
        } else if ok {
            let dialog = match self.dialog.take().unwrap() {
                Dialog::Delete(asked) => return self.go_on_deleting(asked, ctx),
                other => other,
            };
            let result = match &dialog {
                Dialog::New { kind, dir, name, .. } => self.create_new(*kind, dir, name, ctx),
                Dialog::Rename { path, name, class, refs, .. } => {
                    self.rename_path(path, name, class.as_deref().filter(|_| *refs), ctx)
                }
                Dialog::NewTest { test, .. } => self.create_test(test, ctx),
                Dialog::Members { path, hash, offer, chosen, .. } => self.write_members(path, *hash, offer, chosen),
                Dialog::Delete(_) => Ok(()),
                Dialog::ReplaceAll { spec, .. } => {
                    self.replace_in_files(spec, ctx);
                    Ok(())
                }
            };
            // Keep the dialog open to show the error.
            if let Err(message) = result {
                self.dialog = Some(match dialog {
                    Dialog::New { kind, dir, name, .. } => Dialog::New { kind, dir, name, focus: true, error: message },
                    Dialog::Rename { path, name, class, refs, .. } => {
                        Dialog::Rename { path, name, class, refs, focus: true, error: message }
                    }
                    Dialog::NewTest { test, .. } => Dialog::NewTest { test, focus: true, error: message },
                    other => other,
                });
            }
        } else if close || modal.should_close() {
            if let Some(Dialog::Delete(Deletion { step: DeleteStep::Searching { stop, .. }, .. })) = &self.dialog {
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            self.dialog = None;
        }
    }
}

pub(crate) fn dialog_box(name: &'static str) -> egui::Modal {
    let shadow = egui::Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(110) };
    let frame = egui::Frame::new()
        .fill(theme().bg_panel)
        .stroke(egui::Stroke::new(1.0, theme().line))
        .corner_radius(12)
        .inner_margin(egui::Margin::symmetric(22, 18))
        .shadow(shadow);
    egui::Modal::new(egui::Id::unique(("dialog", name))).frame(frame)
}

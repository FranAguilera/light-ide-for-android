use super::*;

/// Lines whose numbers are given: a gap is a line filtered out.
fn with<R>(all: &[(u64, &str)], run: impl FnOnce(&Lines) -> R) -> R {
    let number = |row: usize| all[row].0;
    let line = |row: usize| Line { text: all[row].1.to_string(), color: Color32::WHITE, link: false };
    run(&Lines { count: all.len(), number: &number, line: &line })
}

fn from_to(from: Place, to: Place) -> Selection {
    Selection::between(from, to)
}

const LOG: [(u64, &str); 4] = [(10, "first line"), (11, "segunda línea"), (12, ""), (13, "last")];

#[test]
fn several_lines_are_copied_from_where_it_starts_to_where_it_ends() {
    with(&LOG, |log| {
        assert_eq!(from_to((10, 6), (13, 2)).text(log).as_deref(), Some("line\nsegunda línea\n\nla"));
        // Dragged upwards, it is the same text.
        assert_eq!(from_to((13, 2), (10, 6)).text(log).as_deref(), Some("line\nsegunda línea\n\nla"));
        assert_eq!(from_to((11, 8), (11, 13)).text(log).as_deref(), Some("línea"));
        assert_eq!(from_to((11, 8), (11, 8)).text(log), None);
    });
}

#[test]
fn everything_can_be_selected() {
    with(&LOG, |log| {
        let mut all = Selection::default();
        all.select_all(log);
        assert_eq!(all.text(log).as_deref(), Some("first line\nsegunda línea\n\nlast"));
    });
    with(&[], |none| {
        let mut all = Selection::default();
        all.select_all(none);
        assert!(all.is_empty());
    });
}

#[test]
fn a_selection_stays_on_its_lines_when_others_are_dropped_or_filtered_out() {
    let selected = from_to((10, 6), (13, 4));
    // The first line is no longer kept, and the second does not pass a filter.
    with(&[(12, "third"), (13, "last"), (14, "new")], |log| {
        assert_eq!(selected.text(log).as_deref(), Some("third\nlast"));
    });
    // The line it ends on is filtered out.
    with(&[(10, "first line"), (14, "new")], |log| {
        assert_eq!(selected.text(log).as_deref(), Some("line"));
    });
}

#[test]
fn a_double_click_takes_the_word() {
    let text = "at com.example.Main_kt(Main.kt:12)";
    let word =
        |at| text.chars().skip(word_around(text, at).start).take(word_around(text, at).len()).collect::<String>();
    assert_eq!(word(5), "com");
    assert_eq!(word(18), "Main_kt");
    assert_eq!(word(100), ")");
    assert_eq!(word_around("", 3), 0..0);
}

/// One frame of a small window with the lines in it.
fn frame(ctx: &egui::Context, selection: &mut Selection, events: Vec<egui::Event>) -> egui::FullOutput {
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        with(&LOG, |log| show(ui, "test", log, selection));
    });
    out.textures_delta.clear();
    out
}

#[test]
fn dragging_over_lines_and_pressing_copy_copies_them() {
    let ctx = egui::Context::default();
    let mut selection = Selection::default();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let (start, end) = (Pos2::new(0.0, 10.0), Pos2::new(390.0, 190.0));
    frame(&ctx, &mut selection, vec![]);
    frame(&ctx, &mut selection, vec![egui::Event::PointerMoved(start)]);
    frame(&ctx, &mut selection, vec![button(start, true)]);
    frame(&ctx, &mut selection, vec![egui::Event::PointerMoved(end)]);
    frame(&ctx, &mut selection, vec![egui::Event::PointerMoved(end)]);
    frame(&ctx, &mut selection, vec![button(end, false)]);
    let out = frame(&ctx, &mut selection, vec![egui::Event::Copy]);
    let copied = out.platform_output.commands.iter().find_map(|c| match c {
        egui::OutputCommand::CopyText(text) => Some(text.as_str()),
        _ => None,
    });
    assert_eq!(copied, Some("first line\nsegunda línea\n\nlast"));
}

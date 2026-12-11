use super::*;

#[test]
fn keys_are_distinct_and_the_first_is_the_default() {
    assert_eq!(ALL[0].key, "default");
    for (i, a) in ALL.iter().enumerate() {
        assert!(ALL.iter().skip(i + 1).all(|b| b.key != a.key && b.name != a.name));
    }
}

/// Code has to stay readable on its background in every theme.
#[test]
fn text_contrasts_with_the_editor() {
    let luma = |c: Color32| 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    for t in ALL {
        let bg = luma(t.bg_editor);
        for c in [t.text, t.keyword, t.string, t.number, t.function, t.type_name, t.property, t.parameter] {
            assert!((luma(c) - bg).abs() > 60.0, "{}: {c:?}", t.name);
        }
        assert_eq!(luma(t.text) > bg, t.dark, "{}", t.name);
    }
}

fn luma(c: Color32) -> f32 {
    0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32
}

/// Every colour of a theme, by its name.
fn colours(t: &Theme) -> Vec<(&'static str, Color32)> {
    vec![
        ("bg_editor", t.bg_editor),
        ("bg_current_line", t.bg_current_line),
        ("bg_match", t.bg_match),
        ("selection", t.selection),
        ("line_number", t.line_number),
        ("indent_guide", t.indent_guide),
        ("bg_window", t.bg_window),
        ("bg_panel", t.bg_panel),
        ("bg_faint", t.bg_faint),
        ("bg_code_block", t.bg_code_block),
        ("line", t.line),
        ("widget", t.widget),
        ("widget_hover", t.widget_hover),
        ("row_hover", t.row_hover),
        ("strong", t.strong),
        ("dim", t.dim),
        ("accent", t.accent),
        ("green", t.green),
        ("red", t.red),
        ("added", t.added),
        ("modified", t.modified),
        ("text", t.text),
        ("keyword", t.keyword),
        ("string", t.string),
        ("comment", t.comment),
        ("number", t.number),
        ("annotation", t.annotation),
        ("function", t.function),
        ("type_name", t.type_name),
        ("property", t.property),
        ("parameter", t.parameter),
        ("named_argument", t.named_argument),
        ("prose", t.prose),
        ("heading", t.heading),
        ("quote_bar", t.quote_bar),
        ("icon_grey", t.icon_grey),
        ("icon_blue", t.icon_blue),
        ("icon_green", t.icon_green),
        ("icon_orange", t.icon_orange),
        ("icon_purple", t.icon_purple),
        ("icon_yellow", t.icon_yellow),
    ]
}

#[test]
fn every_theme_can_be_saved_and_found_again() {
    for t in ALL {
        assert!(!t.name.is_empty() && t.name.trim() == t.name, "{:?}", t.name);
        // The key is kept in a settings file: small letters, no spaces.
        assert!(!t.key.is_empty() && t.key.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'), "{:?}", t.key);
        assert_eq!(ALL.iter().filter(|other| other.key == t.key).count(), 1, "{}", t.key);
        assert_eq!(ALL.iter().find(|other| other.key == t.key).map(|other| other.name), Some(t.name));
    }
    assert!(ALL.iter().any(|t| t.dark) && ALL.iter().any(|t| !t.dark), "one for the day and one for the night");
    assert!(ALL[0].dark);
}

#[test]
fn every_colour_of_every_theme_is_a_colour() {
    for t in ALL {
        for (name, colour) in colours(t) {
            // Only the wash over a hovered row is see-through.
            assert_eq!(colour.a() == 255, name != "row_hover", "{}: {name} is {colour:?}", t.name);
            assert_ne!(colour, Color32::PLACEHOLDER, "{}: {name}", t.name);
        }
        assert!(t.row_hover.a() > 0 && t.row_hover.a() < 64, "{}", t.name);
    }
}

#[test]
fn dark_themes_are_dark_all_over() {
    for t in ALL {
        for (name, colour) in colours(t).into_iter().filter(|(name, _)| name.starts_with("bg_")) {
            // The highlight of a search match may be bright in either.
            if name != "bg_match" {
                assert_eq!(luma(colour) < 128.0, t.dark, "{}: {name}", t.name);
            }
        }
        for (name, colour) in [("strong", t.strong), ("prose", t.prose), ("heading", t.heading), ("text", t.text)] {
            assert_eq!(luma(colour) > 128.0, t.dark, "{}: {name}", t.name);
        }
    }
}

#[test]
fn everything_written_can_be_read() {
    for t in ALL {
        let on = |name: &str, colour: Color32, bg: Color32, least: f32| {
            assert!((luma(colour) - luma(bg)).abs() > least, "{}: {name} {colour:?} on {bg:?}", t.name);
        };
        // Code that says less may be fainter, but is still there.
        for (name, colour) in
            [("comment", t.comment), ("annotation", t.annotation), ("named_argument", t.named_argument)]
        {
            on(name, colour, t.bg_editor, 40.0);
            on(name, colour, t.bg_current_line, 40.0);
        }
        on("line_number", t.line_number, t.bg_editor, 20.0);
        for bg in [t.bg_current_line, t.selection, t.bg_code_block] {
            on("text", t.text, bg, 60.0);
        }
        for bg in [t.bg_panel, t.bg_window, t.bg_faint, t.widget, t.widget_hover] {
            on("strong", t.strong, bg, 60.0);
            on("dim", t.dim, bg, 40.0);
        }
        for bg in [t.bg_editor, t.bg_panel, t.bg_code_block] {
            on("prose", t.prose, bg, 60.0);
            on("heading", t.heading, bg, 60.0);
        }
        on("property on code block", t.property, t.bg_code_block, 40.0);
    }
}

#[test]
fn marks_that_mean_different_things_look_different() {
    for t in ALL {
        // The current line, a selection and a match all show on the editor.
        for (name, colour) in [("current line", t.bg_current_line), ("selection", t.selection), ("match", t.bg_match)] {
            assert_ne!(colour, t.bg_editor, "{}: {name}", t.name);
        }
        assert_ne!(t.selection, t.bg_current_line, "{}", t.name);
        assert_ne!(t.selection, t.bg_match, "{}", t.name);
        // Lines added, changed and removed; in the gutter and when comparing.
        let marks = [("added", t.added), ("modified", t.modified), ("red", t.red), ("accent", t.accent)];
        for (i, (a, x)) in marks.iter().enumerate() {
            for (b, y) in &marks[i + 1..] {
                assert!(x != y || (*a, *b) == ("modified", "accent"), "{}: {a} and {b}", t.name);
            }
        }
        assert_ne!(t.green, t.red, "{}", t.name);
        assert_ne!(t.widget, t.widget_hover, "{}", t.name);
        // Strings, comments and keywords are never taken for plain text.
        for (name, colour) in
            [("keyword", t.keyword), ("string", t.string), ("comment", t.comment), ("number", t.number)]
        {
            assert_ne!(colour, t.text, "{}: {name}", t.name);
        }
        assert_ne!(t.string, t.comment, "{}", t.name);
        assert_ne!(t.keyword, t.string, "{}", t.name);
    }
}

#[test]
fn a_key_that_is_not_a_theme_is_the_default() {
    // Only ever the default here: other tests read the active theme.
    let ctx = egui::Context::default();
    for unknown in ["no-such-theme", "", "Default", "IDE Dark", "default "] {
        let before = generation();
        select(unknown, &ctx);
        assert_eq!((key(), theme().name), ("default", "Default"), "{unknown:?}");
        assert!(generation() > before, "{unknown:?}");
    }
    select("default", &ctx);
    assert_eq!(key(), ALL[0].key);
    // The window is painted in the theme's colours.
    let t = ALL[0];
    assert_eq!(ctx.theme(), egui::Theme::Dark);
    let v = &ctx.style_of(egui::Theme::Dark).visuals;
    assert_eq!((v.panel_fill, v.window_fill, v.extreme_bg_color), (t.bg_panel, t.bg_panel, t.bg_editor));
    assert_eq!((v.selection.bg_fill, v.hyperlink_color, v.faint_bg_color), (t.selection, t.accent, t.bg_faint));
    assert_eq!((v.widgets.inactive.bg_fill, v.widgets.hovered.bg_fill), (t.widget, t.widget_hover));
    assert_eq!((v.widgets.noninteractive.fg_stroke.color, v.text_edit_bg_color), (t.strong, Some(t.bg_window)));
}

#[test]
fn colours_are_written_as_red_green_and_blue() {
    assert_eq!(rgb(0x123456), Color32::from_rgb(0x12, 0x34, 0x56));
    assert_eq!((rgb(0), rgb(0xffffff)), (Color32::BLACK, Color32::WHITE));
    assert_eq!(rgb(0xff00_0000), Color32::BLACK, "anything above is dropped");
}

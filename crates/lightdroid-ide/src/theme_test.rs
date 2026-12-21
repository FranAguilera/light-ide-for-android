use super::*;

#[test]
fn keys_are_distinct_and_the_first_is_the_default() {
    assert_eq!(ALL[0].key, "ide-dark");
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
    for unknown in ["no-such-theme", "", "Default", "IDE Dark", "default ", "Evergreen"] {
        let before = generation();
        select(unknown, &ctx);
        assert_eq!((key(), theme().name), ("ide-dark", "IDE Dark"), "{unknown:?}");
        assert!(generation() > before, "{unknown:?}");
    }
    select(ALL[0].key, &ctx);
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

#[test]
fn a_theme_saved_by_an_earlier_version_is_still_the_same_theme() {
    // Evergreen was the theme to start with, saved as "default".
    assert_eq!(find("default").name, "Evergreen");
    assert_eq!(find("evergreen").name, "Evergreen");
    assert_eq!(find("ide-dark").name, "IDE Dark");
    assert_eq!(find("ide-light").name, "IDE Light");
    assert_eq!(find("").key, ALL[0].key);
    assert_eq!(find("custom:no such scheme").key, ALL[0].key);
}

#[test]
fn every_theme_has_room_between_its_lines_and_a_font_that_is_a_file() {
    for t in ALL {
        assert!((1.2..=2.0).contains(&t.line_spacing), "{}", t.name);
        assert!(t.code_font.is_empty() || t.code_font.starts_with('/'), "{}", t.name);
    }
}

const SCHEME: &str = r#"<scheme name="Dusk" version="142" parent_scheme="Darcula">
  <option name="LINE_SPACING" value="1.4" />
  <option name="EDITOR_FONT_NAME" value="No Such Font Anywhere" />
  <colors>
    <option name="CARET_ROW_COLOR" value="2c313c" />
    <option name="SELECTION_BACKGROUND" value="404859" />
    <option name="LINE_NUMBERS_COLOR" value="495162" />
  </colors>
  <attributes>
    <option name="TEXT"><value>
      <option name="FOREGROUND" value="abb2bf" /><option name="BACKGROUND" value="282c34" />
    </value></option>
    <option name="KOTLIN_KEYWORD"><value><option name="FOREGROUND" value="ac66d1" /></value></option>
    <option name="DEFAULT_STRING"><value><option name="FOREGROUND" value="98c379" /></value></option>
    <option name="KOTLIN_INSTANCE_PROPERTY"><value><option name="FOREGROUND" value="74e06c" /></value></option>
    <option name="KOTLIN_CLASS"><value><option name="FOREGROUND" value="282c35" /></value></option>
  </attributes>
</scheme>"#;

#[test]
fn a_scheme_becomes_a_theme_over_the_ide_theme_that_suits_it() {
    let scheme = crate::scheme::parse(SCHEME).unwrap();
    let t = from_scheme(&scheme, "custom:Dusk");
    assert_eq!((t.name, t.key, t.dark), ("Dusk", "custom:Dusk", true));
    assert_eq!((t.bg_editor, t.text), (rgb(0x282c34), rgb(0xabb2bf)));
    assert_eq!((t.keyword, t.string, t.property), (rgb(0xac66d1), rgb(0x98c379), rgb(0x74e06c)));
    assert_eq!((t.bg_current_line, t.selection, t.line_number), (rgb(0x2c313c), rgb(0x404859), rgb(0x495162)));
    // Left out of the scheme, or not readable on its background: IDE Dark's.
    assert_eq!((t.number, t.function, t.type_name), (IDE_DARK.number, IDE_DARK.function, IDE_DARK.type_name));
    assert_eq!((t.bg_panel, t.accent, t.icon_blue), (IDE_DARK.bg_panel, IDE_DARK.accent, IDE_DARK.icon_blue));
    // A font this Mac has not got is the usual one; the spacing follows the scheme.
    assert_eq!(t.code_font, "");
    assert!(t.line_spacing > IDE_DARK.line_spacing && t.line_spacing <= 2.0);

    let light = SCHEME.replace("282c34", "fafafa").replace("abb2bf", "202020");
    let t = from_scheme(&crate::scheme::parse(&light).unwrap(), "custom:Day");
    assert!(!t.dark);
    assert_eq!((t.bg_panel, t.number), (IDE_LIGHT.bg_panel, IDE_LIGHT.number));
    // Nothing said about the background: the parent decides.
    let bare = |parent: &str| {
        from_scheme(
            &crate::scheme::parse(&format!("<scheme name=\"b\" parent_scheme=\"{parent}\"/>")).unwrap(),
            "custom:b",
        )
    };
    assert!(bare("Darcula").dark && bare("").dark);
    assert!(!bare("Default").dark && !bare("IntelliJ Light").dark);
    assert_eq!(bare("Default").text, IDE_LIGHT.text);
}

#[test]
fn an_imported_scheme_is_kept_listed_and_removed() {
    let dir = std::env::temp_dir().join(format!("lightdroid-themes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("from")).unwrap();
    let source = dir.join("from/My: scheme.icls");
    std::fs::write(&source, SCHEME.replace("\"Dusk\"", "\"Dusk / one\"")).unwrap();
    let kept = dir.join("kept");
    let key = import(&kept, &source).unwrap();
    assert_eq!(key, "custom:Dusk _ one");
    assert!(kept.join("Dusk _ one.icls").is_file());
    assert_eq!(find(key).name, "Dusk / one");
    assert!(custom().iter().any(|t| t.key == key));
    // Again: in place of the first, not beside it.
    assert_eq!(import(&kept, &source).unwrap(), key);
    assert_eq!(custom().iter().filter(|t| t.key == key).count(), 1);
    // A name one of the editor's own themes has is told apart.
    let same = dir.join("from/same.icls");
    std::fs::write(&same, "<scheme name=\"IDE Dark\"/>").unwrap();
    let other = import(&kept, &same).unwrap();
    assert_eq!((other, find(other).name), ("custom:IDE Dark", "IDE Dark (imported)"));

    // What is not a scheme is refused and nothing is kept of it.
    let wrong = dir.join("from/notes.icls");
    std::fs::write(&wrong, "not xml").unwrap();
    assert!(import(&kept, &wrong).unwrap_err().contains("not a colour scheme"));
    assert!(import(&kept, &dir.join("from/missing.icls")).is_err());
    assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 2);

    // Listed again from the folder, as when the editor starts.
    let ctx = egui::Context::default();
    remove(&kept, "custom:../from/same", &ctx);
    remove(&kept, "ide-dark", &ctx);
    assert!(same.is_file() && kept.join("IDE Dark.icls").is_file());
    if let Ok(mut list) = CUSTOM.lock() {
        list.retain(|t| t.key != key && t.key != other);
    }
    load_custom(&kept);
    assert_eq!(find(key).name, "Dusk / one");
    remove(&kept, key, &ctx);
    remove(&kept, other, &ctx);
    assert_eq!(find(key).key, ALL[0].key);
    assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 0);
    load_custom(&dir.join("no such folder"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_scheme_is_kept_under_a_plain_file_name() {
    assert_eq!(file_name("Fran color theme"), "Fran color theme.icls");
    assert_eq!(file_name("../../etc/passwd"), "______etc_passwd.icls");
    assert_eq!(file_name("  "), "scheme.icls");
    assert_eq!(file_name("a/b\\c:d"), "a_b_c_d.icls");
    assert_eq!(font_file(""), None);
    assert_eq!(font_file("../Monaco"), None);
    assert_eq!(font_file("No Such Font Anywhere"), None);
}

#[test]
fn a_window_can_have_a_theme_of_its_own() {
    let ctx = egui::Context::default();
    let before = theme().key;
    let inside = within("review-light", &ctx, || {
        // Another thread draws nothing of this window.
        let elsewhere = std::thread::spawn(|| theme().key).join().unwrap();
        // The windows share one font atlas, which other settings would empty.
        let drawn = if active().dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        assert_eq!(ctx.global_style().visuals.text_options, drawn.text_options);
        (theme().key, elsewhere, ctx.global_style().visuals.dark_mode)
    });
    assert_eq!((inside.0, inside.2), ("review-light", false));
    assert_ne!(inside.1, "review-light");
    // Back to the editor's, colours of the controls included.
    assert_eq!(theme().key, before);
    assert_eq!(ctx.global_style().visuals.dark_mode, theme().dark);
    // One removed since it was chosen: the editor's.
    assert_eq!(within("custom:gone", &ctx, || theme().key), before);
    assert_eq!(within("", &ctx, || theme().key), before);
}

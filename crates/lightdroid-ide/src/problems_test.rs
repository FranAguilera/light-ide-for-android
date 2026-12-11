use super::*;
use crate::fuzz::Rng;
use std::path::Path;

fn error(line: u32, col: Option<u32>, message: &str, text: Option<&str>) -> BuildError {
    BuildError { path: PathBuf::from("/p/A.kt"), line, col, message: message.to_string(), text: text.map(String::from) }
}

fn marked<'a>(text: &'a str, marks: &[Mark]) -> Vec<&'a str> {
    marks.iter().map(|m| &text[m.range.clone()]).collect()
}

#[test]
fn kotlin_errors_as_the_compiler_prints_them_now() {
    let e =
        build_error("e: file:///Users/me/app/src/main/kotlin/a/Main.kt:24:31 Unresolved reference 'AudioTimestamp'.")
            .unwrap();
    assert_eq!(e.path, Path::new("/Users/me/app/src/main/kotlin/a/Main.kt"));
    assert_eq!((e.line, e.col), (24, Some(31)));
    assert_eq!(e.message, "Unresolved reference 'AudioTimestamp'.");
    assert_eq!(e.text, None);
}

#[test]
fn kotlin_errors_as_older_compilers_print_them() {
    let e = build_error("e: /Users/me/app/A.kt: (12, 5): Unresolved reference: foo").unwrap();
    assert_eq!(e.path, Path::new("/Users/me/app/A.kt"));
    assert_eq!((e.line, e.col), (12, Some(5)));
    assert_eq!(e.message, "Unresolved reference: foo");

    let e = build_error("e: /Users/me/app/A.kt:12:5: Type mismatch").unwrap();
    assert_eq!((e.line, e.col, e.message.as_str()), (12, Some(5), "Type mismatch"));
}

#[test]
fn errors_from_annotation_processors() {
    let e = build_error("e: [ksp] /Users/me/app/Dao.kt:9: Cannot find setter for field.").unwrap();
    assert_eq!(e.path, Path::new("/Users/me/app/Dao.kt"));
    assert_eq!((e.line, e.col), (9, None));
    assert_eq!(e.message, "Cannot find setter for field.");

    let e = build_error("e: file:///Users/me/build.gradle.kts:3:1 Unresolved reference: libs").unwrap();
    assert_eq!(e.path, Path::new("/Users/me/build.gradle.kts"));
}

#[test]
fn java_errors() {
    let e = build_error("/Users/me/app/src/main/java/a/Main.java:17: error: cannot find symbol").unwrap();
    assert_eq!(e.path, Path::new("/Users/me/app/src/main/java/a/Main.java"));
    assert_eq!((e.line, e.col), (17, None));
    assert_eq!(e.message, "cannot find symbol");
}

#[test]
fn a_space_in_the_path() {
    let e = build_error("e: file:///Users/me/My%20App/A.kt:1:1 Expecting a top level declaration").unwrap();
    assert_eq!(e.path, Path::new("/Users/me/My App/A.kt"));
    let e = build_error("e: /Users/me/My App/A.kt: (1, 1): Expecting a top level declaration").unwrap();
    assert_eq!(e.path, Path::new("/Users/me/My App/A.kt"));
    // Not a web address: the path is as it is written.
    let e = build_error("/Users/me/100%20/A.java:2: error: ';' expected").unwrap();
    assert_eq!(e.path, Path::new("/Users/me/100%20/A.java"));
}

#[test]
fn lines_that_are_not_errors_about_a_file() {
    for line in [
        "",
        "e: ",
        "> Task :app:compileDebugKotlin FAILED",
        "BUILD FAILED in 3s",
        "w: file:///Users/me/A.kt:3:5 Parameter 'x' is never used",
        "/Users/me/A.java:3: warning: [deprecation] f() has been deprecated",
        "Note: /Users/me/A.java uses unchecked or unsafe operations.",
        "e: Unresolved reference in A.kt:3",
        "e: relative/A.kt:3:5 Unresolved reference",
        "e: file:///Users/me/A.kt",
        "e: file:///Users/me/A.kt: Something",
        "e: file:///Users/me/A.kt:0:1 Line nought",
        "e: file:///Users/me/A.kt:3:5",
        "e: file:///Users/me/A.kt:99999999999:5 Too far",
        "e: /Users/me/A.kt: (3, x): Not a column",
        "    at com.example.A.f(A.kt:12)",
        "/Users/me/A.txt:3: error: not source",
        "See file:///Users/me/app/build/reports/tests/index.html",
    ] {
        assert_eq!(build_error(line), None, "{line:?}");
    }
}

#[test]
fn the_name_at_the_column_is_marked() {
    let text = "class A {\n    val t = AudioTimestamp()\n}\n";
    let marks = build_marks(text, &[error(2, Some(13), "Unresolved reference", None)]);
    assert_eq!(marked(text, &marks), ["AudioTimestamp"]);
    assert_eq!(marks[0].message, "Unresolved reference");
}

#[test]
fn something_that_is_not_a_name_gets_one_character() {
    let text = "val x = (1 + )\n";
    let marks = build_marks(text, &[error(1, Some(14), "Expecting an expression", None)]);
    assert_eq!(marked(text, &marks), [")"]);
}

#[test]
fn without_a_column_the_line_is_marked_without_its_indentation() {
    let text = "class A {\n    int x = y;  \n}\n";
    let marks = build_marks(text, &[error(2, None, "cannot find symbol", None)]);
    assert_eq!(marked(text, &marks), ["int x = y;"]);
}

#[test]
fn the_column_counts_characters_not_bytes() {
    let text = "val é = ñandú\n";
    let marks = build_marks(text, &[error(1, Some(9), "Unresolved reference", None)]);
    assert_eq!(marked(text, &marks), ["ñandú"]);
}

#[test]
fn a_mark_follows_its_line_when_lines_are_added_above() {
    let was = "    val t = Missing()";
    let text = "// new\n// lines\nclass A {\n    val t = Missing()\n}\n";
    let marks = build_marks(text, &[error(2, Some(13), "Unresolved reference", Some(was.trim()))]);
    assert_eq!(marked(text, &marks), ["Missing"]);
    assert_eq!(text[..marks[0].range.start].lines().count(), 4);
}

#[test]
fn a_mark_goes_when_its_line_is_changed() {
    let text = "class A {\n    val t = Found()\n}\n";
    assert_eq!(build_marks(text, &[error(2, Some(13), "Unresolved reference", Some("val t = Missing()"))]), []);
}

#[test]
fn of_two_lines_that_read_the_same_the_nearer_is_marked() {
    let text = "f()\nx\nx\nf()\n";
    let marks = build_marks(text, &[error(3, Some(1), "no f", Some("f()"))]);
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].range, 8..9);
}

#[test]
fn errors_past_the_end_or_the_line_are_left_out() {
    let text = "val x = 1\n";
    assert_eq!(build_marks(text, &[error(40, Some(1), "gone", None)]), []);
    // A column past the line: the whole line is what is known.
    assert_eq!(marked(text, &build_marks(text, &[error(1, Some(400), "far", None)])), ["val x = 1"]);
    assert_eq!(build_marks("", &[error(1, Some(1), "empty", None)]), []);
    assert_eq!(build_marks("\n\n", &[error(2, None, "blank", None)]), []);
}

#[test]
fn two_errors_in_one_place_are_one_mark_saying_both() {
    let text = "val x = y\n";
    let errors = [
        error(1, Some(9), "Unresolved reference", None),
        error(1, Some(9), "Type mismatch", None),
        error(1, Some(9), "Type mismatch", None),
    ];
    let marks = build_marks(text, &errors);
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].message, "Unresolved reference\nType mismatch");
}

#[test]
fn windows_line_ends() {
    let text = "class A {\r\n    val t = Missing()\r\n}\r\n";
    let marks = build_marks(text, &[error(2, None, "bad", Some("val t = Missing()"))]);
    assert_eq!(marked(text, &marks), ["val t = Missing()"]);
}

#[test]
fn the_line_a_build_saw() {
    assert_eq!(line_text("a\n  b  \nc", 2).as_deref(), Some("b"));
    assert_eq!(line_text("a", 0), None);
    assert_eq!(line_text("a", 2), None);
}

#[test]
fn syntax_marks_only_for_kotlin_and_java() {
    let broken = "class A {\n    fun f( {\n";
    assert!(!syntax_marks(broken, Syntax::Kotlin, true, None).is_empty());
    assert!(!syntax_marks(broken, Syntax::Java, true, None).is_empty());
    assert!(faulted(broken, Syntax::Kotlin));
    for other in [Syntax::Groovy, Syntax::Xml, Syntax::Plain] {
        assert_eq!(syntax_marks(broken, other, true, None), []);
        assert!(!faulted(broken, other));
    }
    assert!(!faulted("class A {\n    fun f() = 1\n}\n", Syntax::Kotlin));
}

#[test]
fn a_syntax_mark_says_what_is_missing_when_the_parser_knows() {
    let text = "class A {\n    fun f() {\n        g()\n\n    fun h() {}\n}\n";
    // One brace short: the bracket check finds the one never closed.
    let marks = syntax_marks(text, Syntax::Kotlin, true, None);
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].message, "Syntax: this { is never closed");

    let marks = syntax_marks("class A {\n    void f() {\n        int x = 1\n    }\n}\n", Syntax::Java, true, None);
    assert_eq!(marked("class A {\n    void f() {\n        int x = 1\n    }\n}\n", &marks), ["1"]);
    assert_eq!(marks[0].message, "Syntax: ; expected after this");
}

#[test]
fn an_unclosed_parenthesis_is_marked_on_the_parenthesis() {
    let text = "class A {\n    private val a = ShortArray(0)\n    private val t = AudioTimestamp(\n    private val w: W? =\n        if (x) W(r) else null\n}\n";
    let marks = syntax_marks(text, Syntax::Kotlin, true, None);
    assert_eq!(marks.len(), 1, "{marks:?}");
    assert_eq!(marks[0].range.start, text.find("AudioTimestamp(").unwrap() + "AudioTimestamp".len());
    assert_eq!(marks[0].message, "Syntax: this ( is never closed");
}

#[test]
fn a_stray_closing_bracket_is_marked_where_it_is() {
    let text = "class A {\n    fun f() = 1\n    )\n    fun g() = 2\n}\n";
    let marks = syntax_marks(text, Syntax::Kotlin, true, None);
    assert_eq!(marked(text, &marks), [")"]);
    assert_eq!(marks[0].message, "Syntax: nothing opens this )");
}

#[test]
fn a_string_left_open_is_marked_and_nothing_else() {
    let text = "class A {\n    fun f() {\n        val s = g(\"abc)\n    }\n}\n";
    let marks = syntax_marks(text, Syntax::Kotlin, true, None);
    assert_eq!(marked(text, &marks), ["\"abc)"]);
    assert_eq!(marks[0].message, "Syntax: this string is never closed");

    let text = "class A {\n    /* note\n    fun f() {}\n}\n";
    let marks = syntax_marks(text, Syntax::Java, false, None);
    assert_eq!(marked(text, &marks), ["/*"]);
    assert_eq!(marks[0].message, "Syntax: this comment is never closed");
}

#[test]
fn without_the_committed_version_the_parser_marks_where_it_gave_up() {
    // Two strings side by side: the parser drops the class header instead.
    let text = "class A {\n    fun f() {\n        g(\"a\" \"b\")\n    }\n}\n";
    let marks = syntax_marks(text, Syntax::Kotlin, true, None);
    assert!(!marks.is_empty());
}

const SOUND: &str = "class A {\n    private val a = 1\n\n    fun f() {\n        if (a > 0) {\n            g(\"a\")\n        }\n        h()\n    }\n\n    fun k() = 2\n}\n";

#[test]
fn the_parsers_mark_moves_to_the_change_that_broke_the_file() {
    let text = SOUND.replace("g(\"a\")", "g(\"a\" \"b\")");
    let marks = syntax_marks(&text, Syntax::Kotlin, true, Some(SOUND));
    assert_eq!(marked(&text, &marks).len(), 1);
    let line = text[..marks[0].range.start].matches('\n').count() + 1;
    assert_eq!(line, 6, "{marks:?}");
}

#[test]
fn of_several_changes_the_one_that_does_not_parse_is_marked() {
    let text = SOUND
        .replace("private val a = 1", "private val a = 2")
        .replace("h()", "h() +")
        .replace("fun k() = 2", "fun k() = 3");
    let marks = syntax_marks(&text, Syntax::Kotlin, true, Some(SOUND));
    assert!(!marks.is_empty());
    for mark in &marks {
        assert_eq!(text[..mark.range.start].matches('\n').count() + 1, 8, "{marks:?}");
    }
}

#[test]
fn the_brace_too_many_is_the_one_that_was_typed() {
    // Left to itself the bracket check blames the last brace of the file.
    let text = SOUND.replace("            g(\"a\")\n        }\n", "            g(\"a\")\n        }}\n");
    let alone = syntax_marks(&text, Syntax::Kotlin, true, None);
    assert_eq!(text[..alone[0].range.start].matches('\n').count() + 1, 12);

    let marks = syntax_marks(&text, Syntax::Kotlin, true, Some(SOUND));
    assert_eq!(marks.len(), 1, "{marks:?}");
    assert_eq!(marks[0].range.start, text.find("}}").unwrap() + 1);
    assert_eq!(marks[0].message, "Syntax: nothing opens this }");
}

#[test]
fn a_block_opened_in_a_change_and_never_closed_is_marked_where_it_opens() {
    let text = SOUND.replace("        h()\n", "        while (a < 3) {\n            j()\n        h()\n");
    let alone = syntax_marks(&text, Syntax::Kotlin, true, None);
    assert_eq!(alone[0].range.start, text.find('{').unwrap());

    let marks = syntax_marks(&text, Syntax::Kotlin, true, Some(SOUND));
    assert_eq!(marks.len(), 1, "{marks:?}");
    assert_eq!(marks[0].range.start, text.find("while (a < 3) {").unwrap() + "while (a < 3) ".len());
    assert_eq!(marks[0].message, "Syntax: this { is never closed");
}

#[test]
fn a_brace_that_was_taken_out_is_marked_on_the_line_before_it() {
    let text = SOUND.replace("            g(\"a\")\n        }\n", "            g(\"a\")\n");
    let marks = syntax_marks(&text, Syntax::Kotlin, true, Some(SOUND));
    assert_eq!(marked(&text, &marks), ["g(\"a\")"]);
    assert!(marks[0].message.contains("taken out"), "{marks:?}");
}

#[test]
fn a_mark_already_in_the_change_stays_as_it_is() {
    let text = SOUND.replace("private val a = 1", "private val a = T(");
    let with = syntax_marks(&text, Syntax::Kotlin, true, Some(SOUND));
    assert_eq!(with, syntax_marks(&text, Syntax::Kotlin, true, None));
    assert_eq!(marked(&text, &with), ["("]);
}

#[test]
fn a_committed_version_that_is_broken_itself_moves_nothing() {
    let base = SOUND.replace("fun k() = 2", "fun k() = (");
    let text = base.replace("        }\n", "        }}\n");
    assert_eq!(syntax_marks(&text, Syntax::Kotlin, true, Some(&base)), syntax_marks(&text, Syntax::Kotlin, true, None));
}

#[test]
fn two_changes_that_are_both_wrong_keep_the_marks_they_had() {
    let text = SOUND.replace("private val a = 1", "private val a = (1").replace("fun k() = 2", "fun k() = (2");
    let marks = syntax_marks(&text, Syntax::Kotlin, true, Some(SOUND));
    assert_eq!(marks, syntax_marks(&text, Syntax::Kotlin, true, None));
    assert_eq!(marks.len(), 2);
}

#[test]
fn a_sound_file_has_no_marks_whatever_it_is_compared_with() {
    assert_eq!(syntax_marks(SOUND, Syntax::Kotlin, true, Some(SOUND)), []);
    assert_eq!(syntax_marks(SOUND, Syntax::Kotlin, true, Some("class B {")), []);
    assert_eq!(syntax_marks(SOUND, Syntax::Kotlin, true, Some("")), []);
}

#[test]
fn fuzz_marks_with_a_committed_version_stay_inside_on_one_line() {
    for seed in 0..3 {
        let mut rng = Rng::new(seed);
        for round in 0..150 {
            let text = rng.damage(SOUND);
            let text = if rng.one_in(3) { rng.damage(&text) } else { text };
            let base = if rng.one_in(4) { rng.damage(SOUND) } else { SOUND.to_string() };
            for believed in [true, false] {
                let marks = syntax_marks(&text, Syntax::Kotlin, believed, Some(&base));
                let said = format!("seed {seed} round {round}: {marks:?} in {text:?}");
                // A mark is moved, never made up: none without the committed version, none with it.
                assert_eq!(marks.is_empty(), syntax_marks(&text, Syntax::Kotlin, believed, None).is_empty(), "{said}");
                for mark in &marks {
                    assert!(!mark.range.is_empty() && mark.range.end <= text.len(), "{said}");
                    assert!(text.is_char_boundary(mark.range.start) && text.is_char_boundary(mark.range.end), "{said}");
                    assert!(!text[mark.range.clone()].contains('\n'), "{said}");
                }
            }
        }
    }
}

#[test]
fn the_parser_is_believed_only_when_told_to_be() {
    // Brackets all paired: only the parser can tell that this is wrong.
    let text = "class A {\n    void f() {\n        int x = 1\n    }\n}\n";
    assert_eq!(syntax_marks(text, Syntax::Java, false, None), []);
    assert_eq!(syntax_marks(text, Syntax::Java, true, None).len(), 1);
    assert!(faulted(text, Syntax::Java));
    // An unpaired bracket is marked either way.
    assert_eq!(syntax_marks("fun f( {}\n", Syntax::Kotlin, false, None).len(), 1);
}

#[test]
fn valid_code_the_parser_faults_is_what_believing_is_for() {
    // Valid Kotlin that the grammar does not know: a name that is also a
    // modifier, called and counted up.
    let text = "class A {\n    var open = 0\n    fun f() {\n        open++\n    }\n}\n";
    if faulted(text, Syntax::Kotlin) {
        assert_eq!(syntax_marks(text, Syntax::Kotlin, false, None), []);
    }
}

#[test]
fn a_very_large_file_is_not_checked() {
    let text = "fun f( {\n".repeat(LARGEST / 9 + 1);
    assert_eq!(syntax_marks(&text, Syntax::Kotlin, true, None), []);
}

#[rustfmt::skip]
const LINE_PIECES: &[&str] = &[
    "e: ", "w: ", "file://", "/", "/Users/me/", "A", ".kt", ".kts", ".java", ":", ": (", ", ", "): ", " ", "error: ",
    "warning: ", "[ksp] ", "[", "] ", "1", "24", "0", "99999999999", "-3", "%20", "é", "名", "\u{1F600}", "Unresolved",
    "(", ")", "\t", "\r", "\0",
];

#[test]
fn fuzz_build_lines_never_panic_and_what_is_found_makes_sense() {
    for seed in 0..4 {
        let mut rng = Rng::new(seed);
        for round in 0..2_000 {
            let line = rng.text(LINE_PIECES, 14);
            if let Some(e) = build_error(&line) {
                let said = format!("seed {seed} round {round}: {e:?} from {line:?}");
                assert!(e.path.is_absolute(), "{said}");
                assert!(e.line > 0 && e.col != Some(0) && !e.message.is_empty(), "{said}");
                let name = e.path.to_string_lossy();
                assert!([".kt", ".kts", ".java"].iter().any(|ext| name.ends_with(ext)), "{said}");
            }
        }
    }
}

#[rustfmt::skip]
const TEXT_PIECES: &[&str] = &[
    "val ", "x", "foo", "é", "名", "\u{1F600}", " ", "    ", "\t", "\n", "\r\n", "\r", "(", ")", "=", "1", "_", "\0",
];

#[test]
fn fuzz_build_marks_stay_inside_the_text_on_one_line() {
    for seed in 0..4 {
        let mut rng = Rng::new(seed);
        for round in 0..1_000 {
            let text = rng.text(TEXT_PIECES, 60);
            let errors: Vec<BuildError> = (0..rng.below(4))
                .map(|_| {
                    let line = rng.below(12) as u32;
                    let col = (!rng.one_in(3)).then(|| 1 + rng.below(30) as u32);
                    let was = rng.one_in(2).then(|| line_text(&text, 1 + rng.below(6) as u32)).flatten();
                    BuildError { path: PathBuf::from("/p/A.kt"), line, col, message: "m".to_string(), text: was }
                })
                .collect();
            let marks = build_marks(&text, &errors);
            let said = format!("seed {seed} round {round}: {marks:?} for {errors:?} in {text:?}");
            assert!(marks.len() <= errors.len(), "{said}");
            assert!(marks.windows(2).all(|w| w[0].range.start <= w[1].range.start), "{said}");
            for mark in &marks {
                assert!(!mark.range.is_empty() && mark.range.end <= text.len(), "{said}");
                assert!(text.is_char_boundary(mark.range.start) && text.is_char_boundary(mark.range.end), "{said}");
                assert!(!text[mark.range.clone()].contains('\n'), "{said}");
            }
        }
    }
}

#[test]
fn fuzz_syntax_marks_are_whole_characters() {
    for seed in 0..3 {
        let mut rng = Rng::new(seed);
        for round in 0..300 {
            let text = rng.text(TEXT_PIECES, 60);
            for syntax in [Syntax::Kotlin, Syntax::Java] {
                for mark in syntax_marks(&text, syntax, rng.one_in(2), None) {
                    let said = format!("seed {seed} round {round}: {mark:?} in {text:?}");
                    assert!(!mark.range.is_empty() && mark.range.end <= text.len(), "{said}");
                    assert!(text.is_char_boundary(mark.range.start) && text.is_char_boundary(mark.range.end), "{said}");
                }
            }
        }
    }
}

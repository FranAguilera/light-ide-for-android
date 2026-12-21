use super::*;

#[test]
fn brackets_find_their_partner() {
    let src = "fun f(a: List<Int>) { g(\"(\", a[0]) /* } */ }";
    let pair = |at: usize| bracket_pair(src, Syntax::Kotlin, at);
    let (open, close) = (src.find('{').unwrap(), src.rfind('}').unwrap());
    assert_eq!(pair(open), Some((open, close)));
    assert_eq!(pair(open + 1), Some((open, close)));
    assert_eq!(pair(close + 1), Some((open, close)));
    // The call's own, not the one in the string.
    let call = src.find("g(").unwrap() + 1;
    assert_eq!(pair(call), Some((call, src.find(") /*").unwrap())));
    let index = src.find("[0").unwrap();
    assert_eq!(pair(index), Some((index, index + 2)));
    // Between `)` and `(`, the one just typed wins.
    assert_eq!(bracket_pair("(a)(b)", Syntax::Kotlin, 3), Some((0, 2)));
    assert_eq!(pair(1), None);
    assert_eq!(bracket_pair("(a", Syntax::Kotlin, 0), None);
    // Exactly the one asked about, whatever is beside it.
    assert_eq!(bracket_at("{ f(a)}", Syntax::Kotlin, 6), Some((0, 6)));
    assert_eq!(bracket_at("{ f(a)}", Syntax::Kotlin, 5), Some((3, 5)));
    assert_eq!(bracket_at("{ f(a)}", Syntax::Kotlin, 4), None);
    assert_eq!(bracket_pair("a [b] c", Syntax::Plain, 2), Some((2, 4)));
}

#[test]
fn lambdas_and_locals() {
    let src = "fun draw(state: State) {
    repeat(state.beats) { beat ->
        val lit = beat == state.current
        val color = when {
            lit -> pick(beat)
            else -> other
        }
        items.map { it.name }.forEach { (key, value): Pair<A, B> -> use(key, value) }
    }
    val lit = 3
    show(lit) // lit
}
fun other(lit: Int) = lit
";
    let got = colours(src, Syntax::Kotlin);
    let of = |word: &str| -> Vec<Color32> { got.iter().filter(|(w, _)| w == word).map(|(_, c)| *c).collect() };
    // The lambda's parameter, where it is declared and where it is used.
    assert_eq!(of("beat"), vec![theme().parameter; 3]);
    assert_eq!(of("it"), vec![theme().parameter]);
    assert_eq!(of("key"), vec![theme().parameter; 2]);
    assert_eq!(of("value"), vec![theme().parameter; 2]);
    // A branch of a `when` is not a parameter.
    assert_eq!(of("lit")[..4], vec![theme().text; 4]);

    // Each `lit` is followed through its own scope.
    let at = |nth: usize| src.match_indices("lit").nth(nth).unwrap().0;
    let (inner, local) = same_name(src, Syntax::Kotlin, at(0));
    assert_eq!(inner, vec![at(0)..at(0) + 3, at(1)..at(1) + 3]);
    assert_eq!(local, Some(Local { at: at(0), kind: LocalKind::Variable }));
    let (outer, _) = same_name(src, Syntax::Kotlin, at(3) + 1);
    assert_eq!(outer, vec![at(2)..at(2) + 3, at(3)..at(3) + 3]);
    let (param, local) = same_name(src, Syntax::Kotlin, at(6));
    assert_eq!(param.len(), 2);
    assert_eq!(local.map(|l| l.kind), Some(LocalKind::Parameter));
    let beat = src.find("beat ->").unwrap();
    let (uses, local) = same_name(src, Syntax::Kotlin, src.find("pick(beat").unwrap() + 5);
    assert_eq!((uses.len(), local), (3, Some(Local { at: beat, kind: LocalKind::LambdaParameter })));
    // Not local: by name.
    assert_eq!(same_name(src, Syntax::Kotlin, src.find("state.beats").unwrap()).0.len(), 3);
    assert!(same_name(src, Syntax::Kotlin, src.find("val").unwrap()).0.is_empty());
    assert_eq!(same_name("<a b=\"a\"/> a_b a", Syntax::Xml, 1).0, vec![1..2, 6..7, 15..16]);
}

#[test]
fn bodiless_classes_open_no_class_body() {
    // A class with no body, and `::class`, open no class body.
    let bare = "class Box(val size: Int)
fun a() {
    val kind = Box::class
    run { one, (two, three) -> val inner = one + two + three }
}
val top = list.map { item -> item }
";
    let got = colours(bare, Syntax::Kotlin);
    let of = |word: &str| -> Vec<Color32> { got.iter().filter(|(w, _)| w == word).map(|(_, c)| *c).collect() };
    for name in ["one", "two", "three", "item"] {
        assert_eq!(of(name), vec![theme().parameter; 2], "{name}");
    }
    assert_eq!(of("inner"), vec![theme().text]);
    assert_eq!(of("kind"), vec![theme().text]);
    assert_eq!(of("top"), vec![theme().property]);
}

#[test]
fn sections_cover_the_text_exactly() {
    let font = FontId::monospace(13.0);
    for src in [
            "package a.b\n\n@Inject class Foo(val x: Int = 0x1F) { // c\n  fun <T> String.bar(y: T) = \"s\\\"t\" + '\\n'\n}\n/* open",
            "val s = \"\"\"multi\nline\"\"\" + 1.5f\nfun héllo() = \"é\\",
            "",
            "\"unterminated\\",
            "<?xml version=\"1.0\"?>\n<!-- c --><a:B x:y=\"é\" z='1'/>\n<![CDATA[ <x> ]]><t>té</t><open attr=\"",
            "<",
        ] {
            for syntax in [Syntax::Kotlin, Syntax::Java, Syntax::Groovy, Syntax::Xml, Syntax::Plain] {
                let job = highlight(src, syntax, &font);
                let mut at = 0;
                for s in &job.sections {
                    assert_eq!(s.byte_range.start.0, at, "gap in {src:?}");
                    assert!(src.is_char_boundary(s.byte_range.end.0));
                    at = s.byte_range.end.0;
                }
                assert_eq!(at, src.len());
            }
        }
}

fn colours(src: &str, syntax: Syntax) -> Vec<(String, Color32)> {
    let job = highlight(src, syntax, &FontId::monospace(13.0));
    job.sections
        .iter()
        .flat_map(|s| {
            // Sections of one colour are merged, so split them into words.
            job.text[s.byte_range.start.0..s.byte_range.end.0]
                .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '@'))
                .filter(|w| !w.is_empty())
                .map(|w| (w.to_string(), s.format.color))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn kotlin_colours() {
    let src = "package a.b
import kotlin.math.min

// note
@Inject
class NoiseFloor(
    private val initialDb: Double,
    plain: Int,
) : Base(), Runnable {
    var db = initialDb
        private set
    val data = 1

    fun update(levelDb: Double, hold: Boolean) {
        if (!levelDb.isFinite()) return
        val rise = if (hold) MAX_RISE else riseDb
        db = min(levelDb, db + rise * 2.5)
        state.value = other.copy(count = 3)
        scope.launch { emit(data) }
    }

    fun reset() = also { db = initialDb }

    fun later(db: Int) = db + 1
    val after = db
    companion object { const val MAX_RISE = 1 }
}
";
    let got = colours(src, Syntax::Kotlin);
    let all = |word: &str| -> Vec<Color32> { got.iter().filter(|(w, _)| w == word).map(|(_, c)| *c).collect() };
    let one = |word: &str| {
        let v = all(word);
        assert!(!v.is_empty() && v.iter().all(|c| *c == v[0]), "{word}: {v:?}");
        v[0]
    };
    for kw in [
        "package",
        "import",
        "class",
        "private",
        "val",
        "var",
        "fun",
        "if",
        "return",
        "else",
        "set",
        "companion",
        "object",
        "const",
    ] {
        assert_eq!(one(kw), theme().keyword, "{kw}");
    }
    // Import and package paths stay plain.
    assert_eq!(one("kotlin"), theme().text);
    assert_eq!(one("math"), theme().text);
    assert_eq!(one("note"), theme().comment);
    assert_eq!(one("@Inject"), theme().annotation);
    for ty in ["NoiseFloor", "Double", "Boolean", "Base", "Runnable", "Int"] {
        assert_eq!(one(ty), theme().type_name, "{ty}");
    }
    // Properties are green where declared and where used.
    assert_eq!(one("initialDb"), theme().property);
    assert_eq!(one("MAX_RISE"), theme().property);
    assert_eq!(one("value"), theme().property);
    // `data` is a name here, not the `data class` modifier.
    assert_eq!(one("data"), theme().property);
    for call in ["update", "reset", "isFinite", "copy", "launch", "emit", "also", "later"] {
        assert_eq!(one(call), theme().function, "{call}");
    }
    assert_eq!(one("levelDb"), theme().parameter);
    assert_eq!(one("hold"), theme().parameter);
    // Locals, unknown names and constructor parameters are plain.
    for plain in ["rise", "state", "other", "scope", "plain"] {
        assert_eq!(one(plain), theme().text, "{plain}");
    }
    assert_eq!(one("count"), theme().named_argument);
    assert_eq!(one("2"), theme().number);
    // `db` is a property, except inside `later` where a parameter hides it.
    let db = all("db");
    let params = db.iter().filter(|c| **c == theme().parameter).count();
    assert_eq!((db.len(), params), (7, 2), "{db:?}");
    assert!(db.iter().all(|c| *c == theme().parameter || *c == theme().property));
    assert_eq!(*db.last().unwrap(), theme().property);
}

#[test]
fn java_and_gradle_colours() {
    let got =
        colours("public class A extends B {\n  int f(String s) { return s.length() + list.size; }\n}", Syntax::Java);
    assert!(got.contains(&("class".into(), theme().keyword)));
    assert!(got.contains(&("A".into(), theme().type_name)));
    assert!(got.contains(&("length".into(), theme().function)));
    assert!(got.contains(&("size".into(), theme().property)));
    let got = colours("android {\n  implementation libs.core\n  id 'x'\n}", Syntax::Groovy);
    assert!(got.contains(&("android".into(), theme().function)));
    assert!(got.contains(&("implementation".into(), theme().function)));
    assert!(got.contains(&("id".into(), theme().function)));
}

#[test]
fn xml_colours() {
    let font = FontId::monospace(13.0);
    let src = "<!-- note -->\n<LinearLayout android:id=\"@+id/a\" style='s'>\n  text\n</LinearLayout>";
    let job = highlight(src, Syntax::Xml, &font);
    let color_of = |word: &str| section(&job, word);
    assert_eq!(color_of("<!-- note -->"), Some(theme().comment));
    assert_eq!(color_of("<LinearLayout"), Some(theme().type_name));
    assert_eq!(color_of("android:"), Some(theme().keyword));
    assert_eq!(color_of("id"), Some(theme().property));
    assert_eq!(color_of("\"@+id/a\""), Some(theme().string));
    assert_eq!(color_of("style"), Some(theme().property));
    assert_eq!(color_of("</LinearLayout>"), Some(theme().type_name));
}

#[test]
fn keyword_tables_are_sorted() {
    for table in [
        KOTLIN,
        JAVA,
        GROOVY,
        more::RUST,
        more::SWIFT,
        more::OBJC,
        more::CPP,
        more::SCRIPT,
        more::SHELL,
        more::STARLARK,
        more::DART,
    ] {
        assert!(table.windows(2).all(|w| w[0] < w[1]));
    }
}

/// The tokens of a text, each with what it is.
fn kinds(src: &str) -> Vec<(Kind, &str)> {
    tokenize(src, Syntax::Kotlin).iter().map(|t| (t.kind, &src[t.start..t.end])).collect()
}

/// Highlights, and checks what must hold for any text: the sections are
/// the whole text in order, each once, cut between characters, and no
/// two of one colour lie side by side.
fn tiled(src: &str, syntax: Syntax, what: &str) -> LayoutJob {
    let job = highlight(src, syntax, &FontId::monospace(13.0));
    assert_eq!(job.text, src, "{what}");
    let (mut at, mut last) = (0, None);
    for s in &job.sections {
        let (start, end) = (s.byte_range.start.0, s.byte_range.end.0);
        assert_eq!(start, at, "{what}: a gap or an overlap, {syntax:?}");
        assert!(end > start && end <= src.len() && src.is_char_boundary(end), "{what}: {start}..{end}, {syntax:?}");
        assert_ne!(last, Some(s.format.color), "{what}: one colour twice at {start}, {syntax:?}");
        (at, last) = (end, Some(s.format.color));
    }
    assert_eq!(at, src.len(), "{what}: the end is missing, {syntax:?}");
    job
}

/// The colour of the first `needle` in `src`, which is all of one colour.
fn colour_of(src: &str, syntax: Syntax, needle: &str) -> Color32 {
    let job = tiled(src, syntax, src);
    let at = src.find(needle).unwrap_or_else(|| panic!("no {needle:?}"));
    let inside = |s: &&LayoutSection| s.byte_range.start.0 <= at && at + needle.len() <= s.byte_range.end.0;
    job.sections.iter().find(inside).unwrap_or_else(|| panic!("{needle:?} is of more than one colour")).format.color
}

/// The colour of the section that is exactly `word`.
/// The colour of the piece that is `word`. In a theme where what follows
/// or goes before has the same colour they are one piece, which holds it.
fn section(job: &LayoutJob, word: &str) -> Option<Color32> {
    let piece = |s: &&eframe::egui::text::LayoutSection| &job.text[s.byte_range.start.0..s.byte_range.end.0];
    let first = |fits: &dyn Fn(&str) -> bool| job.sections.iter().find(|s| fits(piece(s)));
    first(&|p| p == word)
        .or_else(|| first(&|p| p.starts_with(word)))
        .or_else(|| first(&|p| p.contains(word)))
        .map(|s| s.format.color)
}

const ALL: [Syntax; 17] = [
    Syntax::Kotlin,
    Syntax::Java,
    Syntax::Groovy,
    Syntax::Xml,
    Syntax::Rust,
    Syntax::Swift,
    Syntax::ObjC,
    Syntax::Cpp,
    Syntax::Script,
    Syntax::Shell,
    Syntax::Html,
    Syntax::Starlark,
    Syntax::Json,
    Syntax::Toml,
    Syntax::Dart,
    Syntax::Yaml,
    Syntax::Plain,
];

#[test]
fn the_language_comes_from_the_file_name() {
    for (name, syntax) in [
        ("Main.kt", Syntax::Kotlin),
        ("build.gradle.kts", Syntax::Kotlin),
        ("src/A.java", Syntax::Java),
        ("build.gradle", Syntax::Groovy),
        ("AndroidManifest.xml", Syntax::Xml),
        ("res/drawable/icon.svg", Syntax::Xml),
        ("README.md", Syntax::Plain),
        ("Makefile", Syntax::Plain),
        (".kt", Syntax::Plain),
        ("kt", Syntax::Plain),
        ("a.kt.bak", Syntax::Plain),
        ("", Syntax::Plain),
        // As it is written: the files of a project are in small letters.
        ("A.KT", Syntax::Plain),
    ] {
        assert_eq!(Syntax::from_path(Path::new(name)), syntax, "{name}");
    }
}

#[test]
fn strings_end_where_they_end() {
    assert_eq!(kinds("\"a\\\"b\" x"), vec![(Kind::Str, "\"a\\\"b\""), (Kind::Ident, "x")]);
    assert_eq!(kinds("\"a\\\\\" x"), vec![(Kind::Str, "\"a\\\\\""), (Kind::Ident, "x")]);
    assert_eq!(kinds("\"\" x"), vec![(Kind::Str, "\"\""), (Kind::Ident, "x")]);
    assert_eq!(kinds("\"\\é\" x"), vec![(Kind::Str, "\"\\é\""), (Kind::Ident, "x")]);
    assert_eq!(kinds("\"it's\" 'a\"b'"), vec![(Kind::Str, "\"it's\""), (Kind::Str, "'a\"b'")]);
    let chars = kinds("'a' '\\'' '\\n' '\\u0041' '\"' 'é'");
    assert_eq!(chars.len(), 6, "{chars:?}");
    assert!(chars.iter().all(|(kind, _)| *kind == Kind::Str));
    // One left open ends with its line, and the next line is code again.
    assert_eq!(
        kinds("\"open\nx 'c\n"),
        vec![
            (Kind::Str, "\"open"),
            (Kind::Newline, "\n"),
            (Kind::Ident, "x"),
            (Kind::Str, "'c"),
            (Kind::Newline, "\n")
        ]
    );
    assert_eq!(kinds("\"open"), vec![(Kind::Str, "\"open")]);
    assert_eq!(kinds("\"open\\"), vec![(Kind::Str, "\"open\\")]);
    assert_eq!(kinds("'\\😀"), vec![(Kind::Str, "'\\😀")]);
    assert_eq!(kinds("\""), vec![(Kind::Str, "\"")]);
}

#[test]
fn strings_over_many_lines() {
    let src = "\"\"\"a \"q\" 'c' // no\n /* no */ b\"\"\" x";
    assert_eq!(kinds(src), vec![(Kind::Str, &src[..src.len() - 2]), (Kind::Ident, "x")]);
    assert_eq!(kinds("\"\"\"\"\"\" x"), vec![(Kind::Str, "\"\"\"\"\"\""), (Kind::Ident, "x")], "an empty one");
    assert_eq!(kinds("\"\"\"open\nmore\n"), vec![(Kind::Str, "\"\"\"open\nmore\n")]);
    assert_eq!(kinds("\"\"\""), vec![(Kind::Str, "\"\"\"")]);
    // A backslash is a backslash in these.
    assert_eq!(kinds("\"\"\"a\\\"\"\" x"), vec![(Kind::Str, "\"\"\"a\\\"\"\""), (Kind::Ident, "x")]);
}

#[test]
fn templates_are_part_of_their_string() {
    assert_eq!(kinds("\"$x and ${y.z} \\$ $\""), vec![(Kind::Str, "\"$x and ${y.z} \\$ $\"")]);
    assert_eq!(kinds("\"\"\"${a}\n$b\"\"\""), vec![(Kind::Str, "\"\"\"${a}\n$b\"\"\"")]);
    // A string inside a template is part of it, however deep.
    assert_eq!(kinds("\"${f(\"a\")}\" + b")[0], (Kind::Str, "\"${f(\"a\")}\""));
    assert_eq!(kinds("\"${a.map { \"<${it.b[\"k\"]}>\" }}\" c")[0].1, "\"${a.map { \"<${it.b[\"k\"]}>\" }}\"");
    assert_eq!(kinds("\"${ if (a) '}' else \"}\" }\" c")[0].1, "\"${ if (a) '}' else \"}\" }\"");
    // One left open ends with the line, as any string does.
    assert_eq!(kinds("\"${f(\"a\nb")[0], (Kind::Str, "\"${f(\"a"));
    assert_eq!(kinds("\"${f(\nb")[0], (Kind::Str, "\"${f("));
    assert_eq!(kinds("\"${"), vec![(Kind::Str, "\"${")]);
    // Java has no templates: the quote ends the string. Gradle files do have them.
    let first = |src: &'static str, syntax| tokenize(src, syntax).first().map(|t| &src[t.start..t.end]);
    assert_eq!(first("\"${f(\"a\")}\"", Syntax::Java), Some("\"${f(\""));
    assert_eq!(first("\"${f(\"a\")}\"", Syntax::Groovy), Some("\"${f(\"a\")}\""));
    assert_eq!(first("'${f('a')}'", Syntax::Groovy), Some("'${f('"), "not in single quotes");
    assert_eq!(colour_of("val s = \"n = ${n + 1}\"", Syntax::Kotlin, "\"n = ${n + 1}\""), theme().string);
}

#[test]
fn numbers_in_every_spelling() {
    for number in ["0", "42", "0x1F", "0XFF_FFu", "0b1010", "1_000_000", "1.5f", "10L", "1e10", "3.14", "0.5F", "1uL"] {
        assert_eq!(kinds(number), vec![(Kind::Num, number)], "{number}");
        assert_eq!(kinds(&format!("({number})"))[1], (Kind::Num, number), "{number}");
    }
    let dot = Kind::Punct(b'.');
    assert_eq!(kinds("1..2"), vec![(Kind::Num, "1"), (dot, "."), (dot, "."), (Kind::Num, "2")], "a range");
    assert_eq!(kinds("1.toString")[..2], [(Kind::Num, "1"), (dot, ".")]);
    assert_eq!(kinds(".5"), vec![(dot, "."), (Kind::Num, "5")]);
    assert_eq!(kinds("1."), vec![(Kind::Num, "1"), (dot, ".")]);
    // The sign of an exponent cuts the number in two; both halves are numbers.
    assert_eq!(kinds("1.5e-3"), vec![(Kind::Num, "1.5e"), (Kind::Punct(b'-'), "-"), (Kind::Num, "3")]);
    // A digit inside a name is part of the name.
    assert_eq!(kinds("x1 _1 a2b"), vec![(Kind::Ident, "x1"), (Kind::Ident, "_1"), (Kind::Ident, "a2b")]);
    assert_eq!(kinds("1é"), vec![(Kind::Num, "1"), (Kind::Ident, "é")]);
    for number in ["0x1F", "0b1010", "1_000L", "1e10", "42"] {
        for syntax in [Syntax::Kotlin, Syntax::Java, Syntax::Groovy] {
            assert_eq!(colour_of(&format!("x = {number};"), syntax, number), theme().number, "{number}");
        }
    }
}

#[test]
fn comments_to_the_end_of_the_line_or_to_their_end() {
    assert_eq!(
        kinds("a // b \"c\" /* d\ne"),
        vec![(Kind::Ident, "a"), (Kind::Comment, "// b \"c\" /* d"), (Kind::Newline, "\n"), (Kind::Ident, "e")]
    );
    assert_eq!(
        kinds("a /* b\n// c \" */ d"),
        vec![(Kind::Ident, "a"), (Kind::Comment, "/* b\n// c \" */"), (Kind::Ident, "d")]
    );
    assert_eq!(kinds("/**/x"), vec![(Kind::Comment, "/**/"), (Kind::Ident, "x")]);
    assert_eq!(kinds("/** doc */"), vec![(Kind::Comment, "/** doc */")]);
    // Left open: all the rest.
    assert_eq!(kinds("/* open\nx"), vec![(Kind::Comment, "/* open\nx")]);
    assert_eq!(kinds("/*/ x"), vec![(Kind::Comment, "/*/ x")], "the star cannot open and close it");
    assert_eq!(kinds("// é"), vec![(Kind::Comment, "// é")]);
    assert_eq!(kinds("//"), vec![(Kind::Comment, "//")]);
    // Not comments.
    assert_eq!(kinds("\"// no\" // yes"), vec![(Kind::Str, "\"// no\""), (Kind::Comment, "// yes")]);
    assert_eq!(kinds("a / b"), vec![(Kind::Ident, "a"), (Kind::Punct(b'/'), "/"), (Kind::Ident, "b")]);
    assert_eq!(kinds("/"), vec![(Kind::Punct(b'/'), "/")]);
    // Kotlin lets these lie inside each other; Java and Gradle end at the first `*/`.
    let of = |src: &'static str, syntax| -> Vec<(Kind, &'static str)> {
        tokenize(src, syntax).iter().map(|t| (t.kind, &src[t.start..t.end])).collect()
    };
    let nested = "/* a /* b */ c */ d";
    assert_eq!(of(nested, Syntax::Kotlin), [(Kind::Comment, "/* a /* b */ c */"), (Kind::Ident, "d")]);
    assert_eq!(of(nested, Syntax::Java)[..2], [(Kind::Comment, "/* a /* b */"), (Kind::Ident, "c")]);
    assert_eq!(of(nested, Syntax::Groovy)[..2], [(Kind::Comment, "/* a /* b */"), (Kind::Ident, "c")]);
    assert_eq!(of("/* a /* b */ c", Syntax::Kotlin), [(Kind::Comment, "/* a /* b */ c")], "the outer one left open");
    assert_eq!(of("/*/ x */ y", Syntax::Kotlin), [(Kind::Comment, "/*/ x */"), (Kind::Ident, "y")]);
    assert_eq!(of("/**/*/", Syntax::Kotlin)[0], (Kind::Comment, "/**/"));
    assert_eq!(of("/*/*/*", Syntax::Kotlin), [(Kind::Comment, "/*/*/*")]);
}

#[test]
fn annotations_and_labels() {
    let marked: Vec<(Kind, &str)> = kinds("@Inject @file:JvmName(\"x\") @a.b.C return@loop this@Outer x @ y a@ @1 @é")
        .into_iter()
        .filter(|(kind, _)| !matches!(kind, Kind::Ident | Kind::Str | Kind::Num | Kind::Punct(b'(' | b')')))
        .collect();
    assert_eq!(
        marked,
        vec![
            (Kind::Annot, "@Inject"),
            (Kind::Annot, "@file:JvmName"),
            (Kind::Annot, "@a.b.C"),
            (Kind::Label, "@loop"),
            (Kind::Label, "@Outer"),
            (Kind::Punct(b'@'), "@"),
            (Kind::Punct(b'@'), "@"),
            (Kind::Punct(b'@'), "@"),
            (Kind::Annot, "@é"),
        ]
    );
    let src = "@Composable\n@file:JvmName(\"x\")\n@Suppress(\"a\") fun F() { return@F }\n";
    assert_eq!(colour_of(src, Syntax::Kotlin, "@Composable"), theme().annotation);
    assert_eq!(colour_of(src, Syntax::Kotlin, "@file:JvmName"), theme().annotation);
    assert_eq!(colour_of(src, Syntax::Kotlin, "@Suppress"), theme().annotation);
    assert_eq!(colour_of(src, Syntax::Kotlin, "\"a\""), theme().string);
    assert_eq!(colour_of(src, Syntax::Kotlin, "@F"), theme().keyword);
    assert_eq!(colour_of("@Override public void f() {}", Syntax::Java, "@Override"), theme().annotation);
}

#[test]
fn names_and_white_space() {
    assert_eq!(kinds("a\r\n\tb"), vec![(Kind::Ident, "a"), (Kind::Newline, "\n"), (Kind::Ident, "b")]);
    assert_eq!(kinds(" \t\r "), vec![]);
    assert_eq!(
        kinds("val héllo = 日本"),
        vec![(Kind::Ident, "val"), (Kind::Ident, "héllo"), (Kind::Punct(b'='), "="), (Kind::Ident, "日本")]
    );
    assert_eq!(kinds("😀+_x"), vec![(Kind::Ident, "😀"), (Kind::Punct(b'+'), "+"), (Kind::Ident, "_x")]);
    // Every token is in the text, after the one before it.
    let src = "fun f(a: Int) = \"s\" + 'c' // é\n/* 日本 */ @A x@y 1.5";
    let mut at = 0;
    for t in tokenize(src, Syntax::Kotlin) {
        assert!(t.start >= at && t.end > t.start && src.is_char_boundary(t.start) && src.is_char_boundary(t.end));
        at = t.end;
    }
}

#[test]
fn kotlin_literals_and_comments() {
    let src = "val s = \"a $x ${y.z} \\\" b\"\nval c = '\\''\nval t = \"\"\"raw \"quoted\"\n  second\"\"\"\n\
                   val n = 0x1F + 0b1010 + 1_000L + 1.5f + 1e10\n// line \"c\"\n/* block\n   more */ val after = 2\n";
    let of = |needle: &str| colour_of(src, Syntax::Kotlin, needle);
    assert_eq!(of("\"a $x ${y.z} \\\" b\""), theme().string);
    assert_eq!(of("'\\''"), theme().string);
    assert_eq!(of("\"\"\"raw \"quoted\"\n  second\"\"\""), theme().string);
    for number in ["0x1F", "0b1010", "1_000L", "1.5f", "1e10"] {
        assert_eq!(of(number), theme().number, "{number}");
    }
    assert_eq!(of("// line \"c\""), theme().comment);
    assert_eq!(of("/* block\n   more */"), theme().comment);
    assert_eq!(of("after"), theme().property);
    assert_eq!(of(" + "), theme().text);
}

#[test]
fn kotlin_words_that_are_keywords_only_in_their_place() {
    let all = |src: &str, word: &str| -> Vec<Color32> {
        tiled(src, Syntax::Kotlin, src);
        colours(src, Syntax::Kotlin).iter().filter(|(w, _)| w == word).map(|(_, c)| *c).collect()
    };
    let (keyword, property, text) = (theme().keyword, theme().property, theme().text);
    let src = "data class P(val a: Int)\nval data = 1\nval x = data + 1\n";
    assert_eq!(all(src, "data"), vec![keyword, property, property]);
    let src = "open class B { open fun f() {} }\nval open = 2\n";
    assert_eq!(all(src, "open"), vec![keyword, keyword, property]);
    let src = "class A {\n    val size: Int\n        get() = 1\n    var name = \"\"\n        set(value) { field = value }\n    \
                   init { run() }\n}\nval v = map.get(1)\nval init = 2\n";
    assert_eq!(all(src, "get"), vec![keyword, theme().function]);
    assert_eq!(all(src, "set"), vec![keyword]);
    assert_eq!(all(src, "init"), vec![keyword, property]);
    let src = "class A private constructor(val x: Int) { constructor() : this(1) }\nval constructor = 1\n";
    assert_eq!(all(src, "constructor"), vec![keyword, keyword, property]);
    assert_eq!(all(src, "this"), vec![keyword]);
    // The words of an import are a path, whatever they are elsewhere.
    let src = "package com.example.data\nimport a.b.fun\nimport x.data.Foo as Bar\nval y = 1\n";
    for word in ["fun", "as", "Foo", "Bar", "data", "example"] {
        assert!(all(src, word).iter().all(|c| *c == text), "{word}");
    }
    assert_eq!(
        (all(src, "package"), all(src, "import"), all(src, "val")),
        (vec![keyword], vec![keyword; 2], vec![keyword])
    );
    // A word after a dot is a member, never a keyword.
    let src = "val a = x.value.class.java\nval b = if (a) x else y\n";
    assert_eq!(all(src, "class"), vec![property]);
    assert_eq!((all(src, "if"), all(src, "else")), (vec![keyword], vec![keyword]));
    // Every soft keyword is a keyword in the first place.
    assert!(SOFT.iter().all(|word| KOTLIN.binary_search(word).is_ok()));
}

#[test]
fn kotlin_names_by_what_they_are() {
    let all = |src: &str, word: &str| -> Vec<Color32> {
        tiled(src, Syntax::Kotlin, src);
        colours(src, Syntax::Kotlin).iter().filter(|(w, _)| w == word).map(|(_, c)| *c).collect()
    };
    let (type_name, function, property, parameter, text) =
        (theme().type_name, theme().function, theme().property, theme().parameter, theme().text);
    let src =
        "class Foo<T : Any>(val items: List<T>) : Bar(), Baz {\n    val limit = MAX_VALUE\n    val t: T? = null\n}\n";
    for word in ["Foo", "Any", "List", "Bar", "Baz"] {
        assert_eq!(all(src, word), vec![type_name], "{word}");
    }
    assert_eq!(all(src, "T"), vec![type_name; 3]);
    assert_eq!(
        (all(src, "items"), all(src, "limit"), all(src, "MAX_VALUE")),
        (vec![property], vec![property], vec![property])
    );
    assert_eq!(all(src, "null"), vec![theme().keyword]);
    // An extension: the type it is for, then its name.
    let src = "fun <T> List<T>.second(): T = this[1]\nval String.size2: Int get() = length\n";
    assert_eq!(
        (all(src, "List"), all(src, "String"), all(src, "T")),
        (vec![type_name], vec![type_name], vec![type_name; 3])
    );
    assert_eq!((all(src, "second"), all(src, "size2")), (vec![function], vec![property]));
    // Arguments given by name, and comparisons that are not.
    let src = "val r = f(count = 3, other == 4, name = \"x\", flag != y)\nfun g() { z = 2 }\n";
    assert_eq!((all(src, "count"), all(src, "name")), (vec![theme().named_argument], vec![theme().named_argument]));
    assert_eq!((all(src, "other"), all(src, "flag"), all(src, "z")), (vec![text], vec![text], vec![text]));
    // A parameter is one in its own function only.
    let src = "fun f(a: Int, b: String = \"\") { g(a, b) }\nfun h() { a }\n";
    assert_eq!(all(src, "a"), vec![parameter, parameter, text]);
    assert_eq!(all(src, "b"), vec![parameter, parameter]);
    assert_eq!((all(src, "f"), all(src, "g"), all(src, "h")), (vec![function], vec![function], vec![function]));
    let src = "val xs = list.map { it + 1 }\nval y = it\n";
    assert_eq!(all(src, "it"), vec![parameter, text], "only in a lambda");
}

#[test]
fn java_colours_by_what_they_are() {
    let src = "package a;\nimport java.util.List;\n\n@Override\npublic final class A extends B implements C {\n  \
                   private static final int MAX_SIZE = 0x1F;\n  /** doc */\n  void run(String name) {\n    \
                   List<String> xs = new ArrayList<>(); // note\n    char c = '\\n'; String s = \"a\\\"b\"; long n = 1_000L;\n    \
                   int val = fun + data;\n    if (name instanceof String) return;\n  }\n}\n";
    tiled(src, Syntax::Java, "java");
    let got = colours(src, Syntax::Java);
    let all = |word: &str| -> Vec<Color32> { got.iter().filter(|(w, _)| w == word).map(|(_, c)| *c).collect() };
    for word in [
        "package",
        "import",
        "public",
        "final",
        "class",
        "extends",
        "implements",
        "private",
        "static",
        "int",
        "void",
        "new",
        "char",
        "long",
        "if",
        "instanceof",
        "return",
    ] {
        let found = all(word);
        assert!(!found.is_empty() && found.iter().all(|c| *c == theme().keyword), "{word}");
    }
    for word in ["A", "B", "C", "String", "ArrayList"] {
        let found = all(word);
        assert!(!found.is_empty() && found.iter().all(|c| *c == theme().type_name), "{word}");
    }
    // Plain in the import, a type where it is used.
    assert_eq!(all("List"), vec![theme().text, theme().type_name]);
    assert_eq!((all("java"), all("util")), (vec![theme().text], vec![theme().text]));
    assert_eq!((all("MAX_SIZE"), all("run")), (vec![theme().property], vec![theme().function]));
    assert_eq!(
        (all("@Override"), all("doc"), all("note")),
        (vec![theme().annotation], vec![theme().comment], vec![theme().comment])
    );
    assert_eq!((all("0x1F"), all("1_000L")), (vec![theme().number], vec![theme().number]));
    assert_eq!(colour_of(src, Syntax::Java, "'\\n'"), theme().string);
    assert_eq!(colour_of(src, Syntax::Java, "\"a\\\"b\""), theme().string);
    // Kotlin's words are names here.
    assert_eq!((all("val"), all("fun"), all("data")), (vec![theme().text], vec![theme().text], vec![theme().text]));
}

#[test]
fn gradle_colours_by_what_they_are() {
    let src = "plugins {\n    id 'com.android.application'\n    id \"x\" version \"1.0\"\n}\ndef v = 3 // note\n\
                   apply plugin: 'y'\nandroid {\n    defaultConfig { minSdk = 24 }\n}\ndependencies {\n    \
                   implementation libs.core\n    implementation \"a:b:$v\"\n    testImplementation project(':lib')\n}\n";
    tiled(src, Syntax::Groovy, "gradle");
    let got = colours(src, Syntax::Groovy);
    let all = |word: &str| -> Vec<Color32> { got.iter().filter(|(w, _)| w == word).map(|(_, c)| *c).collect() };
    for block in ["plugins", "defaultConfig", "dependencies", "apply", "testImplementation", "project"] {
        assert_eq!(all(block), vec![theme().function], "{block}");
    }
    // A word in a string is string, whatever it is outside one.
    assert_eq!(all("android"), vec![theme().string, theme().function]);
    assert_eq!((all("id"), all("implementation")), (vec![theme().function; 2], vec![theme().function; 2]));
    assert_eq!(
        (all("def"), all("note"), all("core")),
        (vec![theme().keyword], vec![theme().comment], vec![theme().property])
    );
    assert_eq!((all("3"), all("24")), (vec![theme().number], vec![theme().number]));
    assert_eq!(
        (all("libs"), all("plugin"), all("minSdk")),
        (vec![theme().text], vec![theme().text], vec![theme().text])
    );
    for string in ["'com.android.application'", "\"x\"", "\"1.0\"", "'y'", "\"a:b:$v\"", "':lib'"] {
        assert_eq!(colour_of(src, Syntax::Groovy, string), theme().string, "{string}");
    }
}

#[test]
fn keywords_of_each_language() {
    for (word, kotlin, java, groovy) in [
        ("fun", true, false, false),
        ("val", true, false, false),
        ("static", false, true, true),
        ("def", false, false, true),
        ("class", true, true, true),
        ("data", true, false, false),
        ("Class", false, false, false),
        ("", false, false, false),
        ("classes", false, false, false),
    ] {
        assert_eq!(is_keyword(word, Syntax::Kotlin), kotlin, "{word}");
        assert_eq!(is_keyword(word, Syntax::Java), java, "{word}");
        assert_eq!(is_keyword(word, Syntax::Groovy), groovy, "{word}");
        assert!(!is_keyword(word, Syntax::Xml) && !is_keyword(word, Syntax::Plain), "{word}");
    }
}

#[test]
fn plain_text_is_one_colour() {
    let job = tiled("fun \"x\" // <a b='c'>\n", Syntax::Plain, "plain");
    assert_eq!(job.sections.len(), 1);
    assert_eq!(job.sections[0].format.color, theme().text);
    assert_eq!(job.sections[0].format.font_id, FontId::monospace(13.0));
    assert_eq!(job.sections[0].format.line_height, Some((13.0 * line_height()).round()));
    for syntax in ALL {
        assert!(tiled("", syntax, "empty").sections.is_empty());
        assert_eq!(tiled(" \n\t", syntax, "blank").sections.len(), 1);
    }
}

#[test]
fn xml_by_its_parts() {
    let src = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE x>\n<!-- a <b> c -->\n\
                   <a:Root xmlns:a=\"u\" plain='1' a:attr = \"x > y\">\n  text &amp; more <![CDATA[ <not a=\"tag\"> ]]> tail\n  \
                   <child/>\n  <other a:b=\"1\" />\n</a:Root>";
    let job = tiled(src, Syntax::Xml, "xml");
    let of = |word: &str| section(&job, word).unwrap_or_else(|| panic!("no section {word:?}"));
    assert_eq!(of("<?xml version=\"1.0\" encoding=\"utf-8\"?>"), theme().annotation);
    assert_eq!(of("<!DOCTYPE x>"), theme().annotation);
    assert_eq!(of("<!-- a <b> c -->"), theme().comment);
    assert_eq!(of("<a:Root"), theme().type_name);
    assert_eq!((of("xmlns:"), of("a"), of("\"u\"")), (theme().keyword, theme().property, theme().string));
    assert_eq!((of("plain"), of("'1'")), (theme().property, theme().string));
    assert_eq!((of("a:"), of("attr"), of("b")), (theme().keyword, theme().property, theme().property));
    // A `>` in a value does not end the tag.
    assert_eq!((of("\"x > y\""), of(">")), (theme().string, theme().type_name));
    // An entity is text, and so is everything in a CDATA section.
    assert_eq!(of("\n  text &amp; more <![CDATA[ <not a=\"tag\"> ]]> tail\n  "), theme().text);
    assert_eq!((of("<child/>"), of("<other"), of("/>")), (theme().type_name, theme().type_name, theme().type_name));
    assert_eq!(of("</a:Root>"), theme().type_name);
}

#[test]
fn xml_cut_short() {
    let last = |src: &str| {
        let job = tiled(src, Syntax::Xml, src);
        let s = job.sections.last().unwrap();
        (job.text[s.byte_range.start.0..].to_string(), s.format.color)
    };
    assert_eq!(last("<a b=\"open\n<c/>"), ("\"open\n<c/>".to_string(), theme().string));
    assert_eq!(last("<a b='é"), ("'é".to_string(), theme().string));
    assert_eq!(last("x <!-- open\n<a>"), ("<!-- open\n<a>".to_string(), theme().comment));
    assert_eq!(last("<![CDATA[ open <a>"), ("<![CDATA[ open <a>".to_string(), theme().text));
    assert_eq!(last("<?xml version"), ("<?xml version".to_string(), theme().annotation));
    assert_eq!(last("no tags > here & there"), ("no tags > here & there".to_string(), theme().text));
    assert_eq!(last("<a"), ("<a".to_string(), theme().type_name));
    assert_eq!(last("<a b"), ("b".to_string(), theme().property));
    assert_eq!(last("</"), ("</".to_string(), theme().type_name));
    assert_eq!(last("<a><"), ("<a><".to_string(), theme().type_name));
}

#[test]
fn awkward_texts_are_covered_exactly() {
    for src in [
        "\"\\",
        "'",
        "'\\",
        "\"\"\"",
        "\"\"\"\"",
        "\"\"\"\"\"",
        "/*",
        "/",
        "//",
        "@",
        "@é",
        "a@b",
        "0x",
        "1.",
        "1..",
        "é",
        "😀\"😀\\",
        "\\",
        "\"é\\é\"",
        "'\\😀",
        "$",
        "${",
        "\"${\"",
        "\r\n",
        "\n\n",
        "\t",
        "\0",
        "\u{feff}fun",
        "<é",
        "<a é='ü",
        "<!--é",
        "<![CDATA[é",
        "<?é",
        "</",
        "<a/",
        "<a /",
        "<a b=",
        "&#x1F600;",
        "<a b=\"1\"/",
        ">",
        "fun f() =\n\n\n.x",
        "{{{{",
        "}}}}",
        "((((",
        "))))",
        "fun fun fun",
        "val val = val",
        "class",
        "when {",
        "->",
        "{ a, b -> }",
        "{ (a, b): P<A, B>, c -> }",
        "{ a -",
        "import",
        "import\nimport",
        "@@@",
        "return@",
        "a.b.c.",
        "fun <",
        "fun <T",
        "fun <T>",
        "val <",
        "x = = y",
        "f(a = )",
        "f(a =",
        "= = =",
        "日本語のテキスト",
        "a\u{a0}b",
    ] {
        for syntax in ALL {
            tiled(src, syntax, src);
        }
    }
}

#[test]
fn brackets_of_every_kind() {
    let plain = |text: &str, at: usize| bracket_at(text, Syntax::Plain, at);
    assert_eq!((plain("a (b [c] d) e", 2), plain("a (b [c] d) e", 10)), (Some((2, 10)), Some((2, 10))));
    assert_eq!((plain("a (b [c] d) e", 5), plain("a (b [c] d) e", 7)), (Some((5, 7)), Some((5, 7))));
    assert_eq!(plain("{[()]}", 0), Some((0, 5)));
    // Each kind is counted on its own.
    assert_eq!((plain("([)]", 0), plain("([)]", 1)), (Some((0, 2)), Some((1, 3))));
    assert_eq!((plain(")(", 0), plain(")(", 1)), (None, None));
    assert_eq!((plain("((a)", 0), plain("((a)", 1), plain("(a))", 3)), (None, Some((1, 3)), None));
    assert_eq!((plain("abc", 1), plain("", 0), plain("()", 2), plain("()", 99)), (None, None, None, None));
    assert_eq!(bracket_at("<a b=\"(\">)</a>", Syntax::Xml, 6), Some((6, 9)), "in XML a bracket is one anywhere");
    // In code, those in strings, characters and comments are not brackets.
    let src = "f('(', \"\"\")\"\"\", \"}\") // )\n/* ( */ { }";
    let close = src.find(") //").unwrap();
    assert_eq!(bracket_at(src, Syntax::Kotlin, 1), Some((1, close)));
    assert_eq!(bracket_at(src, Syntax::Java, close), Some((1, close)));
    assert_eq!(bracket_at(src, Syntax::Kotlin, 3), None);
    assert_eq!(bracket_at(src, Syntax::Kotlin, src.find("( */").unwrap()), None);
    assert_eq!(bracket_at(src, Syntax::Groovy, src.len() - 1), Some((src.len() - 3, src.len() - 1)));
    // Beside the caret: the one before it first.
    assert_eq!(bracket_pair("()", Syntax::Kotlin, 0), Some((0, 1)));
    assert_eq!(bracket_pair("()", Syntax::Kotlin, 2), Some((0, 1)));
    assert_eq!(bracket_pair("()", Syntax::Kotlin, 3), None);
    assert_eq!(bracket_pair("", Syntax::Kotlin, 0), None);
    assert_eq!(bracket_pair("é(a)é", Syntax::Kotlin, 2), Some((2, 4)));
    assert_eq!(bracket_pair("a[1]{2}", Syntax::Plain, 4), Some((1, 3)));
    assert_eq!(bracket_pair("a[1] {2}", Syntax::Plain, 5), Some((5, 7)));
}

#[test]
fn the_same_name_elsewhere() {
    let plain = |text: &str, at: usize| same_name(text, Syntax::Plain, at).0;
    assert_eq!(plain("foo bar foo_bar foo", 0), vec![0..3, 16..19]);
    assert_eq!(plain("foo bar foo_bar foo", 3), vec![0..3, 16..19], "just after the word");
    assert_eq!(plain("foo bar foo_bar foo", 9), vec![8..15]);
    assert_eq!(plain("héllo wörld héllo", 1), vec![0..6, 14..20]);
    assert_eq!(plain("日本 x 日本", 0), vec![0..6, 9..15]);
    assert!(plain("a  b", 2).is_empty() && plain("", 0).is_empty() && plain("++", 1).is_empty());
    assert_eq!(plain("a", 1), vec![0..1]);
    // In code, words in strings and comments are not names.
    let src = "val a = 1 // a\nval b = \"a\" + a\n";
    assert_eq!(same_name(src, Syntax::Kotlin, 4), (vec![4..5, src.len() - 2..src.len() - 1], None));
    assert_eq!(same_name(src, Syntax::Kotlin, 5).0.len(), 2, "just after the name");
    assert!(same_name(src, Syntax::Kotlin, src.find("// a").unwrap() + 3).0.is_empty());
    assert!(same_name(src, Syntax::Kotlin, src.find("\"a\"").unwrap() + 1).0.is_empty());
    assert!(same_name(src, Syntax::Kotlin, 0).0.is_empty(), "a keyword is not a name");
    assert!(same_name(src, Syntax::Kotlin, 7).0.is_empty() && same_name("", Syntax::Kotlin, 0).0.is_empty());
    // The same name in two functions is two names; outside them it is a third.
    let src = "fun f(x: Int) { g(x) }\nfun h(x: Int) = x\nval x = 1\n";
    let at = |nth: usize| src.match_indices('x').nth(nth).unwrap().0;
    let (first, local) = same_name(src, Syntax::Kotlin, at(1));
    assert_eq!(
        (first, local.map(|l| (l.at, l.kind))),
        (vec![at(0)..at(0) + 1, at(1)..at(1) + 1], Some((at(0), LocalKind::Parameter)))
    );
    assert_eq!(same_name(src, Syntax::Kotlin, at(2)).0, vec![at(2)..at(2) + 1, at(3)..at(3) + 1]);
    let (outside, local) = same_name(src, Syntax::Kotlin, at(4));
    assert_eq!((outside.len(), outside[0].clone(), local), (1, at(4)..at(4) + 1, None));
    // Java is followed by name alone.
    let src = "int f(int a) { return a + a; }";
    assert_eq!(same_name(src, Syntax::Java, 10), (vec![10..11, 22..23, 26..27], None));
    assert!(same_name(src, Syntax::Java, 1).0.is_empty());
}

const KOTLIN_SAMPLE: &str = "package com.example.app\n\nimport kotlin.math.min\n\n/** A thing. */\n@Suppress(\"unused\")\n\
        data class Thing<T : Any>(val name: String, private var count: Int = 0x1F) : Base(), Runnable {\n    \
        val label get() = \"$name: ${count + 1}\"\n    override fun run() {\n        val text = \"\"\"raw \"text\"\n        more\"\"\"\n        \
        items.filter { it.size > 1_000 }.forEach { (key, value) -> println(\"$key=$value\\n\") }\n        \
        loop@ for (i in 0..count) { if (i == 3) break@loop else continue }\n        \
        val c = 'x'; val d = '\\''; val f = 1.5e3f /* inline */ // end\n        when (name) { \"a\" -> Unit; else -> error(text) }\n    }\n    \
        companion object { const val MAX = 10L }\n}\n\nfun <T> List<T>.second(): T? = getOrNull(index = 1)\n";

const XML_SAMPLE: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!-- A layout. -->\n\
        <LinearLayout xmlns:android=\"http://schemas.android.com/apk/res/android\"\n    android:layout_width=\"match_parent\"\n    \
        android:orientation='vertical'>\n    <TextView android:id=\"@+id/title\" android:text=\"a &gt; b\" style=\"@style/T\"/>\n    \
        <![CDATA[ <raw> & text ]]>\n    <include layout=\"@layout/é\" />\n    text &amp; more\n</LinearLayout>\n";

#[test]
fn the_samples_are_coloured_as_expected() {
    let of = |needle: &str| colour_of(KOTLIN_SAMPLE, Syntax::Kotlin, needle);
    assert_eq!(
        (of("/** A thing. */"), of("@Suppress"), of("\"unused\"")),
        (theme().comment, theme().annotation, theme().string)
    );
    assert_eq!((of("data"), of("Thing"), of("Runnable")), (theme().keyword, theme().type_name, theme().type_name));
    assert_eq!(
        (of("\"$name: ${count + 1}\""), of("0x1F"), of("1_000")),
        (theme().string, theme().number, theme().number)
    );
    assert_eq!((of("\"\"\"raw \"text\"\n        more\"\"\""), of("'\\''")), (theme().string, theme().string));
    assert_eq!((of("@loop"), of("/* inline */"), of("// end")), (theme().keyword, theme().comment, theme().comment));
    assert_eq!((of("second"), of("index"), of("MAX")), (theme().function, theme().named_argument, theme().property));
    let of = |needle: &str| colour_of(XML_SAMPLE, Syntax::Xml, needle);
    assert_eq!(
        (of("<!-- A layout. -->"), of("<LinearLayout"), of("android:")),
        (theme().comment, theme().type_name, theme().keyword)
    );
    assert_eq!(
        (of("layout_width"), of("'vertical'"), of("\"a &gt; b\"")),
        (theme().property, theme().string, theme().string)
    );
    assert_eq!((of("<![CDATA[ <raw> & text ]]>"), of("text &amp; more")), (theme().text, theme().text));
}

/// What a bracket's partner and a name's other places have to be, whatever the text.
fn check_places(src: &str, syntax: Syntax, at: usize, what: &str) {
    if let Some((open, close)) = bracket_pair(src, syntax, at) {
        let pair = (src.as_bytes()[open], src.as_bytes()[close]);
        assert!(open < close && matches!(pair, (b'(', b')') | (b'[', b']') | (b'{', b'}')), "{what}: {open} {close}");
        assert!(open == at || close == at || open + 1 == at || close + 1 == at, "{what}: {open} {close} at {at}");
    }
    let (places, local) = same_name(src, syntax, at);
    let mut end = 0;
    for place in &places {
        assert!(place.start >= end && place.end > place.start && place.end <= src.len(), "{what}: {places:?}");
        assert!(src.is_char_boundary(place.start) && src.is_char_boundary(place.end), "{what}: {places:?}");
        assert_eq!(src[place.clone()], src[places[0].clone()], "{what}: {places:?}");
        end = place.end;
    }
    assert!(places.is_empty() || places.iter().any(|p| p.start <= at && at <= p.end), "{what}: {places:?} at {at}");
    if let Some(local) = local {
        assert!(places.iter().any(|p| p.start == local.at), "{what}: {local:?} not in {places:?}");
    }
}

#[test]
fn fuzz_highlighting_of_token_soup() {
    use crate::fuzz::Rng;
    const CODE: [&str; 70] = [
        "fun ",
        "val ",
        "var ",
        "class ",
        "data ",
        "object ",
        "interface ",
        "when ",
        "import ",
        "package ",
        "return",
        "if ",
        "else ",
        "for ",
        "in ",
        "is ",
        "as ",
        "by ",
        "get",
        "set",
        "init",
        "constructor",
        "public ",
        "static ",
        "void ",
        "new ",
        "def ",
        "it",
        "x",
        "y",
        "Foo",
        "MAX_X",
        "héllo",
        "日本",
        "😀",
        "\"",
        "\"\"\"",
        "'",
        "\\",
        "$x",
        "${",
        "{",
        "}",
        "(",
        ")",
        "[",
        "]",
        "<",
        ">",
        "->",
        "=",
        "==",
        ":",
        "::",
        ".",
        ",",
        "?",
        "@",
        "@A",
        "//",
        "/*",
        "*/",
        "\n",
        " ",
        "\t",
        "\r\n",
        "0x1F",
        "1.5f",
        "1_0",
        ";",
    ];
    const MARKUP: [&str; 30] = [
        "<",
        ">",
        "/>",
        "</",
        "<!--",
        "-->",
        "<![CDATA[",
        "]]>",
        "<?",
        "?>",
        "<!",
        "a",
        "android:",
        "x:y",
        "Tag",
        "=",
        "\"",
        "'",
        " ",
        "\n",
        "&amp;",
        "&",
        ";",
        "/",
        "é",
        "😀",
        "-",
        ".",
        "_",
        "\0",
    ];
    for seed in [61, 62] {
        let mut rng = Rng::new(seed);
        for round in 0..500 {
            let src = match rng.below(5) {
                0 => rng.text(&MARKUP, 60),
                1 => rng.damage(KOTLIN_SAMPLE),
                2 => rng.damage(XML_SAMPLE),
                _ => rng.text(&CODE, 60),
            };
            let what = format!("seed {seed} round {round}: {src:?}");
            let boundaries: Vec<usize> = src.char_indices().map(|(i, _)| i).chain([src.len()]).collect();
            for syntax in ALL {
                tiled(&src, syntax, &what);
                for _ in 0..3 {
                    check_places(&src, syntax, *rng.pick(&boundaries), &what);
                }
            }
            for syntax in [Syntax::Kotlin, Syntax::Java, Syntax::Groovy] {
                let mut at = 0;
                for t in tokenize(&src, syntax) {
                    assert!(t.start >= at && t.end > t.start && t.end <= src.len(), "{what}");
                    assert!(src.is_char_boundary(t.start) && src.is_char_boundary(t.end), "{what}");
                    at = t.end;
                }
            }
        }
    }
}

#[test]
fn fuzz_highlighting_of_any_text() {
    use crate::fuzz::Rng;
    let mut rng = Rng::new(71);
    for round in 0..400 {
        let bytes = rng.bytes(80);
        let src = String::from_utf8_lossy(&bytes);
        let what = format!("seed 71 round {round}: {src:?}");
        let boundaries: Vec<usize> = src.char_indices().map(|(i, _)| i).chain([src.len()]).collect();
        for syntax in ALL {
            tiled(&src, syntax, &what);
            check_places(&src, syntax, *rng.pick(&boundaries), &what);
        }
    }
}

fn unpaired_at(text: &str, syntax: Syntax) -> Vec<(usize, char, bool)> {
    unpaired(text, syntax).into_iter().map(|u| (u.at, u.bracket as char, u.opens)).collect()
}

#[test]
fn balanced_brackets_have_none_unpaired() {
    for text in [
        "",
        "fun f(a: List<Int>) { g(a[0]) }",
        "class A { fun f() { if (x) { y() } else { z[1] } } }",
        "val s = \"(\" + ')' + \"}\" // )\n/* ] */ val c = '{'",
        "val s = \"${f(\"(\")} )\"",
        "val raw = \"\"\"\n ( { [ \n\"\"\"",
        "/* outer /* inner ) */ } */ fun f() {}",
        "val c = '\\''; val d = '('",
        "val s = \"\"\"a \"quoted\"\"\"\" + f(1)",
        "fun `a participant's name (odd) }`() { g() }",
        "val s = \"${\n    f(1)\n}:${g(2)}\"\nval t = h(3)",
    ] {
        assert_eq!(unpaired_at(text, Syntax::Kotlin), [], "{text:?}");
    }
    assert_eq!(unpaired_at("class A { void f() { g(a[0]); char c = ')'; String s = \"}\"; } }", Syntax::Java), []);
}

#[test]
fn an_opening_bracket_that_is_never_closed() {
    assert_eq!(unpaired_at("f(", Syntax::Kotlin), [(1, '(', true)]);
    // The brace closes the class; the parenthesis in between was left open.
    assert_eq!(unpaired_at("class A {\n  val t = T(\n}", Syntax::Kotlin), [(21, '(', true)]);
    assert_eq!(unpaired_at("if (x {\n}\n", Syntax::Kotlin), [(3, '(', true)]);
    assert_eq!(unpaired_at("a[1", Syntax::Java), [(1, '[', true)]);
}

#[test]
fn a_closing_bracket_that_nothing_opened() {
    assert_eq!(unpaired_at("f())", Syntax::Kotlin), [(3, ')', false)]);
    assert_eq!(unpaired_at("class A {\n}\n}\n", Syntax::Kotlin), [(12, '}', false)]);
    assert_eq!(unpaired_at("]", Syntax::Java), [(0, ']', false)]);
}

#[test]
fn several_unpaired_brackets_come_in_order() {
    assert_eq!(
        unpaired_at(") ( ] {", Syntax::Kotlin),
        [(0, ')', false), (2, '(', true), (4, ']', false), (6, '{', true)]
    );
}

#[test]
fn unpaired_brackets_only_in_kotlin_and_java() {
    for syntax in [Syntax::Groovy, Syntax::Xml, Syntax::Plain] {
        assert_eq!(unpaired_at("((( }", syntax), []);
    }
}

#[test]
fn a_file_of_nothing_but_brackets_gets_a_bounded_answer() {
    assert_eq!(unpaired(&"(".repeat(10_000), Syntax::Kotlin).len(), MOST_UNPAIRED);
    assert_eq!(unpaired(&")".repeat(10_000), Syntax::Java).len(), MOST_UNPAIRED);
    assert_eq!(unpaired(&"()".repeat(10_000), Syntax::Kotlin), []);
}

#[test]
fn fuzz_unpaired_brackets_are_brackets_of_the_text_in_order() {
    const PIECES: &[&str] = &[
        "(", ")", "[", "]", "{", "}", "\"", "'", "\"\"\"", "${", "$", "//", "/*", "*/", "\\", "a", "é", "名", " ", "\n",
    ];
    for seed in 0..4 {
        let mut rng = crate::fuzz::Rng::new(seed);
        for round in 0..1_000 {
            let text = rng.text(PIECES, 40);
            for syntax in [Syntax::Kotlin, Syntax::Java] {
                let found = unpaired(&text, syntax);
                let said = format!("seed {seed} round {round}: {found:?} in {text:?}");
                assert!(found.len() <= MOST_UNPAIRED, "{said}");
                assert!(found.windows(2).all(|w| w[0].at < w[1].at), "{said}");
                for u in &found {
                    assert_eq!(text.as_bytes()[u.at], u.bracket, "{said}");
                    assert_eq!(u.opens, matches!(u.bracket, b'(' | b'[' | b'{'), "{said}");
                }
                // Taking the unpaired ones out leaves none unpaired.
                let mut rest = text.clone().into_bytes();
                for u in found.iter().rev() {
                    rest[u.at] = b' ';
                }
                if found.len() < MOST_UNPAIRED {
                    assert_eq!(unpaired(&String::from_utf8(rest).unwrap(), syntax), [], "{said}");
                }
            }
        }
    }
}

fn unclosed_in(text: &str, syntax: Syntax) -> Vec<(&str, bool)> {
    unclosed(text, syntax).into_iter().map(|u| (&text[u.range], u.comment)).collect()
}

#[test]
fn closed_strings_and_comments_are_not_reported() {
    for text in [
        "",
        "val s = \"abc\" + 'c' + \"\\\"\" + '\\''",
        "val s = \"${f(\"x\")} and ${\n g()\n}\"",
        "val raw = \"\"\"\n \" ' \n\"\"\"\"",
        "/* a /* b */ c */ val x = 1 // it's fine",
        "/** doc with \" and ' */ fun f() {}",
        "fun `it's a name`() {}",
        "val empty = \"\" + \"\"\"\"\"\"",
    ] {
        assert_eq!(unclosed_in(text, Syntax::Kotlin), [], "{text:?}");
    }
    assert_eq!(unclosed_in("String s = \"a\\\"b\"; char c = '\\''; /* x */", Syntax::Java), []);
}

#[test]
fn a_string_left_open_is_marked_to_the_end_of_its_line() {
    assert_eq!(unclosed_in("val s = \"abc\nval t = 1", Syntax::Kotlin), [("\"abc", false)]);
    assert_eq!(unclosed_in("f(\"abc)\n", Syntax::Java), [("\"abc)", false)]);
    // The quote at the end is escaped: it closes nothing.
    assert_eq!(unclosed_in("val s = \"abc\\\"\n", Syntax::Kotlin), [("\"abc\\\"", false)]);
    assert_eq!(unclosed_in("val c = 'x\n", Syntax::Kotlin), [("'x", false)]);
    assert_eq!(unclosed_in("val s = \"${f(\n", Syntax::Kotlin), [("\"${f(", false)]);
}

#[test]
fn a_raw_string_or_comment_left_open_is_marked_where_it_opens() {
    assert_eq!(unclosed_in("val s = \"\"\"abc\nmore\n", Syntax::Kotlin), [("\"\"\"", false)]);
    assert_eq!(unclosed_in("val s = \"\"\"", Syntax::Kotlin), [("\"\"\"", false)]);
    assert_eq!(unclosed_in("fun f() {}\n/* never\nends", Syntax::Java), [("/*", true)]);
    // Kotlin's comments nest: the inner one is closed, the outer is not.
    assert_eq!(unclosed_in("/* a /* b */ c", Syntax::Kotlin), [("/*", true)]);
    assert_eq!(unclosed_in("/* a /* b */ c", Syntax::Java), []);
    assert_eq!(unclosed_in("/*/", Syntax::Kotlin), [("/*", true)]);
}

#[test]
fn unclosed_only_in_kotlin_and_java() {
    for syntax in [Syntax::Groovy, Syntax::Xml, Syntax::Plain] {
        assert_eq!(unclosed_in("\"open\n/* open", syntax), []);
    }
}

#[test]
fn fuzz_unclosed_marks_are_inside_the_text_and_start_what_they_name() {
    const PIECES: &[&str] =
        &["\"", "'", "\"\"\"", "${", "}", "{", "$", "//", "/*", "*/", "\\", "`", "a", "é", "名", " ", "\n", "\r\n"];
    for seed in 0..4 {
        let mut rng = crate::fuzz::Rng::new(seed);
        for round in 0..1_500 {
            let text = rng.text(PIECES, 30);
            for syntax in [Syntax::Kotlin, Syntax::Java] {
                let found = unclosed(&text, syntax);
                let said = format!("seed {seed} round {round}: {found:?} in {text:?}");
                assert!(found.windows(2).all(|w| w[0].range.end <= w[1].range.start), "{said}");
                for u in &found {
                    assert!(!u.range.is_empty() && u.range.end <= text.len(), "{said}");
                    assert!(text.is_char_boundary(u.range.start) && text.is_char_boundary(u.range.end), "{said}");
                    let opened = &text[u.range.clone()];
                    assert!(!opened.contains('\n'), "{said}");
                    match u.comment {
                        true => assert_eq!(opened, "/*", "{said}"),
                        false => assert!(opened.starts_with(['"', '\'']), "{said}"),
                    }
                }
            }
        }
    }
}

#[test]
fn a_name_still_being_typed_after_a_dot_is_not_yet_a_property() {
    let src = "fun f() {\n    super.onC\n    a.size\n}\n";
    let font = FontId::monospace(13.0);
    let at = src.find("onC").unwrap();
    let mut job = highlight(src, Syntax::Kotlin, &font);
    assert_eq!(section(&job, "onC"), Some(theme().property));
    unfinished(&mut job, at);
    assert_eq!(section(&job, "size"), Some(theme().property), "only the one being typed");
    let typed = job.sections.iter().find(|s| s.byte_range.start.0 == at).unwrap();
    assert_eq!(typed.format.color, theme().text);
    assert_eq!(job.text, src);
    // Anything that is not a property keeps its colour.
    let mut job = highlight(src, Syntax::Kotlin, &font);
    let before: Vec<_> = job.sections.iter().map(|s| s.format.color).collect();
    for start in [0, src.find("f()").unwrap(), at + 1, src.len(), src.len() + 9] {
        unfinished(&mut job, start);
    }
    assert_eq!(job.sections.iter().map(|s| s.format.color).collect::<Vec<_>>(), before);
}

#[path = "./highlight_more_test.rs"]
mod more_test;

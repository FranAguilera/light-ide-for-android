use super::*;
use crate::fuzz::Rng;

const KT: Syntax = Syntax::Kotlin;

/// What is typed where `|` stands, in the text without it.
fn at(marked: &str, syntax: Syntax) -> (String, Option<Typed>) {
    let cursor = marked.find('|').expect("a | for the cursor");
    let text = marked.replacen('|', "", 1);
    let typed = typed(&text, syntax, cursor);
    (text, typed)
}

fn word(marked: &str) -> Option<(String, bool)> {
    let (text, typed) = at(marked, KT);
    typed.map(|t| (text[t.range].to_string(), t.after_dot))
}

fn hit(name: &str, kind: &str, package: &str) -> SymbolHit {
    SymbolHit {
        path: format!("{name}.kt"),
        module: ":app".to_string(),
        package: package.to_string(),
        name: name.to_string(),
        kind: kind.to_string(),
        line: 1,
        col: 1,
        container: String::new(),
        signature: String::new(),
    }
}

/// What is offered, with no library names: those have tests of their own.
fn offered(marked: &str, syntax: Syntax, hits: &[SymbolHit]) -> Vec<String> {
    offered_with(marked, syntax, hits, &Pack::default())
}

fn offered_with(marked: &str, syntax: Syntax, hits: &[SymbolHit], pack: &Pack) -> Vec<String> {
    let (text, typed) = at(marked, syntax);
    let list = items_with(&text, syntax, &typed.expect("something typed"), hits, pack);
    list.iter()
        .map(|i| match i.from {
            From::File => i.name.clone(),
            From::Keyword => format!("{} (keyword)", i.name),
            From::Project => format!("{} ({} {})", i.name, i.kind, i.package),
            From::Library | From::Member => format!("{} ({} {}, {})", i.name, i.kind, i.package, i.note),
        })
        .collect()
}

#[test]
fn the_word_before_the_cursor_is_what_is_typed() {
    assert_eq!(word("val a = Rec|"), Some(("Rec".to_string(), false)));
    assert_eq!(word("val a = Rec|\nnext"), Some(("Rec".to_string(), false)));
    assert_eq!(word("foo(ba|)"), Some(("ba".to_string(), false)));
    assert_eq!(word("x = _a1|"), Some(("_a1".to_string(), false)));
    assert_eq!(word("x = caf\u{e9}|"), Some(("caf\u{e9}".to_string(), false)));
    assert_eq!(word("x = |"), Some((String::new(), false)));
    assert_eq!(word("|"), Some((String::new(), false)));
}

#[test]
fn a_word_after_a_dot_is_a_member() {
    assert_eq!(word("recorder.sta|"), Some(("sta".to_string(), true)));
    assert_eq!(word("recorder?.sta|"), Some(("sta".to_string(), true)));
    assert_eq!(word("recorder\n    .sta|"), Some(("sta".to_string(), true)));
    assert_eq!(word("list.map(Item::na|)"), Some(("na".to_string(), true)));
    assert_eq!(word("recorder.|"), Some((String::new(), true)));
    assert_eq!(word("a.b(c|"), Some(("c".to_string(), false)));
}

#[test]
fn nothing_is_typed_where_no_name_can_be_meant() {
    for marked in [
        "// a comm|",
        "/* a comm| */",
        "/* never closed comm|",
        "val s = \"a str|\"",
        "val s = \"a str|",
        "val s = \"\"\"raw str|\"\"\"",
        "val c = 'c|'",
        "val n = 12ab|",
        "val a = Rec|order",
        "import a.b.Rec|",
        "package a.b|",
        "    import a.Rec|",
        "class Rec|",
        "fun sta|",
        "val na|",
        "var  na|",
        "interface Lis|",
        "object Hol|",
        "typealias Na|",
    ] {
        assert_eq!(word(marked), None, "{marked}");
    }
    // After what is closed, it is code again.
    assert_eq!(word("/* c */ Rec|"), Some(("Rec".to_string(), false)));
    assert_eq!(word("f(\"s\", Rec|"), Some(("Rec".to_string(), false)));
    assert_eq!(word("val\nRec|"), Some(("Rec".to_string(), false)));
    assert_eq!(word("eval(Rec|"), Some(("Rec".to_string(), false)));
    assert_eq!(word("interval Rec|"), Some(("Rec".to_string(), false)));
}

#[test]
fn the_languages_that_get_suggestions() {
    assert!(at("int a = Rec|", Syntax::Java).1.is_some());
    for syntax in [Syntax::Dart, Syntax::Rust, Syntax::Swift] {
        assert!(at("x = Rec|", syntax).1.is_some(), "{syntax:?}");
    }
    for syntax in [Syntax::Xml, Syntax::Groovy, Syntax::Plain] {
        assert_eq!(at("a = Rec|", syntax).1, None);
    }
    let long = format!("{}\nval a = Rec|", "x".repeat(LARGEST));
    assert_eq!(at(&long, KT).1, None);
    assert_eq!(typed("caf\u{e9}", KT, 4), None, "not between the bytes of a letter");
    assert_eq!(typed("ab", KT, 9), None, "not past the end");
}

#[test]
fn the_first_letter_matches_in_either_case() {
    assert!(starts("Recorder", "Rec") && starts("Recorder", "rec") && starts("recorder", "Rec"));
    assert!(!starts("Recorder", "REC") && !starts("Recorder", "rEc"));
    assert!(starts("Recorder", "") && starts("Recorder", "Recorder") && !starts("Rec", "Reco"));
    assert!(starts("\u{c9}cole", "\u{e9}c") && !starts("", "a"));
    assert!(answers("Re", "Rec") && answers("re", "Rec") && answers("Re", "re"));
    assert!(!answers("Rec", "Re") && !answers("", "Re") && !answers("Ra", "Rec"));
}

#[test]
fn the_names_of_the_file_come_first_then_keywords_then_the_project() {
    let hits = [hit("Recorder", "class", "audio"), hit("recordAll", "fun", "audio.util"), hit("Other", "class", "x")];
    let text = "package app\n\nfun main(record: Int, recent: Int) {\n    val x = rec|\n    retry.rec0rd()\n}\n";
    assert_eq!(offered(text, KT, &hits), ["recent", "record", "recordAll (fun audio.util)", "Recorder (class audio)"],);
    assert_eq!(offered("fun f(retry: Int) { re| }", KT, &[]), ["retry", "reified (keyword)", "return (keyword)"]);
    // The spelling typed comes before the other case.
    assert_eq!(offered("val Recent = 1\nval recent = 2\nval x = Rec|", KT, &[]), ["Recent", "recent"]);
}

#[test]
fn a_name_is_offered_once_and_never_the_word_itself() {
    let text = "val count = 1\nval other = count + count\nval x = cou|";
    assert_eq!(offered(text, KT, &[]), ["count"]);
    assert_eq!(offered("val count = 1\nval x = count|", KT, &[]), [] as [&str; 0]);
    assert_eq!(offered("val x = retu|", KT, &[]), ["return (keyword)"]);
    assert_eq!(offered("val x = return|", KT, &[]), [] as [&str; 0]);
    // A name in a comment or a string is not one of the file's.
    assert_eq!(offered("// recorder\nval s = \"recorded\"\nval x = rec|", KT, &[]), [] as [&str; 0]);
    let twice = [hit("Recorder", "class", "audio"), hit("Recorder", "class", "audio"), hit("Recorder", "class", "b")];
    assert_eq!(offered("val x = Rec|", KT, &twice), ["Recorder (class audio)", "Recorder (class b)"]);
}

#[test]
fn a_project_name_the_file_already_uses_is_the_files() {
    let hits = [hit("Recorder", "class", "audio")];
    assert_eq!(offered("import audio.Recorder\n\nval a = Recorder()\nval b = Rec|", KT, &hits), ["Recorder"]);
    // Used only after a dot, it is another thing with that name.
    assert_eq!(offered("val a = x.Recorder\nval b = Rec|", KT, &hits), ["Recorder (class audio)"]);
}

#[test]
fn a_project_name_typed_in_full_is_offered_for_its_import() {
    let hits = [hit("Recorder", "class", "audio")];
    assert_eq!(offered("package app\n\nval b = Recorder|", KT, &hits), ["Recorder (class audio)"]);
    assert_eq!(offered("package audio\n\nval b = Recorder|", KT, &hits), [] as [&str; 0]);
    assert_eq!(offered("package app\n\nimport audio.*\n\nval b = Recorder|", KT, &hits), [] as [&str; 0]);
}

#[test]
fn the_same_package_comes_before_the_others() {
    let hits = [hit("Recorder", "class", "audio"), hit("Recorder", "class", "app"), hit("Rec", "class", "zzz")];
    assert_eq!(
        offered("package app\n\nval b = Re|", KT, &hits),
        ["Rec (class zzz)", "Recorder (class app)", "Recorder (class audio)"],
    );
}

#[test]
fn after_a_dot_only_the_members_the_file_uses_are_offered() {
    let hits = [hit("start", "fun", "audio")];
    let text = "fun f(status: Int) {\n    a.start()\n    b.state.stop()\n    c.st|\n}\n";
    assert_eq!(offered(text, KT, &hits), ["stop", "start", "state"]);
    assert_eq!(offered("fun f(status: Int) {\n    c.st|\n}\n", KT, &hits), [] as [&str; 0]);
    // And none of them where there is no dot.
    assert_eq!(offered("fun f() {\n    a.start()\n    sta|\n}\n", KT, &[]), [] as [&str; 0]);
}

#[test]
fn java_is_not_offered_what_only_kotlin_reaches_by_name() {
    let hits = [
        hit("Recorder", "class", "audio"),
        hit("recordAll", "fun", "audio"),
        hit("recent", "property", "audio"),
        hit("Records", "typealias", "audio"),
        hit("Recording", "interface", "audio"),
    ];
    assert_eq!(
        offered("class A { void f() { Rec| } }", Syntax::Java, &hits),
        ["Recorder (class audio)", "Recording (interface audio)"],
    );
}

#[test]
fn the_list_stops_at_the_most_it_shows() {
    let hits: Vec<SymbolHit> = (0..MOST * 2).map(|i| hit(&format!("Name{i:03}"), "class", "p")).collect();
    let list = offered("val x = Na|", KT, &hits);
    assert_eq!(list.len(), MOST);
    assert_eq!(list[0], "Name000 (class p)");
}

fn import_into(text: &str, syntax: Syntax, package: &str, name: &str) -> Option<String> {
    let (at, line) = import_edit(text, syntax, package, name)?;
    let mut out = text.to_string();
    out.insert_str(at, &line);
    Some(out)
}

#[test]
fn an_import_goes_among_the_imports_in_order() {
    let text = "package app\n\nimport a.B\nimport c.D\n\nclass E\n";
    let with = |package, name| import_into(text, KT, package, name).unwrap();
    assert_eq!(with("b", "X"), "package app\n\nimport a.B\nimport b.X\nimport c.D\n\nclass E\n");
    assert_eq!(with("a", "A"), "package app\n\nimport a.A\nimport a.B\nimport c.D\n\nclass E\n");
    assert_eq!(with("z", "Z"), "package app\n\nimport a.B\nimport c.D\nimport z.Z\n\nclass E\n");
    let java = "package app;\n\nimport a.B;\n\nclass E {}\n";
    assert_eq!(
        import_into(java, Syntax::Java, "b", "X").unwrap(),
        "package app;\n\nimport a.B;\nimport b.X;\n\nclass E {}\n"
    );
}

#[test]
fn a_first_import_goes_after_the_package_or_at_the_top_of_the_code() {
    assert_eq!(
        import_into("package app\n\nclass E\n", KT, "b", "X").unwrap(),
        "package app\n\nimport b.X\n\nclass E\n"
    );
    assert_eq!(import_into("class E\n", KT, "b", "X").unwrap(), "import b.X\n\nclass E\n");
    assert_eq!(import_into("", KT, "b", "X").unwrap(), "import b.X\n\n");
    let licensed = "/*\n * Licence\n */\n\nclass E\n";
    assert_eq!(import_into(licensed, KT, "b", "X").unwrap(), "/*\n * Licence\n */\n\nimport b.X\n\nclass E\n");
    let annotated = "@file:JvmName(\"E\")\n\npackage app\n\nclass E\n";
    assert_eq!(
        import_into(annotated, KT, "b", "X").unwrap(),
        "@file:JvmName(\"E\")\n\npackage app\n\nimport b.X\n\nclass E\n"
    );
    // A last line with no line break.
    assert_eq!(import_into("package app", KT, "b", "X").unwrap(), "package app\n\nimport b.X");
    assert_eq!(import_into("package app\nimport a.B", KT, "b", "X").unwrap(), "package app\nimport a.B\nimport b.X");
}

#[test]
fn no_import_is_added_when_none_is_needed_or_it_would_clash() {
    let text = "package app\n\nimport a.B\nimport c.*\nimport d.Long as Short\nimport static e.F.g;\n\nclass E\n";
    for (package, name) in
        [("app", "X"), ("a", "B"), ("c", "Anything"), ("z", "B"), ("z", "Short"), ("", "X"), ("z", "g"), ("d", "Long")]
    {
        assert_eq!(import_edit(text, KT, package, name), None, "{package}.{name}");
    }
    // An import written in a comment, or after the code starts, is not one.
    assert!(import_edit("package app\n/*\nimport a.B\n*/\nclass E\n", KT, "a", "B").is_some());
    assert!(import_edit("package app\n\nclass E\nimport a.B\n", KT, "a", "B").is_some());
}

fn accepted(marked: &str, item: &Item) -> String {
    let (mut text, typed) = at(marked, KT);
    let (cursor, _) = accept(&mut text, KT, typed.unwrap().range, item);
    text.insert(cursor, '|');
    text
}

#[test]
fn accepting_replaces_the_word_and_adds_the_import() {
    let file = Item {
        name: "recorder".to_string(),
        from: From::File,
        kind: String::new(),
        package: String::new(),
        note: String::new(),
    };
    assert_eq!(accepted("val x = rec|\n", &file), "val x = recorder|\n");
    assert_eq!(accepted("val x = f(rec|)\n", &file), "val x = f(recorder|)\n");
    let class = Item {
        name: "Recorder".to_string(),
        from: From::Project,
        kind: "class".into(),
        package: "audio".into(),
        note: String::new(),
    };
    assert_eq!(
        accepted("package app\n\nimport a.B\n\nval x = rec|\n", &class),
        "package app\n\nimport a.B\nimport audio.Recorder\n\nval x = Recorder|\n"
    );
    assert_eq!(accepted("package audio\n\nval x = Rec|\n", &class), "package audio\n\nval x = Recorder|\n");
    let (mut text, typed) = at("package app\n\nval x = Rec|\n", KT);
    assert_eq!(accept(&mut text, KT, typed.unwrap().range, &class), (52, Some(12)));
    // Code before an import: the file's imports have ended, so it goes on top.
    assert_eq!(accepted("Rec|\nimport a.B\n", &class), "import audio.Recorder\n\nRecorder|\nimport a.B\n");
}

const PIECES: &[&str] = &[
    "package a.b",
    "import a.b.C",
    "import a.*",
    "import static a.D.e;",
    "/*",
    "*/",
    "//",
    "\"",
    "'",
    "\"\"\"",
    "`",
    "class ",
    "fun ",
    "val ",
    "Rec",
    "rec",
    "order",
    ".",
    "::",
    "?.",
    "(",
    ")",
    "{",
    "}",
    " ",
    "\n",
    "\r\n",
    "\u{e9}",
    "9",
    "_",
    "@file:X",
    "${",
    ";",
    " as ",
];

#[test]
fn fuzz_what_is_typed_is_a_word_that_ends_at_the_cursor() {
    for seed in 0..4 {
        let mut rng = Rng::new(seed);
        for round in 0..1_500 {
            let text = rng.text(PIECES, 40);
            let syntax = *rng.pick(&[Syntax::Kotlin, Syntax::Java]);
            for cursor in 0..=text.len() + 1 {
                let Some(typed) = typed(&text, syntax, cursor) else { continue };
                let said = format!("seed {seed} round {round}: {typed:?} at {cursor} in {text:?}");
                assert_eq!(typed.range.end, cursor, "{said}");
                let word = &text[typed.range.clone()];
                assert!(word.chars().all(is_word) && !word.chars().next().is_some_and(char::is_numeric), "{said}");
                let hits = [hit("Recorder", "class", "audio"), hit("recorded", "fun", "a.b"), hit("Rec", "class", "c")];
                let list = items(&text, syntax, &typed, &hits);
                assert!(list.len() <= MOST, "{said}");
                for item in &list {
                    assert!(starts(&item.name, word), "{said}: {item:?}");
                    let mut after = text.clone();
                    let (at, added) = accept(&mut after, syntax, typed.range.clone(), item);
                    assert!(after[..at].ends_with(&item.name), "{said}: {item:?} gave {after:?}");
                    assert_eq!(added.is_some(), after.len() > text.len() - word.len() + item.name.len(), "{said}");
                    if added.is_some() {
                        assert_eq!(import_edit(&after, syntax, &item.package, &item.name), None, "{said}: twice");
                    }
                }
            }
        }
    }
}

#[test]
fn fuzz_an_import_is_added_once_and_on_a_line_of_its_own() {
    for seed in 0..4 {
        let mut rng = Rng::new(seed);
        for round in 0..3_000 {
            let text = rng.text(PIECES, 30);
            let syntax = *rng.pick(&[Syntax::Kotlin, Syntax::Java]);
            let (package, name) = *rng.pick(&[("a.b", "C"), ("a", "Zed"), ("zz.y", "e"), ("m", "Rec")]);
            let Some(after) = import_into(&text, syntax, package, name) else { continue };
            let said = format!("seed {seed} round {round}: {package}.{name} into {text:?} gave {after:?}");
            let line = format!("import {package}.{name}{}", if syntax == Syntax::Java { ";" } else { "" });
            assert!(after.lines().any(|l| l == line), "{said}");
            assert_eq!(import_edit(&after, syntax, package, name), None, "{said}");
        }
    }
}

const DART: Syntax = Syntax::Dart;

#[test]
fn dart_is_offered_its_names_keywords_and_the_projects() {
    let hits = [hit("CaptureExampleApp", "class", ""), hit("Capture", "class", ""), hit("captureAll", "fun", "")];
    let src = "import 'package:flutter/material.dart';\n\nclass HomePage {\n  final Capped capped;\n  void build() {\n    Cap|\n  }\n}\n";
    assert_eq!(
        offered(src, DART, &hits),
        ["Capped", "capped", "Capture (class )", "CaptureExampleApp (class )", "captureAll (fun )"]
    );
    assert_eq!(offered("void f() { awa| }", DART, &[]), ["await (keyword)"]);
    // Top-level functions are reached by name in Dart, unlike from Java.
    assert!(offered("void f() { capt| }", DART, &hits).contains(&"captureAll (fun )".to_string()));
}

#[test]
fn dart_gets_nothing_where_no_name_is_meant() {
    for marked in [
        "import 'package:Cap|",
        "import 'a.dart' show Cap|",
        "export 'src/Cap|",
        "part 'Cap|",
        "class Cap|",
        "mixin Cap|",
        "enum Cap|",
        "var cap|",
        "final s = 'Cap|';",
        "final s = r'Cap|';",
        "final s = '''\nCap|",
        "final s = '${Cap|",
        "// Cap|",
        "/* Cap| */",
    ] {
        assert_eq!(at(marked, DART).1, None, "{marked}");
    }
    // A type may follow `final`, and code follows a closed raw string.
    assert!(at("final Cap|", DART).1.is_some());
    assert!(at("final s = r'x' + Cap|", DART).1.is_some());
}

#[test]
fn dart_adds_no_import() {
    let item = Item {
        name: "Capture".to_string(),
        from: From::Project,
        kind: "class".to_string(),
        package: "x".to_string(),
        note: String::new(),
    };
    let (mut text, typed) = at("void f() { Cap| }", DART);
    let (cursor, added) = accept(&mut text, DART, typed.unwrap().range, &item);
    assert_eq!((text.as_str(), cursor, added), ("void f() { Capture }", 18, None));
}

#[test]
fn rust_and_swift_get_names_but_no_import() {
    let hits = [hit("Buffer", "class", "")];
    assert_eq!(offered("fn f() { let b = Buf| }", Syntax::Rust, &hits), ["Buffer (class )"]);
    assert_eq!(offered("fn f() { mat| }", Syntax::Rust, &[]), ["match (keyword)"]);
    assert_eq!(offered("func f() { gua| }", Syntax::Swift, &[]), ["guard (keyword)"]);
    let item = Item {
        name: "Buffer".to_string(),
        from: From::Project,
        kind: "class".to_string(),
        package: "a".to_string(),
        note: String::new(),
    };
    for syntax in [Syntax::Rust, Syntax::Swift] {
        let (mut text, typed) = at("x = Buf|", syntax);
        let (_, added) = accept(&mut text, syntax, typed.unwrap().range, &item);
        assert_eq!((text.as_str(), added), ("x = Buffer", None), "{syntax:?}");
    }
    assert_eq!(extensions(Syntax::Swift), ["swift", "m", "mm"]);
    assert_eq!(extensions(Syntax::Kotlin), ["kt", "java"]);
}

#[test]
fn rust_and_swift_get_nothing_where_no_name_is_meant() {
    let rust = [
        "use crate::Buf|",
        "pub use a::Buf|",
        "fn buf|",
        "struct Buf|",
        "let buf|",
        "let mut buf|",
        "let s = \"Buf|\";",
        "let s = r#\"Buf|\"#;",
        "// Buf|",
    ];
    for marked in rust {
        assert_eq!(at(marked, Syntax::Rust).1, None, "{marked}");
    }
    assert!(at("let s = r#\"x\"# + Buf|", Syntax::Rust).1.is_some(), "after a closed raw string");
    for marked in ["import Foun|", "func buf|", "class Buf|", "let buf|", "var buf|", "let s = \"Buf|\""] {
        assert_eq!(at(marked, Syntax::Swift).1, None, "{marked}");
    }
    assert!(at("extension Buf|", Syntax::Swift).1.is_some(), "a type that is there already");
}

const LIBRARIES: &str = "#library\tkotlin\tKotlin 2.5.0\tx
#library\tcoroutines\tcoroutines 1.11.0\tx
Flow\tinterface\tkotlinx.coroutines.flow\t\tcoroutines
MutableStateFlow\tfun\tkotlinx.coroutines.flow\t\tcoroutines
MutableStateFlow\tinterface\tkotlinx.coroutines.flow\t\tcoroutines
collectLatest\tfun\tkotlinx.coroutines.flow\tFlow<T>\tcoroutines
collectLatest\tfun\tkotlinx.coroutines.flow\tSharedFlow<T>\tcoroutines
filter\tfun\tkotlin.collections\tIterable<T>\tkotlin
filter\tfun\tkotlin.collections\tArray<out T>\tkotlin
filter\tfun\tkotlin.collections\tIntArray\tkotlin
filter\tfun\tkotlinx.coroutines.flow\tFlow<T>\tcoroutines
listOf\tfun\tkotlin.collections\t\tkotlin
launch\tfun\tkotlinx.coroutines\tCoroutineScope\tcoroutines
lazy\tfun\tkotlin\t\tkotlin
";

fn libraries() -> Pack {
    Pack::parse(LIBRARIES)
}

#[test]
fn kotlin_offers_library_names_after_the_project() {
    let pack = libraries();
    let hits = [hit("Mutator", "class", "app")];
    assert_eq!(
        offered_with("val s = Mut|", KT, &hits, &pack),
        ["Mutator (class app)", "MutableStateFlow (interface kotlinx.coroutines.flow, coroutines 1.11.0)",]
    );
    assert_eq!(offered_with("val s = lis|", KT, &[], &pack), ["listOf (fun kotlin.collections, Kotlin 2.5.0)"]);
    // Not in Java, which has its own libraries.
    assert!(offered_with("var s = Mut|", Syntax::Java, &[], &pack).is_empty());
}

#[test]
fn a_name_of_the_project_or_the_file_hides_the_library_one() {
    let pack = libraries();
    let hits = [hit("Flow", "class", "app.flow")];
    assert_eq!(offered_with("val f: Fl|", KT, &hits, &pack), ["Flow (class app.flow)"]);
    assert_eq!(offered_with("val listOf2 = 1\nval x = lis|", KT, &[], &pack)[0], "listOf2");
    assert_eq!(offered_with("fun listOf() {}\nval x = lis|", KT, &[], &pack), ["listOf"]);
}

#[test]
fn extensions_are_offered_after_a_dot_only() {
    let pack = libraries();
    assert_eq!(
        offered_with("flow.collectL|", KT, &[], &pack),
        ["collectLatest (fun kotlinx.coroutines.flow, on Flow<T>, SharedFlow<T> · coroutines 1.11.0)"]
    );
    assert_eq!(
        offered_with("items.fil|", KT, &[], &pack),
        [
            "filter (fun kotlin.collections, on Array<out T>, IntArray and 1 more · Kotlin 2.5.0)",
            "filter (fun kotlinx.coroutines.flow, on Flow<T> · coroutines 1.11.0)",
        ]
    );
    assert!(offered_with("val x = collectL|", KT, &[], &pack).is_empty());
    assert!(offered_with("x.lis|", KT, &[], &pack).is_empty());
    // A name the file uses after a dot comes first and is not repeated.
    assert_eq!(offered_with("a.filter { }\nb.fil|", KT, &[], &pack)[0], "filter");
    assert_eq!(offered_with("a.filter { }\nb.fil|", KT, &[], &pack).len(), 1);
}

#[test]
fn a_library_name_typed_in_full_is_offered_for_its_import() {
    let pack = libraries();
    assert_eq!(offered_with("val f: Flow|", KT, &[], &pack).len(), 1);
    assert!(offered_with("import kotlinx.coroutines.flow.Flow\n\nval f: Flow|", KT, &[], &pack).is_empty());
    assert!(offered_with("val x = listOf|", KT, &[], &pack).is_empty());
}

#[test]
fn accepting_a_library_name_adds_its_import_unless_kotlin_has_it() {
    let pack = libraries();
    let pick = |marked: &str, name: &str| {
        let (text, typed) = at(marked, KT);
        let list = items_with(&text, KT, &typed.unwrap(), &[], &pack);
        let item = list.into_iter().find(|i| i.name == name).expect(name);
        accepted(marked, &item)
    };
    assert_eq!(
        pick("package app\n\nval s = MutableS|\n", "MutableStateFlow"),
        "package app\n\nimport kotlinx.coroutines.flow.MutableStateFlow\n\nval s = MutableStateFlow|\n"
    );
    assert_eq!(
        pick("package app\n\nfun f() = flow.collectL|\n", "collectLatest"),
        "package app\n\nimport kotlinx.coroutines.flow.collectLatest\n\nfun f() = flow.collectLatest|\n"
    );
    assert_eq!(pick("package app\n\nval x = lis|\n", "listOf"), "package app\n\nval x = listOf|\n");
}

const TYPED: &str = "#library\tkotlin\tKotlin 2.5.0\tx
#library\tcoroutines\tcoroutines 1.11.0\tx
#library\tunit\tCompose UI unit 1.13.1\tx
#library\tmaterial3\tMaterial 3 1.5.0\tx
Flow\tinterface\tkotlinx.coroutines.flow\t\tcoroutines\t\t
StateFlow\tinterface\tkotlinx.coroutines.flow\t\tcoroutines\t\tFlow
MutableStateFlow\tinterface\tkotlinx.coroutines.flow\t\tcoroutines\t\tStateFlow
MutableStateFlow\tfun\tkotlinx.coroutines.flow\t\tcoroutines\t\tMutableStateFlow
value\tproperty\tkotlinx.coroutines.flow\t\tcoroutines\tStateFlow\t
compareAndSet\tfun\tkotlinx.coroutines.flow\t\tcoroutines\tMutableStateFlow\tBoolean
collect\tfun\tkotlinx.coroutines.flow\t\tcoroutines\tFlow\t
update\tfun\tkotlinx.coroutines.flow\tMutableStateFlow<T>\tcoroutines\t\t
collectLatest\tfun\tkotlinx.coroutines.flow\tFlow<T>\tcoroutines\t\t
let\tfun\tkotlin\tT\tkotlin\t\t
Dispatchers\tobject\tkotlinx.coroutines\t\tcoroutines\t\t
IO\tproperty\tkotlinx.coroutines\t\tcoroutines\tDispatchers\tCoroutineDispatcher
Main\tproperty\tkotlinx.coroutines\t\tcoroutines\tDispatchers\tMainCoroutineDispatcher
dp\tproperty\tandroidx.compose.ui.unit\tInt\tunit\t\tDp
List\tinterface\tkotlin.collections\t\tkotlin\t\tCollection
Collection\tinterface\tkotlin.collections\t\tkotlin\t\tIterable
size\tproperty\tkotlin.collections\t\tkotlin\tCollection\tInt
filter\tfun\tkotlin.collections\tIterable<T>\tkotlin\t\tList
listOf\tfun\tkotlin.collections\t\tkotlin\t\tList
MaterialTheme\tobject\tandroidx.compose.material3\t\tmaterial3\t\t
colorScheme\tproperty\tandroidx.compose.material3\t\tmaterial3\tMaterialTheme\tColorScheme
primary\tproperty\tandroidx.compose.material3\t\tmaterial3\tColorScheme\tColor
";

fn typed_pack() -> Pack {
    Pack::parse(TYPED)
}

fn names_after(marked: &str) -> Vec<String> {
    let (text, typed) = at(marked, KT);
    items_with(&text, KT, &typed.expect("something typed"), &[], &typed_pack()).into_iter().map(|i| i.name).collect()
}

#[test]
fn a_type_the_file_shows_lists_its_members_and_extensions_after_a_dot() {
    // Its own first, an extension of it after its members, then those of
    // what it extends, nearest first.
    let flow = "val flow = MutableStateFlow(0)\nfun f() { flow.| }";
    assert_eq!(names_after(flow), ["compareAndSet", "update", "value", "collect", "collectLatest", "let"]);
    assert_eq!(names_after("val flow: StateFlow<Int>\nfun f() { flow.c| }"), ["collect", "collectLatest"]);
    assert_eq!(names_after("fun f(flow: StateFlow<Int>?) = flow?.v|"), ["value"]);
    // The names this file uses after other dots are left out: the type says.
    assert_eq!(
        names_after("val a = other.colour\nval flow = MutableStateFlow(0)\nval b = flow.co|"),
        ["compareAndSet", "collect", "collectLatest"]
    );
}

#[test]
fn a_type_comes_from_a_class_a_number_a_library_function_or_a_property() {
    assert_eq!(names_after("val d = Dispatchers.|"), ["IO", "Main", "let"]);
    assert_eq!(names_after("val pad = 16.|"), ["dp", "let"]);
    assert_eq!(names_after("val items = listOf(1, 2)\nval n = items.|"), ["size", "filter", "let"]);
    assert_eq!(names_after("val c = MaterialTheme.colorScheme.|"), ["primary", "let"]);
}

#[test]
fn an_unknown_type_lists_nothing_until_a_letter_is_typed() {
    assert!(names_after("val x = repo.|").is_empty());
    assert!(names_after("val x = load().|").is_empty());
    assert!(names_after("val x = it.|").is_empty());
    // With a letter, the names used after a dot and the extensions, as before.
    assert_eq!(names_after("val a = other.colour\nval x = repo.co|"), ["colour", "collectLatest"]);
}

#[test]
fn a_member_adds_no_import_and_an_extension_does() {
    let pack = typed_pack();
    let pick = |marked: &str, name: &str| {
        let (text, typed) = at(marked, KT);
        let list = items_with(&text, KT, &typed.unwrap(), &[], &pack);
        let item = list.into_iter().find(|i| i.name == name).expect(name);
        (item.note.clone(), accepted(marked, &item))
    };
    let start = "package app\n\nval flow = MutableStateFlow(0)\nfun f() = flow.";
    assert_eq!(
        pick(&format!("{start}|\n"), "value"),
        ("in StateFlow · coroutines 1.11.0".to_string(), format!("{start}value|\n"))
    );
    assert_eq!(
        pick(&format!("{start}up|\n"), "update"),
        (
            "on MutableStateFlow<T> · coroutines 1.11.0".to_string(),
            "package app\n\nimport kotlinx.coroutines.flow.update\n\nval flow = MutableStateFlow(0)\nfun f() = flow.update|\n"
                .to_string()
        )
    );
}

#[test]
fn the_android_sdk_and_java_reach_the_list_through_chains() {
    let pack = Pack::parse_all(&crate::library::BUILT_IN_FOR_TESTS);
    let after = |marked: &str| {
        let (text, typed) = at(marked, KT);
        items_with(&text, KT, &typed.unwrap(), &[], &pack).into_iter().map(|i| i.name).collect::<Vec<_>>()
    };
    assert!(after("fun f() { System.| }").contains(&"out".to_string()));
    assert!(after("fun f() { System.out.prin| }").contains(&"println".to_string()));
    assert!(after("val v = Build.VERSION.| ").contains(&"SDK_INT".to_string()));
    assert!(after("val p = Manifest.permission.CAM|").contains(&"CAMERA".to_string()));
    let (text, typed) = at("fun f() { Syste| }", KT);
    let list = items_with(&text, KT, &typed.unwrap(), &[], &pack);
    let system = list.iter().find(|i| i.name == "System").expect("System");
    assert_eq!((system.package.as_str(), system.note.as_str()), ("java.lang", "Android API 37"));
    // A member newer than the minSdk says which API it needs.
    pack.set_floor("android", Some("21"));
    let (text, typed) = at("fun f(context: Context) { context.getCol| }", KT);
    let list = items_with(&text, KT, &typed.unwrap(), &[], &pack);
    let color = list.iter().find(|i| i.name == "getColor").expect("getColor");
    assert_eq!(color.note, "in Context · Android API 37 · API 23+");
    // java.lang needs no import in Kotlin.
    assert_eq!(accepted("fun f() { Syste| }", system), "fun f() { System| }");
}

#[test]
fn the_built_in_names_reach_the_list() {
    let (text, typed) = at("package app\n\nval s = MutableStateF|", KT);
    let list = items(&text, KT, &typed.unwrap(), &[]);
    assert!(list.iter().any(|i| i.from == From::Library && i.name == "MutableStateFlow" && i.kind == "interface"));
}

#[test]
fn an_extension_of_a_scope_is_offered_without_a_dot_after_plain_names() {
    let pack = libraries();
    assert_eq!(
        offered_with("fun f() { la| }", KT, &[], &pack),
        [
            "lateinit (keyword)",
            "lazy (fun kotlin, Kotlin 2.5.0)",
            "launch (fun kotlinx.coroutines, on CoroutineScope · coroutines 1.11.0)",
        ]
    );
    assert_eq!(
        offered_with("scope.la|", KT, &[], &pack),
        ["launch (fun kotlinx.coroutines, on CoroutineScope · coroutines 1.11.0)"]
    );
}

#[test]
fn a_keyword_typed_in_full_is_left_alone() {
    let whole = |text: &str| is_whole_keyword(text, Syntax::Kotlin, text.len());
    for text in ["var", "    val", "if (a in", "return", "x\nfun", "{ is"] {
        assert!(whole(text), "{text}");
    }
    // Not finished, longer, a name as well, or a member.
    for text in ["", "va", "vara", "myvar", "get", "data", "a.is", "a?.in", "é", "var "] {
        assert!(!whole(text), "{text}");
    }
    assert!(is_whole_keyword("var", Syntax::Dart, 3));
    assert!(is_whole_keyword("let", Syntax::Swift, 3));
}

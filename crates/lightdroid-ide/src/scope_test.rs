use super::*;

#[test]
fn says_where_a_name_comes_from() {
    let text = "package demo.app\n\nimport androidx.compose.runtime.remember\nimport java.util.Date as Day;\nimport kotlinx.coroutines.*\n";
    let of = |line: &str, name: &str| origin(text, line, line.find(name).unwrap(), name, false);
    assert!(of("val x = remember { 1 }", "remember").contains("imported from androidx.compose.runtime:"));
    assert!(of("val d = Day()", "Day").contains("imported from java.util:"));
    assert!(of("val l: List<Int>", "List").contains("standard library, or from kotlinx.coroutines.*, and"));
    assert!(of("items.forEach { }", "forEach").contains("member of a library type"));
    assert!(of("for (i in 0..n) use(i)", "i").contains("a local name"));
    assert_eq!(of("import androidx.compose.runtime.remember", "compose"), "compose is part of a package name.");
    assert!(of("import androidx.compose.runtime.remember", "remember").contains("imported from"));
    assert_eq!(of("package demo.app", "demo"), "demo is part of a package name.");
    assert!(origin("", "val l: List<Int>", 7, "List", false).contains("standard library, and"));
}

#[test]
fn a_name_of_a_library_completion_knows_says_which_one_in_kotlin() {
    let text = "import kotlinx.coroutines.flow.MutableStateFlow\nimport androidx.compose.runtime.*\n";
    let of = |line: &str, name: &str, kotlin| origin(text, line, line.find(name).unwrap(), name, kotlin);
    let flow = of("val f = MutableStateFlow(0)", "MutableStateFlow", true);
    assert!(flow.contains("It's an interface in kotlinx.coroutines.flow, from coroutines "), "{flow}");
    assert!(flow.contains("no file to open"), "{flow}");
    // Through a wildcard import, or one every Kotlin file has.
    assert!(of("val x = remember { 1 }", "remember", true)
        .contains("a function in androidx.compose.runtime, from Compose runtime"));
    assert!(of("val l = listOf(1)", "listOf", true).contains("a function in kotlin.collections, from Kotlin"));
    // Not in Java, whose libraries are others.
    assert!(
        of("val f = MutableStateFlow(0)", "MutableStateFlow", false).contains("imported from kotlinx.coroutines.flow:")
    );
    assert!(of("String s;", "String", false).contains("Kotlin or Java standard library"));
    // A member, when the file shows the type before the dot.
    let text = "fun f(context: Context) {}\n";
    let line = "    context.packageName";
    let said = origin(text, line, line.find("packageName").unwrap(), "packageName", true);
    assert!(said.contains("It's a property of Context in android.content, from Android API"), "{said}");
    assert!(origin(text, line, line.find("packageName").unwrap(), "packageName", false)
        .contains("member of a library type"));
}

#[test]
fn types_read_off_an_initialiser() {
    let t = |e: &str| guess_type(e);
    assert_eq!(t("beat == state.currentBeat").as_deref(), Some("Boolean"));
    assert_eq!(t("a.isEmpty() || !b").as_deref(), Some("Boolean"));
    assert_eq!(t("!done").as_deref(), Some("Boolean"));
    assert_eq!(t("x is Foo").as_deref(), Some("Boolean"));
    assert_eq!(t("true").as_deref(), Some("Boolean"));
    assert_eq!(t("\"a == b\"").as_deref(), Some("String"));
    assert_eq!(t("5_000").as_deref(), Some("Int"));
    assert_eq!(t("5L").as_deref(), Some("Long"));
    assert_eq!(t("0.25f").as_deref(), Some("Float"));
    assert_eq!(t("2.5").as_deref(), Some("Double"));
    assert_eq!(t("Success(it)").as_deref(), Some("Success"));
    assert_eq!(t("Color(0xFF, a == b)").as_deref(), Some("Color"));
    // Not to be guessed.
    for e in [
        "if (a) b else c == d",
        "list.filter { it == 1 }",
        "Foo(1).bar",
        "\"a\" + b",
        "compute(x)",
        "when {",
        "a ==",
        "x!!",
        "foo(a == b)",
        "0xFF",
        "",
    ] {
        assert_eq!(t(e), None, "{e}");
    }
}

#[test]
fn receivers() {
    let at = |line: &str, name: &str| receiver(line, name_offset(line, name, 1).unwrap());
    assert_eq!(at("floor.update(x)", "update"), Receiver::Name("floor".into()));
    assert_eq!(at("  a.floor?.update(x)", "update"), Receiver::Name("floor".into()));
    assert_eq!(at("floor!!.update(x)", "update"), Receiver::Name("floor".into()));
    assert_eq!(at("update(x)", "update"), Receiver::None);
    assert_eq!(at("this.update(x)", "update"), Receiver::This);
    assert_eq!(at("make().update(x)", "update"), Receiver::Unknown);
    assert_eq!(at("list.map(::update)", "update"), Receiver::None);
    // The occurrence under the cursor wins, and `updated` is another word.
    let line = "updated = a.update(1) + b.update(2)";
    assert_eq!(receiver(line, name_offset(line, "update", 28).unwrap()), Receiver::Name("b".into()));
    assert_eq!(receiver(line, name_offset(line, "update", 13).unwrap()), Receiver::Name("a".into()));
}

#[test]
fn declared_types() {
    let kt = "class A(private val floor: NoiseFloor, val repo: data.Repo?) {\n  \
                  private val gate = NoiseGate(1.0)\n  val list = mutableListOf<Int>()\n  \
                  val flow = MutableStateFlow<State>(State())\n  fun f() { if (gate == other) floor.update() }\n}";
    assert_eq!(declared_type(kt, "floor").as_deref(), Some("NoiseFloor"));
    assert_eq!(declared_type(kt, "repo").as_deref(), Some("Repo"));
    assert_eq!(declared_type(kt, "gate").as_deref(), Some("NoiseGate"));
    assert_eq!(declared_type(kt, "flow").as_deref(), Some("MutableStateFlow"));
    assert_eq!(declared_type(kt, "list"), None);
    assert_eq!(declared_type(kt, "other"), None);
    assert_eq!(declared_type(kt, "Logger").as_deref(), Some("Logger"));
    let java = "class A {\n  private final NoiseFloor floor;\n  void f() { floor.update(); }\n}";
    assert_eq!(declared_type(java, "floor").as_deref(), Some("NoiseFloor"));
    assert!(mentions(kt, "NoiseFloor") && !mentions(kt, "Noise"));
}

use crate::fuzz::Rng;

#[test]
fn the_nearest_whole_word_is_the_name() {
    assert_eq!(name_offset("", "x", 1), None);
    assert_eq!(name_offset("xs x_ _x ax", "x", 1), None, "only parts of longer names");
    assert_eq!(name_offset("x", "x", 0), Some(0), "column zero is the first column");
    assert_eq!(name_offset("x", "x", u32::MAX), Some(0));
    assert_eq!(name_offset("a.x + x", "x", 3), Some(2));
    assert_eq!(name_offset("a.x + x", "x", 4), Some(2), "the cursor right after the name is still on it");
    assert_eq!(name_offset("a.x + x", "x", 6), Some(6));
    // Bytes, not characters: `é` and `日` take two and three.
    assert_eq!(name_offset("é日 foo", "foo", 1), Some(6));
    assert_eq!(name_offset("éfoo fooé foo", "foo", 1), Some(12), "a letter of any alphabet joins a name");
    assert_eq!(name_offset("a.日本(日本)", "日本", 1), Some(2));
}

#[test]
fn receivers_at_the_edges() {
    assert_eq!(receiver("", 0), Receiver::None);
    assert_eq!(receiver("x", 99), Receiver::None, "past the end is the end");
    assert_eq!(receiver("x.", 2), Receiver::Name("x".into()));
    assert_eq!(receiver(".x", 1), Receiver::Unknown);
    assert_eq!(receiver("a.b.c", 4), Receiver::Name("b".into()));
    assert_eq!(receiver("super.x()", 6), Receiver::This);
    assert_eq!(receiver("this?.x", 6), Receiver::This);
    assert_eq!(receiver("a?.b!!.c", 7), Receiver::Name("b".into()));
    assert_eq!(receiver("f()!!.c", 6), Receiver::Unknown);
    assert_eq!(receiver("list[0].c", 8), Receiver::Unknown);
    assert_eq!(receiver("\"text\".length", 7), Receiver::Unknown);
    assert_eq!(receiver("1.toString()", 2), Receiver::Unknown, "a number is not a name");
    assert_eq!(receiver("é日.x", 6), Receiver::Name("é日".into()));
    assert_eq!(receiver("Foo::bar", 5), Receiver::Name("Foo".into()));
    assert_eq!(receiver("f(vm::bar)", 6), Receiver::Name("vm".into()));
    assert_eq!(receiver("this::bar", 6), Receiver::This);
    assert_eq!(receiver("f(::bar)", 4), Receiver::None);
    assert_eq!(receiver("f()::bar", 5), Receiver::Unknown);
    assert_eq!(receiver("a . b", 4), Receiver::None, "spaced out, as nobody writes it");
}

#[test]
fn declared_types_kotlin_and_java() {
    let ty = |text: &str, ident: &str| declared_type(text, ident);
    assert_eq!(ty("", "x"), None);
    assert_eq!(ty("val x: Foo", ""), None);
    assert_eq!(ty("val items: List<Foo> = emptyList()", "items").as_deref(), Some("List"));
    assert_eq!(ty("val x : a.b.Foo?", "x").as_deref(), Some("Foo"));
    assert_eq!(ty("val x = Foo<Int>()", "x").as_deref(), Some("Foo"));
    assert_eq!(ty("val x = a.b.Foo(1)", "x").as_deref(), Some("Foo"));
    assert_eq!(ty("val x = Foo", "x"), None, "a constant or an object: not a constructor call");
    assert_eq!(ty("val x = foo()", "x"), None);
    assert_eq!(ty("if (x == Foo()) y", "x"), None, "a comparison declares nothing");
    assert_eq!(ty("f(x::class)", "x"), None);
    assert_eq!(ty("val x: int", "x"), None, "a type starts with a capital");
    assert_eq!(ty("a.x = Foo()\nxs: Bar\nmax: Baz", "x"), None, "members and longer names are other names");
    assert_eq!(ty("x = make()\nval x: Foo", "x").as_deref(), Some("Foo"), "the first use need not be the one");
    assert_eq!(ty("val é: Foo", "é").as_deref(), Some("Foo"));
    // Java: the type comes first.
    assert_eq!(ty("Foo x = new Foo();", "x").as_deref(), Some("Foo"));
    assert_eq!(ty("void f(Foo x, final Bar y) {}", "x").as_deref(), Some("Foo"));
    assert_eq!(ty("void f(Foo x, final Bar y) {}", "y").as_deref(), Some("Bar"));
    assert_eq!(ty("return x;", "x"), None);
    assert_eq!(ty("int x = 1;", "x"), None);
    assert_eq!(ty("List<Foo> x;", "x"), None, "generics are not read");
    assert_eq!(ty("Foo x;\nBar x;", "x").as_deref(), Some("Foo"), "the first declaration wins");
    // Kotlin's spelling beats Java's, wherever it stands.
    assert_eq!(ty("Foo x;\nval x: Bar", "x").as_deref(), Some("Bar"));
}

#[test]
fn origins_by_import_style() {
    let text = "import static org.junit.Assert.assertEquals;\nimport a.b.C\nimport Top\n";
    let of = |line: &str, name: &str| origin(text, line, line.find(name).unwrap(), name, false);
    assert!(of("assertEquals(1, x);", "assertEquals").contains("imported from org.junit.Assert:"));
    assert!(of("C.make()", "C").contains("imported from a.b:"));
    assert!(of("C.make()", "make").contains("member of a library type"));
    assert!(of("Top()", "Top").contains("imported from a library,"), "an import without a package");
    assert!(of("val s: String", "String").contains("No import names it, so it comes from the Kotlin or Java"));
    assert!(of("println(x)", "println").contains("or it's a local name"));
    assert_eq!(of("import a.b.C", "b"), "b is part of a package name.");
    assert!(of("import a.b.C", "C").starts_with("C isn't declared in this project."));
    // No more than three wildcard imports are listed.
    let many = "import a.*\nimport b.*\nimport c.*\nimport d.*\n";
    let said = origin(many, "val x: Foo", 7, "Foo", false);
    assert!(said.contains("or from a.*, b.*, c.*, and") && !said.contains("d.*"), "{said}");
}

#[test]
fn types_not_read_off_and_odd_literals() {
    let t = |e: &str| guess_type(e);
    assert_eq!(t("1_000L").as_deref(), Some("Long"));
    assert_eq!(t("3f").as_deref(), Some("Float"));
    assert_eq!(t("3.0F").as_deref(), Some("Float"));
    assert_eq!(t("  42 ; ").as_deref(), Some("Int"));
    assert_eq!(t("false;").as_deref(), Some("Boolean"));
    assert_eq!(t("\"a\\\"b\"").as_deref(), Some("String"), "an escaped quote does not end the string");
    assert_eq!(t("\"${a + b} é 日本\"").as_deref(), Some("String"));
    assert_eq!(t("\"a (\"").as_deref(), Some("String"), "brackets in a string are text");
    assert_eq!(t("é == 日本").as_deref(), Some("Boolean"));
    assert_eq!(t("a < b").as_deref(), Some("Boolean"));
    assert_eq!(t("x !in list").as_deref(), Some("Boolean"));
    assert_eq!(t("Foo(a, Bar(b), [c]);").as_deref(), Some("Foo"));
    assert_eq!(t("Foo()").as_deref(), Some("Foo"));
    for e in [
        ".5",
        "5.",
        "L",
        "f",
        "\"abc",
        "\"abc\\\"",
        "a)",
        ")(",
        "((1)",
        "Foo<Int>()",
        "Foo() + Foo()",
        "foo()",
        "Foo",
        "!!x",
        "É()",
        "return Foo()",
        "object : Foo()",
        "run { Foo() }",
        "{ a -> a == 1 }",
        ";",
        "   ",
        "\u{1F600}",
    ] {
        assert_eq!(t(e), None, "{e}");
    }
}

#[test]
fn whole_word_mentions() {
    assert!(mentions("a.Foo(b)", "Foo") && mentions("Foo", "Foo") && mentions("x\nFoo\n", "Foo"));
    assert!(!mentions("FooBar aFoo Foo_ Foo1 Fooé", "Foo") && !mentions("", "Foo"));
    assert!(mentions("日本.x 日本語", "日本") && !mentions("日本語", "日本"));
}

#[test]
fn fuzz_names_and_types_on_token_soup() {
    const PIECES: &[&str] = &[
        "x",
        "floor",
        "Foo",
        "Bar",
        "a.b.C",
        "this",
        "super",
        "import ",
        "package ",
        "static ",
        " as ",
        "val ",
        "new ",
        ".",
        "..",
        ":",
        "::",
        "=",
        "==",
        "?",
        "!!",
        "(",
        ")",
        "{",
        "}",
        "[",
        "]",
        "<",
        ">",
        ",",
        ";",
        "\"",
        "\\",
        "'",
        " ",
        "\t",
        "\n",
        "\r\n",
        "->",
        "0",
        "1_0",
        "L",
        "f",
        "true",
        "if",
        "é",
        "日本",
        "\u{1F600}",
        "// ",
        "/*",
        "*/",
        "$",
        "${",
        "!",
        " is ",
        " in ",
        "||",
    ];
    const NAMES: &[&str] = &["x", "floor", "Foo", "C", "é", "日本", "this", "", ".", "=", "\u{1F600}"];
    const SEED: u64 = 0x5C09E;
    let mut rng = Rng::new(SEED);
    for round in 0..3000 {
        let note = format!("seed {SEED:#x} round {round}");
        let mut text = rng.text(PIECES, 30);
        if rng.one_in(3) {
            text = rng.damage(&text);
        }
        let line = text.lines().nth(rng.below(3)).unwrap_or("").to_string();
        let name = *rng.pick(NAMES);
        // Any byte offset at all, on a character or inside one.
        let at = rng.below(line.len() + 3);
        let col = rng.below(line.len() + 3) as u32;
        if let Some(i) = name_offset(&line, name, col) {
            assert!(line[i..].starts_with(name), "{note}: {i} in {line:?} is not {name:?}");
            let _ = receiver(&line, i);
        }
        match receiver(&line, at) {
            Receiver::Name(found) => {
                assert!(
                    !found.is_empty() && (line.contains(&format!("{found}.")) || line.contains(&format!("{found}::"))),
                    "{note}: {found:?} in {line:?}"
                );
                assert!(found.chars().all(|c| c.is_alphanumeric() || c == '_' || !c.is_ascii()), "{note}");
            }
            Receiver::None | Receiver::This | Receiver::Unknown => {}
        }
        if let Some(ty) = declared_type(&text, name) {
            assert!(ty.as_bytes()[0].is_ascii_uppercase(), "{note}: {ty:?} for {name:?} in {text:?}");
            // A capitalised name is its own type; any other is spelled out in the text.
            let source = if name.as_bytes()[0].is_ascii_uppercase() { name } else { text.as_str() };
            assert!(source.contains(&ty), "{note}: {ty:?} is not in {source:?}");
        }
        assert!(origin(&text, &line, at, name, at.is_multiple_of(2)).starts_with(name), "{note}");
        if let Some(ty) = guess_type(&line) {
            let known = ["Boolean", "String", "Int", "Long", "Float", "Double"].contains(&ty.as_str());
            assert!(known || line.trim_start().starts_with(&format!("{ty}(")), "{note}: {ty:?} for {line:?}");
        }
        let _ = mentions(&text, name);
    }
}

#[test]
fn a_name_on_a_library_type_is_looked_up_on_that_type() {
    let text = "class V : WebView {\n    override fun setWebViewClient(client: WebViewClient) {\n        client.onJsAlert()\n    }\n}\n";
    let line = "        client.onJsAlert()";
    let at = line.find("onJsAlert").unwrap();
    assert_eq!(library_receiver(text, line, at, true).as_deref(), Some("WebViewClient"));
    assert_eq!(library_receiver(text, line, at, false), None, "Kotlin only");
    let said = origin(text, line, at, "onJsAlert", true);
    assert!(said.contains("onJsAlert isn't a member of WebViewClient"), "{said}");
    // A member it has is named.
    let line = "        client.onPageFinished()";
    let said = origin(text, line, line.find("onPageFinished").unwrap(), "onPageFinished", true);
    assert!(said.contains("It's a function of WebViewClient in android.webkit"), "{said}");
    // An unknown type, or none: nothing to look up.
    let other = "fun f(x: Unknown) {\n    x.foo()\n}\n";
    assert_eq!(library_receiver(other, "    x.foo()", 6, true), None);
    assert_eq!(library_receiver(text, "foo()", 0, true), None);
}

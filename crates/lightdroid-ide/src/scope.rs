//! Works out which class a member belongs to from the text around it, so that
//! "find usages" of `NoiseFloor.update` does not list every `update` in the
//! project. There is no type inference here: a receiver's type is known only
//! when the same file spells it out (`floor: NoiseFloor`, `floor = NoiseFloor(`).

/// What a member is called on: the `floor` in `floor.update()`.
#[derive(Debug, PartialEq)]
pub enum Receiver {
    /// `update()`: a call on the enclosing class.
    None,
    This,
    Name(String),
    /// `make().update()`, `list[0].update()`: nothing to look up.
    Unknown,
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

/// Byte offset in `line` of the occurrence of `name` at, or nearest to, the
/// 1-based column `col`.
pub fn name_offset(line: &str, name: &str, col: u32) -> Option<usize> {
    let b = line.as_bytes();
    let col = col.saturating_sub(1) as usize;
    line.match_indices(name)
        .map(|(i, _)| i)
        .filter(|&i| (i == 0 || !is_word(b[i - 1])) && b.get(i + name.len()).is_none_or(|c| !is_word(*c)))
        .min_by_key(|&i| if (i..=i + name.len()).contains(&col) { 0 } else { 1 + i.abs_diff(col) })
}

/// The receiver of the name that starts at byte `at` of `line`.
pub fn receiver(line: &str, at: usize) -> Receiver {
    let b = line.as_bytes();
    let mut i = at.min(b.len());
    if i == 0 || b[i - 1] != b'.' {
        // `::update` is a reference to a member of this class or a function.
        return Receiver::None;
    }
    i -= 1;
    // `a?.b`, `a!!.b`
    while i > 0 && (b[i - 1] == b'?' || b[i - 1] == b'!') {
        i -= 1;
    }
    let end = i;
    while i > 0 && is_word(b[i - 1]) {
        i -= 1;
    }
    match &line[i..end] {
        "" => Receiver::Unknown,
        "this" | "super" => Receiver::This,
        name if name.as_bytes()[0].is_ascii_digit() => Receiver::Unknown,
        name => Receiver::Name(name.to_string()),
    }
}

/// Last segment of a dotted type that starts at `text`, if it looks like a
/// class name, with what follows it.
fn type_at(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start_matches([' ', '\t']);
    let end = text.bytes().position(|c| !(is_word(c) || c == b'.')).unwrap_or(text.len());
    let last = text[..end].rsplit('.').next()?;
    last.as_bytes().first()?.is_ascii_uppercase().then_some((last, &text[end..]))
}

/// The type `ident` is declared with somewhere in `text`: `ident: Type`,
/// `ident = Type(…)`, or Java's `Type ident`. A capitalised `ident` is taken
/// to be a type itself (an object, a companion or a static call).
pub fn declared_type(text: &str, ident: &str) -> Option<String> {
    if ident.as_bytes().first()?.is_ascii_uppercase() {
        return Some(ident.to_string());
    }
    let b = text.as_bytes();
    let mut java = None;
    for (i, _) in text.match_indices(ident) {
        let end = i + ident.len();
        if (i > 0 && (is_word(b[i - 1]) || b[i - 1] == b'.')) || b.get(end).is_some_and(|c| is_word(*c)) {
            continue;
        }
        let rest = text[end..].trim_start_matches([' ', '\t']);
        if let Some(after) = rest.strip_prefix(':') {
            if !after.starts_with(':') {
                if let Some((ty, _)) = type_at(after) {
                    return Some(ty.to_string());
                }
            }
        } else if let Some(after) = rest.strip_prefix('=') {
            if !after.starts_with('=') {
                if let Some((ty, tail)) = type_at(after) {
                    if tail.starts_with('(') || tail.starts_with('<') {
                        return Some(ty.to_string());
                    }
                }
            }
        }
        // `NoiseFloor floor;` or `NoiseFloor floor =`
        if java.is_none() && matches!(rest.as_bytes().first(), Some(b';' | b'=' | b',' | b')')) {
            let before = text[..i].trim_end_matches(' ');
            if before.len() < i {
                let start = before.bytes().rposition(|c| !is_word(c)).map_or(0, |p| p + 1);
                let word = &before[start..];
                if word.as_bytes().first().is_some_and(|c| c.is_ascii_uppercase()) {
                    java = Some(word.to_string());
                }
            }
        }
    }
    java
}

/// Why `name`, at byte `at` of `line` in the file `text`, has no declaration
/// in the project: where the file says it comes from, in a sentence or two.
pub fn origin(text: &str, line: &str, at: usize, name: &str) -> String {
    let lead = format!("{name} isn't declared in this project.");
    const LIBRARY: &str = "library sources aren't indexed";
    let imports: Vec<(&str, &str)> = text
        .lines()
        .map(str::trim)
        .filter_map(|l| l.strip_prefix("import "))
        .map(|l| l.trim_start_matches("static ").trim_end_matches(';').trim())
        .map(|l| match l.split_once(" as ") {
            Some((path, alias)) => (path.trim(), alias.trim()),
            None => (l, l.rsplit('.').next().unwrap_or(l)),
        })
        .collect();
    let start = line.trim_start();
    if start.starts_with("package ") || (start.starts_with("import ") && !imports.iter().any(|(_, n)| *n == name)) {
        return format!("{name} is part of a package name.");
    }
    if !start.starts_with("import ") && !matches!(receiver(line, at), Receiver::None) {
        return format!("{lead} It's a member of a library type, and {LIBRARY}.");
    }
    if let Some((path, _)) = imports.iter().find(|(_, n)| *n == name) {
        return match path.rsplit_once('.') {
            Some((package, _)) => format!("{lead} It's imported from {package}: a library, and {LIBRARY}."),
            None => format!("{lead} It's imported from a library, and {LIBRARY}."),
        };
    }
    let wild: Vec<&str> = imports.iter().map(|(p, _)| *p).filter(|p| p.ends_with(".*")).take(3).collect();
    let mut from = "the Kotlin or Java standard library".to_string();
    if !wild.is_empty() {
        from.push_str(&format!(", or from {}", wild.join(", ")));
    }
    if name.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
        format!("{lead} No import names it, so it comes from {from}, and {LIBRARY}.")
    } else {
        format!("{lead} No import names it: it comes from {from}, or it's a local name this editor doesn't follow, such as a loop variable.")
    }
}

/// The type of a one-line initialiser, when it can be read off the text with
/// no doubt worth mentioning: a literal, a constructor call, a comparison.
pub fn guess_type(init: &str) -> Option<String> {
    let e = init.trim().trim_end_matches(';').trim();
    let b = e.as_bytes();
    if e.is_empty()
        || matches!(b[b.len() - 1], b'(' | b'{' | b',' | b'=' | b'+' | b'-' | b'*' | b'/' | b'&' | b'|' | b'.')
    {
        return None;
    }
    if e == "true" || e == "false" {
        return Some("Boolean".to_string());
    }
    // Brackets and quotes balance, and what is outside them all.
    let (mut depth, mut quote, mut top, mut skip) = (0i32, false, String::new(), false);
    for c in e.chars() {
        if std::mem::take(&mut skip) {
            continue;
        }
        match c {
            '\\' if quote => skip = true,
            '"' => {
                quote = !quote;
                top.push('"');
            }
            _ if quote => {}
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ if depth == 0 => top.push(c),
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    }
    if depth != 0 || quote {
        return None;
    }
    let first = e.split(|c: char| !is_word(c as u8) || !c.is_ascii()).next().unwrap_or("");
    if ["if", "when", "try", "return", "throw", "object", "fun"].contains(&first) || top.contains("->") {
        return None;
    }
    // A comparison or a logical operator binds loosest: the whole is a Boolean.
    if ["==", "!=", "&&", "||", " < ", " > ", "<=", ">=", " in ", " is ", " !is ", " !in "]
        .iter()
        .any(|op| top.contains(op))
        || (e.starts_with('!') && !e.starts_with("!!"))
    {
        return Some("Boolean".to_string());
    }
    if top == "\"\"" {
        return Some("String".to_string());
    }
    let digits = e.replace('_', "");
    if !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit()) {
        return Some("Int".to_string());
    }
    if let Some(n) = digits.strip_suffix('L').filter(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())) {
        let _ = n;
        return Some("Long".to_string());
    }
    let decimal = |n: &str| {
        n.contains('.')
            && n.bytes().all(|c| c.is_ascii_digit() || c == b'.')
            && !n.starts_with('.')
            && !n.ends_with('.')
    };
    if let Some(n) = digits.strip_suffix(['f', 'F']) {
        if decimal(n) || (!n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())) {
            return Some("Float".to_string());
        }
    }
    if decimal(&digits) {
        return Some("Double".to_string());
    }
    // `Foo(…)` and nothing after it.
    if first.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
        && top == first
        && e[first.len()..].starts_with('(')
        && e.ends_with(')')
    {
        return Some(first.to_string());
    }
    None
}

/// Whether `text` uses `name` as a whole word.
pub fn mentions(text: &str, name: &str) -> bool {
    let b = text.as_bytes();
    text.match_indices(name)
        .any(|(i, _)| (i == 0 || !is_word(b[i - 1])) && b.get(i + name.len()).is_none_or(|c| !is_word(*c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_where_a_name_comes_from() {
        let text = "package demo.app\n\nimport androidx.compose.runtime.remember\nimport java.util.Date as Day;\nimport kotlinx.coroutines.*\n";
        let of = |line: &str, name: &str| origin(text, line, line.find(name).unwrap(), name);
        assert!(of("val x = remember { 1 }", "remember").contains("imported from androidx.compose.runtime:"));
        assert!(of("val d = Day()", "Day").contains("imported from java.util:"));
        assert!(of("val l: List<Int>", "List").contains("standard library, or from kotlinx.coroutines.*, and"));
        assert!(of("items.forEach { }", "forEach").contains("member of a library type"));
        assert!(of("for (i in 0..n) use(i)", "i").contains("a local name"));
        assert_eq!(of("import androidx.compose.runtime.remember", "compose"), "compose is part of a package name.");
        assert!(of("import androidx.compose.runtime.remember", "remember").contains("imported from"));
        assert_eq!(of("package demo.app", "demo"), "demo is part of a package name.");
        assert!(origin("", "val l: List<Int>", 7, "List").contains("standard library, and"));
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
        assert_eq!(receiver("Foo::bar", 5), Receiver::None);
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
        let of = |line: &str, name: &str| origin(text, line, line.find(name).unwrap(), name);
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
        let said = origin(many, "val x: Foo", 7, "Foo");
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
                    assert!(!found.is_empty() && line.contains(&format!("{found}.")), "{note}: {found:?} in {line:?}");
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
            assert!(origin(&text, &line, at, name).starts_with(name), "{note}");
            if let Some(ty) = guess_type(&line) {
                let known = ["Boolean", "String", "Int", "Long", "Float", "Double"].contains(&ty.as_str());
                assert!(known || line.trim_start().starts_with(&format!("{ty}(")), "{note}: {ty:?} for {line:?}");
            }
            let _ = mentions(&text, name);
        }
    }
}

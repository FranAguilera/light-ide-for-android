use super::*;
use crate::fuzz::Rng;

fn kt(text: &str) -> String {
    reformat(text, Syntax::Kotlin).unwrap_or_else(|| text.to_string())
}

#[test]
fn kotlin_is_indented_from_its_brackets() {
    let messy = "class A {
fun f(x: Int): Int {
        if (x > 0) {
  return 1
        } else {
return 2
    }
}
}
";
    assert_eq!(
        kt(messy),
        "class A {
    fun f(x: Int): Int {
        if (x > 0) {
            return 1
        } else {
            return 2
        }
    }
}
"
    );
}

#[test]
fn chains_arguments_and_lambdas_are_laid_out_as_android_studio_does() {
    let messy = "val x = list
.map { item ->
item * 2
}
.filter { it > 0 }

Text(
text = \"a\",
modifier = Modifier
.padding(4.dp),
)

foo(bar {
baz()
})

val y =
compute()

when (x) {
is A ->
one()
else -> two()
}
";
    assert_eq!(
        kt(messy),
        "val x = list
    .map { item ->
        item * 2
    }
    .filter { it > 0 }

Text(
    text = \"a\",
    modifier = Modifier
        .padding(4.dp),
)

foo(bar {
    baz()
})

val y =
    compute()

when (x) {
    is A ->
        one()
    else -> two()
}
"
    );
}

#[test]
fn strings_and_comments_are_left_as_they_are() {
    let text = "fun f() {
val s = \"\"\"
   keep {   this
      \"\"\".trimIndent()
val t = \"} ${ if (a) \"{\" else \"}\" } {\"
// a { in a comment
/* and } in
   a block */
val c = '{'
}
";
    assert_eq!(
        kt(text),
        "fun f() {
    val s = \"\"\"
   keep {   this
      \"\"\".trimIndent()
    val t = \"} ${ if (a) \"{\" else \"}\" } {\"
    // a { in a comment
    /* and } in
   a block */
    val c = '{'
}
"
    );
    // A raw string keeps its blank lines and the spaces at its line ends.
    let raw = "val s = \"\"\"\n\n\n\nend   \n\"\"\"\n";
    assert_eq!(reformat(raw, Syntax::Kotlin), None);
}

#[test]
fn a_block_comment_keeps_its_star_margin() {
    let text = "class A {\n/**\n* Does a thing.\n   */\nfun f() = 1\n}\n";
    assert_eq!(kt(text), "class A {\n    /**\n     * Does a thing.\n     */\n    fun f() = 1\n}\n");
}

#[test]
fn blank_lines_and_line_ends_are_tidied() {
    let text = "class A {   \n\n\n\n\nval a = 1\t\n\n\n}\n\n\n";
    assert_eq!(kt(text), "class A {\n\n\n    val a = 1\n}\n");
    assert_eq!(kt("val a = 1"), "val a = 1\n", "one line break at the end");
    assert_eq!(kt("val a = 1  \r\nval b = 2\r\n"), "val a = 1\r\nval b = 2\r\n");
}

#[test]
fn what_is_laid_out_already_is_not_changed() {
    let text = "class A {\n    fun f() = listOf(1)\n        .map { it }\n}\n";
    assert_eq!(reformat(text, Syntax::Kotlin), None);
    assert_eq!(reformat("", Syntax::Kotlin), None);
    let once = kt("fun a() {\nif (x)\n{\ny()\n}\n}\n");
    assert_eq!(reformat(&once, Syntax::Kotlin), None, "{once}");
}

#[test]
fn other_languages_have_their_own_quotes_and_steps() {
    // Java: a char literal is no bracket.
    let java = "class A {\nchar c = '}';\nvoid f() {\nint[] a = {1, 2};\n}\n}\n";
    assert_eq!(
        reformat(java, Syntax::Java).unwrap(),
        "class A {\n    char c = '}';\n    void f() {\n        int[] a = {1, 2};\n    }\n}\n"
    );
    // Rust is left to rustfmt.
    assert!(!supports(Syntax::Rust));
    assert_eq!(reformat("fn f() {\nx\n}\n", Syntax::Rust), None);
    // Dart: two spaces, and strings in single quotes.
    let dart = "void main() {\nprint('{ not a block');\nfoo(() {\nbar();\n});\n}\n";
    assert_eq!(
        reformat(dart, Syntax::Dart).unwrap(),
        "void main() {\n  print('{ not a block');\n  foo(() {\n    bar();\n  });\n}\n"
    );
    // Swift: a `\(…)` in a string is code, with its own quotes.
    let swift = "func f() {\nlet s = \"\\(a[\"}\"]) {\"\nif x {\ny()\n}\n}\n";
    assert_eq!(
        reformat(swift, Syntax::Swift).unwrap(),
        "func f() {\n    let s = \"\\(a[\"}\"]) {\"\n    if x {\n        y()\n    }\n}\n"
    );
    // JSON: the step the file uses, and no chains.
    let json = "{\n  \"a\": [\n1,\n    2\n  ],\n\"b\": \"}\"\n}\n";
    assert_eq!(reformat(json, Syntax::Json).unwrap(), "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": \"}\"\n}\n");
    assert_eq!(reformat("<a>\n<b/>\n</a>\n", Syntax::Xml), None);
    assert!(!supports(Syntax::Yaml) && supports(Syntax::Groovy));
}

#[test]
fn only_whitespace_ever_changes() {
    let mut rng = Rng::new(77);
    let bits = [
        "{", "}", "(", ")", "[", "]", "\"", "\"\"\"", "'", "${", "/*", "*/", "//", "\n", "\n\n\n", " ", "    ", "\t",
        "a", ".b", "=", "->", "+", "x'y'", "\\", "\r\n", "*",
    ];
    for syntax in [Syntax::Kotlin, Syntax::Java, Syntax::Swift, Syntax::Dart, Syntax::Json] {
        for _ in 0..1500 {
            let text: String = (0..rng.below(40)).map(|_| *rng.pick(&bits)).collect();
            let Some(out) = reformat(&text, syntax) else { continue };
            let solid = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
            assert_eq!(solid(&out), solid(&text), "{syntax:?}: {text:?} became {out:?}");
            let ends_once = out.ends_with('\n') && !out.ends_with("\n\n");
            assert!(out.is_empty() || ends_once, "{syntax:?}: {text:?} became {out:?}");
        }
    }
}

#[test]
fn raw_strings_are_left_as_they_are() {
    // Swift: quotes and brackets inside `#"…"#`, multi-line ones
    // included, are text.
    let swift = "func f() {\nlet a = #\"\"\"\n  \"quoted\" (\n\"\"\"#\nlet b = 1\n}\n";
    assert_eq!(
        reformat(swift, Syntax::Swift).unwrap(),
        "func f() {\n    let a = #\"\"\"\n  \"quoted\" (\n\"\"\"#\n    let b = 1\n}\n"
    );
    // A name before `#` is not a raw string.
    assert_eq!(
        reformat("func f() {\nlet a = x#\"(\"\nlet b = 1\n}\n", Syntax::Swift).unwrap(),
        "func f() {\n    let a = x#\"(\"\n    let b = 1\n}\n"
    );
}

#[test]
fn only_the_selected_lines_are_reformatted() {
    // Two-space code, with lines typed at the wrong indent, and an untidy
    // line outside the selection.
    let text = "class A<P> {
  protected constructor(presenter: P) : this() {
        repeat(100){

        }
    this.actualPresenter = presenter
  }

  val messy  =  1
      val odd = 2
}
";
    let (got, last) = reformat_lines(text, Syntax::Kotlin, (3, 5)).unwrap();
    assert_eq!(got, text.replace("        repeat(100){\n\n        }\n", "    repeat(100){\n    }\n"));
    assert_eq!(last, 4);
    assert_eq!(reformat_lines(&got, Syntax::Kotlin, (3, 4)), None, "nothing left to do");

    // From the line that holds it, wherever that is.
    let shifted = "      fun f() {\nval x = 1\n      }\n";
    let (got, _) = reformat_lines(shifted, Syntax::Kotlin, (2, 2)).unwrap();
    assert_eq!(got, "      fun f() {\n          val x = 1\n      }\n");

    // Line endings, and a last line without one, stay.
    let (got, _) = reformat_lines("fun f() {\r\nx()\r\n}\r\n", Syntax::Kotlin, (2, 2)).unwrap();
    assert_eq!(got, "fun f() {\r\n    x()\r\n}\r\n");
    let (got, _) = reformat_lines("fun f() {\n  x()\n  }", Syntax::Kotlin, (3, 3)).unwrap();
    assert_eq!(got, "fun f() {\n  x()\n}");
    // Past the end, or upside down.
    assert_eq!(reformat_lines("a", Syntax::Kotlin, (5, 9)), None);
    assert_eq!(reformat_lines("", Syntax::Kotlin, (1, 1)), None);
    assert_eq!(reformat_lines("a\n b\n", Syntax::Kotlin, (0, 1)), None);
}

#[test]
fn fuzz_reformatting_a_selection_leaves_the_rest() {
    let mut rng = Rng::new(0x5e1ec7);
    let tokens = [
        "{",
        "}",
        "(",
        ")",
        "\n",
        "\n",
        "\n",
        "  ",
        "    ",
        "\t",
        "\r\n",
        "\"",
        "\"\"\"",
        "${",
        "/*",
        "*/",
        "// c",
        "foo",
        ".bar()",
        "=",
        "->",
        ":",
        "é",
        "get() = 1",
        "case 1:",
        "@A",
    ];
    for _ in 0..4000 {
        let text: String = (0..rng.below(40)).map(|_| tokens[rng.below(tokens.len())]).collect();
        let count = text.split_inclusive('\n').count();
        let from = 1 + rng.below(count + 1);
        let to = from + rng.below(4);
        for syntax in [Syntax::Kotlin, Syntax::Java, Syntax::Swift, Syntax::Json] {
            let Some((got, last)) = reformat_lines(&text, syntax, (from as u32, to as u32)) else { continue };
            let old: Vec<&str> = text.split_inclusive('\n').collect();
            let before = old[..from - 1].concat();
            let after = old[to.min(old.len())..].concat();
            assert!(got.starts_with(&before) && got.ends_with(&after), "{text:?} {from}-{to}\n{got:?}");
            assert!(last as usize >= from && last as usize <= to, "{text:?} {from}-{to} {last}");
            let solid = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
            assert_eq!(solid(&got), solid(&text), "no code changes");
        }
    }
}

#[test]
fn a_file_keeps_the_indentation_it_uses() {
    // Two spaces, as ktfmt writes: only the line out of place moves.
    let two = "class A {
  val a
    get() = 1

  fun f() {
    if (a) {
          b()
    }
  }
}
";
    assert_eq!(kt(two), two.replace("          b()", "      b()"));
    let tidy = kt(two);
    assert_eq!(reformat(&tidy, Syntax::Kotlin), None);
    // Tabs stay tabs, and Windows line endings stay.
    let tabs = "class A {\n\tfun f() {\n\tb()\n\t}\n}\n";
    assert_eq!(kt(tabs), tabs.replace("\tb()", "\t\tb()"));
    assert_eq!(kt("fun f() {\r\nb()\r\n}\r\n"), "fun f() {\r\n    b()\r\n}\r\n");
    // Nothing to go by: four.
    assert_eq!(kt("fun f() {\nb()\n}\n"), "fun f() {\n    b()\n}\n");
}

#[test]
fn the_step_is_the_one_in_use() {
    let step = |text| indent_step(text, Syntax::Kotlin);
    assert_eq!(step("class A {\n  fun f() {\n    a()\n  }\n}\n"), "  ");
    assert_eq!(step("class A {\n    fun f() {\n        a()\n    }\n}\n"), "    ");
    assert_eq!(step("class A {\n\tfun f() {\n\t\ta()\n\t}\n}\n"), "\t");
    assert_eq!(step(""), "    ");
    assert_eq!(indent_step("", Syntax::Dart), "  ");
}

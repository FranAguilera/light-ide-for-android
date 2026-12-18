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
    assert_eq!(kt("val a = 1\r\nval b = 2\r\n"), "val a = 1\nval b = 2\n");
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

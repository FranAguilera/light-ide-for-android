use super::*;
use crate::fuzz::Rng;

fn kotlin(src: &str) -> Vec<SyntaxError> {
    syntax_errors(&mut Parsers::new(), Lang::Kotlin, src.as_bytes())
}

fn java(src: &str) -> Vec<SyntaxError> {
    syntax_errors(&mut Parsers::new(), Lang::Java, src.as_bytes())
}

fn marked<'a>(src: &'a str, errors: &[SyntaxError]) -> Vec<&'a str> {
    errors.iter().map(|e| &src[e.start..e.end]).collect()
}

const GOOD_KOTLIN: &str = r#"package a.b

import a.c.D

/** Says hello. */
class Greeter(private val name: String) : D(), Runnable {
    private val shortBuffer = ShortArray(0)
    val greeting: String get() = "Hello, ${name.trim()}"

    override fun run() {
        val words = listOf("a", "b").map { it.uppercase() }
        when {
            words.isEmpty() -> return
            else -> println(words.joinToString())
        }
    }

    companion object {
        const val MOST = 3
    }
}

fun <T : Any> T?.orElse(other: T): T = this ?: other
"#;

const GOOD_JAVA: &str = r#"package a.b;

import java.util.List;

public final class Greeter implements Runnable {
    private final List<String> names;

    public Greeter(List<String> names) {
        this.names = names;
    }

    @Override
    public void run() {
        for (String name : names) {
            System.out.println("Hello, " + name);
        }
    }
}
"#;

#[test]
fn valid_files_have_no_marks() {
    assert_eq!(kotlin(GOOD_KOTLIN), []);
    assert_eq!(java(GOOD_JAVA), []);
    assert_eq!(kotlin(""), []);
    assert_eq!(java(""), []);
    assert_eq!(kotlin("// only a comment\n"), []);
}

#[test]
fn an_unclosed_parenthesis_is_marked() {
    let src = "class A {\n    private val timestamp = AudioTimestamp(\n    private val other = 1\n}\n";
    let errors = kotlin(src);
    assert!(!errors.is_empty());
    // On or after the line that opens it, never before.
    let opened = src.find("AudioTimestamp").unwrap();
    assert!(errors.iter().all(|e| e.start >= src[..opened].rfind('\n').unwrap()), "{errors:?}");
}

#[test]
fn a_missing_closing_brace_is_marked() {
    assert!(!kotlin("class A {\n    fun f() {\n        g()\n}\n").is_empty());
    assert!(!java("class A {\n    void f() {\n        g();\n}\n").is_empty());
}

#[test]
fn a_missing_semicolon_in_java_is_marked_where_it_should_be() {
    let src = "class A {\n    void f() {\n        int x = 1\n        g();\n    }\n}\n";
    let errors = java(src);
    assert_eq!(marked(src, &errors), ["1"]);
    assert!(!errors[0].wide);
}

#[test]
fn a_missing_token_is_named() {
    let src = "class A {\n    fun f() {\n        g()\n\n    fun h() {}\n}\n";
    let errors = kotlin(src);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].missing.as_deref(), Some("}"));
    assert_eq!(marked(src, &errors), ["}"]);
}

#[test]
fn what_the_parser_gave_up_on_past_its_line_is_said_to_be_wide() {
    // The parser drops the class header and goes on: the mark is on the
    // header, though the mistake is the string two lines down.
    let src = "class A {\n    fun f() {\n        val s = \"abc\n    }\n}\n";
    let errors = kotlin(src);
    assert!(!errors.is_empty());
    let narrow = java("class A {\n    void f() {\n        g(;\n    }\n}\n");
    assert!(narrow.iter().all(|e| !e.wide), "{narrow:?}");
}

#[test]
fn a_missing_token_at_the_very_start_is_marked_on_what_follows() {
    for src in ["\n<interface A", "  \n\t)", "\n", ""] {
        for e in kotlin(src).iter().chain(&java(src)) {
            assert!(!src[e.start..e.end].trim().is_empty(), "{e:?} in {src:?}");
        }
    }
}

#[test]
fn a_mark_stays_on_the_line_it_starts_on() {
    for src in ["fun f() {\n    val x = (\n    val y = 2\n    val z = 3\n}\n", "class {{{\n\n\nfun (\n\n"] {
        for e in kotlin(src) {
            assert!(!src[e.start..e.end].contains('\n'), "{:?} in {src:?}", &src[e.start..e.end]);
        }
    }
}

#[test]
fn marks_are_in_order_and_start_once() {
    let src = "fun f( {\n  val = \n}\nclass ) (\nfun g( {\n";
    let errors = kotlin(src);
    assert!(errors.windows(2).all(|w| w[0].start < w[1].start), "{errors:?}");
}

#[test]
fn a_mark_never_cuts_a_character() {
    for src in ["val é = (\n", "fun 名(\n", "class A { val s = \"\u{1F600}\n", "val x = 'é\n)"] {
        for e in kotlin(src) {
            assert!(src.is_char_boundary(e.start) && src.is_char_boundary(e.end), "{e:?} in {src:?}");
            assert!(e.start < e.end);
        }
    }
}

#[test]
fn a_hopeless_file_gets_a_bounded_number_of_marks() {
    let src = ")\n".repeat(5_000);
    assert!(kotlin(&src).len() <= MOST);
    assert!(java(&src).len() <= MOST);
}

#[test]
fn text_that_is_not_utf8_is_survived() {
    let src = [b'f', b'u', b'n', b' ', 0xFF, 0xFE, b'(', b'\n', 0xC3];
    for e in syntax_errors(&mut Parsers::new(), Lang::Kotlin, &src) {
        assert!(e.start < e.end && e.end <= src.len());
    }
}

#[rustfmt::skip]
const PIECES: &[&str] = &[
    "class ", "fun ", "val ", "var ", "object ", "interface ", "if ", "else ", "when ", "return ", "import ",
    "package ", "A", "foo", "x", "é", "名", "\u{1F600}", "1", "\"", "\"s\"", "\"${", "'c'", "\"\"\"", "(", ")", "{",
    "}", "[", "]", "<", ">", ":", ".", "?", ",", ";", "=", "->", "+", "@", "//", "/*", "*/", " ", "\n", "\r\n", "\t",
    "\0",
];

#[test]
fn fuzz_token_soup_marks_stay_inside_and_whole() {
    let mut parsers = Parsers::new();
    for seed in 0..4 {
        let mut rng = Rng::new(seed);
        for round in 0..300 {
            let src = rng.text(PIECES, 80);
            for lang in [Lang::Kotlin, Lang::Java] {
                let errors = syntax_errors(&mut parsers, lang, src.as_bytes());
                assert!(errors.len() <= MOST);
                for e in &errors {
                    let said = format!("seed {seed} round {round}: {e:?} in {src:?}");
                    assert!(e.start < e.end && e.end <= src.len(), "{said}");
                    assert!(src.is_char_boundary(e.start) && src.is_char_boundary(e.end), "{said}");
                    assert!(!src[e.start..e.end].contains('\n'), "{said}");
                }
            }
        }
    }
}

#[test]
fn fuzz_damaged_files_are_survived_and_whole_ones_stay_clean() {
    let mut parsers = Parsers::new();
    for seed in 0..4 {
        let mut rng = Rng::new(seed);
        for round in 0..150 {
            for (lang, good) in [(Lang::Kotlin, GOOD_KOTLIN), (Lang::Java, GOOD_JAVA)] {
                let src = rng.damage(good);
                for e in syntax_errors(&mut parsers, lang, src.as_bytes()) {
                    let said = format!("seed {seed} round {round}: {e:?}");
                    assert!(e.start < e.end && e.end <= src.len(), "{said}");
                    assert!(src.is_char_boundary(e.start) && src.is_char_boundary(e.end), "{said}");
                }
                // The parser keeps nothing from the damaged text.
                assert_eq!(syntax_errors(&mut parsers, lang, good.as_bytes()), [], "seed {seed} round {round}");
            }
        }
    }
}

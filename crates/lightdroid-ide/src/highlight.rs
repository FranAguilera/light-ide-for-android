//! A small hand-written highlighter. It only needs to be fast and roughly
//! right: keywords, strings, comments, numbers, annotations and function names.

use crate::theme::theme;
use eframe::egui::{
    text::{ByteIndex, LayoutJob, LayoutSection},
    Color32, FontId, TextFormat,
};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Syntax {
    Kotlin,
    Java,
    Groovy,
    Xml,
    Plain,
}

impl Syntax {
    pub fn from_path(path: &Path) -> Syntax {
        match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
            "kt" | "kts" => Syntax::Kotlin,
            "java" => Syntax::Java,
            "gradle" => Syntax::Groovy,
            "xml" => Syntax::Xml,
            _ => Syntax::Plain,
        }
    }
}

const KOTLIN: &[&str] = &[
    "abstract",
    "actual",
    "annotation",
    "as",
    "break",
    "by",
    "catch",
    "class",
    "companion",
    "const",
    "constructor",
    "continue",
    "crossinline",
    "data",
    "do",
    "else",
    "enum",
    "expect",
    "external",
    "false",
    "final",
    "finally",
    "for",
    "fun",
    "get",
    "if",
    "import",
    "in",
    "infix",
    "init",
    "inline",
    "inner",
    "interface",
    "internal",
    "is",
    "lateinit",
    "noinline",
    "null",
    "object",
    "open",
    "operator",
    "out",
    "override",
    "package",
    "private",
    "protected",
    "public",
    "reified",
    "return",
    "sealed",
    "set",
    "super",
    "suspend",
    "tailrec",
    "this",
    "throw",
    "true",
    "try",
    "typealias",
    "val",
    "var",
    "vararg",
    "when",
    "where",
    "while",
];

const JAVA: &[&str] = &[
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "for",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "record",
    "return",
    "short",
    "static",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "true",
    "try",
    "var",
    "void",
    "volatile",
    "while",
];

const GROOVY: &[&str] = &[
    "as", "assert", "break", "case", "catch", "class", "def", "else", "false", "final", "for", "if", "import", "in",
    "new", "null", "return", "static", "this", "true", "try", "while",
];

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

/// Appends a coloured section, extending the previous one when it matches.
fn add(job: &mut LayoutJob, font: &FontId, range: std::ops::Range<usize>, color: Color32) {
    if range.is_empty() {
        return;
    }
    if let Some(last) = job.sections.last_mut() {
        if last.format.color == color && last.byte_range.end.0 == range.start {
            last.byte_range.end = ByteIndex(range.end);
            return;
        }
    }
    job.sections.push(LayoutSection::new(
        ByteIndex(range.start)..ByteIndex(range.end),
        TextFormat {
            font_id: font.clone(),
            color,
            line_height: Some((font.size * LINE_HEIGHT).round()),
            ..Default::default()
        },
    ));
}

/// Row height as a multiple of the font size.
pub const LINE_HEIGHT: f32 = 1.5;

fn is_xml_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':') || b >= 0x80
}

fn highlight_xml(text: &str, font: &FontId) -> LayoutJob {
    let mut job = LayoutJob { text: text.to_string(), ..Default::default() };
    let b = text.as_bytes();
    let n = b.len();
    let mut i = 0;
    let mut plain_from = 0;
    macro_rules! token {
        ($start:expr, $end:expr, $color:expr) => {{
            add(&mut job, font, plain_from..$start, theme().text);
            add(&mut job, font, $start..$end, $color);
            plain_from = $end;
        }};
    }
    let until = |from: usize, end: &str| text[from..].find(end).map_or(n, |p| from + p + end.len());
    while i < n {
        if b[i] != b'<' {
            i += 1;
        } else if text[i..].starts_with("<!--") {
            let end = until(i, "-->");
            token!(i, end, theme().comment);
            i = end;
        } else if text[i..].starts_with("<![CDATA[") {
            i = until(i, "]]>");
        } else if text[i..].starts_with("<?") || text[i..].starts_with("<!") {
            let end = until(i, ">");
            token!(i, end, theme().annotation);
            i = end;
        } else {
            // `<name` or `</name`, then attributes up to `>`.
            let mut j = i + 1;
            if j < n && b[j] == b'/' {
                j += 1;
            }
            while j < n && is_xml_name(b[j]) {
                j += 1;
            }
            token!(i, j, theme().type_name);
            i = j;
            while i < n && b[i] != b'>' {
                if b[i] == b'"' || b[i] == b'\'' {
                    let end = text[i + 1..].find(b[i] as char).map_or(n, |p| i + 1 + p + 1);
                    token!(i, end, theme().string);
                    i = end;
                } else if is_xml_name(b[i]) {
                    let mut j = i;
                    while j < n && is_xml_name(b[j]) {
                        j += 1;
                    }
                    // `android:` in purple, the attribute itself in green.
                    match text[i..j].find(':') {
                        Some(colon) => {
                            token!(i, i + colon + 1, theme().keyword);
                            token!(i + colon + 1, j, theme().property);
                        }
                        None => token!(i, j, theme().property),
                    }
                    i = j;
                } else if b[i] == b'/' && i + 1 < n && b[i + 1] == b'>' {
                    break;
                } else {
                    i += 1;
                }
            }
            if i < n {
                let end = if b[i] == b'/' { i + 2 } else { i + 1 };
                token!(i, end, theme().type_name);
                i = end;
            }
        }
    }
    add(&mut job, font, plain_from..n, theme().text);
    job
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Comment,
    Str,
    Num,
    Annot,
    /// `@label` in `return@label`, `this@Outer`.
    Label,
    Ident,
    Punct(u8),
    Newline,
}

struct Tok {
    kind: Kind,
    start: usize,
    end: usize,
}

fn tokenize(text: &str) -> Vec<Tok> {
    let b = text.as_bytes();
    let n = b.len();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < n {
        let c = b[i];
        let (kind, end) = if c == b'\n' {
            (Kind::Newline, i + 1)
        } else if c.is_ascii_whitespace() {
            i += 1;
            continue;
        } else if c == b'/' && i + 1 < n && b[i + 1] == b'/' {
            (Kind::Comment, text[i..].find('\n').map_or(n, |p| i + p))
        } else if c == b'/' && i + 1 < n && b[i + 1] == b'*' {
            (Kind::Comment, text[i + 2..].find("*/").map_or(n, |p| i + 2 + p + 2))
        } else if c == b'"' && text[i..].starts_with("\"\"\"") {
            (Kind::Str, text[i + 3..].find("\"\"\"").map_or(n, |p| i + 3 + p + 3))
        } else if c == b'"' || c == b'\'' {
            let mut j = i + 1;
            while j < n && b[j] != c && b[j] != b'\n' {
                if b[j] == b'\\' {
                    j += 1;
                }
                j += 1;
            }
            let end = (j + 1).min(n);
            // Stay on a char boundary if an escape ran past the end.
            (Kind::Str, (end..=n).find(|&e| text.is_char_boundary(e)).unwrap_or(n))
        } else if c.is_ascii_digit() {
            let mut j = i + 1;
            while j < n
                && (b[j].is_ascii_alphanumeric()
                    || b[j] == b'_'
                    || (b[j] == b'.' && j + 1 < n && b[j + 1].is_ascii_digit()))
            {
                j += 1;
            }
            (Kind::Num, j)
        } else if c == b'@' && i + 1 < n && is_ident_start(b[i + 1]) {
            let label = i > 0 && is_ident(b[i - 1]);
            let mut j = i + 1;
            while j < n && (is_ident(b[j]) || (!label && (b[j] == b':' || b[j] == b'.'))) {
                j += 1;
            }
            (if label { Kind::Label } else { Kind::Annot }, j)
        } else if is_ident_start(c) {
            let mut j = i + 1;
            while j < n && is_ident(b[j]) {
                j += 1;
            }
            (Kind::Ident, j)
        } else {
            (Kind::Punct(c), i + 1)
        };
        toks.push(Tok { kind, start: i, end });
        i = end;
    }
    toks
}

/// Words that are keywords only in front of another word (`data class`), so
/// that `data`, `open` or `value` stay usable as names.
const SOFT: &[&str] = &[
    "actual",
    "annotation",
    "companion",
    "data",
    "enum",
    "expect",
    "external",
    "infix",
    "inline",
    "inner",
    "open",
    "operator",
    "out",
    "sealed",
    "tailrec",
];

#[derive(PartialEq, Clone, Copy)]
enum Decl {
    Val,
    Class,
    Fun,
}

#[derive(Default)]
struct Scope<'a> {
    /// A class body: `val`s in it are properties. Anything else is code.
    class: bool,
    /// Parameters (true) and local variables (false) visible from here.
    names: HashMap<&'a str, bool>,
    /// For `fun f() = …`: the paren depth at which the expression ends.
    expression: Option<i32>,
}

#[derive(Default)]
struct Fun<'a> {
    params: HashMap<&'a str, bool>,
    named: bool,
    /// Paren depth inside the parameter list, while in it.
    in_params: Option<i32>,
    has_params: bool,
}

/// One colour per token; `None` is plain text. Name-based, like the index:
/// properties are the `val`s and `var`s this file declares outside function
/// bodies, parameters are followed through their function.
fn colour_tokens<'a>(
    text: &'a str,
    toks: &[Tok],
    syntax: Syntax,
    props: &HashSet<&'a str>,
    found: &mut HashSet<&'a str>,
) -> Vec<Option<Color32>> {
    let keywords = match syntax {
        Syntax::Kotlin => KOTLIN,
        Syntax::Java => JAVA,
        _ => GROOVY,
    };
    let kotlin = syntax == Syntax::Kotlin;
    let b = text.as_bytes();
    let punct = |t: Option<&Tok>, c: u8| t.is_some_and(|t| t.kind == Kind::Punct(c));
    let mut out = Vec::with_capacity(toks.len());
    let mut scopes: Vec<Scope> = Vec::new();
    let mut paren = 0i32;
    let mut pending_class = false;
    let mut fun: Option<Fun> = None;
    let mut decl: Option<Decl> = None;
    let mut angle = 0i32;
    let mut import_line = false;

    for (i, tok) in toks.iter().enumerate() {
        let prev = i.checked_sub(1).map(|p| &toks[p]);
        let next = toks.get(i + 1);
        let color = match tok.kind {
            Kind::Comment => Some(theme().comment),
            Kind::Str => Some(theme().string),
            Kind::Num => Some(theme().number),
            Kind::Annot => Some(theme().annotation),
            Kind::Label => Some(theme().keyword),
            Kind::Newline => {
                import_line = false;
                // An expression body ends with its statement.
                if let Some(depth) = scopes.last().and_then(|s| s.expression) {
                    let continues = toks[i + 1..]
                        .iter()
                        .find(|t| t.kind != Kind::Newline && t.kind != Kind::Comment)
                        .is_some_and(|t| matches!(t.kind, Kind::Punct(b'.' | b'?' | b':' | b'+' | b'-' | b'|' | b'&')));
                    let open = prev.is_some_and(|t| {
                        matches!(
                            t.kind,
                            Kind::Punct(
                                b'=' | b'+' | b'-' | b'*' | b'/' | b'&' | b'|' | b',' | b'(' | b'.' | b':' | b'>'
                            )
                        )
                    });
                    if paren <= depth && !continues && !open {
                        scopes.pop();
                    }
                }
                None
            }
            Kind::Punct(c) => {
                match c {
                    b'(' => {
                        paren += 1;
                        if let Some(f) = fun.as_mut() {
                            if f.named && !f.has_params && f.in_params.is_none() {
                                f.in_params = Some(paren);
                            }
                        }
                    }
                    b')' => {
                        paren -= 1;
                        if let Some(f) = fun.as_mut() {
                            if f.in_params.is_some_and(|d| paren < d) {
                                f.in_params = None;
                                f.has_params = true;
                            }
                        }
                    }
                    b'{' => {
                        let body = fun.take_if(|f| f.has_params);
                        let scope = match body {
                            Some(f) => Scope { names: f.params, ..Default::default() },
                            None => Scope { class: std::mem::take(&mut pending_class), ..Default::default() },
                        };
                        scopes.push(scope);
                    }
                    b'}' => {
                        while scopes.last().is_some_and(|s| s.expression.is_some()) {
                            scopes.pop();
                        }
                        scopes.pop();
                        fun = None;
                        pending_class = false;
                    }
                    b'=' => {
                        let single = b.get(tok.end) != Some(&b'=') && !punct(prev, b'=') && !punct(prev, b'!');
                        if single && fun.as_ref().is_some_and(|f| f.has_params) {
                            let f = fun.take().unwrap();
                            scopes.push(Scope { names: f.params, expression: Some(paren), ..Default::default() });
                        }
                    }
                    _ => {}
                }
                // `fun <T> List<T>.name`, `val Foo.name`: the name is still to come.
                match (decl, c) {
                    (Some(_), b'<') => angle += 1,
                    (Some(_), b'>') => angle -= 1,
                    (Some(_), b'.' | b'?' | b',' | b'*') => {}
                    _ => {
                        decl = None;
                        angle = 0;
                    }
                }
                None
            }
            Kind::Ident => {
                let word = &text[tok.start..tok.end];
                let member = punct(prev, b'.');
                let upper = word.as_bytes()[0].is_ascii_uppercase();
                let constant = upper
                    && word.len() > 1
                    && word.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_');
                let called = punct(next, b'(');
                let next_word = next.is_some_and(|t| t.kind == Kind::Ident);
                let is_keyword = !member
                    && !import_line
                    && keywords.binary_search(&word).is_ok()
                    && match word {
                        _ if !kotlin => true,
                        "get" | "set" => {
                            !prev.is_some_and(|t| matches!(t.kind, Kind::Punct(_)))
                                && (called || next.is_none_or(|t| t.kind == Kind::Newline))
                        }
                        "init" => punct(next, b'{'),
                        "constructor" => called,
                        w if SOFT.contains(&w) => next_word,
                        _ => true,
                    };
                if import_line {
                    None
                } else if is_keyword {
                    match word {
                        "import" | "package" => import_line = true,
                        "fun" => {
                            decl = Some(Decl::Fun);
                            fun = Some(Fun::default());
                        }
                        "val" | "var" if kotlin => decl = Some(Decl::Val),
                        "class" | "interface" | "object" | "record" | "typealias" => {
                            decl = Some(Decl::Class);
                            pending_class = word != "typealias";
                            fun = None;
                        }
                        "enum" if !kotlin => {
                            decl = Some(Decl::Class);
                            pending_class = true;
                        }
                        _ => {}
                    }
                    Some(theme().keyword)
                } else if decl.is_some() && angle > 0 {
                    Some(theme().type_name)
                } else if decl.is_some() && (punct(next, b'.') || punct(next, b'<')) && !(decl == Some(Decl::Class)) {
                    // The receiver of an extension.
                    Some(theme().type_name)
                } else if let Some(d) = decl.take() {
                    match d {
                        Decl::Class => Some(theme().type_name),
                        Decl::Fun => {
                            if let Some(f) = fun.as_mut() {
                                f.named = true;
                            }
                            Some(theme().function)
                        }
                        // In a class body or a class header it is a property,
                        // in code a local variable.
                        Decl::Val => match scopes.last_mut().filter(|s| !s.class && !pending_class) {
                            Some(code) => {
                                code.names.insert(word, false);
                                None
                            }
                            None => {
                                found.insert(word);
                                Some(theme().property)
                            }
                        },
                    }
                } else if fun.as_ref().is_some_and(|f| f.in_params == Some(paren)) && punct(next, b':') && !member {
                    fun.as_mut().unwrap().params.insert(word, true);
                    Some(theme().parameter)
                } else if called || (!upper && punct(next, b'{') && syntax != Syntax::Java) {
                    Some(if upper { theme().type_name } else { theme().function })
                } else if constant {
                    Some(theme().property)
                } else if upper {
                    Some(theme().type_name)
                } else if member {
                    Some(theme().property)
                } else if let Some(param) = scopes
                    .iter()
                    .rev()
                    .find_map(|s| s.names.get(word))
                    .or_else(|| fun.as_ref().and_then(|f| f.params.get(word)))
                {
                    param.then_some(theme().parameter)
                } else if props.contains(word) {
                    Some(theme().property)
                } else if paren > 0 && punct(next, b'=') && b.get(next.unwrap().end) != Some(&b'=') && kotlin {
                    // A named argument.
                    Some(theme().named_argument)
                } else if syntax == Syntax::Groovy
                    && prev.is_none_or(|t| t.kind == Kind::Newline)
                    && next.is_some_and(|t| matches!(t.kind, Kind::Str | Kind::Ident))
                {
                    // `implementation libs.foo`, `id 'com.android.application'`.
                    Some(theme().function)
                } else {
                    None
                }
            }
        };
        out.push(color);
    }
    out
}

pub fn highlight(text: &str, syntax: Syntax, font: &FontId) -> LayoutJob {
    if syntax == Syntax::Xml {
        return highlight_xml(text, font);
    }
    let mut job = LayoutJob { text: text.to_string(), ..Default::default() };
    if syntax == Syntax::Plain {
        add(&mut job, font, 0..text.len(), theme().text);
        return job;
    }
    let toks = tokenize(text);
    // First pass finds the file's properties, the second colours with them.
    let mut props = HashSet::new();
    colour_tokens(text, &toks, syntax, &HashSet::new(), &mut props);
    let colours = colour_tokens(text, &toks, syntax, &props, &mut HashSet::new());
    let mut at = 0;
    for (tok, colour) in toks.iter().zip(colours) {
        if let Some(colour) = colour {
            add(&mut job, font, at..tok.start, theme().text);
            add(&mut job, font, tok.start..tok.end, colour);
            at = tok.end;
        }
    }
    add(&mut job, font, at..text.len(), theme().text);
    job
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(one("count"), theme().function);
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
        let got = colours(
            "public class A extends B {\n  int f(String s) { return s.length() + list.size; }\n}",
            Syntax::Java,
        );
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
        let color_of = |word: &str| {
            job.sections
                .iter()
                .find(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0] == word)
                .map(|s| s.format.color)
        };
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
        for table in [KOTLIN, JAVA, GROOVY] {
            assert!(table.windows(2).all(|w| w[0] < w[1]));
        }
    }
}

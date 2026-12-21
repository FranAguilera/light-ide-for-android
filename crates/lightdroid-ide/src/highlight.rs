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
    Rust,
    Swift,
    ObjC,
    /// C and C++, and headers, which may be Objective-C's.
    Cpp,
    /// JavaScript and TypeScript, with the tags React puts in them.
    Script,
    Shell,
    Html,
    /// Bazel's build files and `.bzl` extensions.
    Starlark,
    Json,
    Toml,
    /// Flutter's language.
    Dart,
    Yaml,
    Plain,
}

impl Syntax {
    pub fn from_path(path: &Path) -> Syntax {
        match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
            "kt" | "kts" => Syntax::Kotlin,
            "java" => Syntax::Java,
            "gradle" => Syntax::Groovy,
            "xml" | "svg" => Syntax::Xml,
            "rs" => Syntax::Rust,
            "swift" => Syntax::Swift,
            "m" | "mm" => Syntax::ObjC,
            "c" | "h" | "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" | "inl" | "ipp" | "tpp" => Syntax::Cpp,
            "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" => Syntax::Script,
            "sh" | "bash" | "zsh" => Syntax::Shell,
            "html" | "htm" => Syntax::Html,
            "bzl" | "bazel" => Syntax::Starlark,
            "toml" => Syntax::Toml,
            "dart" => Syntax::Dart,
            "yaml" | "yml" => Syntax::Yaml,
            "json" | "jsonc" | "json5" => Syntax::Json,
            // The wrapper scripts of Gradle and Bazel have no extension.
            "" if matches!(path.file_name().and_then(|n| n.to_str()), Some("gradlew" | "bazelw" | ".bazelrc")) => {
                Syntax::Shell
            }
            "" if matches!(path.file_name().and_then(|n| n.to_str()), Some("BUILD" | "WORKSPACE")) => Syntax::Starlark,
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
            line_height: Some((font.size * line_height()).round()),
            ..Default::default()
        },
    ));
}

/// The family the editor's text is set in: the theme's font for code.
pub const CODE_FAMILY: &str = "lightdroid-editor";

/// The same for reviews, when they have a theme of their own.
pub const REVIEW_FAMILY: &str = "lightdroid-review";

pub fn code_font(size: f32) -> FontId {
    let family = if crate::theme::is_own() { REVIEW_FAMILY } else { CODE_FAMILY };
    FontId::new(size, eframe::egui::FontFamily::Name(family.into()))
}

/// Takes the property colour off the name that starts at byte `start`: one
/// still being typed, which may turn out to be a call or anything else.
pub fn unfinished(job: &mut LayoutJob, start: usize) {
    for section in &mut job.sections {
        if section.byte_range.start.0 == start && section.format.color == theme().property {
            section.format.color = theme().text;
        }
    }
}

/// The height of a line of code, in font sizes: the theme's.
pub fn line_height() -> f32 {
    theme().line_spacing
}

fn is_xml_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':') || b >= 0x80
}

/// XML, and HTML when `html`: there, what is inside a `<script>` or a
/// `<style>` is not markup and is left as plain text.
fn highlight_xml(text: &str, font: &FontId, html: bool) -> LayoutJob {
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
            let raw = if html { more::raw_text_tag(&text[i..j]) } else { None };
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
                let end = (if b[i] == b'/' { i + 2 } else { i + 1 }).min(n);
                token!(i, end, theme().type_name);
                i = end;
                if let Some(name) = raw.filter(|_| b[end - 1] == b'>' && b[end.saturating_sub(2)] != b'/') {
                    i = more::raw_text_end(text, end, name);
                }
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

/// Where a `/* … */` comment that starts at `start` ends. Kotlin's nest;
/// one left open runs to the end of the text.
fn block_comment_end(text: &str, start: usize, nests: bool) -> usize {
    block_comment(text, start, nests).0
}

/// That, and whether the comment is closed at all.
fn block_comment(text: &str, start: usize, nests: bool) -> (usize, bool) {
    let b = text.as_bytes();
    let (mut depth, mut j) = (1, start + 2);
    while j + 1 < b.len() {
        if b[j] == b'*' && b[j + 1] == b'/' {
            depth -= 1;
            j += 2;
            if depth == 0 {
                return (j, true);
            }
        } else if nests && b[j] == b'/' && b[j + 1] == b'*' {
            depth += 1;
            j += 2;
        } else {
            j += 1;
        }
    }
    (b.len(), false)
}

/// Where a one-line string that starts at `start` ends: after its closing
/// quote, or at the end of the line when it is left open. With `templates`,
/// a `${ … }` is stepped over whole, strings inside it included; it may run
/// over several lines, but one that is never closed ends with its line too.
fn string_end(b: &[u8], start: usize, templates: bool) -> usize {
    string_span(b, start, templates).0
}

/// That, and whether the string has its closing quote.
fn string_span(b: &[u8], start: usize, templates: bool) -> (usize, bool) {
    let (quote, n) = (b[start], b.len());
    let mut j = start + 1;
    while j < n && b[j] != quote && b[j] != b'\n' {
        if b[j] == b'\\' {
            // What is escaped is stepped over, but never the end of the line.
            if j + 1 < n && b[j + 1] != b'\n' {
                j += 1;
            }
        } else if templates && quote == b'"' && b[j] == b'$' && j + 1 < n && b[j + 1] == b'{' {
            let mut depth = 0;
            let mut line_end = None;
            j += 1;
            while j < n {
                match b[j] {
                    b'\n' if line_end.is_none() => line_end = Some(j),
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    b'"' | b'\'' => {
                        // Back one, for the step after this.
                        j = string_end(b, j, true) - 1;
                    }
                    _ => {}
                }
                j += 1;
            }
            if j >= n {
                return (line_end.unwrap_or(n), false);
            }
        }
        j += 1;
    }
    if j < n && b[j] == quote {
        (j + 1, true)
    } else {
        (j.min(n), false)
    }
}

fn tokenize(text: &str, syntax: Syntax) -> Vec<Tok> {
    if more::covers(syntax) {
        return more::lex(text, syntax);
    }
    let b = text.as_bytes();
    let n = b.len();
    // Kotlin's block comments nest; Kotlin and Groovy have `${…}` in strings.
    let (nests, templates) = (syntax == Syntax::Kotlin, matches!(syntax, Syntax::Kotlin | Syntax::Groovy));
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
            (Kind::Comment, block_comment_end(text, i, nests))
        } else if c == b'"' && text[i..].starts_with("\"\"\"") {
            // More quotes than three at the end: the last three close it.
            let close = text[i + 3..].find("\"\"\"").map(|p| i + 3 + p + 3);
            let more = |end: usize| b[end..].iter().take_while(|q| **q == b'"').count();
            (Kind::Str, close.map_or(n, |end| end + more(end)))
        } else if c == b'`' && syntax == Syntax::Kotlin {
            // A name in backticks can hold anything but a line break.
            match text[i + 1..].find(['`', '\n']) {
                Some(p) if b[i + 1 + p] == b'`' && p > 0 => (Kind::Ident, i + 1 + p + 1),
                _ => (Kind::Punct(c), i + 1),
            }
        } else if c == b'"' || c == b'\'' {
            // A string left open ends with its line; the line break is not part of it.
            let end = string_end(b, i, templates);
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
    /// Parameters and local variables visible from here.
    names: HashMap<&'a str, Local>,
    /// For `fun f() = …`: the paren depth at which the expression ends.
    expression: Option<i32>,
}

/// A name that lives inside a function: where it is declared, and as what.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    /// Byte offset of the name where it is declared.
    pub at: usize,
    pub kind: LocalKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalKind {
    Variable,
    Parameter,
    LambdaParameter,
}

/// The names a lambda declares, when `toks[open]` is its `{`: `{ a, b ->`,
/// `{ (a, b), c: Int ->`. Token indexes.
fn lambda_params(toks: &[Tok], open: usize) -> Vec<usize> {
    let mut names = Vec::new();
    let (mut angle, mut typed) = (0i32, false);
    let mut i = open + 1;
    while let Some(tok) = toks.get(i) {
        match tok.kind {
            Kind::Ident => {
                let after = &toks[i - 1].kind;
                if angle == 0 && !typed && matches!(after, Kind::Punct(b'{' | b',' | b'(')) {
                    names.push(i);
                }
            }
            Kind::Punct(b'-') => {
                let arrow = toks.get(i + 1).is_some_and(|t| t.kind == Kind::Punct(b'>') && t.start == tok.end);
                return if arrow { names } else { Vec::new() };
            }
            Kind::Punct(b':') => typed = true,
            Kind::Punct(b',') if angle == 0 => typed = false,
            Kind::Punct(b'<') => angle += 1,
            Kind::Punct(b'>') => angle -= 1,
            Kind::Punct(b'(' | b')' | b'?' | b'.' | b',' | b'*') => {}
            _ => return Vec::new(),
        }
        i += 1;
    }
    Vec::new()
}

#[derive(Default)]
struct Fun<'a> {
    params: HashMap<&'a str, Local>,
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
    // Each token that is a local name, with what it is.
    locals: &mut Vec<(usize, Local)>,
    // The names read inside strings, when asked for.
    mut in_strings: Option<&mut Vec<(std::ops::Range<usize>, Option<Local>)>>,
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
    // The paren depth a `when` was met at, until its body opens.
    let mut when_at: Option<i32> = None;

    for (i, tok) in toks.iter().enumerate() {
        let prev = i.checked_sub(1).map(|p| &toks[p]);
        let next = toks.get(i + 1);
        let color = match tok.kind {
            Kind::Comment => Some(theme().comment),
            Kind::Str => {
                if let Some(read) = in_strings.as_mut().filter(|_| kotlin) {
                    let mut names = Vec::new();
                    context::template_names(text, tok.start..tok.end, &mut names);
                    read.extend(names.into_iter().map(|at| {
                        let word = &text[at.clone()];
                        let local = scopes
                            .iter()
                            .rev()
                            .find_map(|s| s.names.get(word))
                            .or_else(|| fun.as_ref().and_then(|f| f.params.get(word)));
                        (at, local.copied())
                    }));
                }
                Some(theme().string)
            }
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
                        // In a `when`, `x ->` is a branch, not a parameter.
                        let branches = when_at.take_if(|d| *d == paren).is_some();
                        let mut scope = match body {
                            Some(f) => Scope { names: f.params, ..Default::default() },
                            None => Scope { class: std::mem::take(&mut pending_class), ..Default::default() },
                        };
                        if kotlin && !branches && !scope.class {
                            for p in lambda_params(toks, i) {
                                let (at, end) = (toks[p].start, toks[p].end);
                                scope.names.insert(&text[at..end], Local { at, kind: LocalKind::LambdaParameter });
                            }
                        }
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
                        // `Foo::class` declares nothing.
                        "class" if punct(prev, b':') => {}
                        "fun" => {
                            // A class before it had no body.
                            pending_class = false;
                            decl = Some(Decl::Fun);
                            fun = Some(Fun::default());
                        }
                        "val" | "var" if kotlin => {
                            if paren == 0 {
                                pending_class = false;
                            }
                            decl = Some(Decl::Val);
                        }
                        "when" if kotlin => when_at = Some(paren),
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
                                let local = Local { at: tok.start, kind: LocalKind::Variable };
                                code.names.insert(word, local);
                                locals.push((i, local));
                                None
                            }
                            None => {
                                found.insert(word);
                                Some(theme().property)
                            }
                        },
                    }
                } else if fun.as_ref().is_some_and(|f| f.in_params == Some(paren)) && punct(next, b':') && !member {
                    let local = Local { at: tok.start, kind: LocalKind::Parameter };
                    fun.as_mut().unwrap().params.insert(word, local);
                    locals.push((i, local));
                    Some(theme().parameter)
                } else if called || (!upper && punct(next, b'{') && syntax != Syntax::Java) {
                    Some(if upper { theme().type_name } else { theme().function })
                } else if constant {
                    Some(theme().property)
                } else if upper {
                    Some(theme().type_name)
                } else if member {
                    Some(theme().property)
                } else if let Some(local) = scopes
                    .iter()
                    .rev()
                    .find_map(|s| s.names.get(word))
                    .or_else(|| fun.as_ref().and_then(|f| f.params.get(word)))
                    .copied()
                {
                    locals.push((i, local));
                    (local.kind != LocalKind::Variable).then_some(theme().parameter)
                } else if kotlin && word == "it" && !scopes.is_empty() {
                    // The parameter a lambda does not name.
                    Some(theme().parameter)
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
    if matches!(syntax, Syntax::Xml | Syntax::Html) {
        return highlight_xml(text, font, syntax == Syntax::Html);
    }
    let mut job = LayoutJob { text: text.to_string(), ..Default::default() };
    if syntax == Syntax::Plain {
        add(&mut job, font, 0..text.len(), theme().text);
        return job;
    }
    let toks = tokenize(text, syntax);
    let colours = if more::covers(syntax) {
        more::colour(text, &toks, syntax)
    } else {
        // First pass finds the file's properties, the second colours with them.
        let mut props = HashSet::new();
        colour_tokens(text, &toks, syntax, &HashSet::new(), &mut props, &mut Vec::new(), None);
        colour_tokens(text, &toks, syntax, &props, &mut HashSet::new(), &mut Vec::new(), None)
    };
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

/// The names written in the code of Kotlin or Java source, not those in
/// comments or strings: where each is, and whether it follows a dot.
pub fn names(text: &str, syntax: Syntax) -> Vec<(std::ops::Range<usize>, bool)> {
    let mut out = Vec::new();
    let mut after_dot = false;
    for t in tokenize(text, syntax) {
        if t.kind == Kind::Ident && !text[t.start..].starts_with('`') {
            out.push((t.start..t.end, after_dot));
        }
        if t.kind != Kind::Newline {
            after_dot = t.kind == Kind::Punct(b'.');
        }
    }
    out
}

/// Whether byte `at` is in code, not inside a comment or a string.
pub fn in_code(text: &str, syntax: Syntax, at: usize) -> bool {
    for t in tokenize(text, syntax) {
        if t.start >= at {
            break;
        }
        if at > t.end || !matches!(t.kind, Kind::Comment | Kind::Str) {
            continue;
        }
        let body = &text.as_bytes()[t.start..t.end];
        // A raw string, Dart's `r'…'` or Rust's `r#"…"#`, is closed by the
        // quote it opens with.
        let body = match syntax {
            Syntax::Dart => body.strip_prefix(b"r").unwrap_or(body),
            Syntax::Rust => {
                let start = body.iter().take_while(|c| matches!(c, b'b' | b'r' | b'#')).count();
                let end = body.len() - body.iter().rev().take_while(|c| **c == b'#').count();
                body.get(start..end.max(start)).unwrap_or(body)
            }
            _ => body,
        };
        // Just past one that is closed is code again.
        let closed = match t.kind {
            Kind::Comment => !body.starts_with(b"//") && body.len() >= 4 && body.ends_with(b"*/"),
            _ => body.len() >= 2 && body[body.len() - 1] == body[0],
        };
        return at == t.end && closed;
    }
    true
}

/// The keywords of the language, in order.
pub fn keywords(syntax: Syntax) -> &'static [&'static str] {
    match syntax {
        Syntax::Kotlin => KOTLIN,
        Syntax::Java => JAVA,
        Syntax::Groovy => GROOVY,
        _ => more::keywords(syntax),
    }
}

/// Whether `word` is a keyword of the language.
pub fn is_keyword(word: &str, syntax: Syntax) -> bool {
    match syntax {
        Syntax::Kotlin => KOTLIN.binary_search(&word).is_ok(),
        Syntax::Java => JAVA.binary_search(&word).is_ok(),
        Syntax::Groovy => GROOVY.binary_search(&word).is_ok(),
        _ => more::keywords(syntax).binary_search(&word).is_ok(),
    }
}

/// A string or a block comment that is opened and never closed: the part
/// of it to mark, and whether it is a comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unclosed {
    pub range: std::ops::Range<usize>,
    pub comment: bool,
}

/// The strings and block comments of Kotlin or Java source that are never
/// closed. A string in one pair of quotes has to close on its line, so it is
/// marked to the end of that line; a raw string or a comment swallows the
/// rest of the file, so only what opens it is marked.
pub fn unclosed(text: &str, syntax: Syntax) -> Vec<Unclosed> {
    if !matches!(syntax, Syntax::Kotlin | Syntax::Java) {
        return Vec::new();
    }
    let b = text.as_bytes();
    let (nests, templates) = (syntax == Syntax::Kotlin, syntax == Syntax::Kotlin);
    let mut out = Vec::new();
    for tok in tokenize(text, syntax) {
        let (start, end) = (tok.start, tok.end);
        match tok.kind {
            Kind::Comment if text[start..].starts_with("/*") && !block_comment(text, start, nests).1 => {
                out.push(Unclosed { range: start..start + 2, comment: true });
            }
            Kind::Str if text[start..].starts_with("\"\"\"") => {
                if end - start < 6 || !text[start..end].ends_with("\"\"\"") {
                    out.push(Unclosed { range: start..start + 3, comment: false });
                }
            }
            Kind::Str if !string_span(b, start, templates).1 && end > start => {
                // A `${…}` in it may have run over lines: the first is enough.
                let line = text[start..end].find('\n').map_or(end, |i| start + i);
                let line = start + text[start..line].trim_end().len();
                out.push(Unclosed { range: start..line.max(start + 1), comment: false });
            }
            _ => {}
        }
        if out.len() >= MOST_UNPAIRED {
            break;
        }
    }
    out
}

/// A bracket without a partner: where it is, which it is, and whether it
/// opens (and is never closed) or closes (and nothing opened it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unpaired {
    pub at: usize,
    pub bracket: u8,
    pub opens: bool,
}

/// No more of them than this are reported.
pub const MOST_UNPAIRED: usize = 50;

/// The brackets of Kotlin or Java source that have no partner. Brackets in
/// strings and comments do not count. A closing bracket of another kind than
/// the last one opened closes the nearest one of its own kind, and what was
/// opened in between is unclosed; with none to close, it is the stray one.
pub fn unpaired(text: &str, syntax: Syntax) -> Vec<Unpaired> {
    if !matches!(syntax, Syntax::Kotlin | Syntax::Java) {
        return Vec::new();
    }
    let mut open: Vec<(usize, u8)> = Vec::new();
    let mut out = Vec::new();
    for tok in tokenize(text, syntax) {
        let Kind::Punct(c) = tok.kind else { continue };
        let partner = match c {
            b'(' | b'[' | b'{' => {
                open.push((tok.start, c));
                continue;
            }
            b')' => b'(',
            b']' => b'[',
            b'}' => b'{',
            _ => continue,
        };
        match open.iter().rposition(|(_, o)| *o == partner) {
            Some(i) => {
                out.extend(open.drain(i + 1..).map(|(at, bracket)| Unpaired { at, bracket, opens: true }));
                open.pop();
            }
            None => out.push(Unpaired { at: tok.start, bracket: c, opens: false }),
        }
        if out.len() >= MOST_UNPAIRED {
            break;
        }
    }
    out.extend(open.into_iter().map(|(at, bracket)| Unpaired { at, bracket, opens: true }));
    out.sort_by_key(|u| u.at);
    out.truncate(MOST_UNPAIRED);
    out
}

/// The bracket next to byte `at` (the one before it first, then the one
/// after) and its partner, as byte offsets. Brackets in strings and comments
/// are text, not brackets.
pub fn bracket_pair(text: &str, syntax: Syntax, at: usize) -> Option<(usize, usize)> {
    at.checked_sub(1).and_then(|before| bracket_at(text, syntax, before)).or_else(|| bracket_at(text, syntax, at))
}

/// The bracket at byte `at` exactly, and its partner.
pub fn bracket_at(text: &str, syntax: Syntax, at: usize) -> Option<(usize, usize)> {
    let is_bracket = |c: u8| matches!(c, b'(' | b')' | b'[' | b']' | b'{' | b'}');
    // Every bracket that counts, in order.
    let all: Vec<(usize, u8)> = if matches!(syntax, Syntax::Xml | Syntax::Html | Syntax::Plain) {
        text.bytes().enumerate().filter(|(_, c)| is_bracket(*c)).collect()
    } else {
        tokenize(text, syntax)
            .iter()
            .filter_map(|t| match t.kind {
                Kind::Punct(c) if is_bracket(c) => Some((t.start, c)),
                _ => None,
            })
            .collect()
    };
    let here = all.iter().position(|(i, _)| *i == at)?;
    let (from, c) = all[here];
    let (partner, forward) = match c {
        b'(' => (b')', true),
        b'[' => (b']', true),
        b'{' => (b'}', true),
        b')' => (b'(', false),
        b']' => (b'[', false),
        _ => (b'{', false),
    };
    let mut depth = 0;
    let mut step = |(i, k): &(usize, u8)| {
        if *k == c {
            depth += 1;
        } else if *k == partner {
            depth -= 1;
        }
        (depth == 0).then_some(*i)
    };
    let to =
        if forward { all[here..].iter().find_map(&mut step) } else { all[..=here].iter().rev().find_map(&mut step) }?;
    Some((from.min(to), from.max(to)))
}

/// The name at byte `at`: every place in the file that means the same thing,
/// as byte ranges, and what it is if it is local to a function. A local is
/// followed through its own scope; any other name is matched by name, leaving
/// out the locals that share it. Comments do not count, and of a string only
/// the names Kotlin reads in it. A constructor parameter that is no property
/// is local to the initialisers of its class.
pub fn same_name(text: &str, syntax: Syntax, at: usize) -> (Vec<std::ops::Range<usize>>, Option<Local>) {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    if matches!(syntax, Syntax::Xml | Syntax::Html | Syntax::Json | Syntax::Toml | Syntax::Yaml | Syntax::Plain) {
        // No scopes to follow: whole words.
        let start =
            text[..at].rfind(|c| !is_word(c)).map_or(0, |i| i + text[i..].chars().next().map_or(1, char::len_utf8));
        let end = text[at..].find(|c| !is_word(c)).map_or(text.len(), |i| at + i);
        let word = &text[start..end];
        if word.is_empty() {
            return (Vec::new(), None);
        }
        let b = text.as_bytes();
        let whole = |i: usize| {
            let before = text[..i].chars().next_back().is_some_and(is_word);
            let after = text[i + word.len()..].chars().next().is_some_and(is_word);
            !before && !after && b.len() >= i + word.len()
        };
        let found = text.match_indices(word).map(|(i, _)| i).filter(|&i| whole(i)).map(|i| i..i + word.len());
        return (found.collect(), None);
    }
    let toks = tokenize(text, syntax);
    let touches = |r: &std::ops::Range<usize>| r.start <= at && at <= r.end;
    let mut here = toks.iter().find(|t| t.kind == Kind::Ident && touches(&(t.start..t.end))).map(|t| t.start..t.end);
    if let (None, Syntax::Kotlin) = (&here, syntax) {
        let mut names = Vec::new();
        for tok in toks.iter().filter(|t| t.kind == Kind::Str && touches(&(t.start..t.end))) {
            context::template_names(text, tok.start..tok.end, &mut names);
        }
        here = names.into_iter().find(touches);
    }
    let Some(here) = here else { return (Vec::new(), None) };
    let word = &text[here.clone()];
    if is_keyword(word, syntax) {
        return (Vec::new(), None);
    }
    if more::covers(syntax) {
        // No scopes are followed in these: the same name anywhere in the code.
        let same = toks.iter().filter(|t| t.kind == Kind::Ident && &text[t.start..t.end] == word);
        return (same.map(|t| t.start..t.end).collect(), None);
    }
    let (mut props, mut locals, mut in_strings) = (HashSet::new(), Vec::new(), Vec::new());
    colour_tokens(text, &toks, syntax, &HashSet::new(), &mut props, &mut locals, Some(&mut in_strings));
    let locals: HashMap<usize, Local> = locals.into_iter().map(|(i, l)| (toks[i].start, l)).collect();
    let idents = toks.iter().filter(|t| t.kind == Kind::Ident).map(|t| (t.start..t.end, locals.get(&t.start).copied()));
    let mut same: Vec<_> = idents.chain(in_strings).filter(|(at, _)| &text[at.clone()] == word).collect();
    if syntax == Syntax::Kotlin {
        let code = Code::new(text, syntax);
        // In `f(name = name)` only the second is the local one.
        for (at, local) in same.iter_mut() {
            if code.names_argument(at.start) {
                *local = None;
            }
        }
        for (at, local) in same.iter_mut().filter(|(_, local)| local.is_none()) {
            *local =
                code.constructor_parameter(text, at.start, word).map(|at| Local { at, kind: LocalKind::Parameter });
        }
    }
    let local = same.iter().find(|(at, _)| *at == here).and_then(|(_, local)| *local);
    let mut found: Vec<_> = same.into_iter().filter(|(_, l)| l.map(|l| l.at) == local.map(|l| l.at)).collect();
    found.sort_by_key(|(at, _)| at.start);
    let found = found.into_iter().map(|(at, _)| at).collect();
    (found, local)
}

#[path = "./highlight_more.rs"]
mod more;

#[path = "./highlight_context.rs"]
mod context;
pub use context::Code;

#[cfg(test)]
#[path = "./highlight_test.rs"]
mod highlight_test;

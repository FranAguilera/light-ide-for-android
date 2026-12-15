//! Rust, Swift, Objective-C, Dart, shell scripts, Bazel files, JSON, TOML,
//! YAML and HTML: lighter colouring than Kotlin and Java get. Comments, strings, numbers, keywords, names that
//! are called and names that start with a capital; nothing is followed
//! through scopes.

use super::{block_comment_end, is_ident, is_ident_start, Kind, Syntax, Tok};
use crate::theme::theme;
use eframe::egui::Color32;

pub(super) const RUST: &[&str] = &[
    "Self", "as", "async", "await", "bool", "break", "char", "const", "continue", "crate", "dyn", "else", "enum",
    "extern", "f32", "f64", "false", "fn", "for", "i128", "i16", "i32", "i64", "i8", "if", "impl", "in", "isize",
    "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "static", "str", "struct", "super",
    "trait", "true", "type", "u128", "u16", "u32", "u64", "u8", "union", "unsafe", "use", "usize", "where", "while",
];

pub(super) const SWIFT: &[&str] = &[
    "Any",
    "Self",
    "actor",
    "as",
    "associatedtype",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "continue",
    "convenience",
    "default",
    "defer",
    "deinit",
    "didSet",
    "do",
    "dynamic",
    "else",
    "enum",
    "extension",
    "fallthrough",
    "false",
    "fileprivate",
    "final",
    "for",
    "func",
    "get",
    "guard",
    "if",
    "import",
    "in",
    "indirect",
    "init",
    "inout",
    "internal",
    "is",
    "lazy",
    "let",
    "mutating",
    "nil",
    "nonisolated",
    "open",
    "operator",
    "override",
    "private",
    "protocol",
    "public",
    "repeat",
    "required",
    "rethrows",
    "return",
    "self",
    "set",
    "some",
    "static",
    "struct",
    "subscript",
    "super",
    "switch",
    "throw",
    "throws",
    "true",
    "try",
    "typealias",
    "unowned",
    "var",
    "weak",
    "where",
    "while",
    "willSet",
];

pub(super) const OBJC: &[&str] = &[
    "BOOL",
    "NO",
    "NULL",
    "YES",
    "auto",
    "break",
    "case",
    "char",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extern",
    "float",
    "for",
    "goto",
    "id",
    "if",
    "in",
    "inline",
    "instancetype",
    "int",
    "long",
    "nil",
    "nonatomic",
    "nullable",
    "register",
    "return",
    "self",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "super",
    "switch",
    "typedef",
    "union",
    "unsigned",
    "void",
    "volatile",
    "while",
];

pub(super) const SHELL: &[&str] = &[
    "break", "case", "continue", "declare", "do", "done", "elif", "else", "esac", "eval", "exec", "exit", "export",
    "fi", "for", "function", "if", "in", "local", "readonly", "return", "select", "set", "shift", "source", "then",
    "trap", "unset", "until", "while",
];

pub(super) const DART: &[&str] = &[
    "abstract",
    "as",
    "assert",
    "async",
    "await",
    "base",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "covariant",
    "default",
    "deferred",
    "do",
    "dynamic",
    "else",
    "enum",
    "export",
    "extends",
    "extension",
    "external",
    "factory",
    "false",
    "final",
    "finally",
    "for",
    "get",
    "hide",
    "if",
    "implements",
    "import",
    "in",
    "interface",
    "is",
    "late",
    "library",
    "mixin",
    "new",
    "null",
    "on",
    "operator",
    "part",
    "required",
    "rethrow",
    "return",
    "sealed",
    "set",
    "show",
    "static",
    "super",
    "switch",
    "sync",
    "this",
    "throw",
    "true",
    "try",
    "typedef",
    "var",
    "void",
    "when",
    "while",
    "with",
    "yield",
];

pub(super) const STARLARK: &[&str] = &[
    "False", "None", "True", "and", "break", "continue", "def", "elif", "else", "for", "if", "in", "lambda", "load",
    "not", "or", "pass", "return",
];

/// A Bazel string at `i`, in single or double quotes, one or three of them,
/// with an `r` or a `b` in front or not: where it ends.
fn starlark_string_end(text: &str, i: usize) -> Option<usize> {
    let b = text.as_bytes();
    let open = i + b[i..].iter().take(2).take_while(|c| matches!(c, b'r' | b'b')).count();
    let quote = *b.get(open).filter(|c| matches!(c, b'"' | b'\''))?;
    if b.get(open + 1) != Some(&quote) || b.get(open + 2) != Some(&quote) {
        return Some(line_string_end(b, open, false));
    }
    let mut j = open + 3;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 1,
            _ if b[j..].starts_with(&[quote; 3]) => return Some(j + 3),
            _ => {}
        }
        j += 1;
    }
    Some(b.len())
}

/// The end of a Dart string at `i`: `'…'`, `"…"`, three of either quote, with
/// an `r` in front or not. A `${ … }` in it is stepped over, quotes and all.
fn dart_string_end(b: &[u8], i: usize) -> usize {
    let raw = b[i] == b'r';
    let open = i + usize::from(raw);
    let quote = b[open];
    let long = b[open..].starts_with(&[quote; 3]);
    let mut j = open + if long { 3 } else { 1 };
    let mut depth = 0;
    while j < b.len() {
        match b[j] {
            b'\\' if !raw => j += 1,
            b'$' if !raw && b.get(j + 1) == Some(&b'{') => {
                depth += 1;
                j += 1;
            }
            b'{' if depth > 0 => depth += 1,
            b'}' if depth > 0 => depth -= 1,
            b'\'' | b'"' if depth > 0 => j = dart_string_end(b, j) - 1,
            b'\n' if !long && depth == 0 => return j,
            c if c == quote && depth == 0 && (!long || b[j..].starts_with(&[quote; 3])) => {
                return j + if long { 3 } else { 1 };
            }
            _ => {}
        }
        j += 1;
    }
    b.len()
}

/// Whether the language is one of those coloured here, HTML aside.
pub(super) fn covers(syntax: Syntax) -> bool {
    matches!(
        syntax,
        Syntax::Rust
            | Syntax::Swift
            | Syntax::ObjC
            | Syntax::Shell
            | Syntax::Starlark
            | Syntax::Json
            | Syntax::Toml
            | Syntax::Dart
            | Syntax::Yaml
    )
}

pub(super) fn keywords(syntax: Syntax) -> &'static [&'static str] {
    match syntax {
        Syntax::Rust => RUST,
        Syntax::Swift => SWIFT,
        Syntax::ObjC => OBJC,
        Syntax::Shell => SHELL,
        Syntax::Starlark => STARLARK,
        Syntax::Json => &["false", "null", "true"],
        Syntax::Toml => &["false", "true"],
        Syntax::Dart => DART,
        Syntax::Yaml => &["false", "null", "true"],
        _ => &[],
    }
}

/// The end of a string that starts at `start` with the quote `b[start]` and
/// may run over lines. A backslash steps over what follows it when `escapes`.
fn long_string_end(b: &[u8], start: usize, escapes: bool) -> usize {
    let (quote, n) = (b[start], b.len());
    let mut j = start + 1;
    while j < n && b[j] != quote {
        j += if escapes && b[j] == b'\\' { 2 } else { 1 };
    }
    (j + 1).min(n)
}

/// The end of a one-line string. In Swift a `\( … )` in it is stepped over
/// whole, quotes inside it included.
fn line_string_end(b: &[u8], start: usize, swift: bool) -> usize {
    let (quote, n) = (b[start], b.len());
    let mut j = start + 1;
    let mut depth = 0;
    while j < n && b[j] != b'\n' {
        match b[j] {
            b'\\' if swift && b.get(j + 1) == Some(&b'(') => {
                depth += 1;
                j += 1;
            }
            b'\\' if b.get(j + 1).is_some_and(|c| *c != b'\n') => j += 1,
            b'(' if depth > 0 => depth += 1,
            b')' if depth > 0 => depth -= 1,
            c if c == quote && depth == 0 => return j + 1,
            _ => {}
        }
        j += 1;
    }
    j.min(n)
}

/// A Rust raw string at `i` (`r"…"`, `r#"…"#`, with `b` in front or not):
/// where it ends.
fn raw_string_end(text: &str, i: usize) -> Option<usize> {
    let b = text.as_bytes();
    let mut j = i;
    if b.get(j) == Some(&b'b') {
        j += 1;
    }
    if b.get(j) != Some(&b'r') {
        return None;
    }
    j += 1;
    let hashes = b[j..].iter().take_while(|c| **c == b'#').count();
    j += hashes;
    if b.get(j) != Some(&b'"') {
        return None;
    }
    let close = format!("\"{}", "#".repeat(hashes));
    Some(text[j + 1..].find(&close).map_or(b.len(), |p| j + 1 + p + close.len()))
}

/// The body of a here-document whose `<<` is at `i`: from the end of that
/// line to the end of the line that holds only the word after `<<`.
fn heredoc(text: &str, i: usize) -> Option<(usize, usize)> {
    let b = text.as_bytes();
    let mut j = i + 2;
    if b.get(j) == Some(&b'-') {
        j += 1;
    }
    while b.get(j) == Some(&b' ') {
        j += 1;
    }
    let quoted = matches!(b.get(j), Some(b'"' | b'\''));
    if quoted {
        j += 1;
    }
    let from = j;
    while j < b.len() && is_ident(b[j]) {
        j += 1;
    }
    let word = &text[from..j];
    // `<<<` is a here-string, and `1 << 2` arithmetic.
    if word.is_empty() || word.as_bytes()[0].is_ascii_digit() {
        return None;
    }
    let body = text[j..].find('\n').map(|p| j + p + 1)?;
    let mut at = body;
    for line in text[body..].split_inclusive('\n') {
        if line.trim() == word {
            return Some((body, at + line.trim_end_matches('\n').len()));
        }
        at += line.len();
    }
    Some((body, b.len()))
}

/// The tokens of Rust, Swift, Objective-C or shell source.
pub(super) fn lex(text: &str, syntax: Syntax) -> Vec<Tok> {
    let b = text.as_bytes();
    let n = b.len();
    let (rust, swift, objc, shell) =
        (syntax == Syntax::Rust, syntax == Syntax::Swift, syntax == Syntax::ObjC, syntax == Syntax::Shell);
    let (starlark, toml) = (syntax == Syntax::Starlark, syntax == Syntax::Toml);
    let (dart, yaml) = (syntax == Syntax::Dart, syntax == Syntax::Yaml);
    // How many brackets of TOML values are open here.
    let mut nested = 0usize;
    let mut toks: Vec<Tok> = Vec::new();
    // A here-document announced on this line: its body starts on the next.
    let mut doc: Option<(usize, usize)> = None;
    let mut i = 0;
    while i < n {
        let c = b[i];
        let at = |k: usize| b.get(i + k).copied().unwrap_or(0);
        let word_end = |from: usize| (from..n).find(|&j| !is_ident(b[j])).unwrap_or(n);
        let (kind, end) = if c == b'\n' {
            if let Some((from, to)) = doc.take().filter(|(from, _)| *from == i + 1) {
                toks.push(Tok { kind: Kind::Newline, start: i, end: i + 1 });
                if to > from {
                    toks.push(Tok { kind: Kind::Str, start: from, end: to });
                }
                i = to.max(i + 1);
                continue;
            }
            (Kind::Newline, i + 1)
        } else if c.is_ascii_whitespace() {
            i += 1;
            continue;
        } else if shell {
            let boundary = i == 0 || b[i - 1].is_ascii_whitespace() || matches!(b[i - 1], b';' | b'(' | b')');
            if c == b'#' && boundary {
                (Kind::Comment, text[i..].find('\n').map_or(n, |p| i + p))
            } else if c == b'\'' {
                (Kind::Str, long_string_end(b, i, false))
            } else if c == b'"' {
                (Kind::Str, long_string_end(b, i, true))
            } else if c == b'\\' && i + 1 < n && b[i + 1] != b'\n' {
                // An escaped quote or hash opens nothing.
                let next = text[i + 1..].chars().next().map_or(1, char::len_utf8);
                (Kind::Punct(c), i + 1 + next)
            } else if c == b'$' && at(1) == b'{' {
                (Kind::Annot, text[i..].find(['}', '\n']).map_or(n, |p| i + p + 1))
            } else if c == b'$' && (is_ident(at(1)) || matches!(at(1), b'@' | b'#' | b'?' | b'*' | b'!' | b'$')) {
                let name = word_end(i + 1);
                (Kind::Annot, if name > i + 1 { name } else { i + 2 })
            } else if c == b'<' && at(1) == b'<' && at(2) != b'<' && (i == 0 || b[i - 1] != b'<') {
                if doc.is_none() {
                    doc = heredoc(text, i);
                }
                (Kind::Punct(c), i + 1)
            } else if c.is_ascii_digit() {
                (Kind::Num, word_end(i))
            } else if is_ident_start(c) {
                (Kind::Ident, word_end(i))
            } else {
                (Kind::Punct(c), i + 1)
            }
        } else if yaml && c == b'#' && (i == 0 || b[i - 1].is_ascii_whitespace()) {
            (Kind::Comment, text[i..].find('\n').map_or(n, |p| i + p))
        } else if yaml && matches!(c, b'"' | b'\'') {
            (Kind::Str, line_string_end(b, i, false))
        } else if yaml && (is_ident(c) || (c == b'-' && is_ident(at(1)))) {
            // A key or a plain value: `flutter_test`, `sdk`, `^1.2.3`.
            let end = (i..n).find(|&j| !is_ident(b[j]) && !matches!(b[j], b'-' | b'.' | b'/')).unwrap_or(n);
            let number = c.is_ascii_digit() && text[i..end].bytes().all(|d| d.is_ascii_digit() || d == b'.');
            (if number { Kind::Num } else { Kind::Ident }, end)
        } else if dart && (matches!(c, b'\'' | b'"') || (c == b'r' && matches!(at(1), b'\'' | b'"'))) {
            (Kind::Str, dart_string_end(b, i))
        } else if toml && c == b'[' && nested == 0 && matches!(toks.last().map(|t| t.kind), None | Some(Kind::Newline))
        {
            // `[versions]`: a section.
            (Kind::Annot, text[i..].find(['\n', '#']).map_or(n, |p| i + p))
        } else if toml && (is_ident(c) || c == b'-') {
            let end = (i..n).find(|&j| !is_ident(b[j]) && b[j] != b'-').unwrap_or(n);
            (if c.is_ascii_digit() { Kind::Num } else { Kind::Ident }, end)
        } else if toml && c == b'\'' && !b[i..].starts_with(b"'''") {
            let end = text[i + 1..].find(['\'', '\n']).map_or(n, |p| i + 1 + p);
            (Kind::Str, end + usize::from(b.get(end) == Some(&b'\'')))
        } else if (starlark || toml) && c == b'#' {
            (Kind::Comment, text[i..].find('\n').map_or(n, |p| i + p))
        } else if let Some(end) = (starlark || toml).then(|| starlark_string_end(text, i)).flatten() {
            (Kind::Str, end)
        } else if !starlark && !toml && c == b'/' && at(1) == b'/' {
            (Kind::Comment, text[i..].find('\n').map_or(n, |p| i + p))
        } else if !starlark && !toml && c == b'/' && at(1) == b'*' {
            (Kind::Comment, block_comment_end(text, i, rust || swift || dart))
        } else if rust && matches!(c, b'r' | b'b') && raw_string_end(text, i).is_some() {
            (Kind::Str, raw_string_end(text, i).unwrap_or(n))
        } else if rust && c == b'b' && matches!(at(1), b'"' | b'\'') {
            (Kind::Str, if at(1) == b'"' { long_string_end(b, i + 1, true) } else { line_string_end(b, i + 1, false) })
        } else if rust && c == b'"' {
            (Kind::Str, long_string_end(b, i, true))
        } else if rust && c == b'\'' {
            // `'a'` and `'\n'` are characters; `'a` alone is a lifetime.
            let one = text[i + 1..].chars().next().map_or(0, char::len_utf8);
            if at(1) == b'\\' {
                (Kind::Str, line_string_end(b, i, false))
            } else if one > 0 && b.get(i + 1 + one) == Some(&b'\'') {
                (Kind::Str, i + 2 + one)
            } else if is_ident_start(at(1)) {
                (Kind::Annot, word_end(i + 1))
            } else {
                (Kind::Punct(c), i + 1)
            }
        } else if rust && c == b'#' && (at(1) == b'[' || (at(1) == b'!' && at(2) == b'[')) {
            // An attribute, to the bracket that closes it.
            let mut depth = 0;
            let mut j = i;
            while j < n {
                match b[j] {
                    b'[' => depth += 1,
                    b']' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    b'"' => j = long_string_end(b, j, true) - 1,
                    _ => {}
                }
                j += 1;
            }
            (Kind::Annot, (j + 1).min(n))
        } else if swift && text[i..].starts_with("\"\"\"") {
            (Kind::Str, text[i + 3..].find("\"\"\"").map_or(n, |p| i + 3 + p + 3))
        } else if objc && c == b'@' && at(1) == b'"' {
            (Kind::Str, line_string_end(b, i + 1, false))
        } else if c == b'"' || (objc && c == b'\'') {
            (Kind::Str, line_string_end(b, i, swift))
        } else if objc && c == b'<' && preprocessor_include(text, &toks) {
            // `#import <UIKit/UIKit.h>`.
            (Kind::Str, text[i..].find(['>', '\n']).map_or(n, |p| i + p + 1))
        } else if ((swift || objc) && matches!(c, b'@' | b'#') || (dart && c == b'@')) && is_ident_start(at(1)) {
            (Kind::Annot, word_end(i + 1))
        } else if c.is_ascii_digit() {
            let mut j = i + 1;
            while j < n && (is_ident(b[j]) || (b[j] == b'.' && b.get(j + 1).is_some_and(u8::is_ascii_digit))) {
                j += 1;
            }
            (Kind::Num, j)
        } else if is_ident_start(c) {
            (Kind::Ident, word_end(i))
        } else {
            (Kind::Punct(c), i + 1)
        };
        if toml {
            match kind {
                Kind::Punct(b'[' | b'{') => nested += 1,
                Kind::Punct(b']' | b'}') => nested = nested.saturating_sub(1),
                _ => {}
            }
        }
        // Never inside a character, whatever an escape stepped over.
        let end = (end.max(i + 1)..=n).find(|&e| text.is_char_boundary(e)).unwrap_or(n);
        toks.push(Tok { kind, start: i, end });
        i = end;
    }
    toks
}

/// Whether the token before is `#import` or `#include`.
fn preprocessor_include(text: &str, toks: &[Tok]) -> bool {
    toks.last().is_some_and(|t| t.kind == Kind::Annot && matches!(&text[t.start..t.end], "#import" | "#include"))
}

/// One colour per token; `None` is plain text.
pub(super) fn colour(text: &str, toks: &[Tok], syntax: Syntax) -> Vec<Option<Color32>> {
    let b = text.as_bytes();
    let words = keywords(syntax);
    let (rust, objc, shell) = (syntax == Syntax::Rust, syntax == Syntax::ObjC, syntax == Syntax::Shell);
    let punct = |t: Option<&Tok>, c: u8| t.is_some_and(|t| t.kind == Kind::Punct(c));
    let mut out = Vec::with_capacity(toks.len());
    // How many round brackets are open here.
    let mut paren = 0i32;
    for (i, tok) in toks.iter().enumerate() {
        match tok.kind {
            Kind::Punct(b'(') => paren += 1,
            Kind::Punct(b')') => paren -= 1,
            _ => {}
        }
        let prev = i.checked_sub(1).map(|p| &toks[p]);
        let next = toks.get(i + 1);
        let word = &text[tok.start..tok.end];
        let colour = match tok.kind {
            Kind::Comment => Some(theme().comment),
            // `dependencies:` and `flutter:`.
            Kind::Ident | Kind::Str if syntax == Syntax::Yaml && punct(next, b':') => Some(theme().property),
            Kind::Ident | Kind::Str if syntax == Syntax::Yaml => {
                if keywords(syntax).contains(&word) {
                    Some(theme().keyword)
                } else if tok.kind == Kind::Str {
                    Some(theme().string)
                } else {
                    None
                }
            }
            // `core`, `version.ref` and `"a b"` before an `=`.
            Kind::Ident | Kind::Num | Kind::Str
                if syntax == Syntax::Toml && (punct(next, b'=') || (tok.kind != Kind::Num && punct(next, b'.'))) =>
            {
                Some(theme().property)
            }
            // A key, beside its value.
            Kind::Str
                if syntax == Syntax::Json && {
                    let after = toks[i + 1..].iter().find(|t| t.kind != Kind::Newline);
                    punct(after, b':')
                } =>
            {
                Some(theme().property)
            }
            Kind::Str => Some(theme().string),
            Kind::Num => Some(theme().number),
            // `$HOME` is a value, `@interface` a keyword, `#[derive]` and `@objc` annotations.
            Kind::Annot if shell => Some(theme().property),
            Kind::Annot if objc && word.starts_with('@') => Some(theme().keyword),
            Kind::Annot | Kind::Label => Some(theme().annotation),
            Kind::Newline | Kind::Punct(_) => None,
            Kind::Ident => {
                let member = punct(prev, b'.') && !shell;
                let first = word.as_bytes()[0];
                let upper = first.is_ascii_uppercase();
                let constant = upper
                    && word.len() > 1
                    && word.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_');
                let declared = prev.is_some_and(|t| {
                    t.kind == Kind::Ident && matches!(&text[t.start..t.end], "fn" | "func" | "function" | "def")
                });
                let called = punct(next, b'(') && next.is_some_and(|t| t.start == tok.end || !shell);
                // `println!(…)`, but not `a != b`.
                let macro_call = rust && b.get(tok.end) == Some(&b'!') && b.get(tok.end + 1) != Some(&b'=');
                // `name=value` where a shell statement starts.
                let assigned = shell
                    && b.get(tok.end) == Some(&b'=')
                    && prev.is_none_or(|t| {
                        matches!(t.kind, Kind::Newline | Kind::Punct(b';'))
                            || matches!(&text[t.start..t.end], "export" | "local" | "readonly" | "declare")
                    });
                // `name = "app"` in a Bazel rule, but not `a == b`.
                let argument = syntax == Syntax::Starlark
                    && paren > 0
                    && next.is_some_and(|t| t.kind == Kind::Punct(b'=') && b.get(t.end) != Some(&b'='));
                if argument {
                    Some(theme().named_argument)
                } else if !member && words.binary_search(&word).is_ok() {
                    Some(theme().keyword)
                } else if declared {
                    Some(theme().function)
                } else if assigned || constant {
                    Some(theme().property)
                } else if upper {
                    Some(theme().type_name)
                } else if called || macro_call {
                    Some(theme().function)
                } else if member {
                    Some(theme().property)
                } else {
                    None
                }
            }
        };
        out.push(colour);
    }
    out
}

/// Whether a tag is one whose content is not markup: a script or a style
/// sheet. `tag` is the tag as written, with its `<`.
pub(super) fn raw_text_tag(tag: &str) -> Option<&'static str> {
    let name = tag.trim_start_matches('<');
    ["script", "style"].into_iter().find(|raw| name.eq_ignore_ascii_case(raw))
}

/// Where the content of a `<script>` or `<style>` that starts at `from`
/// ends: at its closing tag, in any case.
pub(super) fn raw_text_end(text: &str, from: usize, name: &str) -> usize {
    let b = text.as_bytes();
    let close = name.len() + 2;
    (from..b.len().saturating_sub(close - 1))
        .find(|&i| {
            b[i] == b'<'
                && b[i + 1] == b'/'
                && text.is_char_boundary(i + close)
                && text[i + 2..i + close].eq_ignore_ascii_case(name)
        })
        .unwrap_or(b.len())
}

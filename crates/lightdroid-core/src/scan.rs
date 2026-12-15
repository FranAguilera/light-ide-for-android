//! Declarations and usages in Rust, Swift, Objective-C and Dart sources, read from
//! their tokens with no grammar behind it. It is lighter than what Kotlin and
//! Java get: enough to go to a type or a function by name and to list where
//! a name is used. Like there, nothing is resolved; everything is matched by
//! simple name.

use crate::extract::{FileIndex, Ref, RefKind, Symbol};
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Language {
    Rust,
    Swift,
    ObjC,
    /// Flutter's language.
    Dart,
}

impl Language {
    /// Objective-C headers are left out: most `.h` files in an Android
    /// repository are C or C++.
    pub fn from_path(path: &std::path::Path) -> Option<Language> {
        match path.extension()?.to_str()? {
            "rs" => Some(Language::Rust),
            "swift" => Some(Language::Swift),
            "m" | "mm" => Some(Language::ObjC),
            "dart" => Some(Language::Dart),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum T {
    Ident,
    /// `@interface`, `@end`: Objective-C's own words.
    At,
    Punct(u8),
}

#[derive(Clone, Copy, Debug)]
struct Tok {
    t: T,
    start: usize,
    end: usize,
    /// Nothing but white space before it on its line.
    first: bool,
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

/// The end of a string that opens at `start`. `lines`: it may run over
/// lines. `swift`: a `\( … )` in it is stepped over, quotes and all.
fn string_end(b: &[u8], start: usize, lines: bool, swift: bool) -> usize {
    let (quote, n) = (b[start], b.len());
    let mut j = start + 1;
    let mut depth = 0;
    while j < n && (lines || b[j] != b'\n') {
        match b[j] {
            b'\\' if swift && b.get(j + 1) == Some(&b'(') => {
                depth += 1;
                j += 1;
            }
            b'\\' => j += 1,
            b'(' if depth > 0 => depth += 1,
            b')' if depth > 0 => depth -= 1,
            c if c == quote && depth == 0 => return j + 1,
            _ => {}
        }
        j += 1;
    }
    j.min(n)
}

/// The end of a Dart string at `i`: `'…'`, `"…"`, three of either quote,
/// with an `r` in front or not. A `${ … }` in it is stepped over, quotes and
/// all.
fn dart_string_end(b: &[u8], i: usize) -> usize {
    let raw = b[i] == b'r';
    let open = i + usize::from(raw);
    let quote = b[open];
    let long = b[open..].starts_with(&[quote; 3]);
    let n = b.len();
    let mut j = open + if long { 3 } else { 1 };
    let mut depth = 0;
    while j < n {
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
    n
}

fn find(b: &[u8], from: usize, what: &[u8]) -> Option<usize> {
    b.get(from..)?.windows(what.len()).position(|w| w == what).map(|p| from + p)
}

fn block_comment_end(b: &[u8], start: usize, nests: bool) -> usize {
    let (mut depth, mut j) = (1, start + 2);
    while j + 1 < b.len() {
        if b[j] == b'*' && b[j + 1] == b'/' {
            depth -= 1;
            j += 2;
            if depth == 0 {
                return j;
            }
        } else if nests && b[j] == b'/' && b[j + 1] == b'*' {
            depth += 1;
            j += 2;
        } else {
            j += 1;
        }
    }
    b.len()
}

/// The names and the punctuation of the source. Comments, strings, numbers
/// and attributes are stepped over.
fn lex(b: &[u8], lang: Language) -> Vec<Tok> {
    let n = b.len();
    let (rust, swift, objc) = (lang == Language::Rust, lang == Language::Swift, lang == Language::ObjC);
    let dart = lang == Language::Dart;
    let mut toks = Vec::new();
    let mut first = true;
    let mut i = 0;
    while i < n {
        let c = b[i];
        let at = |k: usize| b.get(i + k).copied().unwrap_or(0);
        let word_end = |from: usize| (from..n).find(|&j| !is_ident(b[j])).unwrap_or(n);
        if c == b'\n' {
            first = true;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // What is stepped over, to where.
        let skip = if c == b'/' && at(1) == b'/' {
            Some(find(b, i, b"\n").unwrap_or(n))
        } else if c == b'/' && at(1) == b'*' {
            Some(block_comment_end(b, i, !objc))
        } else if objc && c == b'#' && first {
            // A preprocessor line, with the lines a backslash joins to it.
            let mut j = i;
            let end = loop {
                j = find(b, j, b"\n").unwrap_or(n);
                if j >= n || b[j - 1] != b'\\' {
                    break j;
                }
                j += 1;
            };
            Some(end)
        } else if rust && c == b'#' && (at(1) == b'[' || (at(1) == b'!' && at(2) == b'[')) {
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
                    b'"' => j = string_end(b, j, true, false) - 1,
                    _ => {}
                }
                j += 1;
            }
            Some((j + 1).min(n))
        } else if rust && matches!(c, b'r' | b'b') && raw_string_end(b, i).is_some() {
            raw_string_end(b, i)
        } else if rust && c == b'b' && matches!(at(1), b'"' | b'\'') {
            Some(string_end(b, i + 1, at(1) == b'"', false))
        } else if rust && c == b'\'' {
            // `'a'` and `'\n'` are characters; `'a` alone is a lifetime.
            let one = match at(1) {
                0..=0x7f => 1,
                0x80..=0xdf => 2,
                0xe0..=0xef => 3,
                _ => 4,
            };
            if at(1) == b'\\' {
                Some(string_end(b, i, false, false))
            } else if b.get(i + 1 + one) == Some(&b'\'') {
                Some(i + 2 + one)
            } else if is_ident_start(at(1)) {
                Some(word_end(i + 1))
            } else {
                None
            }
        } else if dart && (matches!(c, b'\'' | b'"') || (c == b'r' && matches!(at(1), b'\'' | b'"'))) {
            Some(dart_string_end(b, i))
        } else if swift && b[i..].starts_with(b"\"\"\"") {
            Some(find(b, i + 3, b"\"\"\"").map_or(n, |p| p + 3))
        } else if objc && c == b'@' && at(1) == b'"' {
            Some(string_end(b, i + 1, false, false))
        } else if c == b'"' || (objc && c == b'\'') {
            Some(string_end(b, i, rust, swift))
        } else if ((swift && c == b'#') || ((swift || dart) && c == b'@')) && is_ident_start(at(1)) {
            // `@available(iOS 13, *)`, `#selector(…)` stay; only the word goes,
            // and for an attribute what it has in brackets.
            let mut j = word_end(i + 1);
            if c == b'@' && b.get(j) == Some(&b'(') {
                let mut depth = 0;
                while j < n {
                    match b[j] {
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        b'\n' => break,
                        _ => {}
                    }
                    j += 1;
                }
                j = (j + 1).min(n);
            }
            Some(j)
        } else if c.is_ascii_digit() {
            let mut j = i + 1;
            while j < n && (is_ident(b[j]) || (b[j] == b'.' && b.get(j + 1).is_some_and(u8::is_ascii_digit))) {
                j += 1;
            }
            Some(j)
        } else {
            None
        };
        if let Some(end) = skip {
            first = false;
            i = end.max(i + 1);
            continue;
        }
        let (t, end) = if objc && c == b'@' && is_ident_start(at(1)) {
            (T::At, word_end(i + 1))
        } else if is_ident_start(c) {
            (T::Ident, word_end(i))
        } else {
            (T::Punct(c), i + 1)
        };
        toks.push(Tok { t, start: i, end, first });
        first = false;
        i = end;
    }
    toks
}

/// A Rust raw string at `i` (`r"…"`, `r#"…"#`, with `b` in front or not):
/// where it ends.
fn raw_string_end(b: &[u8], i: usize) -> Option<usize> {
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
    let mut close = vec![b'"'];
    close.resize(hashes + 1, b'#');
    Some(find(b, j + 1, &close).map_or(b.len(), |p| p + close.len()))
}

/// Words that are never a name to look up.
fn reserved(lang: Language) -> &'static [&'static str] {
    match lang {
        Language::Rust => &[
            "Err", "None", "Ok", "Self", "Some", "as", "async", "await", "break", "const", "continue", "crate", "dyn",
            "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move",
            "mut", "pub", "ref", "return", "self", "static", "struct", "super", "trait", "true", "type", "union",
            "unsafe", "use", "where", "while",
        ],
        Language::Swift => &[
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
            "default",
            "defer",
            "deinit",
            "do",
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
            "init",
            "inout",
            "internal",
            "is",
            "let",
            "nil",
            "open",
            "override",
            "private",
            "protocol",
            "public",
            "repeat",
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
            "var",
            "where",
            "while",
        ],
        Language::ObjC => &[
            "BOOL",
            "NO",
            "NULL",
            "YES",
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
            "instancetype",
            "int",
            "long",
            "nil",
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
        ],
        Language::Dart => &[
            "abstract",
            "as",
            "assert",
            "async",
            "await",
            "base",
            "bool",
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
            "double",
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
            "int",
            "interface",
            "is",
            "late",
            "library",
            "mixin",
            "new",
            "null",
            "num",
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
        ],
    }
}

/// What may stand before a Dart field's name besides its type.
const DART_MODIFIERS: &[&str] = &["const", "covariant", "external", "final", "late", "static", "var"];

enum Scope {
    /// The body of a type, an extension or a module: what is declared in it
    /// belongs to the name, which may be empty.
    Type(String),
    /// Code: nothing declared in it is indexed.
    Code,
}

struct Scan<'a> {
    b: &'a [u8],
    lang: Language,
    toks: Vec<Tok>,
    line_starts: Vec<usize>,
    out: FileIndex,
    scopes: Vec<Scope>,
    /// What the next `{` opens, when a declaration said so.
    pending: Option<Scope>,
    /// Tokens that are the name of a declaration: not usages.
    declared: HashSet<usize>,
    /// The Objective-C class or protocol between `@interface` and `@end`.
    objc: Option<String>,
}

impl<'a> Scan<'a> {
    fn text(&self, i: usize) -> &'a str {
        let t = &self.toks[i];
        std::str::from_utf8(&self.b[t.start..t.end]).unwrap_or("")
    }

    fn is(&self, i: usize, c: u8) -> bool {
        self.toks.get(i).is_some_and(|t| t.t == T::Punct(c))
    }

    fn ident(&self, i: usize) -> Option<&'a str> {
        self.toks.get(i).filter(|t| t.t == T::Ident).map(|_| self.text(i)).filter(|w| !w.is_empty())
    }

    fn position(&self, at: usize) -> (u32, u32) {
        let line = self.line_starts.partition_point(|s| *s <= at) - 1;
        (line as u32 + 1, (at - self.line_starts[line]) as u32 + 1)
    }

    fn line_of(&self, at: usize) -> String {
        let start = self.b[..at].iter().rposition(|&c| c == b'\n').map_or(0, |p| p + 1);
        let end = self.b[at..].iter().position(|&c| c == b'\n').map_or(self.b.len(), |p| at + p);
        let line = String::from_utf8_lossy(&self.b[start..end]);
        let line = line.trim();
        let mut cut = line.len().min(200);
        while !line.is_char_boundary(cut) {
            cut -= 1;
        }
        line[..cut].to_string()
    }

    fn container(&self) -> String {
        let mut names: Vec<&str> = self.objc.as_deref().into_iter().collect();
        names.extend(self.scopes.iter().filter_map(|s| match s {
            Scope::Type(name) if !name.is_empty() => Some(name.as_str()),
            _ => None,
        }));
        names.join(".")
    }

    /// Whether what is declared here is worth a place in the index: not
    /// inside the code of a function.
    fn outside_code(&self) -> bool {
        self.scopes.iter().all(|s| matches!(s, Scope::Type(_)))
    }

    fn symbol(&mut self, i: usize, kind: &'static str, supers: Vec<String>) {
        let name = self.text(i);
        if name.is_empty() || name == "_" {
            return;
        }
        let at = self.toks[i].start;
        let (line, col) = self.position(at);
        self.declared.insert(i);
        self.out.symbols.push(Symbol {
            name: name.to_string(),
            kind,
            line,
            col,
            container: self.container(),
            signature: self.line_of(at),
            supers,
        });
    }

    fn reference(&mut self, i: usize, kind: RefKind) {
        let name = self.text(i);
        if name.is_empty() {
            return;
        }
        let (line, col) = self.position(self.toks[i].start);
        self.out.refs.push(Ref { name: name.to_string(), kind, line, col });
    }

    /// The token after the bracket that closes the one at `open`.
    fn after_group(&self, open: usize) -> usize {
        let T::Punct(o) = self.toks[open].t else { return open + 1 };
        let c = match o {
            b'(' => b')',
            b'[' => b']',
            b'<' => b'>',
            _ => b'}',
        };
        let mut depth = 0;
        for (j, t) in self.toks.iter().enumerate().skip(open) {
            if t.t == T::Punct(o) {
                depth += 1;
            } else if t.t == T::Punct(c) {
                depth -= 1;
                if depth == 0 {
                    return j + 1;
                }
            } else if matches!(t.t, T::Punct(b'{' | b';')) && o == b'<' {
                // A `<` that was a comparison after all.
                return open + 1;
            }
        }
        self.toks.len()
    }

    /// The types named after a `:` at `i`, up to the body: `: A, B.C<D> {`.
    fn supers(&self, mut i: usize) -> Vec<String> {
        let mut out = Vec::new();
        if !self.is(i, b':') {
            return out;
        }
        i += 1;
        let mut last: Option<&str> = None;
        while let Some(t) = self.toks.get(i) {
            match t.t {
                T::Ident if matches!(self.text(i), "where" | "for") => break,
                T::Ident => last = Some(self.text(i)),
                T::Punct(b'<') => {
                    i = self.after_group(i);
                    continue;
                }
                T::Punct(b',' | b'+' | b'&') => out.extend(last.take().map(str::to_string)),
                T::Punct(b'.' | b':' | b'?') => {}
                _ => break,
            }
            i += 1;
        }
        out.extend(last.map(str::to_string));
        out.retain(|s| !reserved(self.lang).contains(&s.as_str()));
        out
    }

    /// The types a Dart class names after its own name, up to its body:
    /// `extends A with B implements C, D`.
    fn dart_supers(&self, mut i: usize) -> Vec<String> {
        let mut out = Vec::new();
        while let Some(t) = self.toks.get(i) {
            match t.t {
                T::Punct(b'{' | b';') => break,
                T::Punct(b'<' | b'(') => {
                    i = self.after_group(i);
                    continue;
                }
                // `prefix.Type`: the last name is the type.
                T::Ident if self.is(i + 1, b'.') => {}
                T::Ident if !reserved(self.lang).contains(&self.text(i)) => out.push(self.text(i).to_string()),
                _ => {}
            }
            i += 1;
        }
        out
    }

    /// The `{` or `=>` that a Dart function's body starts with, after the
    /// bracket that closes its parameters at `open`, if that is what follows.
    fn dart_body(&self, open: usize) -> Option<usize> {
        let mut j = self.after_group(open);
        // `async`, `async*`, `sync*`.
        while self.ident(j).is_some_and(|w| matches!(w, "async" | "sync")) || self.is(j, b'*') {
            j += 1;
        }
        let arrow = self.is(j, b'=') && self.is(j + 1, b'>') && self.toks[j].end == self.toks[j + 1].start;
        // `: super(x)` of a constructor, `;` of what has no body here.
        (arrow || self.is(j, b'{') || self.is(j, b':') || self.is(j, b';')).then_some(j)
    }

    /// What a Dart word at `i` declares. Returns where to go on when it
    /// read further, as through a `typedef`.
    fn dart_declaration(&mut self, i: usize, paren: i32) -> Option<usize> {
        let word = self.text(i);
        let outside = self.outside_code() && paren == 0;
        let not_reserved = |w: &&str| !reserved(Language::Dart).contains(w);
        let name = self.ident(i + 1).filter(not_reserved);
        let prev = i.checked_sub(1).map(|p| self.toks[p]);
        match word {
            "class" | "mixin" | "enum" if name.is_some() => {
                let mut after = i + 2;
                if self.is(after, b'<') {
                    after = self.after_group(after);
                }
                let kind = if word == "enum" { "enum" } else { "class" };
                if outside {
                    let supers = self.dart_supers(after);
                    self.symbol(i + 1, kind, supers);
                }
                self.pending = Some(Scope::Type(name.unwrap_or("").to_string()));
            }
            // `extension type Id(int value)` is a type; `extension Names on
            // String` adds to `String`.
            "extension" => {
                let (named, on) = match self.ident(i + 1) {
                    Some("type") => (Some(i + 2), None),
                    Some("on") => (None, Some(i + 2)),
                    Some(_) => (Some(i + 1), (i + 2..self.toks.len()).find(|&k| self.ident(k) == Some("on"))),
                    None => (None, None),
                };
                let named = named.filter(|k| self.ident(*k).is_some_and(|w| not_reserved(&w)));
                if let (Some(at), true) = (named, outside) {
                    self.symbol(at, "class", Vec::new());
                }
                let owner = on.and_then(|k| self.ident(k + 1)).or(named.map(|k| self.text(k)));
                self.pending = Some(Scope::Type(owner.unwrap_or("").to_string()));
            }
            "typedef" if outside => {
                let end = (i..self.toks.len()).find(|&k| self.is(k, b';')).unwrap_or(self.toks.len());
                let at = if self.is(i + 2, b'=') || self.is(i + 2, b'<') {
                    Some(i + 1)
                } else {
                    (i + 1..self.toks.len()).find(|&k| self.is(k, b'(') || self.is(k, b';')).map(|k| k - 1)
                };
                if let Some(at) = at.filter(|k| self.ident(*k).is_some_and(|w| not_reserved(&w))) {
                    self.symbol(at, "typealias", Vec::new());
                }
                // What it is made of is only used.
                for k in i + 1..end {
                    if self.toks[k].t == T::Ident {
                        self.usage(k, 0);
                    }
                }
                return Some(end);
            }
            // `int get size =>` and `set size(int v) {`.
            "get" | "set" if name.is_some() && !self.is(i + 2, b'.') => {
                if outside {
                    self.symbol(i + 1, if word == "get" { "property" } else { "fun" }, Vec::new());
                } else {
                    self.declared.insert(i + 1);
                }
                self.pending = Some(Scope::Code);
            }
            _ if not_reserved(&word) && !self.declared.contains(&i) => {
                let mut open = i + 1;
                if self.is(open, b'<') {
                    open = self.after_group(open);
                }
                let class = match self.scopes.last() {
                    Some(Scope::Type(name)) => name.as_str(),
                    _ => "",
                };
                // `Name.named(…)` and `factory Name.empty()`: the class's own name.
                if word == class && self.is(i + 1, b'.') && self.ident(i + 2).is_some() && outside {
                    self.declared.insert(i);
                    return None;
                }
                // What a declaration may follow: its type, or nothing.
                let typed = prev.is_some_and(|p| match p.t {
                    T::Ident => {
                        let w = std::str::from_utf8(&self.b[p.start..p.end]).unwrap_or("");
                        not_reserved(&w)
                            || matches!(w, "void" | "dynamic" | "int" | "double" | "bool" | "num")
                            || DART_MODIFIERS.contains(&w)
                    }
                    // Not the `>` of `=>`: what follows it is code.
                    T::Punct(b'>') => self.b.get(p.start.wrapping_sub(1)) != Some(&b'='),
                    T::Punct(c) => c == b'?' || (self.toks[i].first && matches!(c, b';' | b'}' | b'{')),
                    T::At => false,
                }) || prev.is_none();
                if !typed || !outside {
                    return None;
                }
                if self.is(open, b'(') {
                    let body = self.dart_body(open)?;
                    // A constructor: `Name(…)`, `const Name(…)`, `Name.named(…)`.
                    let constructor = word == class || (self.is(i + 1, b'.') && word == class);
                    if constructor || (self.is(body, b':') && word != class) {
                        self.declared.insert(i);
                    } else {
                        self.symbol(i, "fun", Vec::new());
                    }
                    self.pending = Some(Scope::Code);
                } else if self.is(i + 1, b';') || self.is(i + 1, b',') || {
                    let eq = self.toks.get(i + 1).filter(|t| t.t == T::Punct(b'='));
                    eq.is_some_and(|t| !matches!(self.b.get(t.end), Some(b'=' | b'>')))
                } {
                    // A field or a top-level variable, but not a parameter.
                    let after_type = prev.is_some_and(|p| {
                        matches!(p.t, T::Ident | T::Punct(b'?'))
                            || (p.t == T::Punct(b'>') && self.b.get(p.start.wrapping_sub(1)) != Some(&b'='))
                    });
                    if after_type {
                        self.symbol(i, "property", Vec::new());
                    }
                }
            }
            _ => {}
        }
        None
    }

    /// `import 'package:a/b.dart' show A, B;`: the names it shows.
    fn dart_import(&mut self, i: usize) -> usize {
        let mut j = i + 1;
        let mut shown = false;
        while let Some(t) = self.toks.get(j) {
            match t.t {
                T::Punct(b';') => break,
                T::Ident => match self.text(j) {
                    "show" => shown = true,
                    "hide" => shown = false,
                    "as" => {
                        self.declared.insert(j + 1);
                    }
                    _ if shown => self.reference(j, RefKind::Import),
                    _ => {}
                },
                _ => {}
            }
            j += 1;
        }
        j
    }

    /// The type an `impl` at `i` is for, read from its header.
    fn impl_target(&self, i: usize) -> String {
        let mut j = i + 1;
        if self.is(j, b'<') {
            j = self.after_group(j);
        }
        let mut last = "";
        while let Some(t) = self.toks.get(j) {
            match t.t {
                T::Ident if self.text(j) == "where" => break,
                // What came before `for` was the trait.
                T::Ident if self.text(j) == "for" => last = "",
                T::Ident if !reserved(self.lang).contains(&self.text(j)) => last = self.text(j),
                T::Punct(b'<') => {
                    j = self.after_group(j);
                    continue;
                }
                T::Punct(b'{' | b';') => break,
                _ => {}
            }
            j += 1;
        }
        last.to_string()
    }

    fn rust_declaration(&mut self, i: usize) {
        let word = self.text(i);
        let outside = self.outside_code();
        let name = self.ident(i + 1).filter(|w| !reserved(self.lang).contains(w));
        match word {
            "fn" => {
                if name.is_some() && outside {
                    self.symbol(i + 1, "fun", Vec::new());
                } else if name.is_some() {
                    self.declared.insert(i + 1);
                }
                self.pending = Some(Scope::Code);
            }
            "struct" | "union" | "enum" | "trait" if name.is_some() => {
                let mut after = i + 2;
                if self.is(after, b'<') {
                    after = self.after_group(after);
                }
                let (kind, supers) = match word {
                    "enum" => ("enum", Vec::new()),
                    "trait" => ("interface", self.supers(after)),
                    _ => ("class", Vec::new()),
                };
                if outside {
                    self.symbol(i + 1, kind, supers);
                } else {
                    self.declared.insert(i + 1);
                }
                self.pending = Some(Scope::Type(name.unwrap_or("").to_string()));
            }
            "type" if name.is_some() && outside => self.symbol(i + 1, "typealias", Vec::new()),
            "const" | "static" if outside => {
                let at = if self.ident(i + 1) == Some("mut") { i + 2 } else { i + 1 };
                if self.ident(at).is_some_and(|w| !reserved(self.lang).contains(&w)) && self.is(at + 1, b':') {
                    self.symbol(at, "property", Vec::new());
                }
            }
            "mod" if name.is_some() => {
                self.declared.insert(i + 1);
                self.pending = Some(Scope::Type(name.unwrap_or("").to_string()));
            }
            "impl" => self.pending = Some(Scope::Type(self.impl_target(i))),
            // `macro_rules! name`.
            "macro_rules" if self.is(i + 1, b'!') && self.ident(i + 2).is_some() && outside => {
                self.symbol(i + 2, "fun", Vec::new());
            }
            _ => {}
        }
    }

    fn swift_declaration(&mut self, i: usize) {
        let word = self.text(i);
        let outside = self.outside_code();
        let name = self.ident(i + 1).filter(|w| !reserved(self.lang).contains(w));
        match word {
            "func" => {
                if name.is_some() && outside {
                    self.symbol(i + 1, "fun", Vec::new());
                } else if name.is_some() {
                    self.declared.insert(i + 1);
                }
                self.pending = Some(Scope::Code);
            }
            "init" | "deinit" | "subscript" if !self.is(i.wrapping_sub(1), b'.') => self.pending = Some(Scope::Code),
            "class" | "struct" | "actor" | "enum" | "protocol" | "extension" if name.is_some() => {
                let mut after = i + 2;
                // `extension Foo.Bar`: the last name is the type.
                let mut named = i + 1;
                while self.is(after, b'.') && self.ident(after + 1).is_some() {
                    named = after + 1;
                    after += 2;
                }
                if self.is(after, b'<') {
                    after = self.after_group(after);
                }
                let kind = match word {
                    "enum" => "enum",
                    "protocol" => "interface",
                    _ => "class",
                };
                if word == "extension" || !outside {
                    self.declared.insert(named);
                } else {
                    let supers = self.supers(after);
                    self.symbol(named, kind, supers);
                }
                self.pending = Some(Scope::Type(self.text(named).to_string()));
            }
            "typealias" | "associatedtype" if name.is_some() && outside => self.symbol(i + 1, "typealias", Vec::new()),
            "let" | "var" if name.is_some() => {
                if outside {
                    self.symbol(i + 1, "property", Vec::new());
                } else {
                    self.declared.insert(i + 1);
                }
            }
            _ => {}
        }
    }

    /// What an Objective-C `@word` at `i` declares.
    fn objc_word(&mut self, i: usize) {
        let word = self.text(i);
        let name = self.ident(i + 1);
        match word {
            "@end" => self.objc = None,
            // `@class A, B;` only says the names exist.
            "@class" => {
                let mut j = i + 1;
                while self.toks.get(j).is_some_and(|t| matches!(t.t, T::Ident | T::Punct(b','))) {
                    self.declared.insert(j);
                    j += 1;
                }
            }
            "@interface" | "@implementation" | "@protocol" => {
                let Some(name) = name else { return };
                // `@protocol A;` and `@protocol A, B;` only say the names exist.
                if word == "@protocol" && (self.is(i + 2, b';') || self.is(i + 2, b',')) {
                    self.declared.insert(i + 1);
                    return;
                }
                let category = self.is(i + 2, b'(');
                let known = self.out.symbols.iter().any(|s| s.name == name && s.container.is_empty());
                self.objc = None;
                if category || (word == "@implementation" && known) {
                    self.declared.insert(i + 1);
                } else {
                    let mut supers = Vec::new();
                    let mut j = i + 2;
                    if self.is(j, b':') {
                        supers.extend(self.ident(j + 1).map(str::to_string));
                        j += 2;
                    }
                    if self.is(j, b'<') {
                        let end = self.after_group(j);
                        supers.extend((j + 1..end).filter_map(|k| self.ident(k)).map(str::to_string));
                    }
                    self.symbol(i + 1, if word == "@protocol" { "interface" } else { "class" }, supers);
                }
                self.objc = Some(name.to_string());
            }
            "@property" => {
                // `@property (nonatomic, copy) NSString *name;`: the last name.
                let mut j = i + 1;
                if self.is(j, b'(') {
                    j = self.after_group(j);
                }
                let mut last = None;
                while let Some(t) = self.toks.get(j) {
                    match t.t {
                        T::Punct(b';') | T::At => break,
                        T::Punct(b'(') if last.is_some() => break,
                        T::Ident => last = Some(j),
                        _ => {}
                    }
                    j += 1;
                }
                if let Some(at) = last.filter(|_| self.is(j, b';')) {
                    self.symbol(at, "property", Vec::new());
                }
            }
            _ => {}
        }
    }

    /// An Objective-C method, `- (void)name:(int)x`, whose `-` is at `i`,
    /// or a C function whose name is.
    fn objc_function(&mut self, i: usize) {
        let depth = self.scopes.len();
        let tok = self.toks[i];
        if depth > 0 {
            return;
        }
        if matches!(tok.t, T::Punct(b'-' | b'+')) && tok.first && self.objc.is_some() && self.is(i + 1, b'(') {
            let name = self.after_group(i + 1);
            if self.ident(name).is_some() {
                self.symbol(name, "fun", Vec::new());
                self.pending = Some(Scope::Code);
            }
        } else if tok.t == T::Ident && self.is(i + 1, b'(') && i > 0 {
            let before = self.toks[i - 1];
            let typed = before.t == T::Ident || before.t == T::Punct(b'*');
            let body = self.after_group(i + 1);
            if typed && self.is(body, b'{') && !reserved(self.lang).contains(&self.text(i)) {
                let objc = self.objc.take();
                self.symbol(i, "fun", Vec::new());
                self.objc = objc;
                self.pending = Some(Scope::Code);
            }
        }
    }

    fn usage(&mut self, i: usize, square: i32) {
        let word = self.text(i);
        if reserved(self.lang).contains(&word) || self.declared.contains(&i) {
            return;
        }
        let Some(first) = word.chars().next() else { return };
        // `_Private` in Dart is still a type's name.
        let upper = first.is_uppercase()
            || (self.lang == Language::Dart && word.trim_start_matches('_').starts_with(char::is_uppercase));
        let prev = i.checked_sub(1).map(|p| self.toks[p].t);
        let called = self.is(i + 1, b'(');
        // `: Foo` and `-> Foo`, through what may stand before the name
        // (`: &mut Foo`, `: [Foo]`, `-> impl Foo`), but not `a::Foo`.
        let mut p = i;
        while p > 0 {
            let wraps = match self.toks[p - 1].t {
                T::Punct(b'&' | b'*' | b'[' | b'(' | b'?') => true,
                T::Ident => matches!(self.text(p - 1), "mut" | "dyn" | "impl" | "inout" | "some" | "any"),
                _ => false,
            };
            if !wraps {
                break;
            }
            p -= 1;
        }
        let (lead, before) = (p.checked_sub(1).map(|q| self.toks[q].t), p.checked_sub(2).map(|q| self.toks[q].t));
        // In Dart a colon is a named argument's, not a type's.
        let after_colon = lead == Some(T::Punct(b':')) && before != Some(T::Punct(b':')) && self.lang != Language::Dart;
        let after_arrow = lead == Some(T::Punct(b'>')) && before == Some(T::Punct(b'-'));
        let kind = match self.lang {
            Language::ObjC => {
                let all_caps = word.bytes().all(|c| !c.is_ascii_lowercase());
                // `[receiver name]`, `[receiver name:argument]`.
                let sent = square > 0
                    && !upper
                    && (self.is(i + 1, b']') || self.is(i + 1, b':'))
                    && matches!(prev, Some(T::Ident | T::Punct(b']' | b')')));
                if called && !all_caps || sent {
                    RefKind::Call
                } else if !upper || all_caps {
                    return;
                } else if self.is(i + 1, b'*') {
                    RefKind::Type
                } else {
                    RefKind::Name
                }
            }
            _ if called => RefKind::Call,
            _ if !upper => return,
            _ if after_colon || after_arrow => RefKind::Type,
            _ => RefKind::Name,
        };
        self.reference(i, kind);
    }

    /// `use a::b::{C, d};` and `import Foo`: what is brought in.
    fn imports(&mut self, i: usize) -> usize {
        let mut j = i + 1;
        if self.lang == Language::Swift {
            // `import struct Foo.Bar`: the last name on the line.
            let mut last = None;
            while self.toks.get(j).is_some_and(|t| !t.first && matches!(t.t, T::Ident | T::Punct(b'.'))) {
                if self.toks[j].t == T::Ident {
                    last = Some(j);
                }
                j += 1;
            }
            if let Some(at) = last {
                self.reference(at, RefKind::Import);
            }
            return j;
        }
        while let Some(t) = self.toks.get(j) {
            match t.t {
                T::Punct(b';') => break,
                T::Ident => {
                    let word = self.text(j);
                    let ends = matches!(self.toks.get(j + 1).map(|t| t.t), Some(T::Punct(b';' | b',' | b'}')) | None);
                    let renamed = self.ident(j + 1) == Some("as");
                    let alias = self.ident(j.wrapping_sub(1)) == Some("as");
                    if (ends || renamed) && !alias && !reserved(self.lang).contains(&word) {
                        self.reference(j, RefKind::Import);
                    }
                }
                _ => {}
            }
            j += 1;
        }
        j
    }

    fn run(mut self) -> FileIndex {
        let (mut square, mut paren) = (0i32, 0i32);
        let mut i = 0;
        while i < self.toks.len() {
            let tok = self.toks[i];
            match tok.t {
                T::Punct(b'{') => {
                    let scope = self.pending.take().unwrap_or(Scope::Code);
                    self.scopes.push(scope);
                }
                T::Punct(b'}') => {
                    self.scopes.pop();
                    self.pending = None;
                }
                T::Punct(b';') => self.pending = None,
                T::Punct(b'[') => square += 1,
                T::Punct(b']') => square -= 1,
                T::Punct(b'(') => paren += 1,
                T::Punct(b')') => paren -= 1,
                T::Punct(b'-' | b'+') if self.lang == Language::ObjC => self.objc_function(i),
                T::Punct(_) => {}
                T::At => self.objc_word(i),
                T::Ident => {
                    let word = self.text(i);
                    let member = self.is(i.wrapping_sub(1), b'.');
                    match self.lang {
                        Language::Rust if word == "use" && self.outside_code() => {
                            i = self.imports(i);
                            continue;
                        }
                        Language::Swift if word == "import" && tok.first => {
                            i = self.imports(i);
                            continue;
                        }
                        Language::Rust if !member => self.rust_declaration(i),
                        // `class func`, `class var`: a modifier there.
                        Language::Swift
                            if !member
                                && !(word == "class"
                                    && matches!(self.ident(i + 1), Some("func" | "var" | "let" | "subscript"))) =>
                        {
                            self.swift_declaration(i)
                        }
                        Language::ObjC => self.objc_function(i),
                        Language::Dart if matches!(word, "import" | "export") && tok.first => {
                            i = self.dart_import(i);
                            continue;
                        }
                        Language::Dart if !member => {
                            if let Some(next) = self.dart_declaration(i, paren) {
                                i = next;
                                continue;
                            }
                        }
                        // `Name.named(…)` in its class: a constructor.
                        Language::Dart
                            if self.outside_code()
                                && paren == 0
                                && matches!(self.scopes.last(), Some(Scope::Type(c)) if i >= 2 && self.text(i - 2) == c.as_str())
                                && self.is(i + 1, b'(')
                                && self.dart_body(i + 1).is_some() =>
                        {
                            self.declared.insert(i);
                            self.declared.insert(i - 2);
                            self.pending = Some(Scope::Code);
                        }
                        _ => {}
                    }
                    self.usage(i, square);
                }
            }
            i += 1;
        }
        self.out
    }
}

/// The declarations and usages of one source file.
pub fn extract(lang: Language, src: &[u8]) -> FileIndex {
    let toks = lex(src, lang);
    let mut line_starts = vec![0];
    line_starts.extend(src.iter().enumerate().filter(|(_, c)| **c == b'\n').map(|(i, _)| i + 1));
    let scan = Scan {
        b: src,
        lang,
        toks,
        line_starts,
        out: FileIndex::default(),
        scopes: Vec::new(),
        pending: None,
        declared: HashSet::new(),
        objc: None,
    };
    scan.run()
}

#[cfg(test)]
#[path = "./scan_test.rs"]
mod scan_test;

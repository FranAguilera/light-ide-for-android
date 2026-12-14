//! Bazel's files, read from their text: the targets of a `BUILD` file, the
//! macros, rules and constants of a `.bzl` file, and the labels that name
//! them. Bazel is never run, so a target that only a macro creates is not
//! known here.

use crate::extract::{FileIndex, Ref, RefKind, Symbol};
use std::collections::HashSet;
use std::path::Path;

/// The kind a target has in the index.
pub const TARGET: &str = "target";

/// The names a package's build file can have, in Bazel's own order.
pub const BUILD_FILES: [&str; 2] = ["BUILD.bazel", "BUILD"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum File {
    /// `BUILD` or `BUILD.bazel`: its calls declare targets.
    Build,
    /// `.bzl`, `MODULE.bazel`, `WORKSPACE`.
    Other,
}

impl File {
    pub fn from_path(path: &Path) -> Option<File> {
        let name = path.file_name()?.to_str()?;
        if BUILD_FILES.contains(&name) {
            Some(File::Build)
        } else if name == "WORKSPACE" || name.ends_with(".bzl") || name.ends_with(".bazel") {
            Some(File::Other)
        } else {
            None
        }
    }
}

/// A label such as `//app:lib`, `:lib`, `//app` or `@repo//app:lib`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Label<'a> {
    /// Another repository's name; `None` for this one.
    pub repo: Option<&'a str>,
    /// The package from the top of the workspace; `None` for `:lib`, which
    /// is of the package it is written in.
    pub package: Option<&'a str>,
    pub name: &'a str,
}

impl<'a> Label<'a> {
    pub fn parse(text: &'a str) -> Option<Label<'a>> {
        let fits = |c: char| !c.is_whitespace() && !matches!(c, '{' | '}' | '%' | '*' | '"' | '\'' | '$' | '\\');
        if !text.chars().all(fits) {
            return None;
        }
        let (repo, rest) = match text.strip_prefix('@') {
            Some(after) => {
                let after = after.strip_prefix('@').unwrap_or(after);
                let (repo, _) = after.split_once("//")?;
                (Some(repo).filter(|r| !r.is_empty()), &after[repo.len()..])
            }
            None => (None, text),
        };
        let (package, name) = match rest.strip_prefix("//") {
            Some(rest) => match rest.split_once(':') {
                Some((package, name)) => (Some(package), name),
                None => (Some(rest), rest.rsplit('/').next().unwrap_or(rest)),
            },
            None => (None, rest.strip_prefix(':')?),
        };
        // `//app/...` is a pattern; the other two are Bazel's own.
        let special = matches!(package, Some("visibility" | "conditions")) && repo.is_none();
        if name.is_empty() || name.contains(':') || name == "..." || special {
            return None;
        }
        Some(Label { repo, package, name })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum T {
    Ident,
    /// A string; the token is what is between its quotes.
    Str,
    Punct(u8),
}

#[derive(Clone, Copy, Debug)]
struct Tok {
    t: T,
    start: usize,
    end: usize,
    /// At the very start of its line, where statements of the file are.
    first: bool,
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

fn lex(b: &[u8]) -> Vec<Tok> {
    let n = b.len();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < n {
        let c = b[i];
        let first = i == 0 || b[i - 1] == b'\n';
        // `r"…"` and `b"…"`: the quote is what counts.
        let prefix = b[i..].iter().take(2).take_while(|c| matches!(c, b'r' | b'b')).count();
        let quote = b.get(i + prefix).copied().filter(|q| matches!(q, b'"' | b'\''));
        if c == b'#' {
            i = b[i..].iter().position(|c| *c == b'\n').map_or(n, |p| i + p);
        } else if let Some(q) = quote {
            let open = i + prefix;
            let long = b[open..].starts_with(&[q; 3]);
            let start = open + if long { 3 } else { 1 };
            let mut j = start;
            while j < n && !(if long { b[j..].starts_with(&[q; 3]) } else { b[j] == q || b[j] == b'\n' }) {
                j += if b[j] == b'\\' { 2 } else { 1 };
            }
            let end = j.min(n);
            toks.push(Tok { t: T::Str, start: start.min(n), end, first });
            i = if long { (end + 3).min(n) } else { end + usize::from(b.get(end) == Some(&q)) };
        } else if is_ident(c) {
            let end = (i..n).find(|&j| !is_ident(b[j])).unwrap_or(n);
            if !c.is_ascii_digit() {
                toks.push(Tok { t: T::Ident, start: i, end, first });
            }
            i = end;
        } else {
            if !c.is_ascii_whitespace() {
                toks.push(Tok { t: T::Punct(c), start: i, end: i + 1, first });
            }
            i += 1;
        }
    }
    toks
}

/// What is between the quotes of the string byte `at` is in or touches.
pub fn string_at(text: &str, at: usize) -> Option<std::ops::Range<usize>> {
    let tok = lex(text.as_bytes()).into_iter().find(|t| t.t == T::Str && t.start <= at && at <= t.end)?;
    text.get(tok.start..tok.end).filter(|s| !s.is_empty() && !s.contains('\n')).map(|_| tok.start..tok.end)
}

const WORDS: &[&str] = &[
    "False", "None", "True", "and", "break", "continue", "def", "elif", "else", "for", "if", "in", "lambda", "load",
    "not", "or", "pass", "return",
];

/// Calls whose result, given a name, is something to call.
const MAKES_A_RULE: &[&str] = &["aspect", "macro", "module_extension", "repository_rule", "rule", "tag_class"];

struct Reader<'a> {
    b: &'a [u8],
    toks: Vec<Tok>,
    line_starts: Vec<usize>,
    out: FileIndex,
}

impl<'a> Reader<'a> {
    fn text(&self, i: usize) -> &'a str {
        self.toks.get(i).and_then(|t| std::str::from_utf8(&self.b[t.start..t.end]).ok()).unwrap_or("")
    }

    fn is(&self, i: usize, t: T) -> bool {
        self.toks.get(i).is_some_and(|tok| tok.t == t)
    }

    /// Whether `name =` stands at `i`, and not `name ==`.
    fn assigned(&self, i: usize) -> bool {
        self.is(i, T::Ident) && self.is(i + 1, T::Punct(b'=')) && self.b.get(self.toks[i + 1].end) != Some(&b'=')
    }

    fn position(&self, at: usize) -> (u32, u32) {
        let line = self.line_starts.partition_point(|s| *s <= at) - 1;
        (line as u32 + 1, (at - self.line_starts[line]) as u32 + 1)
    }

    fn line_of(&self, at: usize) -> String {
        let start = self.b[..at].iter().rposition(|c| *c == b'\n').map_or(0, |p| p + 1);
        let end = self.b[at..].iter().position(|c| *c == b'\n').map_or(self.b.len(), |p| at + p);
        String::from_utf8_lossy(&self.b[start..end]).trim().chars().take(200).collect()
    }

    fn symbol(&mut self, i: usize, kind: &'static str, signature: Option<String>) {
        let (name, at) = (self.text(i).to_string(), self.toks[i].start);
        if name.is_empty() {
            return;
        }
        let (line, col) = self.position(at);
        let signature = signature.unwrap_or_else(|| self.line_of(at));
        self.out.symbols.push(Symbol {
            name,
            kind,
            line,
            col,
            container: String::new(),
            signature,
            supers: Vec::new(),
        });
    }

    fn reference(&mut self, name: &str, at: usize, kind: RefKind) {
        if !name.is_empty() {
            let (line, col) = self.position(at);
            self.out.refs.push(Ref { name: name.to_string(), kind, line, col });
        }
    }

    /// The names `load(…)` at `i` brings in; returns where it ends.
    fn load(&mut self, i: usize) -> usize {
        let mut j = i + 2;
        let mut strings = 0;
        while let Some(tok) = self.toks.get(j).copied() {
            match tok.t {
                T::Punct(b')') => return j,
                T::Str => {
                    strings += 1;
                    let text = self.text(j);
                    if strings > 1 {
                        self.reference(text, tok.start, RefKind::Import);
                    } else if let Some(label) = Label::parse(text) {
                        self.reference(label.name, tok.end - label.name.len(), RefKind::Import);
                    }
                }
                _ => {}
            }
            j += 1;
        }
        j
    }

    /// The names this file loads or declares at its top level: the ones
    /// worth following when they are read without being called.
    fn known(&self) -> HashSet<&'a str> {
        let mut known = HashSet::new();
        let mut i = 0;
        while i < self.toks.len() {
            let tok = self.toks[i];
            if tok.first && self.assigned(i) {
                known.insert(self.text(i));
            } else if tok.first && self.text(i) == "def" {
                known.insert(self.text(i + 1));
            } else if tok.first && self.text(i) == "load" {
                while i < self.toks.len() && !self.is(i, T::Punct(b')')) {
                    // `alias = "name"` is used by its alias.
                    if self.is(i, T::Str) || self.assigned(i) {
                        known.insert(self.text(i));
                    }
                    i += 1;
                }
            }
            i += 1;
        }
        known
    }

    fn run(mut self, file: File) -> FileIndex {
        let known = self.known();
        // Each open bracket, with the function called if it is a call's.
        let mut open: Vec<Option<&str>> = Vec::new();
        let mut i = 0;
        while i < self.toks.len() {
            let tok = self.toks[i];
            let word = self.text(i);
            match tok.t {
                T::Punct(b'(') => {
                    let callee = i.checked_sub(1).filter(|p| self.is(*p, T::Ident)).map(|p| self.text(p));
                    open.push(callee.filter(|w| !WORDS.contains(w)));
                }
                T::Punct(b'[' | b'{') => open.push(None),
                T::Punct(b')' | b']' | b'}') => {
                    open.pop();
                }
                T::Punct(_) => {}
                T::Str => {
                    if let Some(label) = Label::parse(word) {
                        self.reference(label.name, tok.end - label.name.len(), RefKind::Name);
                    }
                }
                T::Ident if tok.first && word == "load" && self.is(i + 1, T::Punct(b'(')) => i = self.load(i),
                T::Ident if word == "def" => {
                    if tok.first && self.is(i + 1, T::Ident) {
                        self.symbol(i + 1, "fun", None);
                    }
                    i += 1;
                }
                T::Ident if WORDS.contains(&word) => {}
                T::Ident if tok.first && self.assigned(i) => {
                    let made = self.text(i + 2);
                    let kind = match made {
                        _ if !self.is(i + 3, T::Punct(b'(')) => "property",
                        "provider" => "class",
                        _ if MAKES_A_RULE.contains(&made) => "fun",
                        _ => "property",
                    };
                    self.symbol(i, kind, None);
                }
                // `name = "app"` in a rule called at the top level of a BUILD
                // file, or in a list there. Not `name = "a" + b`.
                T::Ident if self.assigned(i) => {
                    let call = open.last().copied().flatten();
                    let top = open.iter().filter(|o| o.is_some()).count() == 1;
                    let whole = matches!(self.toks.get(i + 3).map(|t| t.t), Some(T::Punct(b',' | b')')));
                    if let (File::Build, "name", true, true, Some(rule)) = (file, word, top, whole, call) {
                        if self.is(i + 2, T::Str) {
                            let signature = format!("{rule}(name = \"{}\")", self.text(i + 2));
                            self.symbol(i + 2, TARGET, Some(signature));
                        }
                    }
                }
                T::Ident => {
                    let member = i > 0 && self.is(i - 1, T::Punct(b'.'));
                    if self.is(i + 1, T::Punct(b'(')) {
                        self.reference(word, tok.start, RefKind::Call);
                    } else if !member && known.contains(word) {
                        self.reference(word, tok.start, RefKind::Name);
                    }
                }
            }
            i += 1;
        }
        self.out
    }
}

/// The declarations and usages of one Bazel file.
pub fn extract(file: File, src: &[u8]) -> FileIndex {
    let mut line_starts = vec![0];
    line_starts.extend(src.iter().enumerate().filter(|(_, c)| **c == b'\n').map(|(i, _)| i + 1));
    Reader { b: src, toks: lex(src), line_starts, out: FileIndex::default() }.run(file)
}

#[cfg(test)]
#[path = "./bazel_test.rs"]
mod bazel_test;

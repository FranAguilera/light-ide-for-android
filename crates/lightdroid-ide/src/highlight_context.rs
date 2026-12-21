//! What surrounds a place in Kotlin or Java code: the classes it is in, the
//! call it is an argument of, and the constructor parameters it can see.
//! Worked out from the tokens alone.

use super::{tokenize, Kind, Syntax, Tok};
use std::ops::Range;

/// A class, an extension or a function, from its keyword to its end.
struct Span {
    /// The class, or the type an extension is on. None for a function, a
    /// companion and an anonymous object.
    name: Option<String>,
    function: bool,
    from: usize,
    to: usize,
    /// Tokens of the constructor parameters that are not properties.
    params: Vec<usize>,
}

struct Frame {
    span: Option<usize>,
    /// The paren depth it was met at.
    paren: i32,
    /// Whether its `{` was met; until then it is a header or an expression.
    body: bool,
    /// Whether `=` was: any `{` from there on is inside the expression.
    expression: bool,
    /// Where the constructor's parameters are, while in them.
    params_at: Option<i32>,
    has_params: bool,
}

pub struct Code {
    toks: Vec<Tok>,
    spans: Vec<Span>,
}

/// The names `text[range]`, a Kotlin string, reads: `$a`, `${b.c}`.
pub fn template_names(text: &str, range: Range<usize>, out: &mut Vec<Range<usize>>) {
    let b = text.as_bytes();
    let mut i = range.start;
    while i < range.end {
        match b[i] {
            b'\\' => i += 1,
            b'$' if b.get(i + 1) == Some(&b'{') => {
                let inner = tokenize(&text[i + 2..range.end], Syntax::Kotlin);
                let mut depth = 0;
                let mut end = range.end;
                for (k, tok) in inner.iter().enumerate() {
                    let at = i + 2 + tok.start..i + 2 + tok.end;
                    match tok.kind {
                        Kind::Punct(b'{') => depth += 1,
                        Kind::Punct(b'}') if depth == 0 => {
                            end = at.end;
                            break;
                        }
                        Kind::Punct(b'}') => depth -= 1,
                        Kind::Str => template_names(text, at, out),
                        Kind::Ident if k == 0 || inner[k - 1].kind != Kind::Punct(b'.') => out.push(at),
                        _ => {}
                    }
                }
                i = end;
                continue;
            }
            b'$' if b.get(i + 1).is_some_and(|c| super::is_ident_start(*c)) => {
                let end = (i + 1..range.end).find(|&j| !super::is_ident(b[j])).unwrap_or(range.end);
                out.push(i + 1..end);
                i = end;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
}

impl Code {
    pub fn new(text: &str, syntax: Syntax) -> Self {
        let known = matches!(syntax, Syntax::Kotlin | Syntax::Java);
        let mut toks = if known { tokenize(text, syntax) } else { Vec::new() };
        toks.retain(|t| !matches!(t.kind, Kind::Newline | Kind::Comment));
        let spans = spans(text, &toks, syntax == Syntax::Kotlin);
        Self { toks, spans }
    }

    /// The token at byte `at`, or the one that ends there.
    fn token(&self, at: usize) -> Option<usize> {
        let i = self.toks.partition_point(|t| t.end <= at);
        if self.toks.get(i).is_some_and(|t| t.start <= at) {
            return Some(i);
        }
        i.checked_sub(1).filter(|&p| self.toks[p].end == at)
    }

    /// The spans around a token, innermost first.
    fn around(&self, tok: usize) -> impl Iterator<Item = &Span> {
        // In the order they open, so a later one is further in.
        self.spans.iter().rev().filter(move |s| s.from <= tok && tok < s.to)
    }

    /// The classes around byte `at`, innermost first. In an extension the
    /// type it is on comes first.
    pub fn types(&self, at: usize) -> Vec<String> {
        let Some(tok) = self.token(at) else { return Vec::new() };
        self.around(tok).filter_map(|s| s.name.clone()).collect()
    }

    /// Where the constructor parameter `word`, read at byte `at`, is
    /// declared, if the class around it has one that is not a property.
    /// Functions do not see it.
    pub fn constructor_parameter(&self, text: &str, at: usize, word: &str) -> Option<usize> {
        let tok = self.token(at)?;
        if self.is_member(tok) || self.is_argument(tok) {
            return None;
        }
        for span in self.around(tok) {
            if span.function {
                return None;
            }
            let found = span.params.iter().find(|&&p| &text[self.toks[p].start..self.toks[p].end] == word);
            if let Some(&p) = found {
                return Some(self.toks[p].start);
            }
            if span.name.is_some() {
                return None;
            }
        }
        None
    }

    fn punct(&self, tok: usize, c: u8) -> bool {
        self.toks.get(tok).is_some_and(|t| t.kind == Kind::Punct(c))
    }

    fn is_member(&self, tok: usize) -> bool {
        tok > 0 && (self.punct(tok - 1, b'.') || self.punct(tok - 1, b':') && tok > 1 && self.punct(tok - 2, b':'))
    }

    /// Whether the name at byte `at` is that of an argument, `name` in
    /// `f(name = …)`.
    pub fn names_argument(&self, at: usize) -> bool {
        self.token(at).is_some_and(|tok| self.is_argument(tok))
    }

    fn is_argument(&self, tok: usize) -> bool {
        self.toks[tok].kind == Kind::Ident
            && self.punct(tok + 1, b'=')
            && !self.punct(tok + 2, b'=')
            && tok > 0
            && (self.punct(tok - 1, b'(') || self.punct(tok - 1, b','))
    }

    /// The name before the parenthesis that byte `at` is directly inside of,
    /// and where it starts: what is called, or the function or class whose
    /// parameters these are.
    pub fn callee<'a>(&self, text: &'a str, at: usize) -> Option<(&'a str, usize)> {
        let mut i = self.token(at)?;
        let mut depth = 0;
        loop {
            i = i.checked_sub(1)?;
            match self.toks[i].kind {
                Kind::Punct(b')' | b']' | b'}') => depth += 1,
                Kind::Punct(b'(') if depth == 0 => break,
                Kind::Punct(b'[' | b'{') if depth == 0 => return None,
                Kind::Punct(b'(' | b'[' | b'{') => depth -= 1,
                _ => {}
            }
        }
        i = i.checked_sub(1)?;
        // `Foo<Bar>(`
        if self.punct(i, b'>') {
            let mut angle = 0;
            loop {
                match self.toks[i].kind {
                    Kind::Punct(b'>') => angle += 1,
                    Kind::Punct(b'<') => angle -= 1,
                    _ => {}
                }
                i = i.checked_sub(1)?;
                if angle == 0 {
                    break;
                }
            }
        }
        let word = |i: usize| &text[self.toks[i].start..self.toks[i].end];
        if self.toks[i].kind != Kind::Ident {
            return None;
        }
        if word(i) == "constructor" {
            i = (0..i).rev().find(|&k| word(k) == "class" && !self.punct(k.wrapping_sub(1), b':'))? + 1;
        }
        Some((word(i), self.toks[i].start))
    }
}

fn spans(text: &str, toks: &[Tok], kotlin: bool) -> Vec<Span> {
    let word = |i: usize| toks.get(i).filter(|t| t.kind == Kind::Ident).map(|t| &text[t.start..t.end]);
    let punct = |i: usize, c: u8| toks.get(i).is_some_and(|t| t.kind == Kind::Punct(c));
    let mut spans: Vec<Span> = Vec::new();
    let mut frames: Vec<Frame> = Vec::new();
    let mut paren = 0;
    // Whether the constructor parameter being read is a property, or read.
    let mut skip = false;

    fn close(spans: &mut [Span], frame: Frame, at: usize) {
        if let Some(s) = frame.span {
            spans[s].to = at;
        }
    }
    for i in 0..toks.len() {
        match toks[i].kind {
            Kind::Punct(b'(') => {
                if let Some(f) = frames.last_mut() {
                    let class = f.span.is_some_and(|s| !spans[s].function && spans[s].name.is_some());
                    // Not the parenthesis of an annotation or a supertype.
                    let after = i > 0
                        && (word(i - 1) == Some("constructor")
                            || punct(i - 1, b'>')
                            || f.span.is_some_and(|s| spans[s].from + 2 == i));
                    if class && !f.body && !f.has_params && f.paren == paren && after && kotlin {
                        f.has_params = true;
                        f.params_at = Some(paren + 1);
                        skip = false;
                    }
                }
                paren += 1;
            }
            Kind::Punct(b')') => {
                paren -= 1;
                if let Some(f) = frames.last_mut() {
                    f.params_at = f.params_at.filter(|d| paren >= *d);
                }
            }
            Kind::Punct(b',') => {
                if frames.last().is_some_and(|f| f.params_at == Some(paren)) {
                    skip = false;
                }
            }
            // Past `class Foo : Base`, a parenthesis is the supertype's.
            Kind::Punct(b':') => {
                if let Some(f) = frames.last_mut().filter(|f| !f.body && f.paren == paren) {
                    f.has_params = true;
                }
            }
            Kind::Punct(b'=') => {
                if let Some(f) = frames.last_mut().filter(|f| !f.body && f.paren == paren) {
                    f.expression = true;
                }
            }
            Kind::Punct(b'{') => match frames.last_mut() {
                Some(f) if !f.body && !f.expression && f.paren == paren => f.body = true,
                _ => frames.push(Frame {
                    span: None,
                    paren,
                    body: true,
                    expression: false,
                    params_at: None,
                    has_params: true,
                }),
            },
            Kind::Punct(b'}') => {
                while let Some(f) = frames.pop() {
                    let body = f.body;
                    paren = f.paren;
                    close(&mut spans, f, if body { i + 1 } else { i });
                    if body {
                        break;
                    }
                }
            }
            Kind::Ident => {
                let it = &text[toks[i].start..toks[i].end];
                if let Some(f) = frames.last().filter(|f| f.params_at == Some(paren)) {
                    if it == "val" || it == "var" {
                        skip = true;
                        continue;
                    }
                    if !skip && punct(i + 1, b':') {
                        skip = true;
                        if let Some(s) = f.span {
                            spans[s].params.push(i);
                        }
                        continue;
                    }
                }
                let member = i > 0 && (punct(i - 1, b'.') || punct(i - 1, b':') && i > 1 && punct(i - 2, b':'));
                let class = match it {
                    "class" | "interface" => true,
                    "object" => kotlin,
                    "enum" => !kotlin,
                    "record" => !kotlin && word(i + 1).is_some() && (punct(i + 2, b'(') || punct(i + 2, b'<')),
                    _ => false,
                };
                let of_class =
                    it == "constructor" && frames.last().is_some_and(|f| !f.body && !f.has_params && f.paren == paren);
                let function = kotlin
                    && (it == "fun" && word(i + 1) != Some("interface")
                        || it == "constructor" && punct(i + 1, b'(') && !of_class);
                let value = kotlin && (it == "val" || it == "var");
                if member || !(class || function || value) {
                    continue;
                }
                // What had no body ends where the next declaration starts.
                while frames.last().is_some_and(|f| !f.body && f.paren >= paren) {
                    if let Some(f) = frames.pop() {
                        close(&mut spans, f, i);
                    }
                }
                let name = if class {
                    let companion = i > 0 && word(i - 1) == Some("companion");
                    word(i + 1).filter(|_| !companion).map(str::to_string)
                } else {
                    extended(text, &toks[i + 1..])
                };
                if value && name.is_none() {
                    continue;
                }
                let mut add = |name: Option<String>, function: bool| {
                    spans.push(Span { name, function, from: i, to: toks.len(), params: Vec::new() });
                };
                // An extension is a function, and the type it is on.
                if !class && name.is_some() {
                    add(None, true);
                    frames.push(Frame {
                        span: Some(spans.len() - 1),
                        paren,
                        body: false,
                        expression: false,
                        params_at: None,
                        has_params: true,
                    });
                    spans.push(Span { name, function: false, from: i, to: toks.len(), params: Vec::new() });
                } else {
                    add(name, function);
                    frames.push(Frame {
                        span: Some(spans.len() - 1),
                        paren,
                        body: false,
                        expression: false,
                        params_at: None,
                        has_params: !class,
                    });
                }
            }
            _ => {}
        }
    }
    // The type an extension is on ends with it.
    for i in 1..spans.len() {
        if spans[i].from == spans[i - 1].from {
            spans[i].to = spans[i - 1].to;
        }
    }
    spans
}

/// The type an extension is on, from what follows `fun` or `val`: `Foo` in
/// `<T> a.Foo<T>?.name(`.
fn extended(text: &str, toks: &[Tok]) -> Option<String> {
    let (mut angle, mut names) = (0, Vec::new());
    for tok in toks {
        match tok.kind {
            Kind::Punct(b'<') => angle += 1,
            Kind::Punct(b'>') => angle -= 1,
            Kind::Ident if angle == 0 => names.push(&text[tok.start..tok.end]),
            Kind::Punct(b'.' | b'?') | Kind::Annot => {}
            _ if angle > 0 => {}
            _ => break,
        }
        // `val a by b`, `val a get()`: two names with no dot between them.
        if names.len() > 1 && !text[..tok.start].trim_end().ends_with('.') && tok.kind == Kind::Ident && angle == 0 {
            names.pop();
            break;
        }
    }
    names.len().checked_sub(2).map(|i| names[i].to_string())
}

#[cfg(test)]
#[path = "./highlight_context_test.rs"]
mod highlight_context_test;

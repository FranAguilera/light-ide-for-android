//! Where a Kotlin or Java file stops being valid syntax: the places the
//! parser could not make sense of, or had to assume a token that is not
//! there. Nothing here knows about types or names; a file with no mark can
//! still fail to compile.

use crate::extract::{Lang, Parsers};

/// One place to underline, in bytes of the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxError {
    pub start: usize,
    pub end: usize,
    /// The token the parser expected and did not find, when it knows.
    pub missing: Option<String>,
    /// What the parser gave up on went on past this line: the mistake may
    /// be anywhere in what follows, and the mark only says where that starts.
    pub wide: bool,
}

/// No file gets more marks than this: past it the file is not source the
/// parser understands, and the marks would say nothing.
pub const MOST: usize = 100;

/// The syntax errors of `src`, in order. Each is kept to the line it starts
/// on, since the parser often gives up on everything after a mistake.
pub fn syntax_errors(parsers: &mut Parsers, lang: Lang, src: &[u8]) -> Vec<SyntaxError> {
    let Some(tree) = parsers.parse(lang, src) else {
        return Vec::new();
    };
    let root = tree.root_node();
    if !root.has_error() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut cursor = root.walk();
    'walk: loop {
        let node = cursor.node();
        let mut descend = node.has_error();
        if node.is_missing() {
            out.extend(missing(src, node.start_byte(), node.kind()));
            descend = false;
        } else if node.is_error() {
            out.push(on_one_line(src, node.start_byte(), node.end_byte()));
            descend = false;
        }
        if out.len() >= MOST {
            break;
        }
        if descend && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                break 'walk;
            }
        }
    }
    out.retain(|e| e.start < e.end);
    out.sort_by_key(|e| (e.start, e.end));
    out.dedup_by_key(|e| e.start);
    out
}

/// The part of `start..end` on its first line that has something in it.
fn on_one_line(src: &[u8], start: usize, end: usize) -> SyntaxError {
    let end = end.min(src.len());
    let mut start = start.min(end);
    while start < end && src[start].is_ascii_whitespace() {
        start += 1;
    }
    let mut stop = src[start..end].iter().position(|b| *b == b'\n').map_or(end, |i| start + i);
    while stop > start && src[stop - 1].is_ascii_whitespace() {
        stop -= 1;
    }
    let wide = src[stop..end].iter().any(|b| !b.is_ascii_whitespace());
    let (start, stop) = widened(src, start, stop);
    SyntaxError { start, end: stop, missing: None, wide }
}

/// A token that is not there has no width: the mark goes on what stands
/// just before the gap, which is where one would type it.
fn missing(src: &[u8], at: usize, kind: &str) -> Option<SyntaxError> {
    let mut at = at.min(src.len());
    while at > 0 && src[at - 1].is_ascii_whitespace() {
        at -= 1;
    }
    // Nothing stands before it: the mark goes on what comes next.
    let from = match at {
        0 => src.iter().position(|b| !b.is_ascii_whitespace())?,
        _ => at - 1,
    };
    let (start, end) = widened(src, from, from + 1);
    Some(SyntaxError { start, end, missing: Some(kind.to_string()), wide: false })
}

/// At least one whole character, on character boundaries.
fn widened(src: &[u8], mut start: usize, mut end: usize) -> (usize, usize) {
    let inside = |b: u8| b & 0xC0 == 0x80;
    while start > 0 && start < src.len() && inside(src[start]) {
        start -= 1;
    }
    if end <= start {
        end = (start + 1).min(src.len());
    }
    while end < src.len() && inside(src[end]) {
        end += 1;
    }
    (start, end)
}

#[cfg(test)]
#[path = "./syntax_test.rs"]
mod syntax_test;

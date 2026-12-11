//! What gets a red underline in the editor: places where a Kotlin or Java
//! file is not valid syntax, and the errors the compiler printed in the last
//! build. Neither knows about types: the first comes from the parser the
//! index already uses, the second is read from the build's own output.

use crate::highlight::Syntax;
use lightdroid_core::extract::{Lang, Parsers};
use lightdroid_core::syntax::syntax_errors;
use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;

/// One underline: bytes of the text, and what to say when pointed at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub range: Range<usize>,
    pub message: String,
}

/// An error a build printed about a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildError {
    pub path: PathBuf,
    /// From 1, as printed.
    pub line: u32,
    pub col: Option<u32>,
    pub message: String,
    /// The line as it was when the build read it, without the space around
    /// it: the mark follows that line when others are added above it, and
    /// goes when the line itself is changed.
    pub text: Option<String>,
}

thread_local! {
    static PARSERS: RefCell<Parsers> = RefCell::new(Parsers::new());
}

fn lang(syntax: Syntax) -> Option<Lang> {
    match syntax {
        Syntax::Kotlin => Some(Lang::Kotlin),
        Syntax::Java => Some(Lang::Java),
        _ => None,
    }
}

/// Files past this size are not checked as they are typed in.
const LARGEST: usize = 600_000;

/// What found the syntax marks of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    /// A string or comment left open: exact, and nothing else is looked at.
    Quotes,
    /// A bracket without its partner: exact that there is one, though which
    /// of several brackets is the one too many cannot always be told.
    Brackets,
    /// The parser, which often gives up well before the mistake.
    Parser,
}

fn found(text: &str, syntax: Syntax, parser_believed: bool) -> (Vec<Mark>, By) {
    let unclosed = crate::highlight::unclosed(text, syntax);
    if !unclosed.is_empty() {
        let mark = |u: crate::highlight::Unclosed| {
            let what = if u.comment { "comment" } else { "string" };
            Mark { range: u.range, message: format!("Syntax: this {what} is never closed") }
        };
        return (unclosed.into_iter().map(mark).collect(), By::Quotes);
    }
    let unpaired = crate::highlight::unpaired(text, syntax);
    if !unpaired.is_empty() {
        return (unpaired.into_iter().map(bracket_mark).collect(), By::Brackets);
    }
    (if parser_believed { parser_marks(text, syntax) } else { Vec::new() }, By::Parser)
}

fn bracket_mark(u: crate::highlight::Unpaired) -> Mark {
    let bracket = u.bracket as char;
    let message = match u.opens {
        true => format!("Syntax: this {bracket} is never closed"),
        false => format!("Syntax: nothing opens this {bracket}"),
    };
    Mark { range: u.at..u.at + 1, message }
}

/// Where `text` is not valid syntax. Empty for anything but Kotlin and Java.
///
/// A string or comment left open, and a bracket without its partner, are
/// known exactly and always marked; what the parser makes of the rest is
/// then only their consequence, and is left out. Otherwise the parser's own
/// marks are given when `parser_believed`: see [`faulted`].
///
/// With `base`, the committed version of the file, a mark that is not where
/// the mistake is gets moved there: when taking back one of the changes
/// since then leaves nothing to mark, that change is the mistake.
pub fn syntax_marks(text: &str, syntax: Syntax, parser_believed: bool, base: Option<&str>) -> Vec<Mark> {
    if lang(syntax).is_none() || text.len() > LARGEST {
        return Vec::new();
    }
    let (marks, by) = found(text, syntax, parser_believed);
    match base {
        Some(base) if !marks.is_empty() && by != By::Quotes && base.len() <= LARGEST => {
            blamed(text, syntax, parser_believed, base, marks, by)
        }
        _ => marks,
    }
}

/// No more changes than this are tried one by one.
const MOST_CHANGES: usize = 8;

fn blamed(text: &str, syntax: Syntax, parser_believed: bool, base: &str, marks: Vec<Mark>, by: By) -> Vec<Mark> {
    use crate::compare;
    let clean = |text: &str| found(text, syntax, parser_believed).0.is_empty();
    if !clean(base) {
        return marks;
    }
    let changes = compare::diffs(base, text);
    let culprit = match changes.as_slice() {
        [only] => Some(only),
        several if several.len() <= MOST_CHANGES => {
            let mut fixing = several.iter().filter(|change| clean(&compare::take(base, text, change)));
            // Two that each mend the file alone: there is no saying which.
            fixing.next().filter(|_| fixing.next().is_none())
        }
        _ => None,
    };
    let Some(change) = culprit else { return marks };

    let starts = |text: &str| -> Vec<usize> {
        let mut starts = vec![0];
        starts.extend(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1));
        starts
    };
    let lines = starts(text);
    let at = |lines: &[usize], whole: &str, line: usize| lines.get(line).copied().unwrap_or(whole.len());
    let here = at(&lines, text, change.new.start)..at(&lines, text, change.new.end);
    let inside = |mark: &Mark| here.contains(&mark.range.start);

    if by == By::Brackets {
        // The brackets the change has without a partner of their own, past
        // those the lines it replaced had: these are the ones too many.
        let was_lines = starts(base);
        let was = &base[at(&was_lines, base, change.old.start)..at(&was_lines, base, change.old.end)];
        let before = crate::highlight::unpaired(was, syntax);
        let now = crate::highlight::unpaired(&text[here.clone()], syntax);
        let mut extra = Vec::new();
        for (bracket, opens) in [(b'(', true), (b'[', true), (b'{', true), (b')', false), (b']', false), (b'}', false)]
        {
            let same = |u: &crate::highlight::Unpaired| u.bracket == bracket && u.opens == opens;
            let had = before.iter().filter(|u| same(u)).count();
            let has: Vec<_> = now.iter().copied().filter(same).collect();
            // The last ones: what was typed after what was there.
            extra.extend(has.into_iter().skip(had));
        }
        if !extra.is_empty() {
            extra.sort_by_key(|u| u.at);
            return extra
                .into_iter()
                .map(|u| bracket_mark(crate::highlight::Unpaired { at: here.start + u.at, ..u }))
                .collect();
        }
    }
    if marks.iter().any(inside) {
        return marks.into_iter().filter(inside).collect();
    }
    // Nothing in the change to point at, as when it only took lines away:
    // the first line of it that has something on it, or the one before.
    let line_of = |from: usize, to: usize| {
        let line = text[from..to].trim_end_matches(['\n', '\r']);
        let indent = line.len() - line.trim_start().len();
        (from + indent..from + line.trim_end().len(), !line.trim().is_empty())
    };
    let end_of = |line: usize| at(&lines, text, line + 1);
    let mut candidates = (change.new.start..change.new.end).chain((0..change.new.start).rev());
    let Some(range) = candidates.find_map(|line| {
        let (range, filled) = line_of(*lines.get(line)?, end_of(line));
        filled.then_some(range)
    }) else {
        return marks;
    };
    let gone = change.new.is_empty();
    let message = match (by, gone) {
        (By::Brackets, true) => "Syntax: what was taken out after this leaves a bracket without its partner",
        (By::Brackets, false) => "Syntax: this change leaves a bracket without its partner",
        (_, true) => "Syntax: what was taken out after this leaves something that does not parse",
        (_, false) => "Syntax: this change does not parse",
    };
    vec![Mark { range, message: message.to_string() }]
}

fn parser_marks(text: &str, syntax: Syntax) -> Vec<Mark> {
    let Some(lang) = lang(syntax) else { return Vec::new() };
    let errors = PARSERS.with(|p| syntax_errors(&mut p.borrow_mut(), lang, text.as_bytes()));
    errors
        .into_iter()
        .filter(|e| e.start < e.end && text.is_char_boundary(e.start) && text.is_char_boundary(e.end))
        .map(|e| Mark { range: e.start..e.end, message: said(e.missing.as_deref(), e.wide) })
        .collect()
}

/// Whether the parser finds fault with `text`. Asked of the committed
/// version of a file: the grammar has gaps (about one valid file in four
/// hundred is faulted), and in a file it already faults while it compiles,
/// its marks cannot be believed.
pub fn faulted(text: &str, syntax: Syntax) -> bool {
    text.len() <= LARGEST && !parser_marks(text, syntax).is_empty()
}

fn said(missing: Option<&str>, wide: bool) -> String {
    match missing {
        // A token, as opposed to the grammar's name for a kind of thing.
        Some(token) if !token.is_empty() && !token.chars().any(|c| c.is_alphanumeric() || c == '_') => {
            format!("Syntax: {token} expected after this")
        }
        Some(_) => "Syntax: something is missing after this".to_string(),
        None if wide => "Syntax: this does not parse. The mistake is here or in what follows it.".to_string(),
        None => "Syntax: this is not expected here".to_string(),
    }
}

/// The error a line of build output reports about a source file, if it is
/// one. Understands the Kotlin compiler (`e: file:///a/B.kt:3:7 …` and the
/// older `e: /a/B.kt: (3, 7): …`), KSP and kapt (`e: [ksp] /a/B.kt:3: …`)
/// and javac (`/a/B.java:3: error: …`).
pub fn build_error(line: &str) -> Option<BuildError> {
    let line = line.trim_end();
    let (rest, kotlin) = match line.strip_prefix("e: ") {
        Some(rest) => (rest, true),
        None => (line, false),
    };
    // "[ksp] " and the like.
    let rest = match rest.strip_prefix('[').and_then(|r| r.split_once("] ")) {
        Some((tag, after)) if kotlin && !tag.contains(' ') => after,
        _ => rest,
    };
    let (rest, uri) = match rest.strip_prefix("file://") {
        Some(rest) => (rest, true),
        None => (rest, false),
    };
    if !rest.starts_with('/') {
        return None;
    }
    let end = [".kts:", ".kt:", ".java:"].iter().filter_map(|ext| rest.find(ext).map(|i| i + ext.len() - 1)).min()?;
    let (path, after) = rest.split_at(end);
    let path = if uri { path.replace("%20", " ") } else { path.to_string() };

    let (line_no, col, message) = match after.strip_prefix(": (") {
        Some(old) => {
            let (place, message) = old.split_once("): ")?;
            let (l, c) = place.split_once(", ")?;
            (l.parse().ok()?, Some(c.parse().ok()?), message)
        }
        None => {
            let after = after.strip_prefix(':')?;
            let (l, after) = number(after)?;
            let (c, after) = match after.strip_prefix(':').and_then(number) {
                Some((c, after)) => (Some(c), after),
                None => (None, after),
            };
            let message = after.strip_prefix(':').unwrap_or(after);
            (l, c, message.strip_prefix(' ')?)
        }
    };
    let message = message.trim();
    let message = match message.strip_prefix("error: ") {
        Some(m) => m,
        // javac says what kind of line it is; a warning is not an error.
        None if !kotlin => return None,
        None => message,
    };
    if line_no == 0 || message.is_empty() {
        return None;
    }
    Some(BuildError {
        path: PathBuf::from(path),
        line: line_no,
        col: col.filter(|c| *c > 0),
        message: message.to_string(),
        text: None,
    })
}

fn number(s: &str) -> Option<(u32, &str)> {
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    Some((s[..digits].parse().ok()?, &s[digits..]))
}

/// Line `line` (from 1) of `text`, without the space around it.
pub fn line_text(text: &str, line: u32) -> Option<String> {
    text.lines().nth(line.checked_sub(1)? as usize).map(|l| l.trim().to_string())
}

/// How far from where the build saw it a line is still looked for.
const REACH: usize = 200;

/// Where the build's errors are in `text` now. An error whose line has been
/// changed since is left out: it may well be fixed.
pub fn build_marks(text: &str, errors: &[BuildError]) -> Vec<Mark> {
    if errors.is_empty() {
        return Vec::new();
    }
    let mut starts = vec![0];
    starts.extend(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1));
    let whole = |i: usize| -> &str {
        let end = starts.get(i + 1).map_or(text.len(), |next| next - 1);
        text[starts[i]..end].trim_end_matches('\r')
    };
    let mut marks: Vec<Mark> = Vec::new();
    for error in errors {
        let wanted = (error.line as usize).saturating_sub(1);
        let at = match &error.text {
            None => (wanted < starts.len()).then_some(wanted),
            Some(was) => {
                let same = |i: usize| i < starts.len() && whole(i).trim() == was;
                // The nearest line that still reads the same.
                (0..=REACH).flat_map(|d| [wanted.checked_sub(d), wanted.checked_add(d)]).flatten().find(|i| same(*i))
            }
        };
        let Some(at) = at else { continue };
        let line = whole(at);
        let indent = line.len() - line.trim_start().len();
        let all = starts[at] + indent..starts[at] + line.trim_end().len();
        // The column counts characters; the name there is what is wrong.
        let named = error.col.and_then(|col| {
            let from = line.char_indices().nth(col as usize - 1)?.0;
            let name = |c: char| c.is_alphanumeric() || c == '_';
            let len: usize = line[from..].chars().take_while(|c| name(*c)).map(char::len_utf8).sum();
            let len = if len == 0 { line[from..].chars().next()?.len_utf8() } else { len };
            Some(starts[at] + from..starts[at] + from + len)
        });
        let range = named.unwrap_or(all);
        if range.is_empty() {
            continue;
        }
        match marks.iter_mut().find(|m| m.range == range) {
            Some(mark) if !mark.message.contains(&error.message) => {
                mark.message.push('\n');
                mark.message.push_str(&error.message);
            }
            Some(_) => {}
            None => marks.push(Mark { range, message: error.message.clone() }),
        }
    }
    marks.sort_by_key(|m| (m.range.start, m.range.end));
    marks
}

#[cfg(test)]
#[path = "./problems_test.rs"]
mod problems_test;

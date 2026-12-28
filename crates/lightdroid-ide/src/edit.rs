//! Text operations behind the editor shortcuts: line edits, find in file and
//! find in files. All pure, so they can be tested without a window.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

pub fn byte_of_char(text: &str, char_idx: usize) -> usize {
    text.char_indices().nth(char_idx).map_or(text.len(), |(b, _)| b)
}

pub fn char_of_byte(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())].chars().count()
}

/// Byte range of a 1-based line, without its line break.
fn line_bounds(text: &str, line: u32) -> Option<(usize, usize)> {
    let mut start = 0;
    for (i, l) in text.split('\n').enumerate() {
        if i as u32 + 1 == line {
            return Some((start, start + l.len()));
        }
        start += l.len() + 1;
    }
    None
}

/// Byte range of the lines from `first` to `last`, 1-based, without the
/// line break of the last.
fn block_bounds(text: &str, (first, last): (u32, u32)) -> Option<(usize, usize)> {
    Some((line_bounds(text, first)?.0, line_bounds(text, last)?.1))
}

/// The first and last line, 1-based, of the chars `from..to`. A selection
/// that ends before the first character of a line leaves that line out.
pub fn lines_of_range(text: &str, from: usize, to: usize) -> (u32, u32) {
    let line = |at: usize| text[..byte_of_char(text, at)].matches('\n').count() as u32 + 1;
    let (first, last) = (line(from), line(to));
    let at_start = last > first && text[..byte_of_char(text, to)].ends_with('\n');
    (first, if at_start { last - 1 } else { last })
}

/// Char range of the lines from `first` to `last`.
pub fn range_of_lines(text: &str, lines: (u32, u32)) -> Option<(usize, usize)> {
    let (start, end) = block_bounds(text, lines)?;
    Some((char_of_byte(text, start), char_of_byte(text, end)))
}

/// Comments the lines, or uncomments them when every one is a comment. The
/// marks go in one column, at the least indented line; blank lines are left
/// alone. Returns false if nothing changed.
pub fn toggle_comments(text: &mut String, lines: (u32, u32), mark: &str) -> bool {
    if lines.0 == lines.1 {
        return toggle_comment(text, lines.0, mark);
    }
    let Some((start, end)) = block_bounds(text, lines) else { return false };
    let block = &text[start..end];
    let written = || block.split('\n').filter(|line| !line.trim().is_empty());
    let Some(first) = written().next() else { return false };
    let all = written().all(|line| line.trim_start().starts_with(mark));
    // The indentation every line has, whether of tabs or spaces.
    let indent = written().fold(&first[..first.len() - first.trim_start().len()], |common, line| {
        let same =
            common.char_indices().zip(line.chars()).find(|((_, a), b)| a != b).map_or(common.len(), |(c, _)| c.0);
        &common[..same.min(line.len())]
    });
    let changed: Vec<String> = block
        .split('\n')
        .map(|line| {
            let own = line.len() - line.trim_start().len();
            if line.trim().is_empty() {
                line.to_string()
            } else if all {
                let rest = &line[own + mark.len()..];
                format!("{}{}", &line[..own], rest.strip_prefix(' ').unwrap_or(rest))
            } else {
                format!("{indent}{mark} {}", &line[indent.len()..])
            }
        })
        .collect();
    let changed = changed.join("\n");
    text.replace_range(start..end, &changed);
    true
}

/// Adds or removes the language's comment mark on a line: `//`, or `#` in a
/// shell script. Returns false if nothing changed.
pub fn toggle_comment(text: &mut String, line: u32, mark: &str) -> bool {
    let Some((start, end)) = line_bounds(text, line) else { return false };
    let content = &text[start..end];
    if content.trim().is_empty() {
        return false;
    }
    let at = start + (content.len() - content.trim_start().len());
    if text[at..end].starts_with(mark) {
        let len = mark.len() + usize::from(text[at + mark.len()..end].starts_with(' '));
        text.replace_range(at..at + len, "");
    } else {
        text.insert_str(at, &format!("{mark} "));
    }
    true
}

/// Copies the lines from the first to the last below themselves.
pub fn duplicate_lines(text: &mut String, lines: (u32, u32)) -> bool {
    let Some((start, end)) = block_bounds(text, lines) else { return false };
    let last = line_bounds(text, lines.1).map_or(start, |(at, _)| at);
    // The last line of a Windows file has no line break of its own to copy.
    let windows = end == text.len() && !text[start..end].ends_with('\r') && text[..last].ends_with("\r\n");
    let copy = format!("{}{}", if windows { "\r\n" } else { "\n" }, &text[start..end]);
    text.insert_str(end, &copy);
    true
}

/// Takes the lines from the first to the last away.
pub fn delete_lines(text: &mut String, lines: (u32, u32)) -> bool {
    let Some((start, end)) = block_bounds(text, lines) else { return false };
    if end < text.len() {
        text.replace_range(start..end + 1, "");
    } else if start > 0 {
        // The break before the last line goes with it: both bytes of a Windows one.
        let windows = !text[start..end].ends_with('\r') && text[..start].ends_with("\r\n");
        text.replace_range(start - if windows { 2 } else { 1 }..end, "");
    } else {
        text.clear();
    }
    true
}

/// What Enter types at byte `at`: a line break, then the indentation of the
/// line being left, deeper by `step` after an opening bracket.
pub fn newline_indent(text: &str, at: usize, step: &str) -> String {
    let start = text[..at].rfind('\n').map_or(0, |p| p + 1);
    let mut before = &text[start..at];
    if before.is_empty() {
        // On an empty line, follow the code above it.
        before = text[..start].lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
    }
    let indent: String = before.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let opens = matches!(before.trim_end().as_bytes().last(), Some(b'{' | b'(' | b'['));
    // A line that is not indented as the rest of the file goes its own way.
    let step = match indent.chars().next() {
        Some('\t') => "\t",
        Some(_) if step == "\t" => "    ",
        _ => step,
    };
    format!("\n{indent}{}", if opens { step } else { "" })
}

/// What Tab does with chars `from..to` selected, or ⇧Tab when `back`: the
/// new text, and the chars selected in it. Over several lines it moves the
/// lines by `step`, and ⇧Tab moves the line the cursor is on; otherwise it
/// goes to the next stop. None when nothing changes.
pub fn tab(text: &str, (from, to): (usize, usize), back: bool, step: &str) -> Option<(String, (usize, usize))> {
    let (s, e) = (byte_of_char(text, from), byte_of_char(text, to));
    let many = text[s..e].contains('\n');
    if !back && !many {
        let start = text[..s].rfind('\n').map_or(0, |p| p + 1);
        let blanks = match step {
            "\t" => step.to_string(),
            _ => " ".repeat(step.len() - text[start..s].chars().count() % step.len()),
        };
        let at = from + blanks.len();
        return Some((format!("{}{blanks}{}", &text[..s], &text[e..]), (at, at)));
    }
    let lines = lines_of_range(text, from, to);
    let (start, end) = block_bounds(text, lines)?;
    let moved: String = text[start..end]
        .split_inclusive('\n')
        .map(|line| {
            if !back {
                return if line.trim().is_empty() { line.to_string() } else { format!("{step}{line}") };
            }
            let spaces = line.len() - line.trim_start_matches(' ').len();
            // Back to a stop, when it is between two.
            let size = if step == "\t" { 4 } else { step.len() };
            let by = match spaces {
                0 => usize::from(line.starts_with('\t')),
                n if n % size == 0 => size,
                n => n % size,
            };
            line[by..].to_string()
        })
        .collect();
    if moved == text[start..end] {
        return None;
    }
    let shorter = (end - start) - moved.len().min(end - start);
    let new = format!("{}{moved}{}", &text[..start], &text[end..]);
    let selected = if many {
        range_of_lines(&new, lines)?
    } else {
        let first = char_of_byte(text, start);
        (from.saturating_sub(shorter).max(first), to.saturating_sub(shorter).max(first))
    };
    Some((new, selected))
}

/// The closing bracket that follows byte `at` on its line, with only
/// spaces between, when there is code before `at` on that line: Enter there
/// sends the bracket to a line of its own.
pub fn closer_ahead(text: &str, at: usize) -> Option<usize> {
    let start = text[..at].rfind('\n').map_or(0, |p| p + 1);
    if text[start..at].trim().is_empty() {
        return None;
    }
    let rest = &text[at..];
    let skip = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    matches!(rest.as_bytes().get(skip), Some(b'}' | b')' | b']')).then_some(at + skip)
}

/// The indentation of the line byte `at` is on.
pub fn indent_at(text: &str, at: usize) -> &str {
    let start = text[..at].rfind('\n').map_or(0, |p| p + 1);
    let line = &text[start..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// The closing half of a bracket or quote.
fn closer_of(open: char) -> Option<char> {
    Some(match open {
        '{' => '}',
        '(' => ')',
        '[' => ']',
        '"' => '"',
        '\'' => '\'',
        _ => return None,
    })
}

/// What Enter adds after the cursor when it sits between a bracket pair, as
/// in `{|}`: the closing bracket goes to a line of its own, at the
/// indentation of the line that opened it.
pub fn newline_closing(text: &str, start: usize, end: usize) -> Option<String> {
    let open = text[..start].chars().next_back().filter(|c| matches!(c, '{' | '(' | '['))?;
    if text[end..].chars().next() != closer_of(open) {
        return None;
    }
    let line = text[..start].rfind('\n').map_or(0, |p| p + 1);
    let indent: String = text[line..start].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    Some(format!("\n{indent}"))
}

/// What typing `ch` at byte `at` does beyond inserting it: the text to
/// insert in its place and how many characters the cursor moves. An opening
/// bracket or quote brings its closing half; a closing one typed in front of
/// itself steps over it. `None` leaves the key to the editor.
pub fn auto_pair(text: &str, at: usize, ch: char) -> Option<(&'static str, usize)> {
    let prev = text[..at].chars().next_back();
    let next = text[at..].chars().next();
    let quote = matches!(ch, '"' | '\'');
    if next == Some(ch) && (quote || matches!(ch, '}' | ')' | ']')) {
        // Not through the middle of an escape such as \".
        return (prev != Some('\\')).then_some(("", 1));
    }
    let room = next.is_none_or(|c| c.is_whitespace() || matches!(c, '}' | ')' | ']' | ',' | ';' | '.' | ':'));
    // A quote after a letter is an apostrophe or the end of a string, and one
    // after a quote is a raw string being opened.
    let apostrophe = quote && prev.is_some_and(|c| c.is_alphanumeric() || matches!(c, '\\' | '"' | '\'' | '_'));
    if !room || apostrophe {
        return None;
    }
    Some((
        match ch {
            '{' => "{}",
            '(' => "()",
            '[' => "[]",
            '"' => "\"\"",
            '\'' => "\'\'",
            _ => return None,
        },
        1,
    ))
}

/// True when Backspace at byte `at` should take an empty pair such as `()`
/// away in one go.
pub fn empty_pair(text: &str, at: usize) -> bool {
    let open = text[..at].chars().next_back();
    open.and_then(closer_of).is_some_and(|close| text[at..].starts_with(close))
}

/// `text` with the name `old` changed to `new` at the given places only:
/// 1-based line and column of each. A place where `old` is no longer a whole
/// word on that line is left alone. Returns the text and how many changed.
pub fn rename_at(text: &str, spots: &[(u32, u32)], old: &str, new: &str) -> (String, usize) {
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    let mut at: Vec<usize> = spots
        .iter()
        .filter_map(|&(line, col)| {
            let from = *starts.get(line.checked_sub(1)? as usize)?;
            let row = text[from..].lines().next().unwrap_or("");
            // The column counts characters; the search wants bytes.
            let byte = row.char_indices().nth(col.saturating_sub(1) as usize).map_or(row.len(), |(i, _)| i);
            crate::scope::name_offset(row, old, byte as u32 + 1).map(|i| from + i)
        })
        .collect();
    at.sort_unstable();
    at.dedup();
    let mut out = text.to_string();
    for &i in at.iter().rev() {
        out.replace_range(i..i + old.len(), new);
    }
    (out, at.len())
}

/// The line (from 1) where a Kotlin or Java file starts saying something of
/// its own: the first line after the licence comment, the package and the
/// imports. A comment or annotation that belongs to the first declaration
/// comes after the imports, so it is that line. 1 when there is nothing to
/// skip, or nothing after it.
pub fn first_declaration_line(text: &str) -> u32 {
    let comment = |line: &str| line.starts_with("//") || line.starts_with("/*");
    let (mut in_comment, mut seen_header, mut first) = (false, false, None);
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if in_comment {
            in_comment = !line.contains("*/");
            continue;
        }
        if line.is_empty() {
            continue;
        }
        if line.starts_with("package ") || line.starts_with("import ") || line.starts_with("@file:") {
            // Whatever came before it was the licence, not a declaration.
            (seen_header, first) = (true, None);
            continue;
        }
        first = first.or(Some(i as u32 + 1));
        if comment(line) {
            in_comment = line.starts_with("/*") && !line.contains("*/");
        } else {
            // Code: the file starts here, or at the comment just above it.
            return if seen_header { first.unwrap_or(1) } else { 1 };
        }
    }
    1
}

/// How a line differs from the version it is compared with.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Change {
    Same,
    Added,
    Modified,
    /// Lines were removed just above this one.
    RemovedAbove,
}

/// One entry per line of `new`, compared with `base`.
pub fn line_changes(base: &str, new: &str) -> Vec<Change> {
    use similar::DiffOp;
    let diff = similar::TextDiff::configure().timeout(std::time::Duration::from_millis(150)).diff_lines(base, new);
    let lines = new.split('\n').count();
    let mut out = vec![Change::Same; lines];
    let mut set = |range: std::ops::Range<usize>, change: Change| {
        for i in range {
            if let Some(slot) = out.get_mut(i) {
                *slot = change;
            }
        }
    };
    for op in diff.ops() {
        match *op {
            DiffOp::Equal { .. } => {}
            DiffOp::Insert { new_index, new_len, .. } => set(new_index..new_index + new_len, Change::Added),
            DiffOp::Replace { new_index, new_len, .. } => set(new_index..new_index + new_len, Change::Modified),
            DiffOp::Delete { new_index, .. } => {
                let at = new_index.min(lines.saturating_sub(1));
                set(at..at + 1, Change::RemovedAbove);
            }
        }
    }
    out
}

/// How a search matches.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Opts {
    /// Match case exactly. When off, a lower-case query ignores case and a
    /// query with a capital letter is still exact.
    pub case: bool,
    /// Whole words only.
    pub words: bool,
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

/// Every match as a byte range, in order and without overlaps.
pub fn matches(text: &str, query: &str, opts: Opts) -> Vec<(usize, usize)> {
    if query.is_empty() {
        return Vec::new();
    }
    let exact = opts.case || query.chars().any(|c| c.is_uppercase());
    // ASCII folding keeps byte offsets the same.
    let folded = (!exact).then(|| (text.to_ascii_lowercase(), query.to_ascii_lowercase()));
    let (hay, needle) = match &folded {
        Some((h, n)) => (h.as_str(), n.as_str()),
        None => (text, query),
    };
    let b = text.as_bytes();
    hay.match_indices(needle)
        .map(|(i, _)| (i, i + needle.len()))
        .filter(|&(s, e)| !opts.words || ((s == 0 || !is_word(b[s - 1])) && b.get(e).is_none_or(|c| !is_word(*c))))
        .collect()
}

/// Next match as a byte range. Forward: the first match starting at or after
/// `from`. Backward: the last match ending at or before `from`. Both wrap.
pub fn find(text: &str, query: &str, from: usize, forward: bool, opts: Opts) -> Option<(usize, usize)> {
    let all = matches(text, query, opts);
    if forward {
        all.iter().find(|m| m.0 >= from).or(all.first()).copied()
    } else {
        all.iter().rev().find(|m| m.1 <= from).or(all.last()).copied()
    }
}

pub fn count(text: &str, query: &str, opts: Opts) -> usize {
    matches(text, query, opts).len()
}

/// `text` with every match replaced, and how many there were.
pub fn replace_all(text: &str, query: &str, with: &str, opts: Opts) -> (String, usize) {
    let all = matches(text, query, opts);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for &(s, e) in &all {
        out.push_str(&text[at..s]);
        out.push_str(with);
        at = e;
    }
    out.push_str(&text[at..]);
    (out, all.len())
}

/// `*` matches any run of characters; everything else is literal.
fn glob(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < n.len() {
        if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if i < p.len() && p[i].eq_ignore_ascii_case(&n[j]) {
            i += 1;
            j += 1;
        } else if let Some(s) = star {
            i = s + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// Whether a project-relative file is inside `dir` (empty: anywhere) and its
/// name fits the mask: `*.kt`, or several separated by commas or spaces.
pub fn in_scope(rel: &str, dir: &str, mask: &str) -> bool {
    let dir = dir.trim_matches('/');
    if !dir.is_empty() && !rel.strip_prefix(dir).is_some_and(|r| r.starts_with('/')) {
        return false;
    }
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let mut masks = mask.split([',', ' ']).filter(|m| !m.is_empty()).peekable();
    masks.peek().is_none() || masks.any(|m| glob(m, name))
}

pub fn searchable(root: &Path, rel: &str) -> Option<String> {
    let ext = rel.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    if BINARY.contains(&ext.as_str()) {
        return None;
    }
    let path = root.join(rel);
    if std::fs::metadata(&path).map_or(true, |m| m.len() > 2 * 1024 * 1024) {
        return None;
    }
    std::fs::read_to_string(&path).ok()
}

/// Replaces every match in the given files on disk. Returns files changed,
/// replacements made, and the files that could not be written.
pub fn replace_in_files(
    root: &Path,
    files: &[String],
    query: &str,
    with: &str,
    opts: Opts,
) -> (usize, usize, Vec<String>) {
    let (mut changed, mut total, mut failed) = (0, 0, Vec::new());
    for rel in files {
        let Some(text) = searchable(root, rel) else { continue };
        let (new, n) = replace_all(&text, query, with, opts);
        if n == 0 {
            continue;
        }
        match std::fs::write(root.join(rel), new) {
            Ok(()) => {
                changed += 1;
                total += n;
            }
            Err(_) => failed.push(rel.clone()),
        }
    }
    (changed, total, failed)
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextHit {
    pub rel: String,
    pub line: u32,
    pub col: u32,
    pub text: String,
}

const BINARY: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "ico", "pdf", "jar", "aar", "apk", "aab", "so", "dex", "ttf", "otf", "woff",
    "woff2", "zip", "gz", "7z", "rar", "tar", "tgz", "bz2", "xz", "zst", "keystore", "jks", "mp3", "mp4", "wav", "ogg",
    "bin", "class", "db", "sqlite", "lottie",
];

/// Searches every text file for `query`, reporting each matching line once.
/// Returns the hits in path order and whether the search stopped at `limit`.
/// Setting `stop` ends the search early, for one that has been overtaken.
pub fn search_files(
    root: &Path,
    files: &[String],
    query: &str,
    opts: Opts,
    limit: usize,
    stop: &AtomicBool,
) -> (Vec<TextHit>, bool) {
    if query.is_empty() {
        return (Vec::new(), false);
    }
    let found = AtomicUsize::new(0);
    let hits: Mutex<Vec<TextHit>> = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(12);
    let chunk = files.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for part in files.chunks(chunk) {
            let (found, hits) = (&found, &hits);
            scope.spawn(move || {
                let mut local = Vec::new();
                for rel in part {
                    if found.load(Ordering::Relaxed) >= limit || stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let Some(text) = searchable(root, rel) else { continue };
                    for (i, line) in text.lines().enumerate() {
                        if let Some(&(pos, _)) = matches(line, query, opts).first() {
                            let shown: String = line.trim().chars().take(240).collect();
                            local.push(TextHit {
                                rel: rel.clone(),
                                line: i as u32 + 1,
                                col: line[..pos].chars().count() as u32 + 1,
                                text: shown,
                            });
                            found.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
                hits.lock().unwrap().append(&mut local);
            });
        }
    });
    let mut hits = hits.into_inner().unwrap();
    hits.sort();
    let capped = hits.len() >= limit;
    hits.truncate(limit);
    (hits, capped)
}

#[cfg(test)]
#[path = "./edit_test.rs"]
mod edit_test;

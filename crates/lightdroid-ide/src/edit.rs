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

/// Adds or removes `//` on a line. Returns false if nothing changed.
pub fn toggle_comment(text: &mut String, line: u32) -> bool {
    let Some((start, end)) = line_bounds(text, line) else { return false };
    let content = &text[start..end];
    if content.trim().is_empty() {
        return false;
    }
    let at = start + (content.len() - content.trim_start().len());
    if text[at..end].starts_with("//") {
        let len = if text[at + 2..end].starts_with(' ') { 3 } else { 2 };
        text.replace_range(at..at + len, "");
    } else {
        text.insert_str(at, "// ");
    }
    true
}

pub fn duplicate_line(text: &mut String, line: u32) -> bool {
    let Some((start, end)) = line_bounds(text, line) else { return false };
    // The last line of a Windows file has no line break of its own to copy.
    let windows = end == text.len() && !text[start..end].ends_with('\r') && text[..start].ends_with("\r\n");
    let copy = format!("{}{}", if windows { "\r\n" } else { "\n" }, &text[start..end]);
    text.insert_str(end, &copy);
    true
}

pub fn delete_line(text: &mut String, line: u32) -> bool {
    let Some((start, end)) = line_bounds(text, line) else { return false };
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
/// line being left, one step deeper after an opening bracket.
pub fn newline_indent(text: &str, at: usize) -> String {
    let start = text[..at].rfind('\n').map_or(0, |p| p + 1);
    let mut before = &text[start..at];
    if before.is_empty() {
        // On an empty line, follow the code above it.
        before = text[..start].lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
    }
    let indent: String = before.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let opens = matches!(before.trim_end().as_bytes().last(), Some(b'{' | b'(' | b'['));
    let step = if indent.starts_with('\t') { "\t" } else { "    " };
    format!("\n{indent}{}", if opens { step } else { "" })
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

fn searchable(root: &Path, rel: &str) -> Option<String> {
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
    "woff2", "zip", "gz", "keystore", "jks", "mp3", "mp4", "wav", "ogg", "bin", "class", "db", "sqlite", "lottie",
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
mod tests {
    use super::*;

    #[test]
    fn line_edits() {
        let mut t = "a\n    val x = 1\n\nlast".to_string();
        assert!(toggle_comment(&mut t, 2));
        assert_eq!(t, "a\n    // val x = 1\n\nlast");
        assert!(toggle_comment(&mut t, 2));
        assert_eq!(t, "a\n    val x = 1\n\nlast");
        assert!(!toggle_comment(&mut t, 3), "blank lines are left alone");
        assert!(!toggle_comment(&mut t, 9));
        let mut c = "//x".to_string();
        assert!(toggle_comment(&mut c, 1));
        assert_eq!(c, "x");

        assert!(duplicate_line(&mut t, 2));
        assert_eq!(t, "a\n    val x = 1\n    val x = 1\n\nlast");
        assert!(delete_line(&mut t, 2));
        assert_eq!(t, "a\n    val x = 1\n\nlast");
        assert!(delete_line(&mut t, 4));
        assert_eq!(t, "a\n    val x = 1\n");
        assert!(delete_line(&mut t, 1));
        assert_eq!(t, "    val x = 1\n");
        let mut one = "only".to_string();
        assert!(delete_line(&mut one, 1));
        assert_eq!(one, "");
    }

    #[test]
    fn find_wraps_and_is_smart_case() {
        let t = "Foo foo FOO é foo";
        assert_eq!(find(t, "foo", 0, true, Opts::default()), Some((0, 3)));
        assert_eq!(find(t, "foo", 1, true, Opts::default()), Some((4, 7)));
        assert_eq!(find(t, "foo", 16, true, Opts::default()), Some((0, 3)), "wraps to the start");
        assert_eq!(find(t, "foo", 4, false, Opts::default()), Some((0, 3)));
        assert_eq!(find(t, "foo", 0, false, Opts::default()), Some((15, 18)), "wraps to the end");
        assert_eq!(find(t, "FOO", 0, true, Opts::default()), Some((8, 11)), "capitals match exactly");
        assert_eq!(find(t, "nope", 0, true, Opts::default()), None);
        assert_eq!(find(t, "", 0, true, Opts::default()), None);
        assert_eq!(count(t, "foo", Opts::default()), 4);
        assert_eq!(count(t, "Foo", Opts::default()), 1);
        assert_eq!(char_of_byte(t, 15), 14);
        assert_eq!(byte_of_char(t, 14), 15);
    }

    #[test]
    fn searches_files() {
        let dir = std::env::temp_dir().join(format!("lightdroid-edit-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.kt"), "val x = 1\n  fun payNow() {}\n").unwrap();
        std::fs::write(dir.join("sub/b.xml"), "<Pay android:id=\"@+id/pay\" />\n").unwrap();
        std::fs::write(dir.join("c.png"), "pay").unwrap();
        let files: Vec<String> = ["a.kt", "sub/b.xml", "c.png", "missing.kt"].map(String::from).to_vec();
        let (hits, capped) = search_files(&dir, &files, "pay", Opts::default(), 100, &AtomicBool::new(false));
        assert!(!capped);
        assert_eq!(
            hits.iter().map(|h| (h.rel.as_str(), h.line, h.col)).collect::<Vec<_>>(),
            [("a.kt", 2, 7), ("sub/b.xml", 1, 2)]
        );
        assert_eq!(hits[0].text, "fun payNow() {}");
        let (hits, _) = search_files(&dir, &files, "Pay", Opts::default(), 100, &AtomicBool::new(false));
        assert_eq!(hits.len(), 1, "capital letter makes it exact");
        let (hits, capped) = search_files(&dir, &files, "pay", Opts::default(), 1, &AtomicBool::new(false));
        assert!(capped && hits.len() == 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn options_scope_and_replace() {
        let t = "pay Pay payNow repay pay_x pay";
        let words = Opts { words: true, ..Default::default() };
        let exact = Opts { case: true, ..Default::default() };
        assert_eq!(count(t, "pay", Opts::default()), 6);
        assert_eq!(count(t, "pay", words), 3, "pay, Pay and the last pay");
        assert_eq!(count(t, "pay", exact), 5);
        assert_eq!(count(t, "pay", Opts { case: true, words: true }), 2);
        assert_eq!(
            replace_all(t, "pay", "bill", Opts { case: true, words: true }),
            ("bill Pay payNow repay pay_x bill".to_string(), 2)
        );
        assert_eq!(replace_all("aaa", "aa", "b", exact), ("ba".to_string(), 1));
        assert_eq!(replace_all(t, "", "x", exact).1, 0);

        assert!(in_scope("app/src/A.kt", "", ""));
        assert!(in_scope("app/src/A.kt", "app/src", "*.kt"));
        assert!(in_scope("app/src/A.kt", "app/", "*.xml, *.KT"));
        assert!(!in_scope("app/src/A.kt", "app/sr", "*"));
        assert!(!in_scope("app/src/A.kt", "lib", ""));
        assert!(!in_scope("app/src/A.kt", "", "*.xml"));
        assert!(in_scope("app/build.gradle", "", "build*"));

        let dir = std::env::temp_dir().join(format!("lightdroid-replace-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.kt"), "class Pay\nval p = Pay()\nval payer = 1\n").unwrap();
        std::fs::write(dir.join("b.kt"), "nothing here\n").unwrap();
        let files: Vec<String> = ["a.kt", "b.kt", "gone.kt"].map(String::from).to_vec();
        let (changed, total, failed) = replace_in_files(&dir, &files, "Pay", "Bill", Opts { case: true, words: true });
        assert_eq!((changed, total, failed.len()), (1, 2, 0));
        assert_eq!(std::fs::read_to_string(dir.join("a.kt")).unwrap(), "class Bill\nval p = Bill()\nval payer = 1\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn enter_and_changes() {
        let t = "class A {\n    val x = 1\n\tfun f() {\n}";
        assert_eq!(newline_indent(t, 9), "\n    ", "deeper after an opening brace");
        assert_eq!(newline_indent(t, 23), "\n    ", "same indentation");
        assert_eq!(newline_indent(t, 14), "\n    ", "cursor in the middle of a line");
        assert_eq!(newline_indent(t, 34), "\n\t\t", "tabs stay tabs");
        assert_eq!(newline_indent(t, t.len()), "\n");
        assert_eq!(newline_indent("", 0), "\n");
        let blank = "class A {\n    val x = 1\n\n}";
        assert_eq!(newline_indent(blank, 24), "\n    ", "an empty line follows the code above");
        assert_eq!(newline_indent("fun f() {\n\n}", 10), "\n    ");
    }

    #[test]
    fn renames_only_the_places_given() {
        let text = "val ok = Success()\nval other = Result.Success\nSuccess.also { Success }\n";
        // The first line, and the second Success of the third.
        let (out, n) = rename_at(text, &[(1, 10), (3, 16)], "Success", "Done");
        assert_eq!(out, "val ok = Done()\nval other = Result.Success\nSuccess.also { Done }\n");
        assert_eq!(n, 2);
        // The same place twice counts once; a line without the name is skipped.
        let (out, n) = rename_at("a\nfoo(foo)\n", &[(2, 1), (2, 1), (1, 1), (9, 1)], "foo", "bar");
        assert_eq!((out.as_str(), n), ("a\nbar(foo)\n", 1));
        // Part of a longer name is not the name.
        assert_eq!(rename_at("fooBar", &[(1, 1)], "foo", "x").1, 0);
        // Columns count characters, not bytes.
        assert_eq!(rename_at("é(foo)", &[(1, 3)], "foo", "x").0, "é(x)");
    }

    #[test]
    fn a_closing_bracket_ahead_is_found() {
        let text = "    if (a) {\n        throw B(c) }\n    }\n";
        let at = text.find(" }").unwrap();
        assert_eq!(closer_ahead(text, at), Some(at + 1));
        assert_eq!(closer_ahead(text, at + 1), Some(at + 1));
        // Inside the call, the call's own bracket.
        assert_eq!(closer_ahead(text, text.find("c)").unwrap() + 1), Some(text.find("c)").unwrap() + 1));
        // Not with code in between, nor on a line with nothing before.
        assert_eq!(closer_ahead(text, text.find("B(").unwrap()), None);
        assert_eq!(closer_ahead(text, text.rfind("    }").unwrap() + 4), None);
        assert_eq!(indent_at(text, at), "        ");
        assert_eq!(indent_at(text, 6), "    ");
        assert_eq!(indent_at("a", 1), "");
    }

    #[test]
    fn brackets_and_quotes_come_in_pairs() {
        assert_eq!(auto_pair("if (x) ", 7, '{'), Some(("{}", 1)));
        assert_eq!(auto_pair("foo", 3, '('), Some(("()", 1)));
        assert_eq!(auto_pair("f()", 2, ')'), Some(("", 1)), "typing the closing half steps over it");
        assert_eq!(auto_pair("f(x", 1, '('), None, "not in front of a word");
        assert_eq!(auto_pair("val s = ", 8, '"'), Some(("\"\"", 1)));
        assert_eq!(auto_pair("val s = \"\"", 9, '"'), Some(("", 1)));
        assert_eq!(auto_pair("// don", 6, '\''), None, "an apostrophe");
        assert_eq!(auto_pair("val s = \"\"", 10, '"'), None, "a raw string being opened");
        assert_eq!(auto_pair("x", 1, 'a'), None);

        assert!(empty_pair("f()", 2));
        assert!(!empty_pair("f(x)", 2));

        let t = "    if (x) {}";
        assert_eq!(newline_closing(t, 12, 12).as_deref(), Some("\n    "), "the brace gets its own line");
        assert_eq!(newline_closing("f(a)", 2, 2), None);
        assert_eq!(newline_closing("x = 1", 5, 5), None);

        use Change::*;
        let base = "a\nb\nc\nd\n";
        assert_eq!(line_changes(base, base), vec![Same; 5]);
        assert_eq!(line_changes(base, "a\nb\nnew\nc\nd\n"), [Same, Same, Added, Same, Same, Same]);
        assert_eq!(line_changes(base, "a\nB\nc\nd\n"), [Same, Modified, Same, Same, Same]);
        assert_eq!(line_changes(base, "a\nc\nd\n"), [Same, RemovedAbove, Same, Same]);
        assert_eq!(line_changes(base, "a\nb\nc\n"), [Same, Same, Same, RemovedAbove]);
    }

    use crate::fuzz::Rng;

    /// Pieces of text that line edits have to cope with: both kinds of line
    /// break, tabs, brackets, quotes and characters of two, three and four bytes.
    const PIECES: &[&str] = &[
        "a",
        "foo",
        "Foo",
        "1",
        "_",
        " ",
        "    ",
        "\t",
        "\n",
        "\n",
        "\r\n",
        "//",
        "// ",
        "{",
        "}",
        "(",
        ")",
        "[",
        "]",
        "\"",
        "'",
        "\\",
        ".",
        "é",
        "日本",
        "\u{1F600}",
        "e\u{301}",
    ];

    /// A byte offset in `text` that is on a char boundary.
    fn boundary(rng: &mut Rng, text: &str) -> usize {
        let mut at = rng.below(text.len() + 1);
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    fn lines_of(text: &str) -> u32 {
        text.split('\n').count() as u32
    }

    #[test]
    fn comments_on_any_line() {
        let toggled = |text: &str, line: u32| {
            let mut t = text.to_string();
            toggle_comment(&mut t, line).then_some(t)
        };
        assert_eq!(toggled("", 1), None, "nothing to comment in an empty file");
        assert_eq!(toggled("x", 0), None, "lines count from one");
        assert_eq!(toggled("x", 1).as_deref(), Some("// x"));
        assert_eq!(toggled("x\n", 2), None, "the empty last line");
        assert_eq!(toggled("x\n", 3), None);
        assert_eq!(toggled("a\nb", 2).as_deref(), Some("a\n// b"), "last line without a line break");
        assert_eq!(toggled("\tx", 1).as_deref(), Some("\t// x"), "after the indentation, tabs included");
        assert_eq!(toggled("  //x", 1).as_deref(), Some("  x"));
        assert_eq!(toggled("  // x", 1).as_deref(), Some("  x"));
        assert_eq!(toggled("//  x", 1).as_deref(), Some(" x"), "one space goes with the slashes, not all");
        assert_eq!(toggled("x // why", 1).as_deref(), Some("// x // why"), "a comment at the end is not the line's");
        // Windows line breaks stay where they are.
        assert_eq!(toggled("x\r\ny\r\n", 1).as_deref(), Some("// x\r\ny\r\n"));
        assert_eq!(toggled("x\r\ny\r\n", 2).as_deref(), Some("x\r\n// y\r\n"));
        assert_eq!(toggled("x\r\n\r\ny", 2), None, "a blank line of a Windows file");
        // Characters of more than one byte, before and after the slashes.
        assert_eq!(toggled("é\n  日本 = \u{1F600}\n", 2).as_deref(), Some("é\n  // 日本 = \u{1F600}\n"));
        assert_eq!(toggled("//é", 1).as_deref(), Some("é"));
        assert_eq!(toggled("\u{a0}x", 1).as_deref(), Some("\u{a0}// x"), "a no-break space is indentation too");
    }

    #[test]
    fn duplicates_and_deletes_at_the_edges() {
        let dup = |text: &str, line: u32| {
            let mut t = text.to_string();
            duplicate_line(&mut t, line).then_some(t)
        };
        let del = |text: &str, line: u32| {
            let mut t = text.to_string();
            delete_line(&mut t, line).then_some(t)
        };
        assert_eq!(dup("", 1).as_deref(), Some("\n"));
        assert_eq!(dup("a", 1).as_deref(), Some("a\na"));
        assert_eq!(dup("a\n", 1).as_deref(), Some("a\na\n"));
        assert_eq!(dup("a\n", 2).as_deref(), Some("a\n\n"));
        assert_eq!(dup("a\n", 3), None);
        assert_eq!(dup("a", 0), None);
        assert_eq!(dup("é\n日本\n\u{1F600}", 2).as_deref(), Some("é\n日本\n日本\n\u{1F600}"));
        assert_eq!(dup("\tx {\n}", 1).as_deref(), Some("\tx {\n\tx {\n}"));
        // A Windows file keeps its line breaks, on the last line as well.
        assert_eq!(dup("a\r\nb\r\n", 1).as_deref(), Some("a\r\na\r\nb\r\n"));
        assert_eq!(dup("a\r\nb", 2).as_deref(), Some("a\r\nb\r\nb"));

        assert_eq!(del("", 1).as_deref(), Some(""));
        assert_eq!(del("", 2), None);
        assert_eq!(del("a", 0), None);
        assert_eq!(del("a\nb", 1).as_deref(), Some("b"));
        assert_eq!(del("a\nb", 2).as_deref(), Some("a"));
        assert_eq!(del("a\n", 2).as_deref(), Some("a"), "the empty last line takes the break before it");
        assert_eq!(del("\n\n", 2).as_deref(), Some("\n"));
        assert_eq!(del("é\n日本\n\u{1F600}", 2).as_deref(), Some("é\n\u{1F600}"));
        assert_eq!(del("é\n日本\n\u{1F600}", 3).as_deref(), Some("é\n日本"));
        assert_eq!(del("a\r\nb\r\nc", 2).as_deref(), Some("a\r\nc"));
        assert_eq!(del("a\r\nb", 2).as_deref(), Some("a"), "no stray carriage return is left behind");
        assert_eq!(del("a\r\nb\r\n", 3).as_deref(), Some("a\r\nb"));
    }

    #[test]
    fn enter_keeps_the_indentation() {
        // Windows line breaks: the cursor before and after the carriage return.
        assert_eq!(newline_indent("  a\r\n  b", 3), "\n  ");
        assert_eq!(newline_indent("\tif (x) {\r\n", 9), "\n\t\t");
        // Mixed indentation is copied as it is; the step follows its first character.
        assert_eq!(newline_indent(" \tf(", 4), "\n \t    ");
        assert_eq!(newline_indent("\t f[", 4), "\n\t \t");
        // Spaces after the bracket do not hide it.
        assert_eq!(newline_indent("  f(  ", 6), "\n      ");
        // Only what is before the cursor counts.
        assert_eq!(newline_indent("  f() {", 3), "\n  ");
        assert_eq!(newline_indent("  f() {", 4), "\n      ", "right after the round bracket");
        // In the indentation itself, and at the very start.
        assert_eq!(newline_indent("    x", 2), "\n  ");
        assert_eq!(newline_indent("x", 0), "\n");
        // Blank lines all the way up.
        assert_eq!(newline_indent("\n\n\n", 2), "\n");
        assert_eq!(newline_indent("  é = 日本(", "  é = 日本(".len()), "\n      ");
        assert_eq!(newline_indent("\u{1F600}", 4), "\n");
    }

    #[test]
    fn pairs_with_wide_characters_and_at_the_edges() {
        assert_eq!(auto_pair("", 0, '"'), Some(("\"\"", 1)));
        assert_eq!(auto_pair("", 0, '['), Some(("[]", 1)));
        assert_eq!(auto_pair("é", 2, '('), Some(("()", 1)));
        assert_eq!(auto_pair("(é", 1, '('), None, "no room in front of a letter of any alphabet");
        assert_eq!(auto_pair("日", 3, '\''), None, "after a letter it is an apostrophe");
        assert_eq!(auto_pair("\u{1F600}", 4, '\''), Some(("''", 1)));
        assert_eq!(auto_pair("x = ;", 4, '\''), Some(("''", 1)));
        assert_eq!(auto_pair("\\\"", 1, '"'), None, "the quote of an escape is not stepped over");
        assert_eq!(auto_pair("x)", 1, ')'), Some(("", 1)));
        assert_eq!(auto_pair("x)", 1, ']'), None, "another closing bracket is just typed");
        assert_eq!(auto_pair("f()", 2, '('), Some(("()", 1)), "room before a closing bracket");
        assert_eq!(auto_pair("a b", 1, '{'), Some(("{}", 1)));
        assert_eq!(auto_pair("a\r\n", 1, '('), Some(("()", 1)));

        for pair in ["()", "[]", "{}", "\"\"", "''"] {
            assert!(empty_pair(pair, 1), "{pair}");
            assert!(!empty_pair(pair, 0) && !empty_pair(pair, 2), "{pair}");
        }
        assert!(!empty_pair("(]", 1) && !empty_pair("é)", 2) && !empty_pair("", 0));
        assert!(empty_pair("日本()", 7));

        assert_eq!(newline_closing("[]", 1, 1).as_deref(), Some("\n"));
        assert_eq!(newline_closing("\t\tf({})", 5, 5).as_deref(), Some("\n\t\t"));
        assert_eq!(newline_closing("  {abc}", 3, 6).as_deref(), Some("\n  "), "with what is between them selected");
        assert_eq!(newline_closing("{)", 1, 1), None);
        assert_eq!(newline_closing("{}", 0, 0), None);
        assert_eq!(newline_closing("{}", 2, 2), None);
        assert_eq!(newline_closing("\"\"", 1, 1), None, "quotes stay on one line");
        assert_eq!(newline_closing("é{}", 3, 3).as_deref(), Some("\n"));

        assert_eq!(closer_ahead("é = f(日本 \t)", 13), Some(15));
        assert_eq!(closer_ahead("x", 1), None);
        assert_eq!(closer_ahead("", 0), None);
        assert_eq!(closer_ahead("a\n  )", 2), None, "a bracket alone on its line stays");
        assert_eq!(indent_at("a\n\t  b\n c", 6), "\t  ");
        assert_eq!(indent_at("a\n\t  b\n c", 2), "\t  ", "from inside the indentation");
        assert_eq!(indent_at("", 0), "");
        assert_eq!(indent_at("  \r\n", 2), "  ");
    }

    #[test]
    fn finds_across_lines_and_wide_characters() {
        let plain = Opts::default();
        let words = Opts { words: true, ..plain };
        let exact = Opts { case: true, ..plain };
        assert_eq!(matches("", "a", plain), []);
        assert_eq!(matches("a", "", plain), []);
        assert_eq!(matches("a", "aa", plain), []);
        assert_eq!(matches("aaaa", "aa", plain), [(0, 2), (2, 4)], "matches do not overlap");
        assert_eq!(matches("a\nb\na\nb", "a\nb", plain), [(0, 3), (4, 7)]);
        assert_eq!(matches("a\r\nb", "\r\n", plain), [(1, 3)]);
        assert_eq!(matches("x\ty", "\t", plain), [(1, 2)]);
        // Only ASCII letters fold: offsets stay those of the text.
        assert_eq!(matches("ÉCOLE école Ecole", "école", plain), [(7, 13)]);
        assert_eq!(matches("ÉCOLE école Ecole", "cole", plain), [(2, 6), (9, 13), (15, 19)]);
        assert_eq!(matches("ÉCOLE école", "École", plain), [], "a capital, accented or not, asks for an exact match");
        assert_eq!(matches("日本語 日本", "日本", plain), [(0, 6), (10, 16)]);
        assert_eq!(matches("a\u{1F600}b\u{1F600}", "\u{1F600}", plain), [(1, 5), (6, 10)]);
        assert_eq!(matches("FOO foo", "foo", exact), [(4, 7)]);
        // A letter of any alphabet next to the match makes it part of a longer word.
        assert_eq!(matches("caféfoo foo foo_ (foo)", "foo", words), [(9, 12), (19, 22)]);
        assert_eq!(matches("日本foo foo日本 foo", "foo", words), [(20, 23)]);
        assert_eq!(matches("a.b a_b", "a", words), [(0, 1)]);
        assert_eq!(
            matches("x+y x + y", "+", words),
            [(6, 7)],
            "a symbol is held to the same rule: nothing of a word beside it"
        );

        let t = "ab ab ab";
        assert_eq!(find(t, "ab", 3, true, plain), Some((3, 5)), "a match starting at the cursor is the next one");
        assert_eq!(find(t, "ab", 4, true, plain), Some((6, 8)));
        assert_eq!(find(t, "ab", 99, true, plain), Some((0, 2)));
        assert_eq!(find(t, "ab", 5, false, plain), Some((3, 5)), "a match ending at the cursor is the previous one");
        assert_eq!(find(t, "ab", 4, false, plain), Some((0, 2)));
        assert_eq!(find(t, "ab", 1, false, plain), Some((6, 8)));
        assert_eq!(find(t, "ab", 99, false, plain), Some((6, 8)));
        assert_eq!(find("", "ab", 0, false, plain), None);
        assert_eq!(count("", "", plain), 0);
    }

    #[test]
    fn replaces_without_looking_at_what_it_wrote() {
        let plain = Opts::default();
        assert_eq!(replace_all("a a", "a", "aa", plain), ("aa aa".to_string(), 2));
        assert_eq!(replace_all("Foo foo", "foo", "x", plain), ("x x".to_string(), 2));
        assert_eq!(replace_all("Foo foo", "Foo", "x", plain), ("x foo".to_string(), 1));
        assert_eq!(replace_all("a-b-c", "-", "", plain), ("abc".to_string(), 2));
        assert_eq!(replace_all("é日é", "é", "\u{1F600}", plain), ("\u{1F600}日\u{1F600}".to_string(), 2));
        assert_eq!(replace_all("a\r\nb\r\n", "\r\n", "\n", plain), ("a\nb\n".to_string(), 2));
        assert_eq!(replace_all("abc", "abc", "", plain), (String::new(), 1), "the whole text");
        assert_eq!(replace_all("", "a", "b", plain), (String::new(), 0));
        assert_eq!(replace_all("abc", "x", "y", plain), ("abc".to_string(), 0));
        // What looks like a pattern is plain text.
        assert_eq!(replace_all("a.c abc $1 \\n", ".", "$1", plain), ("a$1c abc $1 \\n".to_string(), 1));
    }

    #[test]
    fn masks_and_folders() {
        assert!(glob("*", "") && glob("*", "anything.kt") && glob("**", "a"));
        assert!(glob("", "") && !glob("", "a") && !glob("a", ""));
        assert!(glob("a*b*c", "aXbYc") && glob("a*b*c", "abc") && !glob("a*b*c", "aXbY"));
        assert!(glob("*.kt", "A.kt") && glob("*.KT", "a.kt") && !glob("*.kt", "A.kts") && !glob("*.kt", "kt"));
        assert!(glob("*Test*", "FooTest.kt") && glob("*a*a", "aaa") && !glob("*a*a", "ab"));
        assert!(glob("日*", "日本.kt") && glob("*é", "café") && !glob("?", "a"), "only * is special");

        assert!(in_scope("A.kt", "", "*.kt"), "a file at the top");
        assert!(!in_scope("app2/A.kt", "app", ""), "a folder with a longer name is another folder");
        assert!(!in_scope("app", "app", ""), "the folder itself is not inside it");
        assert!(in_scope("app/A.kt", "/app/", ""));
        assert!(in_scope("app/A.kt", "app", " , "), "a mask of nothing but separators is no mask");
        assert!(in_scope("app/A.kt", "app", "*.xml,*.kt") && in_scope("app/A.kt", "app", "*.xml *.kt"));
        assert!(!in_scope("app/src/A.kt", "src", ""), "from the top, not anywhere along the path");
        assert!(in_scope("a/b.kt/c.xml", "", "*.xml") && !in_scope("a/b.kt/c.xml", "", "*.kt"), "the name only");
    }

    #[test]
    fn renames_in_odd_places() {
        // The same line twice, and a longer new name: earlier places do not shift later ones.
        assert_eq!(rename_at("foo foo", &[(1, 1), (1, 5)], "foo", "foofoo"), ("foofoo foofoo".to_string(), 2));
        assert_eq!(rename_at("foo foo", &[(1, 5), (1, 1)], "foo", ""), (" ".to_string(), 2));
        // Wide characters on the lines above and before the name on its own line.
        assert_eq!(rename_at("日本\n\u{1F600} é foo", &[(2, 5)], "foo", "x").0, "日本\n\u{1F600} é x");
        assert_eq!(rename_at("val é = é + 1", &[(1, 9)], "é", "e").0, "val é = e + 1");
        // Windows line breaks are not part of the line.
        assert_eq!(rename_at("a\r\nfoo\r\n", &[(2, 1)], "foo", "bar").0, "a\r\nbar\r\n");
        // Lines and columns that do not exist.
        assert_eq!(rename_at("foo", &[(0, 1), (2, 1), (u32::MAX, u32::MAX)], "foo", "x"), ("foo".to_string(), 0));
        assert_eq!(rename_at("foo", &[(1, 0), (1, 99)], "foo", "x"), ("x".to_string(), 1));
        assert_eq!(rename_at("", &[(1, 1)], "foo", "x"), (String::new(), 0));
        assert_eq!(rename_at("foo", &[], "foo", "x"), ("foo".to_string(), 0));
    }

    #[test]
    fn changes_of_empty_and_unterminated_files() {
        use Change::*;
        assert_eq!(line_changes("", ""), [Same]);
        assert_eq!(line_changes("", "a"), [Added]);
        assert_eq!(line_changes("a\n", ""), [RemovedAbove]);
        assert_eq!(line_changes("a\nb", "x\ny"), [Modified, Modified]);
        assert_eq!(line_changes("a\nb\n", "a\nb\nc"), [Same, Same, Added]);
        assert_eq!(line_changes("a\nb\nc\n", "b\nc\n"), [RemovedAbove, Same, Same]);
        assert_eq!(line_changes("é\n日本\n", "é\n日本語\n"), [Same, Modified, Same]);
    }

    #[test]
    fn char_and_byte_offsets() {
        let t = "aé日\u{1F600}e\u{301}";
        assert_eq!(t.char_indices().map(|(b, _)| b).collect::<Vec<_>>(), [0, 1, 3, 6, 10, 11]);
        for (chars, (byte, _)) in t.char_indices().enumerate() {
            assert_eq!(byte_of_char(t, chars), byte);
            assert_eq!(char_of_byte(t, byte), chars);
        }
        assert_eq!(byte_of_char(t, 6), t.len());
        assert_eq!(byte_of_char(t, 99), t.len(), "past the end is the end");
        assert_eq!(char_of_byte(t, 99), 6);
        assert_eq!((byte_of_char("", 0), char_of_byte("", 0)), (0, 0));
    }

    #[test]
    fn file_search_skips_what_is_not_text() {
        let dir = std::env::temp_dir().join(format!("lightdroid-edit-skips-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.kt"), format!("  é = 日本 needle\r\n{}needle\n", "x".repeat(300))).unwrap();
        std::fs::write(dir.join("big.txt"), format!("needle\n{}", "x".repeat(2 * 1024 * 1024))).unwrap();
        std::fs::write(dir.join("raw.txt"), [b'n', 0xff, 0xfe, b'\n']).unwrap();
        std::fs::write(dir.join("Pic.PNG"), "needle").unwrap();
        let files: Vec<String> = ["a.kt", "big.txt", "raw.txt", "Pic.PNG"].map(String::from).to_vec();
        let stop = AtomicBool::new(false);
        let (hits, capped) = search_files(&dir, &files, "needle", Opts::default(), 10, &stop);
        assert!(!capped);
        // Columns count characters; the line is shown trimmed and cut to 240.
        assert_eq!(
            hits.iter().map(|h| (h.rel.as_str(), h.line, h.col)).collect::<Vec<_>>(),
            [("a.kt", 1, 10), ("a.kt", 2, 301)]
        );
        assert_eq!(hits[0].text, "é = 日本 needle");
        assert_eq!(hits[1].text, "x".repeat(240));
        assert_eq!(search_files(&dir, &files, "", Opts::default(), 10, &stop), (Vec::new(), false));
        // A search that has been overtaken stops before it reads anything.
        stop.store(true, Ordering::Relaxed);
        assert_eq!(search_files(&dir, &files, "needle", Opts::default(), 10, &stop), (Vec::new(), false));
        // Replacing leaves alone what searching skips, and what does not match.
        let before = std::fs::read(dir.join("Pic.PNG")).unwrap();
        let (changed, total, failed) = replace_in_files(&dir, &files, "needle", "pin", Opts::default());
        assert_eq!((changed, total, failed), (1, 2, Vec::new()));
        assert_eq!(std::fs::read(dir.join("Pic.PNG")).unwrap(), before);
        assert!(std::fs::read_to_string(dir.join("big.txt")).unwrap().starts_with("needle"));
        assert!(std::fs::read_to_string(dir.join("a.kt")).unwrap().starts_with("  é = 日本 pin\r\n"));
        assert_eq!(replace_in_files(&dir, &files, "", "x", Opts::default()), (0, 0, Vec::new()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Checks what every search result promises: ranges in order, apart, on
    /// char boundaries, inside the text, and holding the query.
    fn check_matches(text: &str, query: &str, opts: Opts, note: &str) {
        let all = matches(text, query, opts);
        let mut last = 0;
        for &(s, e) in &all {
            assert!(s >= last && s < e && e <= text.len(), "{note}: range {s}..{e} in {text:?} for {query:?}");
            assert!(text.is_char_boundary(s) && text.is_char_boundary(e), "{note}: {s}..{e} splits a character");
            assert!(text[s..e].eq_ignore_ascii_case(query), "{note}: {:?} is not {query:?}", &text[s..e]);
            if opts.case {
                assert_eq!(&text[s..e], query, "{note}");
            }
            last = e;
        }
        assert_eq!(count(text, query, opts), all.len(), "{note}");
    }

    #[test]
    fn fuzz_search_ranges_are_sound() {
        const SEED: u64 = 0x5EA2C4;
        let mut rng = Rng::new(SEED);
        for round in 0..1500 {
            let note = format!("seed {SEED:#x} round {round}");
            let text = rng.text(PIECES, 40);
            // Mostly a piece of the text itself, so that there is something to find.
            let query = if rng.one_in(4) {
                rng.text(PIECES, 3)
            } else {
                let (a, b) = (boundary(&mut rng, &text), boundary(&mut rng, &text));
                text[a.min(b)..a.max(b)].chars().take(6).collect()
            };
            let opts = Opts { case: rng.one_in(2), words: rng.one_in(2) };
            check_matches(&text, &query, opts, &note);
            let all = matches(&text, &query, opts);
            let from = rng.below(text.len() + 2);
            for forward in [true, false] {
                let found = find(&text, &query, from, forward, opts);
                assert_eq!(found.is_some(), !all.is_empty(), "{note}");
                assert!(found.is_none_or(|m| all.contains(&m)), "{note}: {found:?} is not a match");
            }
            let with = rng.text(PIECES, 3);
            let (replaced, n) = replace_all(&text, &query, &with, opts);
            assert_eq!(n, all.len(), "{note}");
            let cut: usize = all.iter().map(|(s, e)| e - s).sum();
            assert_eq!(replaced.len(), text.len() - cut + n * with.len(), "{note}: {text:?} {query:?} {with:?}");
            if n == 0 {
                assert_eq!(replaced, text, "{note}");
            }
            // The mask and folder check takes anything.
            let _ = in_scope(&text, &query, &with);
            let _ = glob(&query, &text);
        }
    }

    #[test]
    fn fuzz_line_edits_keep_the_text_whole() {
        const SEED: u64 = 0xED17;
        let mut rng = Rng::new(SEED);
        let mut text = String::new();
        for round in 0..3000 {
            let note = format!("seed {SEED:#x} round {round}");
            if text.len() > 300 || rng.one_in(40) {
                text = rng.text(PIECES, 30);
            }
            let before = text.clone();
            let lines = lines_of(&text);
            // Now and then a line that is not there.
            let line = 1 + rng.below(lines as usize + 1) as u32 - u32::from(rng.one_in(20));
            let at = boundary(&mut rng, &text);
            match rng.below(9) {
                0 => {
                    let (start, end) = line_bounds(&text, line).unwrap_or((0, 0));
                    let was_comment = text[start..end].trim_start().starts_with("//");
                    let changed = toggle_comment(&mut text, line);
                    assert_eq!(
                        changed,
                        line_bounds(&before, line).is_some_and(|(s, e)| !before[s..e].trim().is_empty())
                    );
                    assert_eq!(lines_of(&text), lines, "{note}: commenting {line} of {before:?}");
                    if changed && !was_comment {
                        // Commenting and uncommenting is no change at all.
                        assert!(toggle_comment(&mut text, line), "{note}");
                        assert_eq!(text, before, "{note}: line {line}");
                    } else if !changed {
                        assert_eq!(text, before, "{note}");
                    }
                }
                1 => {
                    let changed = duplicate_line(&mut text, line);
                    assert_eq!(changed, line >= 1 && line <= lines, "{note}");
                    if changed {
                        assert_eq!(lines_of(&text), lines + 1, "{note}: duplicating {line} of {before:?}");
                        let (old, new) = (line_bounds(&text, line).unwrap(), line_bounds(&text, line + 1).unwrap());
                        assert_eq!(
                            text[old.0..old.1].trim_end_matches('\r'),
                            text[new.0..new.1].trim_end_matches('\r'),
                            "{note}"
                        );
                        // Deleting the copy gives the text back.
                        let mut undone = text.clone();
                        assert!(delete_line(&mut undone, line + 1), "{note}");
                        assert_eq!(undone, before, "{note}: line {line}");
                    }
                }
                2 => {
                    let changed = delete_line(&mut text, line);
                    assert_eq!(changed, line >= 1 && line <= lines, "{note}");
                    if changed {
                        assert_eq!(lines_of(&text), (lines - 1).max(1), "{note}: deleting {line} of {before:?}");
                        assert!(text.len() < before.len() || before.is_empty(), "{note}");
                    }
                }
                3 => {
                    // Enter, as the editor types it.
                    let end = at + text[at..].chars().take(rng.below(3)).map(char::len_utf8).sum::<usize>();
                    let insert = newline_indent(&text, at);
                    assert!(insert.starts_with('\n'), "{note}");
                    assert!(insert[1..].chars().all(|c| c == ' ' || c == '\t'), "{note}: {insert:?}");
                    let closing = newline_closing(&text, at, end).unwrap_or_default();
                    assert!(closing.is_empty() || closing.starts_with('\n'), "{note}");
                    assert!(indent_at(&text, at).chars().all(|c| c == ' ' || c == '\t'), "{note}");
                    if let Some(closer) = closer_ahead(&text, end) {
                        assert!(closer >= end && matches!(text.as_bytes()[closer], b'}' | b')' | b']'), "{note}");
                    }
                    text.replace_range(at..end, &format!("{insert}{closing}"));
                    assert_eq!(lines_of(&text) + lines_of(&before[at..end]), lines + 2 + lines_of(&closing) - 1);
                }
                4 => {
                    // A key that may bring or step over its other half.
                    let ch = *rng.pick(&['{', '}', '(', ')', '[', ']', '"', '\'', 'a', 'é']);
                    if let Some((insert, step)) = auto_pair(&text, at, ch) {
                        text.insert_str(at, insert);
                        let cursor = at + text[at..].chars().take(step).map(char::len_utf8).sum::<usize>();
                        assert_eq!(text[at..cursor].chars().count(), step, "{note}: the cursor leaves the text");
                        assert_eq!(text[at..cursor].chars().next(), Some(ch), "{note}: the cursor passes {ch}");
                        // Backspace right after typing an opening half takes both away.
                        if !insert.is_empty() {
                            assert!(empty_pair(&text, cursor), "{note}");
                            text.replace_range(at..at + insert.len(), "");
                            assert_eq!(text, before, "{note}");
                        }
                    }
                }
                5 => {
                    if empty_pair(&text, at) {
                        let open = text[..at].chars().next_back().unwrap();
                        let close = text[at..].chars().next().unwrap();
                        assert_eq!(closer_of(open), Some(close), "{note}");
                        text.replace_range(at - open.len_utf8()..at + close.len_utf8(), "");
                    }
                }
                6 => {
                    let query = rng.text(PIECES, 2);
                    let opts = Opts { case: rng.one_in(2), words: rng.one_in(2) };
                    check_matches(&text, &query, opts, &note);
                    text = replace_all(&text, &query, rng.pick(PIECES), opts).0;
                }
                7 => {
                    let old = *rng.pick(&["a", "foo", "Foo", "é", "日本", "_", "1", ""]);
                    let spots: Vec<(u32, u32)> = (0..rng.below(4))
                        .map(|_| (rng.below(lines as usize + 2) as u32, rng.below(12) as u32))
                        .collect();
                    let (renamed, n) = rename_at(&text, &spots, old, "nu");
                    assert!(n <= spots.len(), "{note}");
                    assert_eq!(renamed.len() + n * old.len(), text.len() + n * 2, "{note}: {text:?} {spots:?} {old:?}");
                    text = renamed;
                }
                _ => {
                    let new = rng.damage(&text);
                    let changes = line_changes(&text, &new);
                    assert_eq!(changes.len(), new.split('\n').count(), "{note}");
                    if new == text {
                        assert!(changes.iter().all(|c| *c == Change::Same), "{note}");
                    }
                    text = new;
                }
            }
            // Cursors are kept as line and column or as a count of characters.
            let chars = text.chars().count();
            let index = rng.below(chars + 2);
            assert!(text.is_char_boundary(byte_of_char(&text, index)), "{note}");
            assert_eq!(char_of_byte(&text, byte_of_char(&text, index)), index.min(chars), "{note}");
        }
    }
}

//! Text operations behind the editor shortcuts: line edits, find in file and
//! find in files. All pure, so they can be tested without a window.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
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
    let copy = format!("\n{}", &text[start..end]);
    text.insert_str(end, &copy);
    true
}

pub fn delete_line(text: &mut String, line: u32) -> bool {
    let Some((start, end)) = line_bounds(text, line) else { return false };
    if end < text.len() {
        text.replace_range(start..end + 1, "");
    } else if start > 0 {
        text.replace_range(start - 1..end, "");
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
pub fn search_files(root: &Path, files: &[String], query: &str, opts: Opts, limit: usize) -> (Vec<TextHit>, bool) {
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
                    if found.load(Ordering::Relaxed) >= limit {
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
        let (hits, capped) = search_files(&dir, &files, "pay", Opts::default(), 100);
        assert!(!capped);
        assert_eq!(
            hits.iter().map(|h| (h.rel.as_str(), h.line, h.col)).collect::<Vec<_>>(),
            [("a.kt", 2, 7), ("sub/b.xml", 1, 2)]
        );
        assert_eq!(hits[0].text, "fun payNow() {}");
        let (hits, _) = search_files(&dir, &files, "Pay", Opts::default(), 100);
        assert_eq!(hits.len(), 1, "capital letter makes it exact");
        let (hits, capped) = search_files(&dir, &files, "pay", Opts::default(), 1);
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

        use Change::*;
        let base = "a\nb\nc\nd\n";
        assert_eq!(line_changes(base, base), vec![Same; 5]);
        assert_eq!(line_changes(base, "a\nb\nnew\nc\nd\n"), [Same, Same, Added, Same, Same, Same]);
        assert_eq!(line_changes(base, "a\nB\nc\nd\n"), [Same, Modified, Same, Same, Same]);
        assert_eq!(line_changes(base, "a\nc\nd\n"), [Same, RemovedAbove, Same, Same]);
        assert_eq!(line_changes(base, "a\nb\nc\n"), [Same, Same, Same, RemovedAbove]);
    }
}

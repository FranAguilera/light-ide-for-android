//! Name completion: what the letters before the cursor could be the start of.
//!
//! There is no compiler behind it. It offers the names written in the file,
//! the keywords, and the project's top-level declarations from the index,
//! adding the import when one of those is picked. After a dot it does not
//! know the type on the left, so it offers only the names this file already
//! uses after a dot.

use crate::highlight::{self, Syntax};
use lightdroid_core::query::SymbolHit;
use std::collections::HashSet;
use std::ops::Range;
use std::sync::atomic::AtomicBool;

/// Whether names are suggested while typing: a setting.
pub static ENABLED: AtomicBool = AtomicBool::new(true);

/// The fewest letters that bring up the list by themselves.
pub const SHORTEST: usize = 2;
/// The most names listed.
pub const MOST: usize = 50;
/// The most declarations asked of the index for each spelling.
pub const ASKED: usize = 200;
/// Larger files get no suggestions: the file is read again on every key.
const LARGEST: usize = 600_000;

/// Words a new name follows, where there is nothing to suggest.
const DECLARES: &[&str] = &["class", "fun", "interface", "object", "typealias", "val", "var"];
/// The same in Dart (not `final`: a type may come after it), Rust and Swift
/// (not `extension`: it names a type that is there already).
const DART_DECLARES: &[&str] = &["class", "enum", "extension", "mixin", "typedef", "var"];
const RUST_DECLARES: &[&str] =
    &["const", "enum", "fn", "let", "macro_rules", "mod", "mut", "static", "struct", "trait", "type", "union"];
const SWIFT_DECLARES: &[&str] =
    &["actor", "associatedtype", "class", "enum", "func", "let", "protocol", "struct", "typealias", "var"];

/// The files whose declarations are offered in a file of `syntax`: those
/// its code can name.
pub fn extensions(syntax: Syntax) -> &'static [&'static str] {
    match syntax {
        Syntax::Dart => &["dart"],
        Syntax::Rust => &["rs"],
        // Objective-C classes reach Swift through its bridging header.
        Syntax::Swift => &["swift", "m", "mm"],
        _ => &["kt", "java"],
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum From {
    File,
    Keyword,
    Project,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub from: From,
    /// For a declaration of the project: what it is and its package.
    pub kind: String,
    pub package: String,
}

/// The word being typed: its bytes up to the cursor, and whether it follows
/// a dot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typed {
    pub range: Range<usize>,
    pub after_dot: bool,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The first letter in either case, the rest as written: what the index can
/// look up without reading every name.
pub fn starts(name: &str, prefix: &str) -> bool {
    let (mut n, mut p) = (name.chars(), prefix.chars());
    match (n.next(), p.next()) {
        (_, None) => true,
        (Some(a), Some(b)) => (a == b || a.to_lowercase().eq(b.to_lowercase())) && n.as_str().starts_with(p.as_str()),
        (None, Some(_)) => false,
    }
}

/// What is being typed at byte `at` of Kotlin, Java, Dart, Rust or Swift
/// source, if a name could be meant there: not in a comment or a string, not in the
/// middle of a word, not where a new name is given, not in the package or an
/// import.
pub fn typed(text: &str, syntax: Syntax, at: usize) -> Option<Typed> {
    if !matches!(syntax, Syntax::Kotlin | Syntax::Java | Syntax::Dart | Syntax::Rust | Syntax::Swift)
        || text.len() > LARGEST
        || !text.is_char_boundary(at)
    {
        return None;
    }
    if text[at..].chars().next().is_some_and(is_word) {
        return None;
    }
    let before = &text[..at];
    let start = before.char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map_or(at, |(i, _)| i);
    if text[start..at].chars().next().is_some_and(|c| c.is_numeric()) {
        return None;
    }
    let line = before.rsplit('\n').next().unwrap_or("").trim_start();
    let header = ["import ", "package ", "export ", "part ", "library ", "use ", "pub use "];
    if header.iter().any(|h| line.starts_with(h)) || !highlight::in_code(text, syntax, at) {
        return None;
    }
    let lead = text[..start].trim_end();
    let last_word = lead.rsplit(|c: char| !is_word(c)).next().unwrap_or("");
    // On the same line only: a declaration does not carry over a line break.
    let declares = match syntax {
        Syntax::Dart => DART_DECLARES,
        Syntax::Rust => RUST_DECLARES,
        Syntax::Swift => SWIFT_DECLARES,
        _ => DECLARES,
    };
    if declares.contains(&last_word) && !text[lead.len()..start].contains('\n') && lead.len() < start {
        return None;
    }
    Some(Typed { range: start..at, after_dot: lead.ends_with('.') || lead.ends_with("::") })
}

/// The names to offer for what is typed, best first: those of the file, the
/// keywords, then the project's declarations the index found (`hits`).
pub fn items(text: &str, syntax: Syntax, typed: &Typed, hits: &[SymbolHit]) -> Vec<Item> {
    let prefix = &text[typed.range.clone()];
    let item = |name: &str, from| Item { name: name.to_string(), from, kind: String::new(), package: String::new() };
    // The spelling typed comes before the one in the other case.
    let order = |name: &str| (!name.starts_with(prefix), name.len(), name.to_string());

    let mut in_file = HashSet::new();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (range, after_dot) in highlight::names(text, syntax) {
        let name = &text[range.clone()];
        if range.end == typed.range.end || highlight::is_keyword(name, syntax) {
            continue;
        }
        if !after_dot {
            in_file.insert(name);
        }
        if after_dot == typed.after_dot && name != prefix && starts(name, prefix) && seen.insert(name) {
            out.push(item(name, From::File));
        }
    }
    out.sort_by_key(|i| order(&i.name));
    if typed.after_dot {
        out.truncate(MOST);
        return out;
    }
    let words = highlight::keywords(syntax).iter().filter(|w| w.len() > prefix.len() && w.starts_with(prefix));
    out.extend(words.map(|w| item(w, From::Keyword)));

    let header = header(text);
    let mut found: Vec<&SymbolHit> = hits
        .iter()
        .filter(|h| starts(&h.name, prefix) && !in_file.contains(h.name.as_str()))
        // A Kotlin function or property is not reached by its name from Java.
        .filter(|h| syntax != Syntax::Java || !matches!(h.kind.as_str(), "fun" | "property" | "typealias"))
        // Typed in full: worth offering only for the import it brings.
        .filter(|h| h.name != prefix || header.import_for(&h.package, &h.name, syntax).is_some())
        .collect();
    found.sort_by_key(|h| (order(&h.name), h.package != header.package, h.package.clone()));
    found.dedup_by(|a, b| a.name == b.name && a.package == b.package);
    out.extend(found.into_iter().map(|h| Item {
        name: h.name.clone(),
        from: From::Project,
        kind: h.kind.clone(),
        package: h.package.clone(),
    }));
    out.truncate(MOST);
    out
}

/// What a file says before its first declaration.
#[derive(Debug, Default)]
struct Header<'a> {
    package: &'a str,
    /// Where the line after the package starts.
    after_package: Option<usize>,
    /// Each import: where its line starts and ends, what it imports, and the
    /// name that gives in the file.
    imports: Vec<(Range<usize>, &'a str, &'a str)>,
    /// Where the first line of code starts, the package included.
    code: Option<usize>,
}

fn header(text: &str) -> Header<'_> {
    let mut header = Header::default();
    let (mut at, mut in_comment) = (0, false);
    for whole in text.split_inclusive('\n') {
        let (start, line) = (at, whole.trim());
        at += whole.len();
        if in_comment {
            in_comment = !line.contains("*/");
            continue;
        }
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line.starts_with("/*") {
            in_comment = !line.contains("*/");
            continue;
        }
        header.code = header.code.or(Some(start));
        let statement = line.trim_end_matches(';').trim_end();
        if let Some(package) = statement.strip_prefix("package ") {
            (header.package, header.after_package) = (package.trim(), Some(at));
        } else if let Some(import) = statement.strip_prefix("import ") {
            let import = import.trim_start().strip_prefix("static ").unwrap_or(import).trim();
            let (path, alias) = import.split_once(" as ").unwrap_or((import, ""));
            let name = if alias.is_empty() { path.rsplit('.').next().unwrap_or(path) } else { alias.trim() };
            header.imports.push((start..at, path.trim(), name));
        } else if !line.starts_with('@') {
            break;
        }
    }
    header
}

impl Header<'_> {
    /// Where the import of `package.name` goes and its text. Nothing when
    /// the file has it, is in that package, or already imports another
    /// `name`: adding it would be an error.
    fn import_for(&self, package: &str, name: &str, syntax: Syntax) -> Option<(usize, String)> {
        let path = format!("{package}.{name}");
        let star = format!("{package}.*");
        if package.is_empty()
            || package == self.package
            || self.imports.iter().any(|(_, p, n)| *p == path || *p == star || *n == name)
        {
            return None;
        }
        let line = format!("import {path}{}", if syntax == Syntax::Java { ";" } else { "" });
        // Kept in order where the imports are; after the last one otherwise.
        if let Some((range, ..)) = self.imports.iter().find(|(_, p, _)| *p > path.as_str()) {
            return Some((range.start, format!("{line}\n")));
        }
        match (self.imports.last(), self.after_package, self.code) {
            (Some((range, ..)), ..) => Some((range.end, format!("{line}\n"))),
            (None, Some(at), _) => Some((at, format!("\n{line}\n"))),
            (None, None, at) => Some((at.unwrap_or(0), format!("{line}\n\n"))),
        }
    }
}

/// Where the import of `package.name` would be added to `text`, and its
/// text; nothing when none is needed.
pub fn import_edit(text: &str, syntax: Syntax, package: &str, name: &str) -> Option<(usize, String)> {
    let (at, mut line) = header(text).import_for(package, name, syntax)?;
    // A last line with no line break gets one first.
    if at > 0 && !text[..at].ends_with('\n') {
        line = format!("\n{}", line.trim_end_matches('\n'));
    }
    Some((at, line))
}

/// Puts the item in place of the word being typed and adds its import, in
/// Kotlin and Java. Dart imports files, Swift modules and Rust paths: there
/// it adds none.
/// Returns where the cursor goes and, when a line was added above, where.
pub fn accept(text: &mut String, syntax: Syntax, range: Range<usize>, item: &Item) -> (usize, Option<usize>) {
    text.replace_range(range.clone(), &item.name);
    let cursor = range.start + item.name.len();
    if item.from != From::Project || !matches!(syntax, Syntax::Kotlin | Syntax::Java) {
        return (cursor, None);
    }
    match import_edit(text, syntax, &item.package, &item.name) {
        Some((at, line)) if at <= range.start => {
            text.insert_str(at, &line);
            (cursor + line.len(), Some(at))
        }
        _ => (cursor, None),
    }
}

/// Whether what the index said for the letters `asked` answers for `prefix`
/// too: every name that starts with `prefix` started with those.
pub fn answers(asked: &str, prefix: &str) -> bool {
    !asked.is_empty() && starts(prefix, asked)
}

#[cfg(test)]
#[path = "./complete_test.rs"]
mod complete_test;

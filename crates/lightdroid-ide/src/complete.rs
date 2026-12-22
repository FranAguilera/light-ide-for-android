//! Name completion: what the letters before the cursor could be the start of.
//!
//! There is no compiler behind it. It offers the names written in the file,
//! the keywords, and the project's top-level declarations from the index,
//! adding the import when one of those is picked. After a dot it does not
//! know the type on the left, so it offers the names this file already uses
//! after a dot. In Kotlin both lists end with the built-in names of common
//! libraries (see `library`): plain declarations where a name starts, and
//! extensions after a dot or, for those of a scope or a view model, there
//! too. When the file shows the type before a Kotlin dot and it is one of
//! those libraries' (`flow: StateFlow<Int>`, `= MutableStateFlow(0)`,
//! `= listOf(1)`, `Dispatchers`, `16`), the list is that type's members and
//! extensions instead, even before a letter is typed.

use crate::highlight::{self, Syntax};
use crate::library::{self, Pack};
use crate::scope;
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
    Library,
    /// A member of a library's class: it needs no import.
    Member,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub from: From,
    /// For a declaration of the project or a library: what it is and its
    /// package.
    pub kind: String,
    pub package: String,
    /// For a library's: what an extension extends, and the library.
    pub note: String,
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

/// Keywords that also start or make up ordinary names (`getUser`, `data`).
const ALSO_NAMES: &[&str] = &[
    "actual",
    "annotation",
    "by",
    "companion",
    "data",
    "enum",
    "expect",
    "external",
    "file",
    "get",
    "infix",
    "inner",
    "it",
    "open",
    "operator",
    "out",
    "set",
    "value",
];

/// Whether the word that ends at byte `at` is a keyword typed in full, as in
/// `var`: it is what was meant, so nothing longer is offered unasked, where
/// Enter would take it. One more letter brings the names back.
pub fn is_whole_keyword(text: &str, syntax: Syntax, at: usize) -> bool {
    let before = &text[..at];
    let lead = before.trim_end_matches(is_word);
    let word = &before[lead.len()..];
    !lead.ends_with(['.', ':']) && !ALSO_NAMES.contains(&word) && highlight::is_keyword(word, syntax)
}

/// The names to offer for what is typed, best first: those of the file, the
/// keywords, the project's declarations the index found (`hits`), then
/// the built-in names of libraries.
pub fn items(text: &str, syntax: Syntax, typed: &Typed, hits: &[SymbolHit]) -> Vec<Item> {
    items_with(text, syntax, typed, hits, library::pack())
}

/// The same, with the libraries' names taken from `pack`.
pub fn items_with(text: &str, syntax: Syntax, typed: &Typed, hits: &[SymbolHit], pack: &Pack) -> Vec<Item> {
    let prefix = &text[typed.range.clone()];
    let item = |name: &str, from| Item {
        name: name.to_string(),
        from,
        kind: String::new(),
        package: String::new(),
        note: String::new(),
    };
    // The spelling typed comes before the one in the other case.
    let order = |name: &str| (!name.starts_with(prefix), name.len(), name.to_string());

    if typed.after_dot {
        let ty = (syntax == Syntax::Kotlin).then(|| receiver_type(text, typed.range.start, pack, 0)).flatten();
        if let Some(ty) = ty.filter(|ty| pack.knows(ty)) {
            return on_type(pack, &ty, prefix);
        }
        // Nothing typed after the dot: only a type known says what could come.
        if prefix.is_empty() {
            return Vec::new();
        }
    }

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
    let header = header(text);
    if typed.after_dot {
        let taken: HashSet<String> = out.iter().map(|i| i.name.clone()).collect();
        out.extend(from_library(pack, &header, syntax, prefix, true, &taken));
        out.truncate(MOST);
        return out;
    }
    let words = highlight::keywords(syntax).iter().filter(|w| w.len() > prefix.len() && w.starts_with(prefix));
    out.extend(words.map(|w| item(w, From::Keyword)));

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
        note: String::new(),
    }));
    let mut taken: HashSet<String> = out.iter().map(|i| i.name.clone()).collect();
    taken.extend(in_file.iter().map(|n| n.to_string()));
    out.extend(from_library(pack, &header, syntax, prefix, false, &taken));
    out.truncate(MOST);
    out
}

/// The names of libraries to offer in Kotlin for `prefix`: the extensions
/// after a dot, the rest elsewhere. One item for each name and package, none
/// for a name in `taken`: a name of the file or the project comes first.
fn from_library(
    pack: &Pack,
    header: &Header,
    syntax: Syntax,
    prefix: &str,
    after_dot: bool,
    taken: &HashSet<String>,
) -> Vec<Item> {
    if syntax != Syntax::Kotlin || prefix.is_empty() {
        return Vec::new();
    }
    let needs_import = |n: &library::Name| {
        !library::imported_by_default(n.package) && header.import_for(n.package, n.name, syntax).is_some()
    };
    // A type before the function that makes one, as with `MutableStateFlow`.
    let is_type = |kind: &str| !matches!(kind, "fun" | "property");
    let mut found: Vec<&library::Name> = pack
        .starting(prefix)
        .into_iter()
        .filter(|n| match after_dot {
            true => !n.receiver.is_empty(),
            false => n.receiver.is_empty() || library::called_without_dot(n.receiver),
        })
        .filter(|n| !taken.contains(n.name))
        // Typed in full: worth offering only for the import it brings.
        .filter(|n| n.name != prefix || needs_import(n))
        .collect();
    // Without a dot, a plain name before an extension of a scope.
    found.sort_by_key(|n| {
        let extension = !after_dot && !n.receiver.is_empty();
        (extension, (!n.name.starts_with(prefix), n.name.len(), n.name), n.package, !is_type(n.kind))
    });
    let mut items = Vec::new();
    let mut listed = HashSet::new();
    for same in found.chunk_by(|a, b| a.name == b.name && a.package == b.package) {
        let first = same[0];
        if !listed.insert((first.name, first.package)) {
            continue;
        }
        let mut receivers: Vec<&str> = same.iter().map(|n| n.receiver).filter(|r| !r.is_empty()).collect();
        receivers.dedup();
        let on = match receivers[..] {
            [] => String::new(),
            [one] => format!("on {one} · "),
            [one, two] => format!("on {one}, {two} · "),
            [one, two, ref more @ ..] => format!("on {one}, {two} and {} more · ", more.len()),
        };
        items.push(Item {
            name: first.name.to_string(),
            from: From::Library,
            kind: first.kind.to_string(),
            package: first.package.to_string(),
            note: format!("{on}{}", pack.note(first)),
        });
    }
    items
}

/// The simple name of the type of what comes before the dot that ends at
/// byte `dot_end` of Kotlin `text`, when the file shows it: a class or
/// object named there, a number, a name declared with its type or set to a
/// constructor or a library function whose type is known, or a property of
/// any of those (`MaterialTheme.colorScheme`).
fn receiver_type(text: &str, dot_end: usize, pack: &Pack, depth: usize) -> Option<String> {
    let before = text[..dot_end].strip_suffix('.')?.trim_end_matches(['?', '!']);
    let start = before.char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map(|(i, _)| i)?;
    let word = &before[start..];
    let left = &before[..start];
    if word.bytes().all(|b| b.is_ascii_digit()) {
        // `1.5.` is a Double; `16.` an Int.
        let decimal = left.strip_suffix('.').is_some_and(|l| l.ends_with(|c: char| c.is_ascii_digit()));
        return Some(if decimal { "Double" } else { "Int" }.to_string());
    }
    if left.ends_with('.') {
        // A property of what is before it, when its type is known too, or a
        // class nested in it: `Build.VERSION`, `Manifest.permission`.
        if depth > 4 {
            return None;
        }
        let of = receiver_type(text, start, pack, depth + 1)?;
        let member = pack
            .on_type(&of)
            .into_iter()
            .map(|(n, _)| n)
            .find(|n| n.name == word && (!n.is_value() || !n.type_.is_empty()));
        return member.map(|n| if n.is_value() { n.type_ } else { n.name }.to_string());
    }
    if matches!(word, "this" | "it" | "super") {
        return None;
    }
    if word.starts_with(|c: char| c.is_ascii_uppercase()) {
        return Some(word.to_string());
    }
    if let Some(ty) = scope::declared_type(text, word) {
        return Some(ty);
    }
    // `val items = listOf(1, 2)`: what the library function returns.
    pack.returns(assigned_call(text, word)?).map(str::to_string)
}

/// The function `name` is set to the result of in `text`: `listOf` in
/// `val name = listOf(1)`.
fn assigned_call<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let b = text.as_bytes();
    for (i, _) in text.match_indices(name) {
        let end = i + name.len();
        if (i > 0 && (is_word(b[i - 1] as char) || b[i - 1] == b'.')) || b.get(end).is_some_and(|c| is_word(*c as char))
        {
            continue;
        }
        let Some(rest) = text[end..].trim_start_matches([' ', '\t']).strip_prefix('=') else { continue };
        if rest.starts_with('=') {
            continue;
        }
        let rest = rest.trim_start_matches([' ', '\t']);
        let call_end = rest.find(|c: char| !is_word(c)).unwrap_or(rest.len());
        if call_end > 0 && rest[call_end..].starts_with(['(', '<', '{']) {
            return Some(&rest[..call_end]);
        }
    }
    None
}

/// The members and extensions of the library type `ty` that start with
/// `prefix`: those of the type itself first, then of what it extends.
fn on_type(pack: &Pack, ty: &str, prefix: &str) -> Vec<Item> {
    let mut found: Vec<(&library::Name, usize)> =
        pack.on_type(ty).into_iter().filter(|(n, _)| n.name != prefix && starts(n.name, prefix)).collect();
    found.sort_by_key(|(n, far)| {
        (*far, n.member_of.is_empty(), (!n.name.starts_with(prefix), n.name.len(), n.name), n.package)
    });
    let mut listed = HashSet::new();
    let mut items = Vec::new();
    for (n, _) in found {
        if !listed.insert(n.name) {
            continue;
        }
        let (from, note) = match n.member_of {
            "" => (From::Library, format!("on {} · {}", n.receiver, pack.note(n))),
            class => (From::Member, format!("in {class} · {}", pack.note(n))),
        };
        items.push(Item {
            name: n.name.to_string(),
            from,
            kind: n.kind.to_string(),
            package: n.package.to_string(),
            note,
        });
        if items.len() == MOST {
            break;
        }
    }
    items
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
/// Kotlin and Java (for a library's name, in Kotlin when its package is not
/// imported by default). Dart imports files, Swift modules and Rust paths:
/// there it adds none.
/// Returns where the cursor goes and, when a line was added above, where.
pub fn accept(text: &mut String, syntax: Syntax, range: Range<usize>, item: &Item) -> (usize, Option<usize>) {
    text.replace_range(range.clone(), &item.name);
    let cursor = range.start + item.name.len();
    let imports = match item.from {
        From::Project => matches!(syntax, Syntax::Kotlin | Syntax::Java),
        From::Library => syntax == Syntax::Kotlin && !library::imported_by_default(&item.package),
        From::File | From::Keyword | From::Member => false,
    };
    if !imports {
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

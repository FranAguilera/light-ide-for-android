//! Which declaration a use of a name means, as far as the text can tell: for
//! find usages, rename and go to declaration. Every use the index has for the
//! name is looked at where it is written, and is either one of this
//! declaration's, another's, or not to be told apart.

use crate::highlight::{self, Code, Local, LocalKind, Syntax};
use crate::scope::{self, Receiver};
use lightdroid_core::extract::RefKind;
use lightdroid_core::query::{Index, RefHit, SymbolHit};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// A file while its uses are looked at.
pub struct Source {
    pub rel: String,
    pub text: String,
    /// Where each line starts.
    starts: Vec<usize>,
    code: Code,
    /// The types receivers are declared with, once asked for.
    types: HashMap<String, Option<String>>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Verdict {
    Yes,
    Maybe,
    No,
}

impl Source {
    pub fn new(rel: &str, text: String) -> Self {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        let code = Code::new(&text, Syntax::from_path(Path::new(rel)));
        Self { rel: rel.to_string(), text, starts, code, types: HashMap::new() }
    }

    pub fn line(&self, line: u32) -> &str {
        let from = self.starts.get(line.saturating_sub(1) as usize).copied().unwrap_or(self.text.len());
        self.text[from..].lines().next().unwrap_or_default()
    }

    /// Where `name` is, at or nearest to a line and column: as a byte of the
    /// text and of the line.
    pub fn place(&self, name: &str, line: u32, col: u32) -> Option<(usize, usize)> {
        let in_line = scope::name_offset(self.line(line), name, col)?;
        Some((self.starts.get(line.saturating_sub(1) as usize)? + in_line, in_line))
    }

    /// The same for a column counted in characters, as the editor's are: the
    /// index counts bytes.
    pub fn place_of_cursor(&self, name: &str, line: u32, col: u32) -> Option<(usize, usize)> {
        let row = self.line(line);
        let byte = row.char_indices().nth(col.saturating_sub(1) as usize).map_or(row.len(), |(i, _)| i);
        self.place(name, line, byte as u32 + 1)
    }

    /// The column of a byte of a line, for the editor.
    pub fn column(&self, line: u32, in_line: usize) -> u32 {
        self.line(line)[..in_line].chars().count() as u32 + 1
    }

    /// What the name at byte `at` is a member of. A line that starts with the
    /// dot continues the one above.
    pub fn receiver(&self, at: usize) -> Receiver {
        let from = self.text[..at].rfind('\n').map_or(0, |p| p + 1);
        let before = &self.text[from..at];
        if !matches!(before.trim_start(), "." | "?.") {
            return scope::receiver(&self.text[from..], at - from);
        }
        let above = self.text[..from].trim_end();
        let above = &above[above.rfind('\n').map_or(0, |p| p + 1)..];
        if above.contains("//") {
            return Receiver::Unknown;
        }
        let joined = format!("{above}{}", before.trim_start());
        scope::receiver(&joined, joined.len())
    }

    /// The type `x` is declared with in this file.
    fn type_of(&mut self, x: &str) -> Option<String> {
        if let Some(known) = self.types.get(x) {
            return known.clone();
        }
        let ty = scope::declared_type(&self.text, x);
        self.types.insert(x.to_string(), ty.clone());
        ty
    }

    /// The classes around byte `at`, innermost first.
    pub fn types_around(&self, at: usize) -> Vec<String> {
        self.code.types(at)
    }

    /// The function or class whose parenthesis byte `at` is in.
    pub fn callee(&self, at: usize) -> Option<(&str, usize)> {
        self.code.callee(&self.text, at)
    }

    fn is_jvm(&self) -> bool {
        self.rel.ends_with(".kt") || self.rel.ends_with(".kts") || self.rel.ends_with(".java")
    }

    fn imports(&self) -> impl Iterator<Item = &str> {
        let lines = self.text.lines().map(str::trim).filter_map(|l| l.strip_prefix("import "));
        lines.map(|l| l.trim_start_matches("static ").trim_end_matches(';').trim())
    }
}

/// The class a member sits in; a companion's members belong to its class.
pub fn owner_of(container: &str) -> &str {
    let container = container.strip_suffix(".Companion").unwrap_or(container);
    container.rsplit('.').next().unwrap_or_default()
}

/// A member of a class, and where else that member can be meant.
pub struct Member<'a> {
    pub name: &'a str,
    /// The class, what it extends, and what extends it.
    pub family: &'a [String],
    /// Files where a name with no receiver is a member of one of them.
    pub inside: HashSet<String>,
    /// The classes of the family whose constructor declares it.
    pub constructed: HashSet<String>,
    /// Every class that declares a member by that name.
    pub declared_in: HashSet<String>,
    /// Packages with a top-level declaration by that name.
    pub top_level: HashSet<String>,
}

impl Member<'_> {
    fn is_family(&self, ty: &str) -> bool {
        self.family.iter().any(|f| f == ty)
    }

    /// Whether the use `hit`, at byte `at` of `source`, is of this member.
    pub fn judge(&self, source: &mut Source, hit: &RefHit, at: usize) -> Verdict {
        if is_resource(source, hit) {
            return Verdict::No;
        }
        if hit.kind == RefKind::Import {
            let named = self.family.iter().any(|ty| scope::mentions(source.line(hit.line), ty));
            return if named { Verdict::Yes } else { Verdict::No };
        }
        if hit.kind == RefKind::Argument {
            return self.judge_argument(source, at);
        }
        match source.receiver(at) {
            Receiver::Name(x) => match source.type_of(&x) {
                Some(ty) if self.is_family(&ty) => Verdict::Yes,
                Some(_) => Verdict::No,
                // The receiver's type is not written in this file.
                None => Verdict::Maybe,
            },
            Receiver::Unknown => Verdict::Maybe,
            _ if !source.is_jvm() => {
                if self.inside.contains(&source.rel) {
                    Verdict::Yes
                } else {
                    Verdict::No
                }
            }
            Receiver::None | Receiver::This => self.judge_bare(source, at),
        }
    }

    /// A name on its own: a member of the nearest class around it that has
    /// one, or of what a `with` or an `apply` is about.
    fn judge_bare(&self, source: &Source, at: usize) -> Verdict {
        for ty in source.types_around(at) {
            if self.is_family(&ty) {
                return Verdict::Yes;
            }
            if self.declared_in.contains(&ty) {
                return Verdict::No;
            }
        }
        let imported = |package: &String| {
            source.text.contains(&format!("package {package}\n"))
                || source.imports().any(|i| i == format!("{package}.{}", self.name) || i == format!("{package}.*"))
        };
        if self.top_level.iter().any(imported) {
            return Verdict::No;
        }
        let near = self.inside.contains(&source.rel) || self.family.iter().any(|ty| scope::mentions(&source.text, ty));
        if near {
            Verdict::Maybe
        } else {
            Verdict::No
        }
    }

    /// The name of an argument: of the constructor that declares the
    /// property, or of the `copy` of a data class.
    fn judge_argument(&self, source: &mut Source, at: usize) -> Verdict {
        if self.constructed.is_empty() {
            return Verdict::No;
        }
        let Some((callee, start)) = source.callee(at) else { return Verdict::Maybe };
        if callee != "copy" {
            let ours = self.constructed.contains(callee);
            return match callee {
                _ if ours => Verdict::Yes,
                "this" | "super" => Verdict::Maybe,
                _ => Verdict::No,
            };
        }
        match source.receiver(start) {
            Receiver::Name(x) => match source.type_of(&x) {
                Some(ty) if self.is_family(&ty) => Verdict::Yes,
                Some(_) => Verdict::No,
                None => Verdict::Maybe,
            },
            Receiver::Unknown => Verdict::Maybe,
            Receiver::None | Receiver::This => self.judge_bare(source, start),
        }
    }
}

/// Whether the use `hit` is of the top-level function or property `d`.
/// `packages` are those with a top-level declaration by that name, and
/// `declared_in` the classes with a member by it.
pub fn judge_top_level(
    d: &SymbolHit,
    packages: &HashSet<String>,
    declared_in: &HashSet<String>,
    source: &mut Source,
    hit: &RefHit,
    at: usize,
) -> Verdict {
    if hit.kind == RefKind::Argument || is_resource(source, hit) {
        return Verdict::No;
    }
    if packages.len() > 1 {
        // Which one shows in what the file imports.
        let sees = |package: &str| {
            source.text.contains(&format!("package {package}\n"))
                || source.text.contains(&format!("package {package};"))
                || source.imports().any(|i| {
                    let i = i.split(" as ").next().unwrap_or(i);
                    i.strip_prefix(package).is_some_and(|rest| rest == ".*" || rest == format!(".{}", d.name))
                })
        };
        if !sees(&d.package) {
            return if packages.iter().any(|p| sees(p)) { Verdict::No } else { Verdict::Maybe };
        }
    }
    if hit.kind == RefKind::Import {
        return Verdict::Yes;
    }
    let extension = d.signature.contains(&format!(".{}", d.name));
    let another = |ty: &str| declared_in.contains(ty);
    match source.receiver(at) {
        Receiver::None | Receiver::This => {
            if source.types_around(at).iter().any(|ty| another(ty)) {
                Verdict::No
            } else {
                Verdict::Yes
            }
        }
        // Java calls it on the class made for the file.
        Receiver::Name(x) if !extension => {
            if x.ends_with("Kt") {
                Verdict::Yes
            } else {
                Verdict::No
            }
        }
        Receiver::Unknown if !extension => Verdict::No,
        Receiver::Name(x) => match source.type_of(&x) {
            Some(ty) if another(&ty) => Verdict::No,
            Some(_) => Verdict::Yes,
            None if declared_in.is_empty() => Verdict::Yes,
            None => Verdict::Maybe,
        },
        Receiver::Unknown if declared_in.is_empty() => Verdict::Yes,
        Receiver::Unknown => Verdict::Maybe,
    }
}

/// `title` in `R.string.title` is no property of anything.
fn is_resource(source: &Source, hit: &RefHit) -> bool {
    let line = source.line(hit.line);
    let at = (hit.col.saturating_sub(1) as usize).min(line.len());
    matches!(hit.kind, RefKind::Read | RefKind::Name)
        && line.is_char_boundary(at)
        && crate::android::code_resource(&source.text, line, at).is_some()
}

/// The class the name at byte `at` is a member of when it is written with no
/// receiver: the nearest class around it that has or inherits one by that
/// name. For the name of an argument, the class that is constructed.
pub fn enclosing_owner(index: &Index, source: &Source, at: usize, declared_in: &HashSet<String>) -> Option<String> {
    let after = source.text[at..].trim_start_matches(|c: char| c.is_alphanumeric() || c == '_').trim_start();
    if after.starts_with('=') && !after.starts_with("==") {
        if let Some((callee, _)) = source.callee(at).filter(|(callee, _)| declared_in.contains(*callee)) {
            return Some(callee.to_string());
        }
    }
    let around = source.types_around(at);
    around.iter().find(|ty| declared_in.contains(*ty)).cloned().or_else(|| {
        around.iter().find_map(|ty| index.family(ty).ok()?.into_iter().find(|above| declared_in.contains(above)))
    })
}

/// Every place that means the local name `local` of `source`, as line,
/// column and whether that is certain: its own file, and for a parameter the
/// calls that name it.
pub fn of_local(
    index: &Index,
    source: &Source,
    (same, local): (&[std::ops::Range<usize>], Local),
    text_of: &mut dyn FnMut(&str) -> String,
) -> Vec<(String, u32, u32, bool)> {
    let place = |text: &str, at: usize| {
        let from = text[..at].rfind('\n').map_or(0, |p| p + 1);
        (text[..from].matches('\n').count() as u32 + 1, text[from..at].chars().count() as u32 + 1)
    };
    let mut out: Vec<(String, u32, u32, bool)> = same
        .iter()
        .map(|at| place(&source.text, at.start))
        .map(|(line, col)| (source.rel.clone(), line, col, true))
        .collect();
    let end = source.text[local.at..]
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .map_or(source.text.len(), |p| local.at + p);
    let name = &source.text[local.at..end];
    let kotlin = Syntax::from_path(Path::new(&source.rel)) == Syntax::Kotlin;
    let callee = source.callee(local.at).map(|c| c.0.to_string());
    let (Some(callee), true) = (callee, kotlin && local.kind == LocalKind::Parameter) else { return out };
    let known = index.defs(&callee, None, None, 3).is_ok_and(|defs| defs.len() == 1);
    let mut file: Option<Source> = None;
    for hit in index.refs(name, Some(RefKind::Argument), None, 100_000).map(|r| r.0).unwrap_or_default() {
        if file.as_ref().is_none_or(|f| f.rel != hit.path) {
            file = Some(Source::new(&hit.path, text_of(&hit.path)));
        }
        let Some(file) = &file else { continue };
        let Some((at, _)) = file.place(name, hit.line, hit.col) else { continue };
        if file.callee(at).is_some_and(|c| c.0 == callee) {
            let (line, col) = place(&file.text, at);
            out.push((hit.path, line, col, known));
        }
    }
    out
}

/// The name local to a function or a constructor at byte `at`.
pub fn local_at(source: &Source, at: usize) -> Option<(Vec<std::ops::Range<usize>>, Local)> {
    let (same, local) = highlight::same_name(&source.text, Syntax::from_path(Path::new(&source.rel)), at);
    local.map(|local| (same, local))
}

/// Whether a word of a name starts at its letter `i`: `ForYou`, `for_you`,
/// `build.gradle`, `HTTPClient`. In `MAX_SIZE` only `M` and `S` do.
fn starts_word(name: &[char], i: usize) -> bool {
    i == 0
        || name[i].is_uppercase() && (!name[i - 1].is_uppercase() || name.get(i + 1).is_some_and(|c| c.is_lowercase()))
        || name[i].is_numeric() && !name[i - 1].is_numeric()
        || matches!(name[i], '.' | '-')
        || !name[i - 1].is_alphanumeric()
}

/// How well `query` names `name`, 0 being best: the whole name, its start,
/// the start of a word in it, the starts of its words from the first one on,
/// those of later words, or anywhere in it. Capitals change nothing. `None`
/// when it does not.
pub fn name_rank(query: &str, name: &str) -> Option<u8> {
    named(query, name).map(|(rank, _)| rank)
}

/// The letters of `name` that `query` names, as `name_rank` finds them, each
/// by its place in the name.
pub fn named_letters(query: &str, name: &str) -> Vec<usize> {
    named(query, name).map_or(Vec::new(), |(_, letters)| letters)
}

fn named(query: &str, name: &str) -> Option<(u8, Vec<usize>)> {
    // Most names in a project are ruled out here, without setting anything up.
    let mut rest = name.chars();
    if query.is_empty() || !query.chars().all(|q| rest.any(|c| same_letter(c, q))) {
        return None;
    }
    let (q, letters): (Vec<char>, Vec<char>) = (query.chars().collect(), name.chars().collect());
    let at = |i: usize| letters.len() >= i + q.len() && q.iter().zip(&letters[i..]).all(|(q, c)| same_letter(*c, *q));
    let run = |i: usize| (i..i + q.len()).collect();
    if at(0) {
        return Some((u8::from(letters.len() != q.len()), run(0)));
    }
    if let Some(i) = (1..letters.len()).find(|i| starts_word(&letters, *i) && at(*i)) {
        return Some((2, run(i)));
    }
    if let Some(found) = by_words(&q, &letters, true) {
        return Some((3, found));
    }
    if let Some(found) = by_words(&q, &letters, false) {
        return Some((4, found));
    }
    (1..letters.len()).find(|i| at(*i)).map(|i| (5, run(i)))
}

fn same_letter(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// Whether `query` names `name` by the starts of its words, from the first
/// word on: `FYVM` and `ForVM` are `ForYouViewModel`.
#[cfg(test)]
pub fn by_initials(query: &str, name: &str) -> bool {
    let (q, letters): (Vec<char>, Vec<char>) = (query.chars().collect(), name.chars().collect());
    by_words(&q, &letters, true).is_some()
}

/// The letters of `name` that `query` names by the starts of its words. An
/// upper-case letter has to be one, or start a word; any other may also go on
/// from the letter before it. `from_first`: the first word is one of them. Without it
/// (`RepoImpl` is `AudioInputRepositoryImpl`) much more could fit, so a word
/// not told by a capital needs two letters, except one still being typed.
fn by_words(query: &[char], name: &[char], from_first: bool) -> Option<Vec<usize>> {
    if query.is_empty() {
        return None;
    }
    let mut failed = vec![false; 2 * query.len() * (name.len() + 1)];
    let mut found = Vec::new();
    let search = Search { query, name, from_first };
    search.word(0, 0, 0, &mut failed, &mut found).then_some(found)
}

struct Search<'a> {
    query: &'a [char],
    name: &'a [char],
    from_first: bool,
}

impl Search<'_> {
    /// Places the letters of the query from `k` on at a word that starts at
    /// `from` or later. `before` is how many the word before it has.
    fn word(&self, k: usize, from: usize, before: usize, failed: &mut [bool], found: &mut Vec<usize>) -> bool {
        let Some(first) = self.query.get(k) else { return true };
        // Whether that word was one letter decides what can follow it.
        let known = 2 * (k * (self.name.len() + 1) + from) + usize::from(before == 1);
        if failed[known] {
            return false;
        }
        let told = self.from_first || k == 0 || first.is_uppercase();
        let last = if self.from_first && k == 0 { self.name.len().min(1) } else { self.name.len() };
        if told || before > 1 {
            for i in from..last {
                if !starts_word(self.name, i) || !same_letter(self.name[i], *first) {
                    continue;
                }
                let goes_on = |n: &usize| {
                    let (Some(q), Some(c)) = (self.query.get(k + n), self.name.get(i + n)) else { return false };
                    same_letter(*c, *q) && (!q.is_uppercase() || c.is_uppercase() || starts_word(self.name, i + n))
                };
                let most = 1 + (1..self.query.len() - k).take_while(goes_on).count();
                for n in (1..=most).rev() {
                    if !told && n == 1 && k + 1 < self.query.len() {
                        continue;
                    }
                    found.extend(i..i + n);
                    if self.word(k + n, i + n, n, failed, found) {
                        return true;
                    }
                    found.truncate(found.len() - n);
                }
            }
        }
        failed[known] = true;
        false
    }
}

#[cfg(test)]
#[path = "./uses_test.rs"]
mod uses_test;

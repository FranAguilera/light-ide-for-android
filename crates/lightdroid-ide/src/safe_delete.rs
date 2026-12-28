//! What still uses a file or folder that is about to be deleted: the uses of
//! what its Kotlin and Java files declare, and of the resources in it.

use crate::edit;
use crate::scope;
use lightdroid_core::extract::{Lang, Parsers, ANONYMOUS};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// Stop looking after this many uses. A few are enough to answer.
pub const LIMIT: usize = 1000;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Also {
    pub comments: bool,
    pub text: bool,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Use {
    pub rel: String,
    pub line: u32,
    pub col: u32,
    pub tag: String,
    pub text: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Declared {
    pub name: String,
    pub kind: &'static str,
    pub package: String,
    /// The file, its name without the extension, and the position in it.
    pub rel: String,
    stem: String,
    pub line: u32,
    pub col: u32,
}

pub trait Lookup {
    fn uses(&self, of: &Declared) -> Vec<Use>;
    fn lines(&self, name: &str) -> HashSet<(String, u32)>;
}

/// The declarations in `text` (the file at `rel`) that other files can use.
pub fn declared(parsers: &mut Parsers, rel: &str, text: &str) -> Vec<Declared> {
    let Some(lang) = Lang::from_path(Path::new(rel)) else { return Vec::new() };
    let file = parsers.extract(lang, text.as_bytes());
    let mut out: Vec<Declared> = Vec::new();
    for s in file.symbols {
        let before = s.signature.split(s.name.as_str()).next().unwrap_or_default();
        let hidden = scope::mentions(before, "private");
        let again = out.iter().any(|d| d.name == s.name);
        if s.container.is_empty() && s.name != ANONYMOUS && !hidden && !again {
            out.push(Declared {
                name: s.name,
                kind: s.kind,
                package: file.package.clone(),
                rel: rel.to_string(),
                stem: stem(rel).to_string(),
                line: s.line,
                col: s.col,
            });
        }
    }
    out
}

/// `foo` for `a/foo.9.png`.
fn stem(rel: &str) -> &str {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name.split('.').next().unwrap_or(name)
}

/// The resource type and name this file is, like `layout` and `row_user`.
fn resource(rel: &str) -> Option<(String, String)> {
    let mut parts = rel.rsplit('/').skip(1);
    let folder = parts.next()?;
    let kind = folder.split('-').next().unwrap_or(folder);
    (parts.next()? == "res" && kind != "values").then(|| (kind.to_string(), stem(rel).to_string()))
}

/// Whether this file holds value resources, which aren't looked up one by one.
pub fn holds_values(rel: &str) -> bool {
    let folder = rel.rsplit('/').nth(1).unwrap_or_default();
    rel.contains("/res/") && (folder == "values" || folder.starts_with("values-"))
}

/// The view binding class for a layout: `RowUserBinding`.
fn binding(layout: &str) -> String {
    let word = |w: &str| w.chars().take(1).flat_map(char::to_uppercase).chain(w.chars().skip(1)).collect::<String>();
    layout.split('_').map(word).collect::<String>() + "Binding"
}

/// Whether a name used in this file can refer to this declaration. Another package or a library may
/// have a class with the same name.
fn reaches(text: &str, d: &Declared) -> bool {
    let named = |line: &str| line.trim().strip_prefix("package ").map(|p| p.trim_end_matches(';').trim().to_string());
    let package = text.lines().find_map(named).unwrap_or_default();
    d.package.is_empty()
        || package == d.package
        || scope::mentions(text, &format!("{}.{}", d.package, d.name))
        || text.contains(&format!("import {}.*", d.package))
        || scope::mentions(text, &format!("{}Kt", d.stem))
}

/// Whether `before`, the text before a class name in an XML file, makes it this class: its package,
/// or the end of it after a dot.
fn names_class(before: &str, d: &Declared) -> bool {
    let at = before.rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.')).map_or(0, |i| i + 1);
    let written = before[at..].trim_start_matches(|c: char| !c.is_ascii());
    let Some(package) = written.strip_suffix('.') else { return false };
    package == d.package || (written.starts_with('.') && d.package.ends_with(package))
}

fn words(line: &str) -> impl Iterator<Item = (usize, &str)> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    line.split(move |c| !word(c)).filter(|w| !w.is_empty()).map(|w| (w.as_ptr() as usize - line.as_ptr() as usize, w))
}

/// Everything outside `rel` (a file, or a folder and its contents) that uses something in it.
/// `files` are the project's files.
pub fn uses(root: &Path, files: &[String], rel: &str, also: Also, index: &impl Lookup, stop: &AtomicBool) -> Vec<Use> {
    let within = format!("{rel}/");
    let inside = |p: &str| p == rel || p.starts_with(&within);
    let stopped = || stop.load(Ordering::Relaxed);
    let mut going: Vec<&str> = files.iter().map(String::as_str).filter(|f| inside(f)).collect();
    // A file created a moment ago may not be listed yet.
    if going.is_empty() && root.join(rel).is_file() {
        going.push(rel);
    }

    let mut parsers = Parsers::new();
    let mut names: HashMap<String, Vec<Declared>> = HashMap::new();
    let mut resources: HashMap<String, Vec<String>> = HashMap::new();
    for file in &going {
        let text = std::fs::read_to_string(root.join(file)).unwrap_or_default();
        for d in declared(&mut parsers, file, &text) {
            names.entry(d.name.clone()).or_default().push(d);
        }
        if let Some((kind, name)) = resource(file) {
            if kind == "layout" {
                resources.entry(binding(&name)).or_default().push(String::new());
            }
            resources.entry(name).or_default().push(kind);
        }
    }
    // A file with no declarations is looked for by its own name.
    let file_name = match going.as_slice() {
        [only] if *only == rel && names.is_empty() && resources.is_empty() && !holds_values(rel) => {
            Some(rel.rsplit('/').next().unwrap_or(rel))
        }
        _ => None,
    };

    let mut out: Vec<Use> = Vec::new();
    let mut texts: HashMap<String, String> = HashMap::new();
    let mut in_code: HashSet<(String, u32)> = HashSet::new();
    for d in names.values().flatten() {
        if stopped() || out.len() >= LIMIT {
            break;
        }
        for found in index.uses(d) {
            if inside(&found.rel) {
                continue;
            }
            let text = texts
                .entry(found.rel.clone())
                .or_insert_with(|| std::fs::read_to_string(root.join(&found.rel)).unwrap_or_default());
            if reaches(text, d) {
                out.push(found);
            }
        }
        if also.comments {
            in_code.extend(index.lines(&d.name));
        }
    }

    // Search line by line for what the index doesn't cover.
    let look = |rel: &str, text: &str, out: &mut Vec<Use>| {
        let code = Lang::from_path(Path::new(rel)).is_some();
        let xml = rel.ends_with(".xml");
        for (i, line) in text.lines().enumerate() {
            let number = i as u32 + 1;
            let mut hit =
                file_name.filter(|name| scope::mentions(line, name)).and_then(|n| Some((line.find(n)?, "text")));
            for (at, word) in words(line) {
                if hit.is_some() {
                    break;
                }
                let before = &line[..at];
                if let Some(kinds) = resources.get(word) {
                    let named = |k: &String| {
                        k.is_empty() || before.ends_with(&format!("{k}/")) || before.ends_with(&format!(".{k}."))
                    };
                    if (code || xml) && kinds.iter().any(named) {
                        hit = Some((at, "resource"));
                        continue;
                    }
                }
                let Some(same) = names.get(word) else { continue };
                if xml && same.iter().any(|d| names_class(before, d)) {
                    hit = Some((at, "xml"));
                } else if code && also.comments && !in_code.contains(&(rel.to_string(), number)) {
                    hit = Some((at, "comment or string"));
                } else if !code && also.text {
                    hit = Some((at, "text"));
                }
            }
            if let Some((at, tag)) = hit {
                out.push(Use {
                    rel: rel.to_string(),
                    line: number,
                    col: line[..at].chars().count() as u32 + 1,
                    tag: tag.to_string(),
                    text: line.trim().chars().take(240).collect(),
                });
            }
        }
    };
    let wanted = |f: &str| {
        let code = Lang::from_path(Path::new(f)).is_some();
        let needed = f.ends_with(".xml") || also.text && !code || code && (also.comments || !resources.is_empty());
        !inside(f) && (needed || file_name.is_some())
    };
    let others: Vec<&String> = files.iter().filter(|f| wanted(f)).collect();
    if !(names.is_empty() && resources.is_empty() && file_name.is_none()) {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
        let found: Mutex<Vec<Use>> = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for part in others.chunks(others.len().div_ceil(threads).max(1)) {
                let (found, look, stopped) = (&found, &look, &stopped);
                scope.spawn(move || {
                    let mut local = Vec::new();
                    for rel in part {
                        if stopped() || local.len() >= LIMIT {
                            break;
                        }
                        if let Some(text) = edit::searchable(root, rel) {
                            look(rel, &text, &mut local);
                        }
                    }
                    found.lock().unwrap().append(&mut local);
                });
            }
        });
        out.append(&mut found.into_inner().unwrap());
    }
    out.sort();
    out.dedup_by(|a, b| (&a.rel, a.line) == (&b.rel, b.line));
    out.truncate(LIMIT);
    out
}

#[cfg(test)]
#[path = "./safe_delete_test.rs"]
mod safe_delete_test;

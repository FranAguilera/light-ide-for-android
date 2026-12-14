//! Gradle version catalogs: from `libs.androidx.core` in a build script to
//! its line in `gradle/libs.versions.toml`, and from there to the version.
//! Read from the text; Gradle is not asked.

use std::path::{Path, PathBuf};

const SUFFIX: &str = ".versions.toml";

/// An entry of a catalog: its section, its alias, and its line from 1.
#[derive(Debug, PartialEq, Eq)]
struct Entry<'a> {
    section: &'a str,
    alias: &'a str,
    line: u32,
}

fn entries(toml: &str) -> Vec<Entry<'_>> {
    let mut section = "";
    let mut found = Vec::new();
    for (i, row) in toml.lines().enumerate() {
        let row = row.trim();
        if let Some(rest) = row.strip_prefix('[') {
            if let Some((name, _)) = rest.split_once(']') {
                section = name.trim();
            }
        } else if let Some((key, _)) = row.split_once('=') {
            let alias = key.trim().trim_matches('"');
            // Anything else is the inside of a longer value.
            if !alias.is_empty() && alias.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.')) {
                found.push(Entry { section, alias, line: i as u32 + 1 });
            }
        }
    }
    found
}

/// Gradle reads `-`, `_` and `.` in an alias alike.
fn same_alias(alias: &str, dotted: &str) -> bool {
    alias.chars().map(|c| if matches!(c, '-' | '_') { '.' } else { c }).eq(dotted.chars())
}

fn line_of(toml: &str, section: &str, dotted: &str) -> Option<u32> {
    entries(toml).iter().find(|e| e.section == section && same_alias(e.alias, dotted)).map(|e| e.line)
}

/// The dotted name that char `at` is in or touches, as `libs.androidx.core`.
fn dotted_at(text: &str, at: usize) -> Option<String> {
    let byte = text.char_indices().nth(at).map_or(text.len(), |(b, _)| b);
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.');
    let start = text[..byte].rfind(|c| !part(c)).map_or(0, |p| {
        // Past that character, whatever its width.
        p + text[p..].chars().next().map_or(1, char::len_utf8)
    });
    let end = text[byte..].find(|c| !part(c)).map_or(text.len(), |p| byte + p);
    let name = text[start..end].trim_matches('.');
    name.contains('.').then(|| name.to_string())
}

/// The line of the catalog that `dotted`, without the catalog's own name in
/// front, stands for. What follows the alias, as in `kotlin.get()`, is left
/// out a name at a time.
fn accessor_line(toml: &str, dotted: &str) -> Option<u32> {
    let (section, mut alias) = ["versions", "plugins", "bundles"]
        .into_iter()
        .find_map(|s| Some((s, dotted.strip_prefix(s)?.strip_prefix('.')?)))
        .unwrap_or(("libraries", dotted));
    loop {
        if let Some(line) = line_of(toml, section, alias) {
            return Some(line);
        }
        alias = alias.rsplit_once('.')?.0;
    }
}

/// In a catalog, the line that the string at char `at` refers to: the
/// version of a `version.ref`, or the library in a bundle.
fn reference_line(toml: &str, at: usize) -> Option<u32> {
    let byte = toml.char_indices().nth(at).map_or(toml.len(), |(b, _)| b);
    let row_start = toml[..byte].rfind('\n').map_or(0, |p| p + 1);
    let row_end = toml[byte..].find('\n').map_or(toml.len(), |p| byte + p);
    let (before, after) = (&toml[row_start..byte], &toml[byte..row_end]);
    // Inside quotes: an odd number of them before it.
    if before.matches('"').count() % 2 == 0 {
        return None;
    }
    let (before, head) = before.rsplit_once('"')?;
    let name = format!("{head}{}", after.split_once('"')?.0).replace(['-', '_'], ".");
    if let Some(key) = before.trim_end().strip_suffix('=') {
        let key = key.trim_end();
        let is_ref = key.strip_suffix("ref").is_some_and(|k| !k.ends_with(|c: char| c.is_alphanumeric() || c == '_'));
        return if is_ref { line_of(toml, "versions", &name) } else { None };
    }
    let section = toml[..row_start].lines().rev().find_map(|l| l.trim().strip_prefix('[')?.split_once(']'))?.0;
    if section.trim() == "bundles" {
        line_of(toml, "libraries", &name)
    } else {
        None
    }
}

/// Where the name at char `at` of `file` leads, if it is about a catalog.
/// `text` is the file as the editor has it, `files` those of the project,
/// by their path in `root`; nothing above it is read.
pub fn find(root: &Path, files: &[String], file: &Path, text: &str, at: usize) -> Option<(PathBuf, u32)> {
    let name = file.file_name()?.to_str()?;
    if name.ends_with(SUFFIX) {
        return reference_line(text, at).map(|line| (file.to_path_buf(), line));
    }
    if !(name.ends_with(".gradle") || name.ends_with(".gradle.kts")) {
        return None;
    }
    let dotted = dotted_at(text, at)?;
    let (catalog, rest) = dotted.split_once('.')?;
    let named = format!("{catalog}{SUFFIX}");
    let look = |path: PathBuf| {
        let line = accessor_line(&std::fs::read_to_string(&path).ok()?, rest)?;
        Some((path, line))
    };
    // The nearest one above: a build inside another has its own.
    let above = file.ancestors().skip(1).take_while(|dir| dir.starts_with(root));
    above.map(|dir| dir.join("gradle").join(&named)).find_map(look).or_else(|| {
        // The settings script may name one kept anywhere else.
        let elsewhere = files.iter().filter(|f| f.rsplit('/').next() == Some(named.as_str()));
        elsewhere.map(|f| root.join(f)).find_map(look)
    })
}

#[cfg(test)]
#[path = "./catalog_test.rs"]
mod catalog_test;

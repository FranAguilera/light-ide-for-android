//! Settings shared by the editors that are open at the same time.
//!
//! Each reads the settings file when it starts and writes all of it back
//! later, which would undo what another one changed in between. So the file
//! is read again before it is written, and only what this editor changed
//! itself since goes over what is there.

use std::collections::HashMap;
use std::path::Path;

/// What is in the settings file now. None when it cannot be read, or is not
/// as expected: half written by another editor, say.
pub fn read(file: &Path) -> Option<HashMap<String, String>> {
    parse(&std::fs::read_to_string(file).ok()?)
}

/// The settings file is one map of texts: `{ "key": "value", … }`.
fn parse(text: &str) -> Option<HashMap<String, String>> {
    let mut map = HashMap::new();
    let mut rest = text.trim_start().strip_prefix('{')?.trim_start();
    while !rest.starts_with('}') {
        let (key, after) = quoted(rest)?;
        let (value, after) = quoted(after.trim_start().strip_prefix(':')?.trim_start())?;
        map.insert(key, value);
        rest = after.trim_start();
        match rest.strip_prefix(',') {
            Some(after) => rest = after.trim_start(),
            None if rest.starts_with('}') => {}
            None => return None,
        }
    }
    Some(map)
}

/// The quoted text at the start, and what follows it.
fn quoted(text: &str) -> Option<(String, &str)> {
    let text = text.strip_prefix('"')?;
    let (mut out, mut chars) = (String::new(), text.char_indices());
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return Some((out, &text[at + 1..])),
            '\\' => out.push(match chars.next()?.1 {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                '0' => '\0',
                'u' => {
                    let code = text[at + 2..].strip_prefix('{')?.split_once('}')?.0;
                    chars.by_ref().find(|(_, c)| *c == '}');
                    char::from_u32(u32::from_str_radix(code, 16).ok()?)?
                }
                same @ ('"' | '\\' | '\'') => same,
                _ => return None,
            }),
            _ => out.push(c),
        }
    }
    None
}

/// What to write for a setting: `ours` if it changed since `last`, when this
/// editor last wrote or read it, and otherwise what is on `disk`.
pub fn value(ours: &str, last: Option<&str>, disk: Option<&str>) -> String {
    match disk {
        Some(disk) if last == Some(ours) => disk.to_string(),
        _ => ours.to_string(),
    }
}

/// The same for a setting of a line for each thing, named by its first
/// `fields` fields: what each editor added, changed or removed is kept.
pub fn lines(ours: &str, last: Option<&str>, disk: Option<&str>, fields: usize) -> String {
    let Some(disk) = disk else { return ours.to_string() };
    let last = last.unwrap_or_default();
    if ours == last {
        return disk.to_string();
    }
    let name = |line: &str| line.split('\t').take(fields).map(str::to_string).collect::<Vec<_>>();
    let find = |text: &str, wanted: &str| text.lines().find(|l| name(l) == name(wanted)).map(str::to_string);
    let mut out: Vec<String> = Vec::new();
    for line in ours.lines() {
        match (find(last, line), find(disk, line)) {
            // Removed by another editor, and not changed here.
            (Some(was), None) if was == line => {}
            (Some(was), Some(now)) if was == line => out.push(now),
            _ => out.push(line.to_string()),
        }
    }
    // Added by another editor. After the first: where the newest is first,
    // that is the one this editor has just opened.
    let added = disk.lines().filter(|l| find(ours, l).is_none() && find(last, l).is_none());
    let at = out.len().min(1);
    out.splice(at..at, added.map(str::to_string));
    out.join("\n")
}

#[cfg(test)]
#[path = "./shared_test.rs"]
mod shared_test;

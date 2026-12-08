//! Compact storage for usages.
//!
//! A row per usage means tens of millions of rows and a long sort to index
//! them. Instead each file keeps one record with its usages grouped by name,
//! and each name keeps the list of files that mention it.
//!
//! File record: for every name, `name_id, byte length, usages`, where a usage
//! is `line, col, kind`. Name record: `file_id gap, count` in file order.
//! Numbers are LEB128 varints.

use crate::extract::{Ref, RefKind};
use std::collections::HashMap;

pub fn put(buf: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        buf.push(v as u8 | 0x80);
        v >>= 7;
    }
    buf.push(v as u8);
}

fn get(data: &[u8], pos: &mut usize) -> Option<u32> {
    let mut v = 0u32;
    let mut shift = 0;
    loop {
        let b = *data.get(*pos)?;
        *pos += 1;
        v |= u32::from(b & 0x7f).checked_shl(shift)?;
        if b & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
    }
}

/// The usages of one name in one file, before the name has a number.
pub struct Group {
    pub name: String,
    pub count: u32,
    pub body: Vec<u8>,
}

/// Groups a file's usages by name. Runs on the parsing threads.
pub fn group(refs: &[Ref]) -> Vec<Group> {
    let mut at: HashMap<&str, usize> = HashMap::new();
    let mut out: Vec<Group> = Vec::new();
    for r in refs {
        let i = *at.entry(r.name.as_str()).or_insert_with(|| {
            out.push(Group { name: r.name.clone(), count: 0, body: Vec::new() });
            out.len() - 1
        });
        let g = &mut out[i];
        g.count += 1;
        put(&mut g.body, r.line);
        put(&mut g.body, r.col);
        g.body.push(r.kind as u8);
    }
    out
}

/// Appends one group to a file record.
pub fn push_group(record: &mut Vec<u8>, name_id: u32, body: &[u8]) {
    put(record, name_id);
    put(record, body.len() as u32);
    record.extend_from_slice(body);
}

/// The `(name_id, usages)` groups of a file record.
pub fn groups(record: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut pos = 0;
    std::iter::from_fn(move || {
        let name_id = get(record, &mut pos)?;
        let len = get(record, &mut pos)? as usize;
        let body = record.get(pos..pos + len)?;
        pos += len;
        Some((name_id, body))
    })
}

/// The `(kind, line, col)` usages of one group.
pub fn usages(body: &[u8]) -> impl Iterator<Item = (RefKind, u32, u32)> + '_ {
    let mut pos = 0;
    std::iter::from_fn(move || {
        let line = get(body, &mut pos)?;
        let col = get(body, &mut pos)?;
        let kind = RefKind::from_i64(i64::from(*body.get(pos)?));
        pos += 1;
        Some((kind, line, col))
    })
}

/// Packs `(file_id, count)` pairs, which must be in file order.
pub fn pack_files(files: &[(u32, u32)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(files.len() * 2);
    let mut last = 0;
    for &(file, count) in files {
        put(&mut out, file - last);
        put(&mut out, count);
        last = file;
    }
    out
}

pub fn unpack_files(data: &[u8]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut pos = 0;
    let mut last = 0;
    while let (Some(gap), Some(count)) = (get(data, &mut pos), get(data, &mut pos)) {
        last += gap;
        out.push((last, count));
    }
    out
}

/// Applies `changes` to a name's file list. Each change is `(file_id, count)`
/// in file order; a count of zero removes the file, and the last change for a
/// file wins.
pub fn merge(old: &[(u32, u32)], changes: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let mut out = Vec::with_capacity(old.len() + changes.len());
    let mut o = 0;
    let mut i = 0;
    while i < changes.len() {
        let mut j = i;
        while j + 1 < changes.len() && changes[j + 1].0 == changes[i].0 {
            j += 1;
        }
        let (file, count) = changes[j];
        while o < old.len() && old[o].0 < file {
            out.push(old[o]);
            o += 1;
        }
        if o < old.len() && old[o].0 == file {
            o += 1;
        }
        if count > 0 {
            out.push((file, count));
        }
        i = j + 1;
    }
    out.extend_from_slice(&old[o..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(name: &str, kind: RefKind, line: u32, col: u32) -> Ref {
        Ref { name: name.to_string(), kind, line, col }
    }

    #[test]
    fn file_record_round_trip() {
        let refs =
            [r("Foo", RefKind::Type, 3, 9), r("bar", RefKind::Call, 300, 70_000), r("Foo", RefKind::Import, 1, 1)];
        let grouped = group(&refs);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].count, 2);
        let mut record = Vec::new();
        for (i, g) in grouped.iter().enumerate() {
            push_group(&mut record, 1000 + i as u32, &g.body);
        }
        let back: Vec<_> = groups(&record).map(|(id, body)| (id, usages(body).collect::<Vec<_>>())).collect();
        assert_eq!(
            back,
            vec![
                (1000, vec![(RefKind::Type, 3, 9), (RefKind::Import, 1, 1)]),
                (1001, vec![(RefKind::Call, 300, 70_000)]),
            ]
        );
    }

    #[test]
    fn file_list_round_trip_and_merge() {
        let files = vec![(2, 1), (9, 40), (70_000, 3)];
        assert_eq!(unpack_files(&pack_files(&files)), files);
        // 9 is removed, 2 is removed then added again, 5 and 80_000 are new.
        let merged = merge(&files, &[(2, 0), (2, 7), (5, 1), (9, 0), (80_000, 2)]);
        assert_eq!(merged, vec![(2, 7), (5, 1), (70_000, 3), (80_000, 2)]);
        assert_eq!(merge(&[], &[(4, 0)]), vec![]);
    }

    #[test]
    fn damaged_records_stop_cleanly() {
        assert_eq!(groups(&[5, 200]).count(), 0);
        assert_eq!(usages(&[1]).count(), 0);
        assert_eq!(unpack_files(&[0x80]), vec![]);
    }
}

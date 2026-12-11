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
    let mut last = 0u32;
    while let (Some(gap), Some(count)) = (get(data, &mut pos), get(data, &mut pos)) {
        // A damaged list can add up past the largest file number: stop there.
        let Some(file) = last.checked_add(gap) else { break };
        last = file;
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

    fn encoded(v: u32) -> Vec<u8> {
        let mut buf = Vec::new();
        put(&mut buf, v);
        buf
    }

    #[test]
    fn varint_boundaries_round_trip() {
        assert_eq!(encoded(0), [0]);
        assert_eq!(encoded(1), [1]);
        assert_eq!(encoded(127), [0x7f]);
        assert_eq!(encoded(128), [0x80, 0x01]);
        assert_eq!(encoded(16_383), [0xff, 0x7f]);
        assert_eq!(encoded(16_384), [0x80, 0x80, 0x01]);
        assert_eq!(encoded(u32::MAX), [0xff, 0xff, 0xff, 0xff, 0x0f]);
        let edges = [0, 1, 127, 128, 255, 256, 16_383, 16_384, 2_097_151, 2_097_152, 268_435_455, 268_435_456];
        for v in edges.into_iter().chain([u32::MAX - 1, u32::MAX]) {
            let buf = encoded(v);
            let mut pos = 0;
            assert_eq!(get(&buf, &mut pos), Some(v), "value {v}");
            assert_eq!(pos, buf.len(), "value {v} must be read to its end");
            assert_eq!(get(&buf, &mut pos), None, "nothing after value {v}");
        }
    }

    #[test]
    fn varints_are_read_one_after_another() {
        let mut buf = Vec::new();
        for v in [300, 0, u32::MAX, 7] {
            put(&mut buf, v);
        }
        let mut pos = 0;
        let read: Vec<u32> = std::iter::from_fn(|| get(&buf, &mut pos)).collect();
        assert_eq!(read, [300, 0, u32::MAX, 7]);
    }

    #[test]
    fn truncated_or_endless_varint_is_refused() {
        let mut pos = 0;
        assert_eq!(get(&[], &mut pos), None);
        // Every byte says another follows.
        for len in 1..12 {
            let mut pos = 0;
            assert_eq!(get(&vec![0x80; len], &mut pos), None, "{len} continuation bytes");
            assert!(pos <= len);
        }
        // Cut short at every length.
        let full = encoded(u32::MAX);
        for len in 0..full.len() {
            let mut pos = 0;
            assert_eq!(get(&full[..len], &mut pos), None, "cut to {len} bytes");
        }
        // Reading past the end stays at the end.
        let mut pos = 9;
        assert_eq!(get(&[1, 2], &mut pos), None);
    }

    #[test]
    fn group_of_nothing_is_nothing() {
        assert!(group(&[]).is_empty());
        assert_eq!(groups(&[]).count(), 0);
        assert_eq!(usages(&[]).count(), 0);
        assert_eq!(pack_files(&[]), Vec::<u8>::new());
        assert_eq!(unpack_files(&[]), vec![]);
        assert_eq!(merge(&[], &[]), vec![]);
    }

    #[test]
    fn group_keeps_first_seen_order_and_usage_order() {
        let refs = [
            r("b", RefKind::Call, 9, 1),
            r("a", RefKind::Name, 2, 2),
            r("b", RefKind::Type, 1, 5),
            r("b", RefKind::Call, 9, 1),
        ];
        let grouped = group(&refs);
        assert_eq!(grouped.iter().map(|g| (g.name.as_str(), g.count)).collect::<Vec<_>>(), [("b", 3), ("a", 1)]);
        // Not sorted and not deduplicated: the order of the source is kept.
        assert_eq!(
            usages(&grouped[0].body).collect::<Vec<_>>(),
            [(RefKind::Call, 9, 1), (RefKind::Type, 1, 5), (RefKind::Call, 9, 1)]
        );
    }

    #[test]
    fn every_kind_and_extreme_positions_round_trip() {
        let refs = [
            r("x", RefKind::Type, 0, 0),
            r("x", RefKind::Call, 1, 127),
            r("x", RefKind::Name, 128, u32::MAX),
            r("x", RefKind::Import, u32::MAX, 1),
        ];
        let grouped = group(&refs);
        assert_eq!(grouped.len(), 1);
        let mut record = Vec::new();
        push_group(&mut record, u32::MAX, &grouped[0].body);
        let back: Vec<_> = groups(&record).collect();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].0, u32::MAX);
        assert_eq!(
            usages(back[0].1).collect::<Vec<_>>(),
            [
                (RefKind::Type, 0, 0),
                (RefKind::Call, 1, 127),
                (RefKind::Name, 128, u32::MAX),
                (RefKind::Import, u32::MAX, 1)
            ]
        );
    }

    #[test]
    fn empty_group_body_is_kept() {
        let mut record = Vec::new();
        push_group(&mut record, 0, &[]);
        push_group(&mut record, 5, &[1, 1, 0]);
        let back: Vec<_> = groups(&record).map(|(id, body)| (id, body.to_vec())).collect();
        assert_eq!(back, [(0, vec![]), (5, vec![1, 1, 0])]);
    }

    #[test]
    fn unknown_kind_byte_reads_as_name() {
        assert_eq!(usages(&[4, 2, 200]).collect::<Vec<_>>(), [(RefKind::Name, 4, 2)]);
    }

    #[test]
    fn record_cut_short_yields_only_whole_groups() {
        let grouped =
            group(&[r("a", RefKind::Type, 3, 4), r("b", RefKind::Call, 500, 600), r("a", RefKind::Name, 7, 8)]);
        let mut record = Vec::new();
        for (i, g) in grouped.iter().enumerate() {
            push_group(&mut record, i as u32 + 1, &g.body);
        }
        let whole: Vec<_> = groups(&record).map(|(id, body)| (id, body.to_vec())).collect();
        assert_eq!(whole.len(), 2);
        for len in 0..record.len() {
            let part: Vec<_> = groups(&record[..len]).map(|(id, body)| (id, body.to_vec())).collect();
            assert!(part.len() < whole.len(), "cut to {len}");
            assert_eq!(part[..], whole[..part.len()], "cut to {len}");
        }
        // The same for the usages inside one group.
        let body = &grouped[0].body;
        let all: Vec<_> = usages(body).collect();
        for len in 0..body.len() {
            let part: Vec<_> = usages(&body[..len]).collect();
            assert_eq!(part[..], all[..part.len()], "cut to {len}");
        }
    }

    #[test]
    fn group_length_beyond_the_record_stops() {
        // Name 1, then a body said to be four gigabytes long.
        let mut record = vec![1];
        put(&mut record, u32::MAX);
        record.extend_from_slice(&[1, 1, 0]);
        assert_eq!(groups(&record).count(), 0);
    }

    #[test]
    fn file_list_boundaries_round_trip() {
        for files in [
            vec![(0, 0)],
            vec![(0, 1), (1, 1), (2, u32::MAX)],
            vec![(127, 127), (128, 128), (255, 1), (16_384, 16_383)],
            vec![(u32::MAX, u32::MAX)],
            vec![(0, 1), (u32::MAX, 1)],
            vec![(u32::MAX - 1, 3), (u32::MAX, 4)],
        ] {
            assert_eq!(unpack_files(&pack_files(&files)), files);
        }
    }

    #[test]
    fn file_list_cut_short_yields_only_whole_pairs() {
        let files = vec![(3, 200), (70_000, 1), (70_001, 99_999)];
        let data = pack_files(&files);
        for len in 0..data.len() {
            let part = unpack_files(&data[..len]);
            assert!(part.len() < files.len(), "cut to {len}");
            assert_eq!(part[..], files[..part.len()], "cut to {len}");
        }
    }

    #[test]
    fn file_list_with_gaps_past_the_largest_id_stops() {
        // Two gaps of u32::MAX: the second file number does not exist.
        let mut data = Vec::new();
        for _ in 0..2 {
            put(&mut data, u32::MAX);
            put(&mut data, 1);
        }
        put(&mut data, 5);
        put(&mut data, 1);
        assert_eq!(unpack_files(&data), vec![(u32::MAX, 1)]);
    }

    #[test]
    fn merge_edge_cases() {
        let old = [(2, 1), (5, 5), (9, 9)];
        assert_eq!(merge(&old, &[]), old);
        assert_eq!(merge(&[], &[(1, 1), (3, 2)]), vec![(1, 1), (3, 2)]);
        // Before, between and after what is there.
        assert_eq!(merge(&old, &[(1, 7)]), vec![(1, 7), (2, 1), (5, 5), (9, 9)]);
        assert_eq!(merge(&old, &[(6, 7)]), vec![(2, 1), (5, 5), (6, 7), (9, 9)]);
        assert_eq!(merge(&old, &[(10, 7)]), vec![(2, 1), (5, 5), (9, 9), (10, 7)]);
        // A new count replaces the old one.
        assert_eq!(merge(&old, &[(5, 1)]), vec![(2, 1), (5, 1), (9, 9)]);
        // Removing the first, the last, all, and one that was never there.
        assert_eq!(merge(&old, &[(2, 0)]), vec![(5, 5), (9, 9)]);
        assert_eq!(merge(&old, &[(9, 0)]), vec![(2, 1), (5, 5)]);
        assert_eq!(merge(&old, &[(2, 0), (5, 0), (9, 0)]), vec![]);
        assert_eq!(merge(&old, &[(4, 0), (100, 0)]), old);
        // The last change for a file wins, whichever it is.
        assert_eq!(merge(&old, &[(5, 0), (5, 3), (5, 4)]), vec![(2, 1), (5, 4), (9, 9)]);
        assert_eq!(merge(&old, &[(5, 3), (5, 0)]), vec![(2, 1), (9, 9)]);
        assert_eq!(merge(&[], &[(0, 0), (0, 2)]), vec![(0, 2)]);
        assert_eq!(merge(&[(u32::MAX, 1)], &[(0, 1), (u32::MAX, 2)]), vec![(0, 1), (u32::MAX, 2)]);
    }

    use crate::fuzz::Rng;

    fn random_u32(rng: &mut Rng) -> u32 {
        // Mostly small, sometimes near a varint boundary, sometimes anything.
        match rng.below(4) {
            0 => rng.below(4) as u32,
            1 => *rng.pick(&[127, 128, 16_383, 16_384, 2_097_151, 2_097_152, 268_435_455, 268_435_456, u32::MAX]),
            2 => rng.below(100_000) as u32,
            _ => rng.next() as u32,
        }
    }

    #[test]
    fn fuzz_varint_round_trip() {
        for seed in 0..4 {
            let mut rng = Rng::new(seed);
            for round in 0..2000 {
                let values: Vec<u32> = (0..rng.below(8)).map(|_| random_u32(&mut rng)).collect();
                let mut buf = Vec::new();
                for v in &values {
                    put(&mut buf, *v);
                }
                let mut pos = 0;
                let back: Vec<u32> = std::iter::from_fn(|| get(&buf, &mut pos)).collect();
                assert_eq!(back, values, "seed {seed} round {round}");
                assert_eq!(pos, buf.len(), "seed {seed} round {round}");
            }
        }
    }

    #[test]
    fn fuzz_file_record_round_trip() {
        let names = ["a", "b", "Foo", "bar", "é", "", "x y", "Foo.Bar"];
        let kinds = [RefKind::Type, RefKind::Call, RefKind::Name, RefKind::Import];
        for seed in 0..4 {
            let mut rng = Rng::new(seed);
            for round in 0..500 {
                let refs: Vec<Ref> = (0..rng.below(30))
                    .map(|_| r(rng.pick(&names), *rng.pick(&kinds), random_u32(&mut rng), random_u32(&mut rng)))
                    .collect();
                let grouped = group(&refs);
                assert_eq!(
                    grouped.iter().map(|g| g.count as usize).sum::<usize>(),
                    refs.len(),
                    "seed {seed} round {round}"
                );
                let mut record = Vec::new();
                let mut ids = Vec::new();
                for g in &grouped {
                    let id = random_u32(&mut rng);
                    ids.push(id);
                    push_group(&mut record, id, &g.body);
                }
                let back: Vec<(u32, Vec<_>)> = groups(&record).map(|(id, body)| (id, usages(body).collect())).collect();
                assert_eq!(back.len(), grouped.len(), "seed {seed} round {round}");
                for (i, g) in grouped.iter().enumerate() {
                    // What went in under this name, in the order it went in.
                    let want: Vec<_> =
                        refs.iter().filter(|x| x.name == g.name).map(|x| (x.kind, x.line, x.col)).collect();
                    assert_eq!(back[i], (ids[i], want), "seed {seed} round {round} group {i}");
                }
            }
        }
    }

    fn random_file_list(rng: &mut Rng, zero_counts: bool) -> Vec<(u32, u32)> {
        let mut out = Vec::new();
        let mut file = 0u32;
        for i in 0..rng.below(12) {
            let gap = if rng.one_in(8) { random_u32(rng) } else { rng.below(5) as u32 };
            let Some(next) = file.checked_add(if i == 0 { gap } else { gap.max(1) }) else { break };
            file = next;
            let count = if zero_counts && rng.one_in(3) { 0 } else { 1 + random_u32(rng) % 1000 };
            out.push((file, count));
        }
        out
    }

    #[test]
    fn fuzz_file_list_round_trip_and_merge() {
        use std::collections::BTreeMap;
        for seed in 0..4 {
            let mut rng = Rng::new(seed);
            for round in 0..1000 {
                let old = random_file_list(&mut rng, false);
                assert_eq!(unpack_files(&pack_files(&old)), old, "seed {seed} round {round}");

                // Changes may name a file more than once; they stay in file order.
                let mut changes = Vec::new();
                for (file, count) in random_file_list(&mut rng, true) {
                    if rng.one_in(3) {
                        changes.push((file, rng.below(3) as u32));
                    }
                    changes.push((file, count));
                }
                if rng.one_in(2) {
                    // Changes to files that are there, not only to new ones.
                    for f in &old {
                        if rng.one_in(2) {
                            changes.push((f.0, rng.below(3) as u32));
                        }
                    }
                    changes.sort_by_key(|c| c.0);
                }
                let mut model: BTreeMap<u32, u32> = old.iter().copied().collect();
                for &(file, count) in &changes {
                    if count == 0 {
                        model.remove(&file);
                    } else {
                        model.insert(file, count);
                    }
                }
                let want: Vec<(u32, u32)> = model.into_iter().collect();
                let merged = merge(&old, &changes);
                assert_eq!(merged, want, "seed {seed} round {round}: old {old:?} changes {changes:?}");
                assert_eq!(unpack_files(&pack_files(&merged)), merged, "seed {seed} round {round}");
            }
        }
    }

    #[test]
    fn fuzz_decoding_random_bytes_stops() {
        for seed in 0..4 {
            let mut rng = Rng::new(seed);
            for round in 0..3000 {
                let mut data = rng.bytes(64);
                if rng.one_in(3) {
                    // Long runs of continuation bytes and of large numbers.
                    let fill = *rng.pick(&[0x80u8, 0xff, 0x7f, 0x00]);
                    let from = rng.below(data.len() + 1);
                    data[from..].fill(fill);
                }
                // Every item takes at least one byte, so none of these can
                // yield more items than there are bytes.
                let found = groups(&data).take(data.len() + 1).count();
                assert!(found <= data.len(), "seed {seed} round {round}: groups of {data:?}");
                let mut inside = 0;
                for (_, body) in groups(&data) {
                    inside += body.len();
                    assert!(usages(body).take(body.len() + 1).count() <= body.len(), "seed {seed} round {round}");
                }
                assert!(inside <= data.len(), "seed {seed} round {round}: bodies overlap in {data:?}");
                assert!(usages(&data).take(data.len() + 1).count() <= data.len(), "seed {seed} round {round}");
                let files = unpack_files(&data);
                assert!(files.len() <= data.len() / 2, "seed {seed} round {round}: files of {data:?}");
                assert!(files.windows(2).all(|w| w[0].0 <= w[1].0), "seed {seed} round {round}: {files:?}");
            }
        }
    }

    #[test]
    fn fuzz_damaged_valid_records_stop() {
        for seed in 0..4 {
            let mut rng = Rng::new(seed);
            for round in 0..1000 {
                let files = random_file_list(&mut rng, false);
                let mut data = pack_files(&files);
                let mut record = Vec::new();
                for (file, count) in &files {
                    let mut body = Vec::new();
                    for _ in 0..rng.below(4) {
                        put(&mut body, random_u32(&mut rng));
                        put(&mut body, *count);
                        body.push(rng.below(4) as u8);
                    }
                    push_group(&mut record, *file, &body);
                }
                for bytes in [&mut data, &mut record] {
                    for _ in 0..1 + rng.below(3) {
                        if bytes.is_empty() {
                            break;
                        }
                        let at = rng.below(bytes.len());
                        match rng.below(3) {
                            0 => bytes[at] = rng.next() as u8,
                            1 => bytes.truncate(at),
                            _ => bytes.insert(at, 0xff),
                        }
                    }
                }
                assert!(unpack_files(&data).len() <= data.len() / 2, "seed {seed} round {round}");
                let mut inside = 0;
                for (_, body) in groups(&record) {
                    inside += body.len();
                    assert!(usages(body).count() <= body.len(), "seed {seed} round {round}");
                }
                assert!(inside <= record.len(), "seed {seed} round {round}");
            }
        }
    }
}

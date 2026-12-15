use super::*;
use crate::fuzz::Rng;

fn lines(n: usize) -> String {
    (0..n).map(|i| format!("line {i}\n")).collect()
}

/// The rows as text: `old|new` for lines, `*` marking a change, `~N` for a gap.
fn shown(rows: &[Row]) -> Vec<String> {
    let at = |l: Option<usize>| l.map_or("-".to_string(), |l| l.to_string());
    rows.iter()
        .map(|row| match row {
            Row::Gap(n) => format!("~{n}"),
            Row::Line { old, new, changed } => format!("{}{}|{}", if *changed { "*" } else { "" }, at(*old), at(*new)),
        })
        .collect()
}

#[test]
fn a_change_in_the_middle_keeps_three_lines_around_it() {
    let old = lines(20);
    let new = old.replace("line 10\n", "changed\n");
    let diffs = compare::diffs(&old, &new);
    let rows = rows(&diffs, 20, 20, false);
    assert_eq!(shown(&rows), ["~7", "7|7", "8|8", "9|9", "*10|10", "11|11", "12|12", "13|13", "~6"]);
    // The whole file: every line, the change marked.
    let whole = rows_whole(&old, &new);
    assert_eq!(whole.len(), 20);
    assert_eq!(whole.iter().filter(|r| matches!(r, Row::Line { changed: true, .. })).count(), 1);
}

fn rows_whole(old: &str, new: &str) -> Vec<Row> {
    let diffs = compare::diffs(old, new);
    rows(&diffs, old.lines().count(), new.lines().count(), true)
}

#[test]
fn lines_only_one_side_has_leave_the_other_blank() {
    let old = "a\nb\nc\n";
    let new = "a\nadded\nb\n";
    let diffs = compare::diffs(old, new);
    assert_eq!(shown(&rows(&diffs, 3, 3, false)), ["0|0", "*-|1", "1|2", "*2|-"]);
}

#[test]
fn a_change_at_either_end_has_no_gap_before_or_after_it() {
    let old = lines(10);
    let new = format!("first\n{}", &old["line 0\n".len()..]);
    let diffs = compare::diffs(&old, &new);
    assert_eq!(shown(&rows(&diffs, 10, 10, false)), ["*0|0", "1|1", "2|2", "3|3", "~6"]);
    let new = format!("{}last\n", &old[..old.len() - "line 9\n".len()]);
    let diffs = compare::diffs(&old, &new);
    assert_eq!(shown(&rows(&diffs, 10, 10, false)), ["~6", "6|6", "7|7", "8|8", "*9|9"]);
}

#[test]
fn a_gap_of_one_line_is_shown_instead() {
    let old = lines(9);
    let new = old.replace("line 1\n", "x\n").replace("line 8\n", "y\n");
    let diffs = compare::diffs(&old, &new);
    let rows = rows(&diffs, 9, 9, false);
    assert!(!rows.iter().any(|r| matches!(r, Row::Gap(_))), "{:?}", shown(&rows));
    assert_eq!(rows.len(), 9);
}

#[test]
fn new_deleted_and_unchanged_files() {
    let added = compare::diffs("", "a\nb\n");
    assert_eq!(shown(&rows(&added, 0, 2, false)), ["*-|0", "*-|1"]);
    let gone = compare::diffs("a\nb\n", "");
    assert_eq!(shown(&rows(&gone, 2, 0, false)), ["*0|-", "*1|-"]);
    assert_eq!(shown(&rows(&[], 0, 0, false)), Vec::<String>::new());
    assert_eq!(shown(&rows(&[], 30, 30, false)), ["~30"]);
    assert_eq!(rows(&[], 30, 30, true).len(), 30);
}

/// Whatever the texts, every line of both sides is in the rows once, in
/// order, and every changed line is marked.
#[test]
fn every_line_is_shown_once_in_order() {
    let mut rng = Rng::new(0xd1ff);
    let pieces = ["a\n", "b\n", "c\n", "\n", "fun x() {\n", "}\n", "é\n", "a", "\r\n"];
    for round in 0..2000 {
        let old = rng.text(&pieces, 30);
        let new = if rng.one_in(3) { rng.damage(&old) } else { rng.text(&pieces, 30) };
        let diffs = compare::diffs(&old, &new);
        let (old_len, new_len) = (old.split_inclusive('\n').count(), new.split_inclusive('\n').count());
        for whole in [false, true] {
            let rows = rows(&diffs, old_len, new_len, whole);
            let (mut o, mut n) = (0, 0);
            for row in &rows {
                match *row {
                    Row::Gap(k) => {
                        assert!(!whole && k > 1, "round {round}");
                        (o, n) = (o + k, n + k);
                    }
                    Row::Line { old, new, .. } => {
                        if let Some(l) = old {
                            assert_eq!(l, o, "round {round}: {old:?} {new:?}");
                            o += 1;
                        }
                        if let Some(l) = new {
                            assert_eq!(l, n, "round {round}");
                            n += 1;
                        }
                    }
                }
            }
            assert_eq!((o, n), (old_len, new_len), "round {round}");
            let changed: usize = rows.iter().filter(|r| matches!(r, Row::Line { changed: true, .. })).count();
            let most: usize = diffs.iter().map(|d| d.old.len().max(d.new.len())).sum();
            assert_eq!(changed, most, "round {round}");
        }
    }
}

#[test]
fn a_long_path_loses_folders_from_the_top_and_keeps_its_name() {
    let path = "app/src/main/java/com/example/NoteRepository.kt";
    let fits = |most: usize| move |p: &str| p.chars().count() <= most;
    assert_eq!(shortened(path, fits(100)), path);
    assert_eq!(shortened(path, fits(40)), "…/java/com/example/NoteRepository.kt");
    assert_eq!(shortened(path, fits(24)), "…/NoteRepository.kt");
    assert_eq!(shortened(path, fits(5)), "NoteRepository.kt");
    assert_eq!(shortened("README.md", fits(3)), "README.md");
}

#[test]
fn only_changes_that_can_show_wake_the_window() {
    let rel = |p: &str| Path::new(p).to_path_buf();
    // git's own files: the index (staging), HEAD and branches.
    for p in ["index", "HEAD", "refs/heads/main", "packed-refs"] {
        assert!(matters(&rel(p), true), "{p}");
    }
    for p in ["objects/ab/cdef", "logs/HEAD", "index.lock", "FETCH_HEAD"] {
        assert!(!matters(&rel(p), true), "{p}");
    }
    // The working copy, without build output.
    assert!(matters(&rel("app/src/main/A.kt"), false));
    assert!(!matters(&rel("app/build/tmp/x.class"), false));
    assert!(!matters(&rel(".gradle/caches/x"), false));
    assert!(!matters(&rel(".git/objects/ab/cd"), false));
}

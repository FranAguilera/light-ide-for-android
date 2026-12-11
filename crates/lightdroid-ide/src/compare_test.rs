use super::*;

#[test]
fn differences_by_line() {
    let base = "a\nb\nc\nd\n";
    assert_eq!(diffs(base, "a\nB\nc\nnew\nd\n"), [Diff { old: 1..2, new: 1..2 }, Diff { old: 3..3, new: 3..4 }]);
    assert_eq!(diffs(base, "a\nd\n"), [Diff { old: 1..3, new: 1..1 }], "a run of removed lines is one difference");
    assert_eq!(diffs("same\n", "same\n"), []);
    assert_eq!(diffs("", "new\n"), [Diff { old: 0..0, new: 0..1 }]);
}

#[test]
fn the_sides_stay_level() {
    // Two lines added locally after line 2, one edited at old line 5.
    let d = [Diff { old: 2..2, new: 2..4 }, Diff { old: 5..6, new: 7..8 }];
    assert_eq!(left_line(&d, 1.0), 1.0, "before any difference");
    assert_eq!(left_line(&d, 2.0), 2.0);
    assert_eq!(left_line(&d, 3.0), 2.0, "added lines have no line on the branch");
    assert_eq!(left_line(&d, 4.0), 2.0);
    assert_eq!(left_line(&d, 6.0), 4.0, "after them the branch is two lines behind");
    assert_eq!(left_line(&d, 7.5), 5.5, "half way through an edited line");
    assert_eq!(left_line(&d, 10.0), 8.0);
    assert_eq!(left_line(&[], 3.5), 3.5);
    // Lines removed locally: the branch jumps over them.
    let d = [Diff { old: 1..4, new: 1..1 }];
    assert_eq!(left_line(&d, 0.5), 0.5);
    assert_eq!(left_line(&d, 1.0), 4.0);
}

#[test]
fn a_difference_is_taken_from_the_branch() {
    let (base, local) = ("a\nb\nc\nd\n", "a\nB\nc\nnew\nd\n");
    let d = diffs(base, local);
    assert_eq!(take(base, local, &d[0]), "a\nb\nc\nnew\nd\n", "an edited line goes back");
    assert_eq!(take(base, local, &d[1]), "a\nB\nc\nd\n", "an added line goes");

    let d = diffs(base, "a\nd\n");
    assert_eq!(take(base, "a\nd\n", &d[0]), base, "removed lines come back");

    // Taking every difference, last first, gives the branch's file.
    let local = "x\na\nc\nd\ny";
    let all = diffs(base, local).iter().rev().fold(local.to_string(), |text, d| take(base, &text, d));
    assert_eq!(all, base);

    // A branch file with no final line break, taken into the middle.
    let d = diffs("a\nb", "a\nX\nc\n");
    assert!(take("a\nb", "a\nX\nc\n", &d[0]).lines().all(|l| l.len() == 1));
}

#[test]
fn sides_know_their_lines() {
    let side = Side::new("one\r\ntwo\n\nlast".to_string());
    let lines: Vec<&str> = side.lines.iter().map(|r| &side.text[r.clone()]).collect();
    assert_eq!(lines, ["one", "two", "", "last"]);
}

/// The lines of a text without their line breaks. Only `\n` ends a line.
fn lines_of(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').map(|l| l.strip_suffix('\n').unwrap_or(l)).collect()
}

/// Every difference taken from the branch, the last first so that the
/// line numbers of the earlier ones still hold.
fn take_all(base: &str, local: &str) -> String {
    diffs(base, local).iter().rev().fold(local.to_string(), |text, d| take(base, &text, d))
}

/// The differences, checked: in order, inside both texts, none empty, and
/// the lines between them the same on both sides.
fn checked(base: &str, local: &str, what: &str) -> Vec<Diff> {
    let found = diffs(base, local);
    let b: Vec<&str> = base.split_inclusive('\n').collect();
    let l: Vec<&str> = local.split_inclusive('\n').collect();
    let (mut old, mut new) = (0, 0);
    for d in &found {
        assert!(old <= d.old.start && d.old.start <= d.old.end && d.old.end <= b.len(), "{what}: {found:?}");
        assert!(new <= d.new.start && d.new.start <= d.new.end && d.new.end <= l.len(), "{what}: {found:?}");
        assert!(!d.old.is_empty() || !d.new.is_empty(), "{what}: an empty difference in {found:?}");
        assert_eq!(b[old..d.old.start], l[new..d.new.start], "{what}: lines between differences, {found:?}");
        (old, new) = (d.old.end, d.new.end);
    }
    assert_eq!(b[old..], l[new..], "{what}: lines after the last difference, {found:?}");
    found
}

fn diff(old: Range<usize>, new: Range<usize>) -> Diff {
    Diff { old, new }
}

fn compare(base: Option<&str>, local: &str) -> Compare {
    Compare::new(PathBuf::from("A.kt"), Syntax::Kotlin, "main", "feature", base.map(str::to_string), local)
}

#[test]
fn the_same_text_has_no_differences() {
    for text in ["", "\n", "a", "a\n", "a\r\nb\r\n", "a\rb", "é\n\n\n", "  \n\t\n"] {
        assert_eq!(checked(text, text, text), [], "{text:?}");
        assert_eq!(take_all(text, text), text);
    }
}

#[test]
fn one_side_empty() {
    assert_eq!(checked("", "a\nb\n", "added"), [diff(0..0, 0..2)]);
    assert_eq!(checked("a\nb\n", "", "removed"), [diff(0..2, 0..0)]);
    assert_eq!(checked("", "a", "no line break"), [diff(0..0, 0..1)]);
    assert_eq!(checked("", "\n", "an empty line"), [diff(0..0, 0..1)]);
    for (base, local) in [("", "a\nb\n"), ("a\nb\n", ""), ("", "a"), ("a\nb", ""), ("", "\n"), ("\n", "")] {
        assert_eq!(take_all(base, local), base, "{base:?} from {local:?}");
    }
}

#[test]
fn differences_at_the_start_the_middle_and_the_end() {
    let base = "1\n2\n3\n4\n5\n";
    for (local, expected) in [
        ("0\n1\n2\n3\n4\n5\n", diff(0..0, 0..1)),
        ("1\n2\nx\n3\n4\n5\n", diff(2..2, 2..3)),
        ("1\n2\n3\n4\n5\n6\n", diff(5..5, 5..6)),
        ("2\n3\n4\n5\n", diff(0..1, 0..0)),
        ("1\n2\n4\n5\n", diff(2..3, 2..2)),
        ("1\n2\n3\n4\n", diff(4..5, 4..4)),
        ("x\n2\n3\n4\n5\n", diff(0..1, 0..1)),
        ("1\n2\nx\ny\n4\n5\n", diff(2..3, 2..4)),
        ("1\n2\n3\n4\nx\n", diff(4..5, 4..5)),
    ] {
        assert_eq!(checked(base, local, local), std::slice::from_ref(&expected), "{local:?}");
        assert_eq!(take(base, local, &expected), base, "{local:?}");
        // And the other way round: the same difference, mirrored.
        assert_eq!(checked(local, base, local), [diff(expected.new.clone(), expected.old.clone())], "{local:?}");
        assert_eq!(take_all(local, base), local);
    }
}

#[test]
fn a_missing_final_line_break_is_a_difference() {
    assert_eq!(checked("a\nb", "a\nb\n", "added"), [diff(1..2, 1..2)]);
    assert_eq!(take_all("a\nb", "a\nb\n"), "a\nb");
    assert_eq!(take_all("a\nb\n", "a\nb"), "a\nb\n");
    // Lines after a last line that has no break.
    assert_eq!(checked("a\nb", "a\nb\nc", "after"), [diff(1..2, 1..3)]);
    assert_eq!(take_all("a\nb", "a\nb\nc"), "a\nb");
    assert_eq!(take_all("a\nb\nc", "a\nb"), "a\nb\nc");
    assert_eq!(take_all("a\n", "a\nb"), "a\n");
    assert_eq!(take_all("a", "a\n\n"), "a");
    // The branch's last line comes back under local lines that stay.
    let (base, local) = ("a\nb", "c\na\n");
    let d = checked(base, local, "two");
    assert_eq!(d, [diff(0..0, 0..1), diff(1..2, 2..2)]);
    assert_eq!(take(base, local, &d[0]), "a\n");
    assert_eq!(take(base, local, &d[1]), "c\na\nb");
    assert_eq!(take_all(base, local), base);
}

#[test]
fn a_line_taken_into_the_middle_gets_a_line_break() {
    // Out of order, as when the local text is ahead of the differences.
    assert_eq!(take("a\nb", "a\nX\nc\n", &diff(1..2, 1..2)), "a\nb\nc\n");
    assert_eq!(take("a\nb", "x", &diff(1..2, 1..1)), "x\nb", "after a last line with no break");
    assert_eq!(take("a\nb", "x\n", &diff(1..2, 1..1)), "x\nb");
    assert_eq!(take("a\nb\n", "", &diff(0..2, 0..0)), "a\nb\n");
    // Lines past the end of either text are its end.
    assert_eq!(take("a\n", "x\n", &diff(5..9, 7..9)), "x\n");
    assert_eq!(take("a\n", "x\n", &diff(0..9, 0..9)), "a\n");
}

#[test]
fn line_endings_are_part_of_the_line() {
    let (dos, unix) = ("a\r\nb\r\n", "a\nb\n");
    assert_eq!(checked(dos, unix, "crlf"), [diff(0..2, 0..2)]);
    assert_eq!(take_all(dos, unix), dos);
    assert_eq!(take_all(unix, dos), unix);
    assert_eq!(checked("a\r\nb\n", "a\r\nc\n", "mixed"), [diff(1..2, 1..2)]);
    assert_eq!(checked("a\r\nb\r\nc\r\n", "a\r\nc\r\n", "all crlf"), [diff(1..2, 1..1)]);
    assert_eq!(take_all("a\r\nb\r\nc\r\n", "a\r\nc\r\n"), "a\r\nb\r\nc\r\n");
}

#[test]
fn a_carriage_return_alone_does_not_end_a_line() {
    // The editor and `Side` count lines by `\n` only; so must the differences.
    let (base, local) = ("a\rb\nc\nd\n", "a\rb\nC\nd\n");
    assert_eq!(checked(base, local, "lone cr"), [diff(1..2, 1..2)]);
    assert_eq!(take_all(base, local), base);
    assert_eq!(checked("x\ry\rz", "x\ry\rz\n", "one line"), [diff(0..1, 0..1)]);
    assert_eq!(checked("a\n\rb\n", "a\nb\n", "cr first"), [diff(1..2, 1..2)]);
    assert_eq!(Side::new(base.to_string()).len(), 3);
}

#[test]
fn lines_removed_after_lines_added_are_where_they_are() {
    // Lines added above a line that stays, and lines removed below it.
    let (base, local) = ("k\np\nq\nr\n", "c\na\nb\nk\na\nd\ne\nd\nk\n");
    let d = checked(base, local, "added then removed");
    assert_eq!(d, [diff(0..0, 0..8), diff(1..4, 9..9)]);
    assert_eq!(take(base, local, &d[1]), format!("{local}p\nq\nr\n"));
    assert_eq!(take_all(base, local), base);
}

#[test]
fn repeated_lines() {
    let (base, local) = ("a\na\na\n", "a\na\n");
    let d = checked(base, local, "one fewer");
    assert_eq!((d.len(), d[0].old.len(), d[0].new.len()), (1, 1, 0));
    assert_eq!(take_all(base, local), base);
    let (base, local) = ("}\n}\n}\n", "}\nx\n}\n}\n");
    let d = checked(base, local, "one between");
    assert_eq!((d.len(), d[0].old.len(), d[0].new.len()), (1, 0, 1));
    assert_eq!(take_all(base, local), base);
    let (base, local) = ("x\n\n\n\ny\n", "x\n\n\ny\n\n");
    checked(base, local, "blank lines");
    assert_eq!(take_all(base, local), base);
}

#[test]
fn white_space_alone_is_a_difference() {
    for (base, local) in [("a\n  b\n", "a\n\tb\n"), ("a\nb \n", "a\nb\n"), ("a\n b\n", "a\nb\n")] {
        assert_eq!(checked(base, local, base), [diff(1..2, 1..2)], "{base:?} / {local:?}");
        assert_eq!(take_all(base, local), base);
    }
    assert_eq!(checked("a\nb\n", "a\n\nb\n", "blank line"), [diff(1..1, 1..2)]);
    assert_eq!(checked("a\n \nb\n", "a\n\nb\n", "blank against a space"), [diff(1..2, 1..2)]);
}

#[test]
fn text_that_is_not_ascii() {
    let (base, local) = ("héllo\n日本語\n😀 ok\nño\n", "héllo\n日本\n😀 ok\nÑo\nnew ✓");
    assert_eq!(checked(base, local, "unicode"), [diff(1..2, 1..2), diff(3..4, 3..5)]);
    let d = diffs(base, local);
    assert_eq!(take(base, local, &d[0]), "héllo\n日本語\n😀 ok\nÑo\nnew ✓");
    assert_eq!(take(base, local, &d[1]), "héllo\n日本\n😀 ok\nño\n");
    assert_eq!(take_all(base, local), base);
    // The same letter written two ways is two different lines.
    assert_eq!(checked("é\n", "e\u{301}\n", "composed").len(), 1);
}

#[test]
fn taking_one_difference_leaves_the_others() {
    let (base, local) = ("a\nb\nc\nd\ne\n", "A\nb\nc\nx\nD\ne\nf\n");
    let d = checked(base, local, "three");
    assert_eq!(d, [diff(0..1, 0..1), diff(3..4, 3..5), diff(5..5, 6..7)]);
    let middle = take(base, local, &d[1]);
    assert_eq!(middle, "A\nb\nc\nd\ne\nf\n");
    assert_eq!(diffs(base, &middle), [diff(0..1, 0..1), diff(5..5, 5..6)]);
    assert_eq!(take(base, local, &d[0]), "a\nb\nc\nx\nD\ne\nf\n");
    assert_eq!(take(base, local, &d[2]), "A\nb\nc\nx\nD\ne\n");
}

#[test]
fn long_files_are_compared_quickly() {
    let base: String = (0..6000).map(|i| format!("line {i} of the file, {}\n", i % 7)).collect();
    let mut lines: Vec<String> = base.lines().map(|l| format!("{l}\n")).collect();
    for at in (100..6000).step_by(500) {
        lines[at] = format!("changed {at}\n");
    }
    lines.drain(3000..3040);
    lines.insert(10, "added\n".to_string());
    lines.push("the end".to_string());
    let local = lines.concat();
    let started = std::time::Instant::now();
    let d = checked(&base, &local, "long");
    assert_eq!(d.len(), 15, "{d:?}");
    assert_eq!(d[0], diff(10..10, 10..11));
    assert_eq!(d[14], diff(6000..6000, 5961..5962));
    assert_eq!(take_all(&base, &local), base);
    assert!(checked(&base, &base, "long, same").is_empty());
    // Far more than it takes; only a search that has gone wrong is this slow.
    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    // Nothing in common: one difference that is all of both.
    let other: String = (0..300).map(|i| format!("other {i}\n")).collect();
    let few: String = base.lines().take(300).map(|l| format!("{l}\n")).collect();
    assert_eq!(checked(&few, &other, "nothing in common"), [diff(0..300, 0..300)]);
}

#[test]
fn the_sides_meet_at_both_ends_of_every_difference() {
    let (base, local) = ("a\nb\nc\nd\ne\nf\ng\n", "a\nB\nB2\nc\ne\nf\nnew\ng\nend\n");
    let d = checked(base, local, "level");
    assert_eq!(d.len(), 4);
    for x in d.iter().filter(|x| !x.new.is_empty()) {
        assert_eq!(left_line(&d, x.new.start as f32), x.old.start as f32, "{x:?}");
    }
    for x in &d {
        assert_eq!(left_line(&d, x.new.end as f32), x.old.end as f32, "{x:?}");
    }
    // Scrolling down never moves the branch's side up.
    let mut last = 0.0;
    for step in 0..=48 {
        let left = left_line(&d, step as f32 * 0.25);
        assert!(left >= last, "{left} after {last} at step {step}");
        last = left;
    }
    // Past the end the two keep their distance.
    assert_eq!(left_line(&d, 20.0), 18.0);
}

#[test]
fn steps_through_the_differences_and_stops_at_the_ends() {
    let mut c = compare(Some("a\nb\nc\nd\ne\n"), "A\nb\nC\nd\nE\n");
    assert_eq!(c.diffs.len(), 3);
    // The first difference is shown on opening, once.
    assert_eq!((c.at, c.take_reveal(), c.take_reveal()), (None, Some(0), None));
    c.step(true);
    assert_eq!((c.at, c.take_reveal()), (Some(0), Some(0)));
    c.step(true);
    assert_eq!((c.at, c.take_reveal()), (Some(1), Some(2)));
    c.step(true);
    c.step(true);
    assert_eq!((c.at, c.take_reveal()), (Some(2), Some(4)), "stops at the last");
    c.step(false);
    c.step(false);
    c.step(false);
    assert_eq!((c.at, c.take_reveal()), (Some(0), Some(0)), "stops at the first");

    // Backwards before any was gone to: the first, too.
    let mut c = compare(Some("a\nb\n"), "a\nB\nc\n");
    c.take_reveal();
    c.step(false);
    assert_eq!((c.at, c.take_reveal()), (Some(0), Some(1)));

    let mut same = compare(Some("a\n"), "a\n");
    assert_eq!(same.take_reveal(), None);
    same.step(true);
    same.step(false);
    assert_eq!((same.at, same.take_reveal()), (None, None));
}

#[test]
fn follows_the_local_text_as_it_changes() {
    let base = "a\nb\nc\nd\ne\n";
    let mut c = compare(Some(base), "A\nb\nC\nd\nE\n");
    c.step(true);
    c.step(true);
    c.step(true);
    assert_eq!(c.at, Some(2));
    // The same text again changes nothing.
    c.sync("A\nb\nC\nd\nE\n");
    assert_eq!((c.at, c.diffs.len()), (Some(2), 3));
    // Fewer differences: the one gone to is still one of them.
    c.sync("A\nb\nc\nd\ne\n");
    assert_eq!((c.at, c.diffs.clone()), (Some(0), vec![diff(0..1, 0..1)]));
    c.sync(base);
    assert_eq!((c.at, c.diffs.len(), c.take_reveal()), (None, 0, None));
    c.step(true);
    assert_eq!(c.at, None);
    // A difference to show that has gone since is not shown.
    let mut c = compare(Some(base), "a\nb\nc\nd\nE\n");
    c.sync(base);
    assert_eq!(c.take_reveal(), None);
    // Taking each difference in turn ends with the branch's text.
    let mut local = "A\nb\nx\nC\nd\n".to_string();
    let mut c = compare(Some(base), &local);
    while let Some(d) = c.diffs.first().cloned() {
        local = take(base, &local, &d);
        c.sync(&local);
    }
    assert_eq!(local, base);
}

#[test]
fn says_what_is_compared() {
    let c = compare(Some("a\n"), "a\n");
    assert_eq!((c.title().as_str(), c.right_title.as_str()), ("Compared with main", "feature (Local)"));
    // A file the branch does not have: every local line is new.
    let c = compare(None, "a\nb\n");
    assert_eq!(c.title(), "Compared with main  (the file is not on this branch)");
    assert_eq!((c.diffs.clone(), c.left.len()), (vec![diff(0..0, 0..2)], 0));
    let c = Compare::new(PathBuf::from("a.xml"), Syntax::Xml, "main", "", Some(String::new()), "");
    assert_eq!((c.right_title.as_str(), c.diffs.len(), c.path.to_str()), ("Local", 0, Some("a.xml")));
}

#[test]
fn bands_mark_the_local_lines_of_each_difference() {
    let c = compare(Some("a\nb\nc\nd\n"), "new\na\nB\nc\n");
    let bands = c.bands();
    let ranges: Vec<Range<usize>> = bands.iter().map(|(r, _)| r.clone()).collect();
    assert_eq!(ranges, [0..1, 2..3, 4..4]);
    // Added, changed and removed lines are told apart.
    assert!(bands[0].1 != bands[1].1 && bands[1].1 != bands[2].1 && bands[0].1 != bands[2].1);
    assert!(compare(Some("a\n"), "a\n").bands().is_empty());
}

#[test]
fn sides_count_lines_as_the_differences_do() {
    for text in ["", "a", "a\n", "\n", "\n\n", "a\r\nb", "a\rb\n", "é\n日本\n"] {
        let side = Side::new(text.to_string());
        assert_eq!(side.len(), lines_of(text).len(), "{text:?}");
        assert_eq!(side.len(), diffs("", text).first().map_or(0, |d| d.new.end), "{text:?}");
        for r in &side.lines {
            assert!(text.is_char_boundary(r.start) && text.is_char_boundary(r.end) && !text[r.clone()].contains('\n'));
        }
    }
}

#[test]
fn a_line_has_the_colours_it_has_in_the_whole_file() {
    let mut side = Side::new("val a = 1 /* open\nstill é comment\n*/ val b = \"s\"\n\n".to_string());
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(Default::default(), |ui| {
        let inside = side.line(ui, 1, Syntax::Kotlin, 13.0);
        assert_eq!(inside.job.text, "still é comment");
        assert!(inside.job.sections.iter().all(|s| s.format.color == theme().comment));
        for i in 0..side.len() {
            let line = side.line(ui, i, Syntax::Kotlin, 13.0);
            let mut at = 0;
            for s in &line.job.sections {
                assert_eq!(s.byte_range.start.0, at, "line {i}");
                at = s.byte_range.end.0;
            }
            assert_eq!(at, line.job.text.len(), "line {i}");
        }
        let last = side.line(ui, 2, Syntax::Kotlin, 13.0);
        let colours: Vec<Color32> = last.job.sections.iter().map(|s| s.format.color).collect();
        assert_eq!(colours.first(), Some(&theme().comment));
        assert_eq!(colours.last(), Some(&theme().string));
    });
    output.textures_delta.clear();
}

#[test]
fn fuzz_differences_of_random_lines() {
    use crate::fuzz::Rng;
    const LINES: [&str; 12] = ["a", "b", "c", "", "  a", "a ", "é", "日本", "a\r", "\r", "x\ry", "😀 }"];
    fn text(rng: &mut Rng) -> String {
        let n = rng.below(10);
        let mut out = String::new();
        for i in 0..n {
            out.push_str(rng.pick(&LINES));
            if i + 1 < n || !rng.one_in(3) {
                out.push('\n');
            }
        }
        out
    }
    for seed in [1, 2, 3] {
        let mut rng = Rng::new(seed);
        for round in 0..700 {
            let base = text(&mut rng);
            // Either another text, or this one with a few lines changed.
            let local = if rng.one_in(2) {
                text(&mut rng)
            } else {
                let mut lines: Vec<&str> = base.split_inclusive('\n').collect();
                for _ in 0..rng.below(4) {
                    let at = rng.below(lines.len() + 1);
                    match rng.below(3) {
                        0 => lines.insert(at, "new\n"),
                        1 if at < lines.len() => lines[at] = "other\n",
                        _ if at < lines.len() => drop(lines.remove(at)),
                        _ => {}
                    }
                }
                lines.concat()
            };
            let what = format!("seed {seed} round {round}: {base:?} / {local:?}");
            let found = checked(&base, &local, &what);
            assert!(checked(&base, &base, &what).is_empty(), "{what}");
            assert!(checked(&local, &local, &what).is_empty(), "{what}");
            assert_eq!(base == local, found.is_empty(), "{what}");
            assert_eq!(take_all(&base, &local), base, "{what}");
            assert_eq!(take_all(&local, &base), local, "{what}");
            // One difference taken changes its own lines and no others.
            let (b, l) = (lines_of(&base), lines_of(&local));
            for d in &found {
                let taken = take(&base, &local, d);
                let expected = [&l[..d.new.start], &b[d.old.clone()], &l[d.new.end..]].concat();
                assert_eq!(lines_of(&taken), expected, "{what}: {d:?}");
            }
            // The two sides stay level: never backwards, and together again after each difference.
            let mut last = 0.0;
            for step in 0..=(l.len() + 2) * 2 {
                let left = left_line(&found, step as f32 * 0.5);
                assert!(left >= last, "{what}: {left} after {last}");
                last = left;
            }
            for d in &found {
                assert_eq!(left_line(&found, d.new.end as f32), d.old.end as f32, "{what}: {d:?}");
            }
            let mut compare = compare(Some(&base), &local);
            for _ in 0..found.len() + 2 {
                compare.step(true);
            }
            assert_eq!(compare.at, found.len().checked_sub(1), "{what}");
            compare.sync(&base);
            assert_eq!((compare.at, compare.take_reveal()), (None, None), "{what}");
        }
    }
}

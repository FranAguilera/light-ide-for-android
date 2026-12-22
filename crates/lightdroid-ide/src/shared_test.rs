use super::*;

#[test]
fn the_settings_file_is_read_as_it_is_written() {
    let text = r#"{
    "projects": "/a b/ñ\tJam \"T\"\tfix/login\n/c\tc\t",
    "egui": "(x:{\"a\":1},y:\\d+\u{1b}[0m \'q\')",
    "empty": "",
}"#;
    let map = parse(text).unwrap();
    assert_eq!(map.len(), 3);
    assert_eq!(map["projects"], "/a b/ñ\tJam \"T\"\tfix/login\n/c\tc\t");
    assert_eq!(map["egui"], "(x:{\"a\":1},y:\\d+\u{1b}[0m 'q')");
    assert_eq!(map["empty"], "");
    assert_eq!(parse("{}"), Some(HashMap::new()));
    assert_eq!(parse(r#"{"a":"b"}"#).unwrap()["a"], "b", "no spaces, no last comma");
}

#[test]
fn a_settings_file_that_is_not_whole_says_nothing() {
    let whole = "{\n    \"a\": \"1\\u{e9}\",\n    \"b\": \"2\",\n}";
    assert_eq!(parse(whole).unwrap().len(), 2);
    for end in 0..whole.len() {
        assert_eq!(parse(&whole[..end]), None, "{:?}", &whole[..end]);
    }
    for odd in [
        "[]",
        "{a: 1}",
        "{\"a\" \"b\"}",
        "{\"a\": 1}",
        "{\"a\": \"b\" \"c\": \"d\"}",
        r#"{"a": "\q"}"#,
        r#"{"a": "\u{zz}"}"#,
    ] {
        assert_eq!(parse(odd), None, "{odd}");
    }
    assert_eq!(read(Path::new("/none/such/app.ron")), None);
}

#[test]
fn a_setting_changed_here_wins_and_others_are_left_alone() {
    assert_eq!(value("dark", Some("dark"), Some("light")), "light", "changed in another window");
    assert_eq!(value("light", Some("dark"), Some("dark")), "light", "changed here");
    assert_eq!(value("light", Some("dark"), Some("evergreen")), "light", "in both: the last to save");
    assert_eq!(value("dark", Some("dark"), None), "dark", "nothing to read");
    assert_eq!(value("dark", None, Some("light")), "dark");
}

#[test]
fn lists_keep_what_every_window_added_and_removed() {
    let last = "/a\ta\tmain\n/b\tb\tmain";
    // One opened here and one in another window; neither is lost.
    let ours = "/new\tn\tx\n/a\ta\tmain\n/b\tb\tmain";
    assert_eq!(
        lines(ours, Some(last), Some("/other\to\ty\n/a\ta\tmain\n/b\tb\tmain"), 1),
        "/new\tn\tx\n/other\to\ty\n/a\ta\tmain\n/b\tb\tmain"
    );
    // Nothing changed here: the other window's list, in its order.
    assert_eq!(lines(last, Some(last), Some("/b\tb\tfix\n/a\ta\tmain"), 1), "/b\tb\tfix\n/a\ta\tmain");
    // Removed here, or there.
    assert_eq!(lines("/a\ta\tmain", Some(last), Some(last), 1), "/a\ta\tmain");
    assert_eq!(lines(ours, Some(last), Some("/a\ta\tmain"), 1), "/new\tn\tx\n/a\ta\tmain");
    // Changed here keeps it, even if it was removed there.
    assert_eq!(lines("/b\tb\tfix\n/a\ta\tmain", Some(last), Some("/a\ta\tmain"), 1), "/b\tb\tfix\n/a\ta\tmain");
    // Changed there while something else changed here.
    assert_eq!(lines(ours, Some(last), Some("/a\ta\tfix\n/b\tb\tmain"), 1), "/new\tn\tx\n/a\ta\tfix\n/b\tb\tmain");
    // Moved to the front here.
    assert_eq!(lines("/b\tb\tmain\n/a\ta\tmain", Some(last), Some(last), 1), "/b\tb\tmain\n/a\ta\tmain");
    // Everything removed here, and nothing to read.
    assert_eq!(lines("", Some(last), Some(last), 1), "");
    assert_eq!(lines(ours, Some(last), None, 1), ours);
    assert_eq!(lines("/a\ta", None, Some("/c\tc"), 1), "/a\ta\n/c\tc");
}

#[test]
fn lines_are_told_apart_by_as_many_fields_as_name_them() {
    // Two tasks of one project are two things.
    let last = "/p\ttest\t:app:test";
    let disk = "/p\ttest\t:app:test\n/p\tlint\t:app:lint";
    assert_eq!(lines("/p\ttest\t:lib:test", Some(last), Some(disk), 2), "/p\ttest\t:lib:test\n/p\tlint\t:app:lint");
}

/// Two windows that save in turn, as the editor does.
#[test]
fn windows_open_at_the_same_time_end_with_every_project() {
    let mut disk = "/old\to\tmain".to_string();
    let (mut a, mut b) = ((disk.clone(), disk.clone()), (disk.clone(), disk.clone()));
    a.0 = format!("/a\ta\tmain\n{}", a.0);
    b.0 = format!("/b\tb\tmain\n{}", b.0);
    for _ in 0..3 {
        for window in [&mut a, &mut b] {
            disk = lines(&window.0, Some(&window.1), Some(&disk), 1);
            *window = (disk.clone(), disk.clone());
        }
    }
    assert_eq!(disk, "/b\tb\tmain\n/a\ta\tmain\n/old\to\tmain");
    // One forgets a project, and it does not come back from the other.
    b.0 = "/b\tb\tmain\n/old\to\tmain".to_string();
    for _ in 0..2 {
        for window in [&mut b, &mut a] {
            disk = lines(&window.0, Some(&window.1), Some(&disk), 1);
            *window = (disk.clone(), disk.clone());
        }
    }
    assert_eq!(disk, "/b\tb\tmain\n/old\to\tmain");
}

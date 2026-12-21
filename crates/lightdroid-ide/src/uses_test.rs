use super::*;

#[test]
fn a_name_by_the_starts_of_its_words() {
    for (query, name) in [
        ("FYVM", "ForYouViewModel"),
        ("fyvm", "ForYouViewModel"),
        ("ForVM", "ForYouViewModel"),
        ("OffNewsRepo", "OfflineFirstNewsRepository"),
        ("offnewsrepo", "OfflineFirstNewsRepository"),
        ("HTTPC", "HTTPClient"),
        ("sbs", "scrollbar_state_by_size"),
        ("ñv", "ÑuView"),
    ] {
        assert!(by_initials(query, name), "{query} {name}");
    }
    for (query, name) in [
        ("FYVM", "ForYouScreen"),
        ("YVM", "ForYouViewModel"),
        ("frm", "ForYouViewModel"),
        ("FoVe", "ForYouViewModel"),
        ("FYVMX", "ForYouViewModel"),
        ("", "A"),
        ("a", ""),
    ] {
        assert!(!by_initials(query, name), "{query} {name}");
    }
}

#[test]
fn a_receiver_can_be_on_the_line_above() {
    let text = "a\n    .b\n    ?.c()\n    .d\n  e // no.\n    .f\n.g";
    let source = Source::new("A.kt", text.to_string());
    let of = |needle: &str| source.receiver(text.find(needle).unwrap() + 1);
    assert_eq!(of(".b"), Receiver::Name("a".into()));
    assert_eq!(of(".c"), Receiver::Name("b".into()));
    assert_eq!(of(".d"), Receiver::Unknown);
    assert_eq!(of(".f"), Receiver::Unknown, "a comment ends that line");
    assert_eq!(Source::new("A.kt", ".x".into()).receiver(1), Receiver::Unknown);
    assert_eq!(source.line(99), "");
    assert_eq!(source.place("b", 99, 1), None);
}

#[test]
fn a_name_is_found_by_parts_of_its_words() {
    let marked = |query: &str, name: &str| -> String {
        let letters = named_letters(query, name);
        name.chars().enumerate().map(|(i, c)| if letters.contains(&i) { c } else { '.' }).collect()
    };
    let name = "AudioInputRepositoryImpl.kt";
    // Every step of typing it.
    for query in ["Repo", "RepoI", "RepoIm", "RepoImpl", "repoi", "repoimpl", "InRepoImpl", "RI", "repoimpl.kt"] {
        assert!(name_rank(query, name).is_some(), "{query}");
    }
    assert_eq!(marked("RepoImpl", name), "..........Repo......Impl...");
    assert_eq!(marked("repoimpl", name), "..........Repo......Impl...");
    assert_eq!(marked("AIRI", name), "A....I....R.........I......");
    assert_eq!(marked("sitory", name), "..............sitory.......");
    assert_eq!(marked("Rx", name), "...........................");
    // A name that has it in one piece comes first.
    assert_eq!(name_rank("RepoImpl", "RepoImpl"), Some(0));
    assert!(name_rank("RepoImpl", "MyRepoImpl") < name_rank("RepoImpl", "RepositoryImpl"));
    assert!(name_rank("RepoImpl", "RepositoryImpl") < name_rank("RepoImpl", name));
    // Letters scattered over later words are not a name.
    for (query, other) in [
        ("Tone", "MyTrackOne"),
        ("Tone", "Metronome.kt"),
        ("repo", "GetRowEpoch"),
        ("RepoImpl", "ImplRepository"),
        ("RepoImpl", "AudioRepository"),
        ("RepoImpl", "RESULT_CODE_PROFILE_ENQUEUED_FOR_COMPILATION"),
        ("FYVM", "FLAG_ENABLE_SET_PUBLICLY_VISIBLE_SCHEMA"),
    ] {
        assert_eq!(name_rank(query, other), None, "{query} {other}");
    }
    assert_eq!(marked("MS", "MAX_SIZE"), "M...S...");
    assert_eq!(marked("HTTPCl", "MyHTTPClient"), "..HTTPCl....");
    // Many ways to fail do not take long.
    assert_eq!(name_rank(&("aA".repeat(30) + "x"), &("Aa".repeat(120) + "bx")), None);
}

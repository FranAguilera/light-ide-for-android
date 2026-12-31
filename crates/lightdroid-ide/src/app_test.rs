use super::demo::command_delete;
use super::*;

#[cfg(unix)]
#[test]
fn symbolic_links_out_of_the_project_are_seen() {
    let base = std::env::temp_dir().join(format!("lightdroid-links-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("project/src")).unwrap();
    std::fs::create_dir_all(base.join("elsewhere")).unwrap();
    std::fs::write(base.join("project/src/Real.kt"), "class Real").unwrap();
    std::fs::write(base.join("elsewhere/secret.txt"), "secret").unwrap();
    // As the editor holds it: with links in the way to it followed.
    let root = base.join("project").canonicalize().unwrap();
    let outside = base.join("elsewhere").canonicalize().unwrap();
    let link = std::os::unix::fs::symlink;
    link(outside.join("secret.txt"), root.join("Notes.kt")).unwrap();
    link(outside.clone(), root.join("vendor")).unwrap();
    link(root.join("src/Real.kt"), root.join("Alias.kt")).unwrap();
    link(root.join("src"), root.join("sources")).unwrap();
    link(root.join("nowhere"), root.join("Broken.kt")).unwrap();

    assert!(!leads_outside(&root, &root.join("src/Real.kt")), "a plain file");
    assert!(leads_outside(&root, &root.join("Notes.kt")), "a file that is a link out");
    assert!(leads_outside(&root, &root.join("vendor/secret.txt")), "a file in a folder that is a link out");
    assert!(!leads_outside(&root, &root.join("Alias.kt")), "a link to a file of the project");
    assert!(!leads_outside(&root, &root.join("sources/Real.kt")), "a linked folder of the project");
    assert!(!leads_outside(&root, &root.join("Broken.kt")), "a link to nothing: opening it fails by itself");
    assert!(!leads_outside(&root, &root.join("Missing.kt")));
    assert!(!leads_outside(&root, &outside.join("secret.txt")), "a file opened from elsewhere on purpose");
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn links_stay_inside_the_project() {
    let (root, here) = (Path::new("/work/app"), Path::new("/work/app/docs/guide"));
    let to = |link: &str| link_target(root, here, link);
    assert_eq!(to("more.md"), Some(PathBuf::from("/work/app/docs/guide/more.md")));
    assert_eq!(to("./a/../more.md"), Some(PathBuf::from("/work/app/docs/guide/more.md")));
    assert_eq!(to("../../README.md"), Some(PathBuf::from("/work/app/README.md")), "up, but not out");
    assert_eq!(to("../../../other/README.md"), None, "a neighbour of the project");
    assert_eq!(to("../../../app2/README.md"), None, "a name that only starts the same");
    assert_eq!(to("../../../../etc/hosts"), None);
    assert_eq!(to("../../../../../../../../etc/hosts"), None, "more steps up than there are folders");
    assert_eq!(to("/etc/hosts"), None, "an absolute path");
    assert_eq!(to("/work/app/README.md"), Some(PathBuf::from("/work/app/README.md")));
    assert_eq!(to(""), None);
}

#[test]
fn reads_changed_files() {
    let files = parse_name_status("M\0app/a.kt\0A\0app/new file.kt\0D\0gone.kt\0T\0link\0");
    let expected = [('M', "app/a.kt"), ('A', "app/new file.kt"), ('D', "gone.kt"), ('M', "link")];
    assert_eq!(files, expected.map(|(status, path)| (status, path.to_string())));
    assert!(parse_name_status("").is_empty());
}

#[test]
fn log_filter() {
    use LogTerm::*;
    assert_eq!(
        log_terms("Tuner -chatty tag:Audio is:crash package:mine tag:"),
        vec![
            (false, Text("tuner".into())),
            (true, Text("chatty".into())),
            (false, Tag("audio".into())),
            (false, Crash),
            (false, Package("mine".into())),
        ]
    );
    let mut log = LogcatView { app: Some("dev.app".into()), ..Default::default() };
    log.push(vec![
        "12-10 01:23:45.678   500   501 I ActivityManager: Start proc 900:dev.app.debug/u0a1 for top-activity".into(),
        "12-10 01:23:45.700   900   901 D Tuner   : pitch 440".into(),
        "12-10 01:23:45.800   900   901 E AndroidRuntime: FATAL EXCEPTION: main".into(),
        "12-10 01:23:45.900   777   778 E AndroidRuntime: FATAL EXCEPTION: other".into(),
    ]);
    // Only the app's own lines, named from the system's start line.
    assert_eq!(log.shown, vec![1, 2]);
    assert_eq!(log.unknown, vec![500, 777]);
    let shown = |log: &mut LogcatView, filter: &str, all: bool| {
        (log.filter, log.all_apps) = (filter.to_string(), all);
        log.refilter();
        log.shown.clone()
    };
    assert_eq!(shown(&mut log, "is:crash", false), vec![2]);
    assert_eq!(shown(&mut log, "is:crash", true), vec![2, 3]);
    assert_eq!(shown(&mut log, "-is:crash", false), vec![1]);
    assert_eq!(shown(&mut log, "tuner 440", true), vec![1]);
    assert_eq!(shown(&mut log, "package:mine -tag:tuner", true), vec![2]);
    assert_eq!(shown(&mut log, "-package:mine", false), vec![0, 3]);
    log.asking = std::mem::take(&mut log.unknown);
    log.name_processes(vec![(500, "system_server".into())]);
    assert_eq!((log.process(500), log.process(777)), ("system_server", ""));
    assert!(is_app("dev.app:sync", "dev.app") && !is_app("dev.apple", "dev.app"));
    let row = log_row(&log.lines[1].text, "dev.app.debug");
    assert_eq!(row, format!("12-10 01:23:45.700  D  {:<28}  Tuner: pitch 440", "dev.app.debug"));
    assert!(log_row(&log.lines[3].text, "").contains("pid 777"));
}

#[test]
fn index_paths_stay_in_the_project() {
    assert!(in_project("app/src/main/Foo.kt"));
    assert!(in_project("./settings.gradle.kts"));
    for rel in ["", "/etc/hosts", "../other/Foo.kt", "app/../../Foo.kt", "~/../x"] {
        assert!(!in_project(rel), "{rel}");
    }
}

#[test]
fn enter_before_a_closing_bracket() {
    let press = |text: &str, at: usize| {
        let (insert, closing, e) = enter_edit(text, Syntax::Kotlin, at, at);
        format!("{}{insert}|{closing}{}", &text[..at], &text[e..])
    };
    // The case from the editor: `)` right before the `}`.
    let text = "    if (a != B.C) {\n        throw D(E.F)}\n";
    let at = text.find(")}").unwrap() + 1;
    assert_eq!(press(text, at), "    if (a != B.C) {\n        throw D(E.F)\n    |}\n");
    let spaced = "    if (a) {\n        b()  }\n";
    assert_eq!(press(spaced, spaced.find("  }").unwrap()), "    if (a) {\n        b()\n    |}\n");
    // A call's own bracket, to the level of the call.
    let call = "    foo(\n        a, b)\n";
    assert_eq!(press(call, call.find("b)").unwrap() + 1), "    foo(\n        a, b\n    |)\n");
    // Between a fresh pair, and with no bracket ahead, as before.
    assert_eq!(press("    f {}", 7), "    f {\n        |\n    }");
    assert_eq!(press("    val a = 1", 13), "    val a = 1\n    |");
}

#[test]
fn branches_are_read_from_refs() {
    let refs = "refs/heads/main\nrefs/remotes/origin/HEAD\nrefs/remotes/origin/main\nrefs/heads/fix/login\n";
    assert_eq!(
        parse_branches(refs),
        [("main".to_string(), false), ("origin/main".to_string(), true), ("fix/login".to_string(), false)]
    );
}

#[test]
fn shift_twice_opens_search() {
    let shift = |down: bool| {
        let mods = Modifiers { shift: down, ..Default::default() };
        let key =
            egui::Event::Key { key: Key::ShiftLeft, physical_key: None, pressed: down, repeat: false, modifiers: mods };
        [key, egui::Event::ModifiersChanged(mods)]
    };
    let tap = || [shift(true), shift(false)].concat();
    let (mut down, mut last) = (false, None);
    assert!(!double_shift(&tap(), &mut down, &mut last));
    assert!(double_shift(&tap(), &mut down, &mut last));
    // Both taps arriving in one frame count too.
    assert!(double_shift(&[tap(), tap()].concat(), &mut down, &mut last));
    // Shift, a letter, Shift is typing, not a double tap.
    let (mut down, mut last) = (false, None);
    double_shift(&tap(), &mut down, &mut last);
    double_shift(&[egui::Event::Text("a".into())], &mut down, &mut last);
    assert!(!double_shift(&tap(), &mut down, &mut last));
}

#[test]
fn ligatures_are_renamed() {
    // One table, GSUB at 28, whose feature list at 28 + 10 has three features.
    let mut font = vec![0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    font.extend_from_slice(b"GSUB");
    font.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 28, 0, 0, 0, 40]);
    font.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 10, 0, 0]);
    font.extend_from_slice(&[0, 3]);
    for tag in [b"calt", b"case", b"liga"] {
        font.extend_from_slice(tag);
        font.extend_from_slice(&[0, 0]);
    }
    without_ligatures(&mut font);
    assert_eq!(&font[40..44], b"cal0");
    assert_eq!(&font[46..50], b"case");
    assert_eq!(&font[52..56], b"lig0");
    // Too short to be a font: left alone, no panic.
    without_ligatures(&mut [0, 1, 0, 0, 0, 9]);
}

#[test]
fn watched_paths() {
    let yes = [
        "app/src/main/java/a/Foo.kt",
        "build.gradle.kts",
        ".git/HEAD",
        ".git/refs/heads/main",
        "app/src/main/java/a/build/Foo.kt",
    ];
    let no = [
        "app/build/tmp/x.class",
        ".lightdroid/index.db-wal",
        ".git/index.lock",
        ".git/objects/ab/cd",
        ".gradle/8.0/x",
        "bazel-out/k8/x",
    ];
    for path in yes {
        assert!(worth_watching(Path::new(path)), "{path}");
    }
    for path in no {
        assert!(!worth_watching(Path::new(path)), "{path}");
    }
}

#[test]
fn cursor_maths() {
    let text = "ab\ncdé f\n\nxyz";
    assert_eq!(line_col(text, 0), (1, 1));
    assert_eq!(line_col(text, 3), (2, 1));
    assert_eq!(line_col(text, 6), (2, 4));
    assert_eq!(char_index(text, 2, 1), 3);
    assert_eq!(char_index(text, 2, 99), 8);
    assert_eq!(char_index(text, 4, 2), 11);
    assert_eq!(char_index(text, 99, 1), text.chars().count());
    for i in 0..text.chars().count() {
        let (l, c) = line_col(text, i);
        assert_eq!(char_index(text, l, c), i);
    }
    assert_eq!(word_at(text, 4).as_deref(), Some("cdé"));
    assert_eq!(word_at(text, 6).as_deref(), Some("cdé"));
    assert_eq!(word_at(text, 9), None);
    assert_eq!(word_at("foo.bar_baz(1)", 5).as_deref(), Some("bar_baz"));
    assert_eq!(word_at("x = 42", 5), None);
}

#[test]
fn file_matching() {
    let files: Vec<String> = [
        "app/src/main/java/a/UserProfileViewModel.kt",
        "app/src/test/java/a/UserProfileViewModelTest.kt",
        "app/src/main/res/layout/fragment_settings.xml",
        "app/build.gradle",
        "settings.gradle",
        "feature/pay/build.gradle",
    ]
    .map(String::from)
    .to_vec();
    let found = |q: &str| -> Vec<&str> {
        match_files(&files, q, 10).into_iter().map(|(_, s)| s.rsplit('/').next().unwrap()).collect()
    };
    assert_eq!(found("userprofileviewmodel"), ["UserProfileViewModel.kt", "UserProfileViewModelTest.kt"]);
    assert_eq!(found("fragment_s"), ["fragment_settings.xml"]);
    assert_eq!(found("upvm")[0], "UserProfileViewModel.kt");
    assert_eq!(found("build.gradle").len(), 2);
    assert_eq!(match_files(&files, "pay/build", 10), [(2, &files[5])]);
    assert!(found("zzz").is_empty() && found("").is_empty());
}

use crate::fuzz::Rng;

/// A directory of this test's own, empty, under the system's temporary one.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lightdroid-app-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn changed_files_of_every_status() {
    let read = |out: &str| parse_name_status(out);
    let one = |status: &str| read(&format!("{status}\0f\0"))[0].0;
    assert_eq!(one("A"), 'A');
    assert_eq!(one("D"), 'D');
    // Modified, type changed, unmerged, unknown, broken, and scores as renames and copies carry.
    for status in ["M", "T", "U", "X", "B", "R100", "C075", "MM", "?", "a", "d", "é", " A"] {
        assert_eq!(one(status), 'M', "{status}");
    }
    assert_eq!(one("AD"), 'A', "the first letter decides");
    // Paths are taken as they are: spaces, line breaks, other alphabets, things that look like statuses.
    let odd = ["a b/c d.kt", "line\nbreak.kt", "tab\there", "日本/é \u{1F600}.kt", "A", "-D", " ", "a\r"];
    let out: String = odd.iter().map(|path| format!("M\0{path}\0")).collect();
    assert_eq!(read(&out), odd.map(|path| ('M', path.to_string())));
    // Output cut short: a status with no path is dropped, a cut path is all there is of it.
    assert_eq!(read("M\0a.kt\0D"), [('M', "a.kt".to_string())]);
    assert_eq!(read("M\0a.kt\0D\0"), [('M', "a.kt".to_string())]);
    assert_eq!(read("M\0a.kt\0D\0gone"), [('M', "a.kt".to_string()), ('D', "gone".to_string())]);
    assert_eq!(read("M"), []);
    assert_eq!(read("\0\0\0"), []);
    assert_eq!(read("\0\0A\0\0\0x\0\0"), [('A', "x".to_string())], "empty fields are not fields");
    // Without -z git would quote and end lines: that is one field here, not a file.
    assert_eq!(read("M\ta.kt\nD\tb.kt\n"), []);
    // Paths that leave the project are still reported: the caller is the one that drops them.
    let outside = read("M\0../x\0A\0/etc/hosts\0");
    assert_eq!(outside.len(), 2);
    assert!(outside.iter().all(|(_, path)| !in_project(path)));
}

#[test]
fn fuzz_name_status_on_random_bytes() {
    const PIECES: &[&str] =
        &["\0", "\0", "A", "D", "M", "R100", "T", "a.kt", "app/", "..", "/", " ", "\n", "\t", "é", "日本", "\u{1F600}"];
    const SEED: u64 = 0x61D;
    let mut rng = Rng::new(SEED);
    for round in 0..3000 {
        let note = format!("seed {SEED:#x} round {round}");
        let out = match rng.below(3) {
            0 => String::from_utf8_lossy(&rng.bytes(80)).to_string(),
            1 => rng.text(PIECES, 30),
            _ => {
                let text = rng.text(PIECES, 30);
                rng.damage(&text)
            }
        };
        let files = parse_name_status(&out);
        let fields = out.split('\0').filter(|f| !f.is_empty()).count();
        assert_eq!(files.len(), fields / 2, "{note}: {out:?}");
        for (status, path) in &files {
            assert!(matches!(status, 'A' | 'D' | 'M'), "{note}: {status:?}");
            assert!(!path.is_empty() && !path.contains('\0') && out.contains(path.as_str()), "{note}: {path:?}");
        }
        let _ = parse_branches(&out);
    }
}

#[test]
fn paths_that_look_inside_and_are_not() {
    let inside = [
        "a",
        "a/b/c.kt",
        "./a",
        "a/./b",
        "a//b",
        "a/",
        ".",
        "...",
        "..a",
        "a..",
        "a..b/c",
        ".hidden/..x",
        "~",
        "~root/x",
        "日本/é.kt",
        "a b/c",
        "C:/x",
        "a\\..\\b",
    ];
    for rel in inside {
        assert!(in_project(rel), "{rel:?}");
    }
    let outside = [
        "",
        "..",
        "../",
        "../a",
        "./..",
        "a/..",
        "a/../b",
        "a/b/../../..",
        "a/b/../../../c",
        "/",
        "/a",
        "//a",
        "/proj/a",
        "/proj/../proj2/a",
        ".././a",
        "a/./../..",
        "日本/../../x",
    ];
    for rel in outside {
        assert!(!in_project(rel), "{rel:?}");
    }
    // Joined to the project, an accepted path is below it and nowhere else:
    // not in a folder whose name only starts the same way.
    let root = Path::new("/proj");
    for rel in inside {
        let path = root.join(rel);
        assert!(path.starts_with(root) && !path.starts_with("/project2"), "{rel:?}");
    }
    assert!(!Path::new("/project2/a").starts_with(root) && !Path::new("/proj2").starts_with(root));
}

#[test]
fn fuzz_no_path_leaves_the_project() {
    const PIECES: &[&str] = &[
        "..",
        "..",
        ".",
        "/",
        "/",
        "//",
        "a",
        "src",
        "é",
        "日本",
        "...",
        "..a",
        "a..",
        " ",
        "~",
        "\\",
        "\u{1F600}",
        "-",
    ];
    const SEED: u64 = 0x9A7B;
    let mut rng = Rng::new(SEED);
    let root = Path::new("/proj");
    let (mut accepted, mut refused) = (0, 0);
    for round in 0..4000 {
        let note = format!("seed {SEED:#x} round {round}");
        let rel = rng.text(PIECES, 8);
        // Worked out by hand, a step at a time: where the path ends up, and
        // whether it ever stood above the project on the way.
        let absolute = rel.starts_with('/');
        let (mut depth, mut lowest, mut up) = (0i32, 0i32, false);
        for part in rel.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    depth -= 1;
                    up = true;
                }
                _ => depth += 1,
            }
            lowest = lowest.min(depth);
        }
        let really_inside = !rel.is_empty() && !absolute && lowest >= 0;
        if in_project(&rel) {
            accepted += 1;
            assert!(really_inside, "{note}: {rel:?} was accepted and leaves the project");
            let joined = root.join(&rel);
            assert!(joined.starts_with(root), "{note}: {rel:?} gives {joined:?}");
            assert!(!joined.components().any(|c| c == std::path::Component::ParentDir), "{note}: {rel:?}");
        } else {
            refused += 1;
            // Refusing is always safe; it is only wrong for a plain path.
            assert!(rel.is_empty() || absolute || up, "{note}: {rel:?} was refused for no reason");
        }
    }
    assert!(accepted > 200 && refused > 200, "both kinds were tried: {accepted} and {refused}");
}

#[test]
fn filter_words_as_typed() {
    use LogTerm::*;
    let text = |t: &str| Text(t.to_string());
    assert_eq!(log_terms(""), []);
    assert_eq!(log_terms(" \t\n "), []);
    assert_eq!(log_terms("-"), [], "a minus with nothing to leave out yet");
    assert_eq!(log_terms("--x"), [(true, text("-x"))]);
    assert_eq!(log_terms("a-b"), [(false, text("a-b"))], "a minus inside a word is part of it");
    assert_eq!(
        log_terms("TAG:Audio Package:Dev.App MESSAGE:Boom IS:CRASH"),
        [
            (false, Tag("audio".into())),
            (false, Package("dev.app".into())),
            (false, Message("boom".into())),
            (false, Crash)
        ]
    );
    assert_eq!(
        log_terms("-tag:a -package:b -message:c -is:crash"),
        [(true, Tag("a".into())), (true, Package("b".into())), (true, Message("c".into())), (true, Crash)]
    );
    // Still being typed: no term yet, and not a word to look for either.
    assert_eq!(log_terms("tag: package: message: is: is:cra -tag: -is:"), []);
    assert_eq!(log_terms("tag:a:b"), [(false, Tag("a:b".into()))], "the first colon ends the key");
    assert_eq!(
        log_terms("level:error :x x: http://a"),
        [(false, text("level:error")), (false, text(":x")), (false, text("x:")), (false, text("http://a"))]
    );
    // Words part at spaces and nowhere else: quotes do not hold a value together.
    assert_eq!(log_terms("tag:\"My Tag\""), [(false, Tag("\"my".into())), (false, text("tag\""))]);
    assert_eq!(
        log_terms("ÉCOLE 日本 tag:É"),
        [(false, text("école")), (false, text("日本")), (false, Tag("é".into()))]
    );
}

/// A log with one line of every level from two apps, and two lines that are not log lines.
fn sample_log() -> LogcatView {
    let mut log = LogcatView { app: Some("dev.App".into()), all_apps: true, ..Default::default() };
    log.procs.insert(100, "dev.App".into());
    log.procs.insert(200, "com.other:push".into());
    log.push(vec![
        "--------- beginning of main".into(),
        "01-02 03:04:05.001   100   101 V Audio Engine: frame 1".into(),
        "01-02 03:04:05.002   100   101 D Net: GET http://x/y: 200".into(),
        "01-02 03:04:05.003   200   201 I Net: connected".into(),
        "01-02 03:04:05.004   200   201 W Push: token: stale".into(),
        "01-02 03:04:05.005   100   101 E AndroidRuntime: FATAL EXCEPTION: main".into(),
        "\tat dev.app.Main.onCreate(Main.kt:12)".into(),
        "01-02 03:04:05.006   200   201 F libc: Fatal signal 11 (SIGSEGV)".into(),
        "01-02 03:04:05.007   200   201 A DEBUG: backtrace:".into(),
        "01-02 03:04:05.008   300   301 E Net: é 日本 Timeout".into(),
    ]);
    log
}

fn shown(log: &mut LogcatView, filter: &str) -> Vec<usize> {
    log.filter = filter.to_string();
    log.refilter();
    assert_eq!(log.applied, (filter.to_string(), log.level, log.all_apps));
    log.shown.clone()
}

#[test]
fn filter_terms_together() {
    let mut log = sample_log();
    assert_eq!(log.unknown, [300], "the one process nobody has named");
    assert_eq!(shown(&mut log, ""), (0..10).collect::<Vec<_>>());
    // A tag with a space or a colon after it is one tag; the message keeps its own colons.
    assert_eq!(shown(&mut log, "tag:audio"), [1]);
    assert_eq!(shown(&mut log, "tag:engine"), [1]);
    assert_eq!(shown(&mut log, "tag:net"), [2, 3, 9]);
    assert_eq!(shown(&mut log, "tag:net message:200"), [2]);
    assert_eq!(shown(&mut log, "message:http://x/y:"), [2]);
    assert_eq!(shown(&mut log, "message:net"), [], "the tag is not the message");
    assert_eq!(shown(&mut log, "tag:token"), [], "nor the message the tag");
    assert_eq!(shown(&mut log, "token"), [4]);
    assert_eq!(shown(&mut log, "net"), [2, 3, 9], "a plain word looks in the tag");
    assert_eq!(shown(&mut log, "PUSH"), [3, 4, 7, 8], "and in the name of the app");
    assert_eq!(shown(&mut log, "package:other"), [3, 4, 7, 8]);
    assert_eq!(shown(&mut log, "package:mine"), [1, 2, 5]);
    assert_eq!(shown(&mut log, "-package:mine -package:other"), [0, 6, 9]);
    assert_eq!(shown(&mut log, "is:crash"), [5, 7, 8]);
    assert_eq!(shown(&mut log, "is:crash -tag:libc"), [5, 8]);
    assert_eq!(shown(&mut log, "-is:crash tag:net -connected"), [2, 9]);
    assert_eq!(shown(&mut log, "日本 timeout é"), [9]);
    assert_eq!(shown(&mut log, "timeout -日本"), []);
    // Lines that are not log lines are all message.
    assert_eq!(shown(&mut log, "beginning"), [0]);
    assert_eq!(shown(&mut log, "message:main.kt"), [6]);
    assert_eq!(shown(&mut log, "tag:main"), []);
    assert_eq!(shown(&mut log, "-tag:x -message:nothing -none"), (0..10).collect::<Vec<_>>());
    assert_eq!(shown(&mut log, "tag:"), (0..10).collect::<Vec<_>>(), "half a term filters nothing");
    assert_eq!(log.text().lines().count(), 10);
}

#[test]
fn filter_by_level_and_app() {
    let mut log = sample_log();
    let by_level: Vec<Vec<usize>> = (0..LOG_LEVELS.len())
        .map(|level| {
            log.level = level;
            shown(&mut log, "")
        })
        .collect();
    assert_eq!(by_level[0], (0..10).collect::<Vec<_>>(), "verbose shows what has no level too");
    assert_eq!(by_level[1], [2, 3, 4, 5, 7, 8, 9]);
    assert_eq!(by_level[2], [3, 4, 5, 7, 8, 9]);
    assert_eq!(by_level[3], [4, 5, 7, 8, 9]);
    assert_eq!(by_level[4], [5, 7, 8, 9], "error stands for fatal and assert as well");
    log.level = 3;
    assert_eq!(shown(&mut log, "tag:net"), [9]);
    // Only the project's app, until the filter names a package.
    (log.level, log.all_apps) = (0, false);
    assert_eq!(shown(&mut log, ""), [1, 2, 5]);
    assert_eq!(shown(&mut log, "tag:net"), [2]);
    assert_eq!(shown(&mut log, "package:other"), [3, 4, 7, 8]);
    assert_eq!(shown(&mut log, "-package:nobody tag:net"), [2, 3, 9]);
    // An id with a capital letter is still the app's own.
    assert_eq!(shown(&mut log, "package:mine"), [1, 2, 5]);
    // No app known: nothing to narrow down to.
    log.app = None;
    assert_eq!(shown(&mut log, ""), (0..10).collect::<Vec<_>>());
    assert_eq!(shown(&mut log, "package:mine"), []);
}

#[test]
fn the_log_names_processes_and_forgets() {
    let mut log = LogcatView::default();
    let line = |n: usize, pid: u32| format!("01-02 03:04:05.{n:03} {pid:5} {pid:5} I Tag: line {n}");
    log.push(vec![line(1, 10), line(2, 20), line(3, 10)]);
    assert_eq!(log.unknown, [10, 20], "each process once");
    // Carrying on from a time stamp repeats the last line: it is shown once.
    log.push(vec![line(3, 10), line(4, 10), line(4, 10)]);
    assert_eq!(log.lines.len(), 5, "only the first line of a batch can be the repeat");
    log.push(Vec::new());
    // A process that is being asked about is not asked about again.
    log.asking = std::mem::take(&mut log.unknown);
    log.push(vec![line(5, 20), line(6, 30)]);
    assert_eq!((log.asking.as_slice(), log.unknown.as_slice()), ([10, 20].as_slice(), [30].as_slice()));
    log.name_processes(vec![(10, "dev.app".into()), (99, "other".into())]);
    assert_eq!((log.process(10), log.process(20), log.process(99), log.process(1)), ("dev.app", "", "other", ""));
    assert!(log.asking.is_empty() && log.procs.contains_key(&20), "one that had gone keeps its number");
    log.push(vec![line(7, 20)]);
    assert_eq!(log.unknown, [30], "and is not asked about again");
    // The system's own line names a process before anybody asks.
    log.push(vec![
        "01-02 03:04:06.000   500   501 I ActivityManager: Start proc 40:dev.app:sync/u0a1 for service".into()
    ]);
    log.push(vec![line(8, 40)]);
    assert_eq!(log.process(40), "dev.app:sync");
    assert_eq!(log.unknown, [30, 500]);
    assert_eq!(log.text().lines().count(), log.lines.len());
    log.clear();
    assert!(log.lines.is_empty() && log.shown.is_empty() && log.text().is_empty());
    assert_eq!(log.process(10), "dev.app", "clearing the screen forgets no names");
    log.forget_device();
    assert!(log.procs.is_empty() && log.unknown.is_empty() && log.asking.is_empty());
}

#[test]
fn a_long_log_drops_its_oldest_lines() {
    let mut log = LogcatView { filter: "keep".into(), ..Default::default() };
    let line = |n: usize| {
        format!("01-02 03:04:05.000     1     1 I Tag: {} {n}", if n.is_multiple_of(100) { "keep" } else { "drop" })
    };
    log.push((0..MAX_LOG_LINES).map(line).collect());
    assert_eq!((log.lines.len(), log.shown.len()), (MAX_LOG_LINES, MAX_LOG_LINES / 100));
    log.push(vec![line(MAX_LOG_LINES)]);
    let dropped = MAX_LOG_LINES / 10;
    assert_eq!(log.lines.len(), MAX_LOG_LINES + 1 - dropped);
    assert!(log.lines[0].text.ends_with(&format!("keep {dropped}")), "{}", log.lines[0].text);
    // What is shown still points at the lines it did before.
    assert_eq!(log.shown.len(), (MAX_LOG_LINES - dropped) / 100 + 1);
    assert!(log.shown.iter().all(|&i| log.lines[i].text.contains("keep")));
    assert_eq!(log.shown.last(), Some(&(log.lines.len() - 1)));
}

#[test]
fn fuzz_log_filter_on_token_soup() {
    const LINES: &[&str] = &[
        "12-10 01:23:45.678",
        "  ",
        " ",
        "1234",
        "5678",
        "77",
        " V ",
        " D ",
        " I ",
        " W ",
        " E ",
        " F ",
        " A ",
        "Tag",
        "AndroidRuntime",
        "libc",
        "DEBUG",
        ": ",
        ":",
        "Start proc ",
        "77:dev.app/u0a1",
        "dev.app",
        "boom",
        "é",
        "日本",
        "\u{1F600}",
        "\t",
        "-",
        "is:crash",
    ];
    const WORDS: &[&str] = &[
        "tag:",
        "package:",
        "message:",
        "is:",
        "is:crash",
        "mine",
        "-",
        "--",
        " ",
        " ",
        "tag",
        "boom",
        "dev.app",
        "androidruntime",
        "libc",
        ":",
        "\"",
        "é",
        "日本",
        "É",
        "\u{1F600}",
        "77",
        "level:",
        "\t",
    ];
    const SEED: u64 = 0x109CA7;
    let mut rng = Rng::new(SEED);
    for round in 0..1500 {
        let note = format!("seed {SEED:#x} round {round}");
        let mut log = LogcatView { app: Some("dev.app".into()), all_apps: true, ..Default::default() };
        log.filter = rng.text(WORDS, 5);
        for _ in 0..rng.below(4) {
            let batch: Vec<String> = (0..rng.below(6))
                .map(|_| {
                    let line = rng.text(LINES, 12);
                    if rng.one_in(4) {
                        rng.damage(&line).replace('\n', " ")
                    } else {
                        line
                    }
                })
                .collect();
            log.push(batch);
        }
        log.asking = std::mem::take(&mut log.unknown);
        log.name_processes(vec![(1234, "dev.app".into()), (5678, "com.Other".into())]);
        // As lines came in and filtered afresh, the same lines show.
        let as_pushed = log.shown.clone();
        let filter = log.filter.clone();
        for level in 0..LOG_LEVELS.len() {
            log.level = level;
            let some = shown(&mut log, &filter);
            assert!(some.windows(2).all(|w| w[0] < w[1]), "{note}: {some:?}");
            assert!(some.iter().all(|&i| i < log.lines.len()), "{note}");
            if level == 0 {
                assert!(as_pushed.iter().all(|i| some.contains(i)), "{note}: {filter:?} {as_pushed:?} {some:?}");
            }
            let every = shown(&mut log, "");
            assert!(some.iter().all(|i| every.contains(i)), "{note}: a filter only takes lines away");
            // One term and its opposite share the lines out between them.
            let word = filter.split_whitespace().next().unwrap_or("x").trim_start_matches('-').to_string();
            if log_terms(&word).len() == 1 {
                let with = shown(&mut log, &word);
                let without = shown(&mut log, &format!("-{word}"));
                let mut both = [with.clone(), without.clone()].concat();
                both.sort_unstable();
                assert_eq!(both, every, "{note}: {word:?} gives {with:?} and {without:?}");
            }
        }
        for line in &log.lines {
            let row = log_row(&line.text, log.process(line.pid));
            assert!(!row.is_empty() || line.text.is_empty(), "{note}");
        }
    }
}

#[test]
fn log_rows_line_up() {
    let line = "01-02 03:04:05.006  1234  1235 W My Tag: text: more";
    assert_eq!(log_row(line, ""), format!("01-02 03:04:05.006  W  {:<28}  My Tag: text: more", "pid 1234"));
    // A long name keeps its end, which is what tells apps apart; the column stays as wide.
    let long = "com.example.organisation.product.feature.debug";
    let row = log_row(line, long);
    assert_eq!(row, "01-02 03:04:05.006  W  …ation.product.feature.debug  My Tag: text: more");
    let exact = "a".repeat(28);
    assert!(log_row(line, &exact).contains(&format!("  {exact}  ")));
    // Counted in characters, not bytes.
    let wide = "日本".repeat(20);
    let row = log_row(line, &wide);
    assert!(row.contains(&format!("  …{}本  My Tag", "本日".repeat(13))), "{row}");
    assert_eq!(log_row("not a log line", "dev.app"), "not a log line");
    assert_eq!(log_row("", ""), "");
    assert!(is_app("dev.app", "dev.app") && is_app("dev.app.debug", "dev.app") && is_app("dev.app:sync", "dev.app"));
    assert!(!is_app("dev.application", "dev.app") && !is_app("dev", "dev.app") && !is_app("", "dev.app"));
    assert!(!is_app("x.dev.app", "dev.app") && !is_app("dev.app-old", "dev.app"));
}

#[test]
fn ranges_and_words_in_characters() {
    let text = "é = 日本(\u{1F600}) + e\u{301}";
    assert_eq!(char_ranges(text, &[]), []);
    assert_eq!(char_ranges(text, &[0..2, 5..11, 12..16, 20..23]), [(0, 1), (4, 6), (7, 8), (12, 14)]);
    assert_eq!(char_ranges(text, &[0..0, 0..text.len(), text.len()..text.len()]), [(0, 0), (0, 14), (14, 14)]);
    assert_eq!(char_ranges("", std::slice::from_ref(&(0..0))), [(0, 0)]);

    let text = "val é_1 = 日本.foo(x)";
    assert_eq!(word_range(text, 0), Some((0, 3)));
    assert_eq!(word_range(text, 2), Some((0, 3)));
    assert_eq!(word_range(text, 3), None, "at the end of a word the cursor is on what follows");
    assert_eq!(word_range(text, 5), Some((4, 7)));
    assert_eq!(word_range(text, 10), Some((10, 12)));
    assert_eq!(word_range(text, 12), None);
    assert_eq!(word_range(text, 13), Some((13, 16)));
    assert_eq!(word_range(text, 17), Some((17, 18)));
    assert_eq!(word_range(text, 19), None, "the end of the text");
    assert_eq!(word_range(text, 99), None);
    assert_eq!(word_range("", 0), None);
    assert_eq!(word_range("x", 0), Some((0, 1)));
}

#[test]
fn fuzz_cursor_maths_round_trips() {
    const PIECES: &[&str] =
        &["a", "foo_1", " ", "\n", "\n", "\r\n", "\t", ".", "(", "é", "日本", "\u{1F600}", "e\u{301}", "9"];
    const SEED: u64 = 0xC0150;
    let mut rng = Rng::new(SEED);
    for round in 0..2000 {
        let note = format!("seed {SEED:#x} round {round}");
        let text = rng.text(PIECES, 30);
        let chars: Vec<char> = text.chars().collect();
        let index = rng.below(chars.len() + 3);
        let (line, col) = line_col(&text, index);
        assert!(line >= 1 && col >= 1 && line as usize <= text.split('\n').count(), "{note}");
        assert_eq!(char_index(&text, line, col), index.min(chars.len()), "{note}: {text:?} at {index}");
        // Any line and column lands in the text, on that line when there is one.
        let (line, col) = (rng.below(8) as u32, rng.below(40) as u32);
        let at = char_index(&text, line, col);
        assert!(at <= chars.len(), "{note}");
        if line >= 1 && (line as usize) <= text.split('\n').count() {
            assert_eq!(line_col(&text, at).0, line, "{note}: {text:?} {line}:{col}");
        }
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        match word_range(&text, index) {
            Some((a, b)) => {
                assert!(a <= index && index < b && b <= chars.len(), "{note}: {a}..{b} around {index}");
                assert!(chars[a..b].iter().all(|c| is_word(*c)), "{note}");
                assert!(a == 0 || !is_word(chars[a - 1]), "{note}");
                assert!(b == chars.len() || !is_word(chars[b]), "{note}");
                let word: String = chars[a..b].iter().collect();
                let found = word_at(&text, index);
                assert_eq!(found.is_some(), !chars[a].is_numeric(), "{note}");
                assert!(found.is_none_or(|w| w == word), "{note}");
                let (from, to) = (edit::byte_of_char(&text, a), edit::byte_of_char(&text, b));
                assert_eq!(char_ranges(&text, std::slice::from_ref(&(from..to))), [(a, b)], "{note}");
            }
            None => assert!(index >= chars.len() || !is_word(chars[index]), "{note}"),
        }
        if let Some(word) = word_at(&text, index) {
            assert!(text.contains(&word) && word.chars().all(is_word), "{note}: {word:?}");
        }
    }
}

#[test]
fn fuzz_enter_never_splits_a_character() {
    const PIECES: &[&str] = &[
        "a",
        "foo",
        " ",
        "    ",
        "\t",
        "\n",
        "\n",
        "\r\n",
        "{",
        "}",
        "(",
        ")",
        "[",
        "]",
        "\"",
        "'",
        "//",
        "/*",
        "*/",
        "\\",
        "é",
        "日本",
        "\u{1F600}",
        "$",
        "${",
    ];
    const SEED: u64 = 0xE27E;
    let mut rng = Rng::new(SEED);
    for round in 0..2000 {
        let note = format!("seed {SEED:#x} round {round}");
        let text = rng.text(PIECES, 30);
        let mut cut = || {
            let mut at = rng.below(text.len() + 1);
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            at
        };
        let (a, b) = (cut(), cut());
        let (s, e) = (a.min(b), a.max(b));
        let syntax = *rng.pick(&[Syntax::Kotlin, Syntax::Java, Syntax::Groovy, Syntax::Xml, Syntax::Plain]);
        let (insert, closing, end) = enter_edit(&text, syntax, s, e);
        assert!(end >= e && end <= text.len() && text.is_char_boundary(end), "{note}: {end} in {text:?}");
        assert!(insert.starts_with('\n') && insert[1..].chars().all(|c| c == ' ' || c == '\t'), "{note}: {insert:?}");
        assert!(closing.is_empty() || closing.starts_with('\n'), "{note}");
        // Only spaces are passed over on the way to a bracket further on.
        assert!(text[e..end].chars().all(|c| c == ' ' || c == '\t'), "{note}: {:?} would be lost", &text[e..end]);
        let mut edited = text.clone();
        edited.replace_range(s..end, &format!("{insert}{closing}"));
        assert!(edited.is_char_boundary(s + insert.len()), "{note}");
    }
}

#[test]
fn files_rank_by_how_well_they_match() {
    let files: Vec<String> = [
        "app/src/main/java/a/Pay.kt",
        "app/src/main/java/a/PayNow.kt",
        "app/src/main/java/a/Repay.kt",
        "app/src/main/java/a/PlayAgain.kt",
        "app/src/main/res/layout/pay.xml",
        "lib/Pay.kt",
        "docs/Pay",
        "app/src/main/java/a/Größe日本.kt",
        "pay/README.md",
    ]
    .map(String::from)
    .to_vec();
    let found = |q: &str, limit: usize| -> Vec<&str> {
        match_files(&files, q, limit).into_iter().map(|(_, rel)| rel.as_str()).collect()
    };
    // The whole name or its stem, then names that start with it, are spelled by their words, or hold it.
    assert_eq!(
        found("pay", 99),
        [
            "docs/Pay",
            "lib/Pay.kt",
            "app/src/main/java/a/Pay.kt",
            "app/src/main/res/layout/pay.xml",
            "app/src/main/java/a/PayNow.kt",
            "app/src/main/java/a/Repay.kt",
        ]
    );
    assert_eq!(found("PAY", 2), ["docs/Pay", "lib/Pay.kt"], "capitals in the query change nothing");
    assert_eq!(
        found("pay.kt", 99),
        ["lib/Pay.kt", "app/src/main/java/a/Pay.kt", "app/src/main/java/a/PayNow.kt", "app/src/main/java/a/Repay.kt",]
    );
    assert_eq!(found("pn", 99), ["app/src/main/java/a/PayNow.kt"]);
    assert_eq!(found("pagn", 99), [""; 0], "letters scattered over a name are not enough");
    assert_eq!(found("größe日", 99), ["app/src/main/java/a/Größe日本.kt"]);
    assert_eq!(found("pay", 0), [""; 0]);
    // With a slash the whole path is matched, and letters in order are not enough.
    assert_eq!(found("pay/", 99), ["pay/README.md"]);
    assert_eq!(found("a/pay", 99), ["app/src/main/java/a/Pay.kt", "app/src/main/java/a/PayNow.kt"]);
    assert_eq!(found("lib/pay", 99), ["lib/Pay.kt"]);
    assert_eq!(found("l/p", 99), [""; 0]);
    assert_eq!(found("/", 99).len(), 9);
    assert_eq!(match_files(&[], "pay", 9), Vec::<(u8, &String)>::new());
}

fn is_subsequence(needle: &str, hay: &str) -> bool {
    let mut hay = hay.chars();
    needle.chars().all(|c| hay.any(|h| h == c))
}

#[test]
fn fuzz_file_matching_on_odd_names() {
    const PIECES: &[&str] =
        &["a", "B", "pay", "Pay", ".", "/", "..", ".kt", " ", "_", "é", "É", "日本", "İ", "ß", "\u{1F600}"];
    const SEED: u64 = 0xF11E5;
    let mut rng = Rng::new(SEED);
    for round in 0..1500 {
        let note = format!("seed {SEED:#x} round {round}");
        let files: Vec<String> = (0..rng.below(8)).map(|_| rng.text(PIECES, 6)).collect();
        let query = rng.text(PIECES, 3);
        let limit = rng.below(6);
        let found: Vec<&String> = match_files(&files, &query, limit).into_iter().map(|(_, rel)| rel).collect();
        assert!(found.len() <= limit && found.len() <= files.len(), "{note}");
        assert!(query.is_empty() && found.is_empty() || !query.is_empty(), "{note}");
        for (i, rel) in found.iter().enumerate() {
            assert!(files.contains(rel), "{note}");
            assert!(!found[..i].iter().any(|earlier| std::ptr::eq(*earlier, *rel)), "{note}: listed twice");
            // Every letter of the query is somewhere in what it found, in order.
            assert!(is_subsequence(&query.to_lowercase(), &rel.to_lowercase()), "{note}: {query:?} found {rel:?}");
        }
        // A file found by its exact name comes first.
        if let Some(exact) =
            files.iter().find(|f| !query.contains('/') && !f.contains('/') && f.to_lowercase() == query.to_lowercase())
        {
            if limit > 0 && !query.is_empty() {
                assert_eq!(found[0].to_lowercase(), exact.to_lowercase(), "{note}: {query:?} in {files:?}");
            }
        }
    }
}

#[test]
fn more_watched_and_unwatched_paths() {
    let yes = [
        "",
        "README.md",
        ".gitignore",
        ".github/workflows/ci.yml",
        ".git/refs",
        ".git/refs/remotes/origin/main",
        "src/build/Foo.kt",
        "app/src/main/assets/build/x.json",
        "builds/x",
        "app/Build/x",
        "bazel/x",
        "日本/é.kt",
    ];
    let no = [
        ".git",
        ".git/config",
        ".git/HEAD.lock",
        ".git/logs/HEAD",
        ".git/logs/refs/heads/main",
        "sub/.git/HEAD",
        "build/x",
        "app/build",
        ".idea/workspace.xml",
        ".kotlin/sessions/x",
        "app/node_modules/x/index.js",
        "app/src/main/.gradle/x",
        "bazel-bin/app/x",
        "app/bazel-testlogs/x",
    ];
    for path in yes {
        assert!(worth_watching(Path::new(path)), "{path}");
    }
    for path in no {
        assert!(!worth_watching(Path::new(path)), "{path}");
    }
}

#[test]
fn branches_and_heads_from_git_files() {
    assert_eq!(parse_branches(""), []);
    assert_eq!(
        parse_branches("  refs/heads/main  \r\nrefs/tags/v1\nHEAD\n\nrefs/heads/é/日本\n"),
        [("main".to_string(), false), ("é/日本".to_string(), false)]
    );
    assert_eq!(parse_branches("refs/remotes/origin/HEAD\nrefs/remotes/up/HEAD/x\n"), [("up/HEAD/x".to_string(), true)]);

    let root = scratch("git");
    let git = root.join(".git");
    std::fs::create_dir_all(git.join("refs/heads/fix")).unwrap();
    std::fs::create_dir_all(root.join("app/src")).unwrap();
    std::fs::write(git.join("HEAD"), "ref: refs/heads/fix/login\n").unwrap();
    std::fs::write(git.join("refs/heads/fix/login"), "1111111111111111111111111111111111111111\n").unwrap();
    assert_eq!(git_dir(&root), Some(git.clone()));
    assert_eq!(git_dir(&root.join("app/src")), Some(git.clone()), "a project inside a bigger repository");
    assert_eq!(read_branch(&root), "fix/login");
    assert_eq!(read_branch(&root.join("app/src")), "fix/login");
    let before = head_id(&root);
    assert_eq!(before, head_id(&root), "the same until something moves");
    // A commit moves the branch; a checkout moves HEAD.
    std::fs::write(git.join("refs/heads/fix/login"), "2222222222222222222222222222222222222222\n").unwrap();
    let committed = head_id(&root);
    assert_ne!(before, committed);
    std::fs::write(git.join("HEAD"), "2222222222222222222222222222222222222222\n").unwrap();
    assert_ne!(committed, head_id(&root));
    assert_eq!(read_branch(&root), "22222222", "no branch: the start of the commit");
    // A branch whose file git has packed away still gives an answer.
    std::fs::write(git.join("HEAD"), "ref: refs/heads/packed\n").unwrap();
    assert_eq!(read_branch(&root), "packed");
    assert!(head_id(&root).starts_with("ref: refs/heads/packed\n"));
    std::fs::write(git.join("HEAD"), "").unwrap();
    assert_eq!((read_branch(&root), head_id(&root)), (String::new(), String::new()));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn worktrees_show_their_branch_and_notice_commits() {
    let dir = scratch("worktrees").canonicalize().unwrap();
    let main = dir.join("main");
    let git = |at: &Path, args: &[&str]| {
        let who = ["-c", "user.name=T", "-c", "user.email=t@example.com"];
        let run = std::process::Command::new("git").arg("-C").arg(at).args(who).args(args).output().unwrap();
        assert!(run.status.success(), "{args:?}: {}", String::from_utf8_lossy(&run.stderr));
    };
    std::fs::create_dir_all(&main).unwrap();
    std::fs::write(main.join("A.kt"), "class A\n").unwrap();
    git(&main, &["init", "-q", "-b", "main"]);
    git(&main, &["add", "-A"]);
    git(&main, &["commit", "-q", "-m", "one"]);
    git(&main, &["worktree", "add", "-q", "-b", "fix/beside", "../beside"]);
    git(&main, &["worktree", "add", "-q", "-b", "fix/inside", "trees/inside"]);
    assert_eq!(list_files(&main), ["A.kt"], "Go to file lists the project's own once");
    for (tree, branch) in [(dir.join("beside"), "fix/beside"), (main.join("trees/inside"), "fix/inside")] {
        assert_eq!(read_branch(&tree), branch);
        let (before, elsewhere) = (head_id(&tree), head_id(&main));
        // What the editor is told of: git's files are outside the project.
        let pending = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, rx) = channel();
        let _watcher = watch(&tree, pending.clone(), tx, egui::Context::default()).unwrap();
        // Until what the worktree's own creation caused has been told.
        while rx.recv_timeout(std::time::Duration::from_millis(700)).is_ok() {
            pending.store(false, std::sync::atomic::Ordering::Relaxed);
        }
        git(&tree, &["commit", "-q", "--allow-empty", "-m", "two"]);
        assert!(rx.recv_timeout(std::time::Duration::from_secs(10)).is_ok(), "{branch}: a commit is noticed");
        assert_ne!(before, head_id(&tree));
        assert_eq!(elsewhere, head_id(&main), "the main checkout did not move");
        git(&tree, &["checkout", "-q", "--detach"]);
        assert_eq!(read_branch(&tree).len(), 8, "no branch: the start of the commit");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn markdown_by_extension_and_hashes() {
    for name in ["README.md", "docs/a b.markdown", "/x/.hidden.md", "日本.md"] {
        assert!(is_markdown(Path::new(name)), "{name}");
    }
    for name in ["README", "md", ".md", "a.mdx", "a.md.txt", "a.md/b.kt", ""] {
        assert!(!is_markdown(Path::new(name)), "{name}");
    }
    assert_eq!(hash_of("a\nb"), hash_of("a\nb"));
    assert_ne!(hash_of("a\nb"), hash_of("a\nb\n"));
    assert_ne!(hash_of(""), hash_of(" "));
}

#[test]
fn names_answered_from_the_file_alone() {
    let text = "fun f(list: List<Int>) = list.map { it + 1 }";
    let local = |word: &str, syntax| {
        let at = text.find(word).unwrap();
        let (a, b) = (text[..at].chars().count(), text[..at + word.len()].chars().count());
        hover_is_local(text, syntax, a, b)
    };
    assert!(local("fun", Syntax::Kotlin), "a keyword");
    assert!(local("it", Syntax::Kotlin), "the lambda's own name");
    assert!(local("1", Syntax::Kotlin), "not a name at all");
    assert!(local("+", Syntax::Kotlin));
    assert!(!local("Int", Syntax::Kotlin), "a type from somewhere else");
    assert!(!local("map", Syntax::Kotlin));
    assert!(hover_is_local(text, Syntax::Kotlin, 3, 3), "nothing selected");
}

fn commit(id: &str, subject: &str) -> Commit {
    Commit { id: id.to_string(), when: "2 days ago".to_string(), subject: subject.to_string() }
}

#[test]
fn the_compare_list_has_the_branches_and_commits_that_match() {
    let branches = [("main".to_string(), false), ("fix/login".to_string(), false)];
    let commits = [commit("a1b2c3d", "Fix the login screen"), commit("9f8e7d6", "Add a tuner")];
    let all = targets(&branches, &commits, "");
    assert_eq!(all.len(), 4);
    assert_eq!(all[0], Target::Branch("main".to_string(), false));
    assert_eq!(all[3], Target::Commit(commit("9f8e7d6", "Add a tuner")));
    // By a branch's name, a commit's message or its id, in either case.
    assert_eq!(
        targets(&branches, &commits, "LOGIN"),
        [Target::Branch("fix/login".to_string(), false), Target::Commit(commit("a1b2c3d", "Fix the login screen"))]
    );
    assert_eq!(targets(&branches, &commits, " 9f8 "), [Target::Commit(commit("9f8e7d6", "Add a tuner"))]);
    // Nothing in the list: what was typed is offered as a revision.
    assert_eq!(targets(&branches, &commits, " HEAD~2 "), [Target::Typed("HEAD~2".to_string())]);
    assert_eq!(targets(&[], &[], ""), []);
    assert_eq!(targets(&[], &[], "   "), []);
}

#[test]
fn commits_are_read_from_the_log() {
    let log = "a1b2c3d\t2 days ago\tFix the login\tscreen\n9f8e7d6\t3 weeks ago\t\n\nnot a commit\tx\ty\nabc\n";
    assert_eq!(
        parse_commits(log),
        [
            ("a1b2c3d".to_string(), "2 days ago".to_string(), "Fix the login\tscreen".to_string()),
            ("9f8e7d6".to_string(), "3 weeks ago".to_string(), String::new()),
        ]
    );
    assert!(parse_commits("").is_empty());
}

#[test]
fn only_one_plain_revision_is_handed_to_git() {
    for typed in ["a1b2c3d", "HEAD~2", "HEAD^", "v0.3.0", "fix/login", "main@{1}"] {
        assert!(is_revision(typed), "{typed}");
    }
    for typed in ["", "-n", "--output=/tmp/x", "main..dev", "a b", "main:file", "a\nb", "a\tb", "a\0b"] {
        assert!(!is_revision(typed), "{typed:?}");
    }
}

#[test]
fn a_file_is_compared_with_a_commit_of_its_repository() {
    let dir = std::env::temp_dir().join(format!("lightdroid-commits-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let dir = dir.canonicalize().unwrap();
    let git = |args: &[&str]| {
        let run = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(run.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&run.stderr));
    };
    let (file, other) = (dir.join("src/A.kt"), dir.join("src/B.kt"));
    git(&["init", "--quiet"]);
    std::fs::write(&file, "class A\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "--quiet", "-m", "Add A"]);
    std::fs::write(&other, "class B\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "--quiet", "-m", "Add B"]);
    std::fs::write(&file, "class A { val x = 1 }\n").unwrap();
    git(&["commit", "--quiet", "-am", "Give A a value"]);

    let subjects = |list: Vec<(String, String, String)>| list.into_iter().map(|c| c.2).collect::<Vec<_>>();
    assert_eq!(subjects(commits(&dir, true)), ["Give A a value", "Add B", "Add A"]);
    // For a file, only the commits that changed it.
    let of_file = commits(&file, false);
    assert_eq!(subjects(of_file.clone()), ["Give A a value", "Add A"]);
    let first = &of_file[1].0;
    assert_eq!(file_at(&file, first).as_deref(), Some("class A\n"));
    assert_eq!(resolve_revision(&dir, "HEAD~2").as_ref(), Some(first));
    assert_eq!(resolve_revision(&dir, first).as_ref(), Some(first));
    assert_eq!(resolve_revision(&dir, "HEAD").as_ref(), Some(&of_file[0].0));
    assert_eq!(file_at(&other, first), None, "B was not there yet");
    let changed = changed_files(&dir, first).unwrap();
    assert_eq!(changed, [('M', "src/A.kt".to_string()), ('A', "src/B.kt".to_string())]);
    for unknown in ["nothing-called-this", "0000000", "--help", "HEAD~9", ""] {
        assert_eq!(resolve_revision(&dir, unknown), None, "{unknown:?}");
    }
    assert!(commits(&std::env::temp_dir().join("lightdroid-no-such-folder/A.kt"), false).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What a lookup at the first `needle` of the file says: the place it jumps
/// to, the rows it lists, or the note.
fn looked_up(root: &Path, nav: fn(String) -> Nav, rel: &str, needle: &str) -> Vec<String> {
    let index = Index::open(&root.join(".lightdroid/index.db")).unwrap();
    let text = std::fs::read_to_string(root.join(rel)).unwrap();
    let at = text[..text.find(needle).unwrap()].chars().count();
    let name = word_at(&text, at).unwrap();
    let (line, col) = line_col(&text, at);
    match resolve_nav(&index, root, &nav(name), Some((rel.to_string(), line, col)), HashMap::new()) {
        NavOutcome::Jump(rel, (line, _)) => vec![format!("jump {rel}:{line}")],
        NavOutcome::List { rows, .. } => rows.iter().map(|r| format!("{}:{}", r.rel, r.line)).collect(),
        NavOutcome::Rename { rows, .. } => {
            rows.iter().map(|(r, on)| format!("{} {}:{}", if *on { "x" } else { "-" }, r.rel, r.line)).collect()
        }
        NavOutcome::Note(note) => vec![note],
    }
}

fn project_of(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("lightdroid-nav-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (rel, text) in files {
        std::fs::create_dir_all(root.join(rel).parent().unwrap()).unwrap();
        std::fs::write(root.join(rel), text).unwrap();
    }
    index::index(&root, &root.join(".lightdroid/index.db"), |_, _| {}).unwrap();
    root
}

#[test]
fn a_name_stays_within_its_language() {
    let root = project_of(
        "languages",
        &[
            ("a/Logger.kt", "package a\n\nclass Logger\n"),
            ("a/Use.kt", "package a\n\nval x = Logger()\n"),
            ("a/OldUse.java", "package a;\nclass OldUse { Logger l = new Logger(); }\n"),
            ("ios/Logger.swift", "class Logger {}\n"),
            ("ios/Use.swift", "let x = Logger()\n"),
            ("native/lib.rs", "pub struct Logger;\nfn f() { Logger::new(); }\n"),
        ],
    );
    assert_eq!(looked_up(&root, Nav::Definition, "a/Use.kt", "Logger"), ["jump a/Logger.kt:3"]);
    assert_eq!(looked_up(&root, Nav::Definition, "ios/Use.swift", "Logger"), ["jump ios/Logger.swift:1"]);
    assert_eq!(looked_up(&root, Nav::Definition, "native/lib.rs", "Logger::"), ["jump native/lib.rs:1"]);
    let usages = looked_up(&root, Nav::Usages, "a/Use.kt", "Logger");
    assert!(
        usages.contains(&"a/Use.kt:3".to_string()) && usages.contains(&"a/OldUse.java:2".to_string()),
        "{usages:?}"
    );
    assert!(usages.iter().all(|u| u.starts_with("a/")), "{usages:?}");
    let renamed = looked_up(&root, Nav::Rename, "a/Logger.kt", "Logger");
    assert!(renamed.len() >= 3 && renamed.iter().all(|u| u.starts_with("x a/")), "{renamed:?}");
    let renamed = looked_up(&root, Nav::Rename, "ios/Logger.swift", "Logger");
    assert_eq!(renamed, ["x ios/Logger.swift:1", "x ios/Use.swift:1"]);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_property_is_found_where_it_is_read() {
    let root = project_of(
        "properties",
        &[
            ("a/src/Vm.kt", "package a\n\nclass Vm(sync: Sync, val id: Int) {\n    val state = sync.state\n    fun f() = state\n    fun g(state: Int) = state\n    fun load() {}\n}\n"),
            ("a/src/Sync.kt", "package a\n\nclass Sync {\n    val state = 1\n    val id = 2\n}\nclass Other(val x: Int) {\n    fun h() = id\n}\n"),
            ("a/src/Use.kt", "package a\n\nfun use(vm: Vm, sync: Sync) {\n    vm.state\n    sync.state\n    list.map(vm::load)\n    Vm(sync = sync, id = 3)\n    Foo(id = 3)\n    make().state\n    vm\n        .state\n    println(\"$sync ${vm.state}\")\n}\n"),
            ("a/src/Old.java", "package a;\nclass Old { int f(Vm vm) { return vm.getState(); } }\n"),
        ],
    );
    let (vm, sync, call) = ("a/src/Vm.kt", "a/src/Sync.kt", "a/src/Use.kt");
    let usages = |rel: &str, needle: &str| looked_up(&root, Nav::Usages, rel, needle);
    let own = ["a/src/Use.kt:4", "a/src/Use.kt:11", "a/src/Use.kt:12", "a/src/Vm.kt:5", "a/src/Use.kt:9"];
    assert_eq!(usages(vm, "state = sync"), own, "the last is only possible");
    assert_eq!(usages(sync, "state"), ["a/src/Use.kt:5", "a/src/Vm.kt:4", "a/src/Use.kt:9"]);
    assert_eq!(usages(vm, "load"), ["a/src/Use.kt:6"]);
    assert_eq!(usages(vm, "id: Int"), ["a/src/Use.kt:7"], "the constructor's argument, not that of Foo");
    // The second name of `val state = sync.state` is the other class's.
    let go = |rel: &str, needle: &str| looked_up(&root, Nav::Definition, rel, needle);
    assert_eq!(go(vm, "state\n    fun f"), ["jump a/src/Sync.kt:4"]);
    assert_eq!(go(vm, "sync.state"), ["jump a/src/Vm.kt:3"], "a parameter of the constructor");
    assert_eq!(go(vm, "state\n    fun g"), ["jump a/src/Vm.kt:4"]);
    assert_eq!(go(call, "id = 3)\n    Foo"), ["jump a/src/Vm.kt:3"]);

    let rename = |rel: &str, needle: &str| looked_up(&root, Nav::Rename, rel, needle);
    let changed = [
        "x a/src/Use.kt:4",
        "- a/src/Use.kt:9",
        "x a/src/Use.kt:11",
        "x a/src/Use.kt:12",
        "x a/src/Vm.kt:4",
        "x a/src/Vm.kt:5",
    ];
    assert_eq!(rename(vm, "state = sync"), changed);
    // A constructor parameter: where it is read, and the calls that name it.
    assert_eq!(rename(vm, "sync: Sync"), ["x a/src/Use.kt:7", "x a/src/Vm.kt:3", "x a/src/Vm.kt:4"]);
    assert_eq!(rename(call, "vm: Vm").len(), 5);
    assert_eq!(rename(vm, "state: Int"), ["x a/src/Vm.kt:6", "x a/src/Vm.kt:6"], "a parameter stays in its function");
    assert_eq!(
        rename(call, "sync: Sync"),
        ["x a/src/Use.kt:3", "x a/src/Use.kt:5", "x a/src/Use.kt:7", "x a/src/Use.kt:12"]
    );
    // What is not changed is said.
    let index = Index::open(&root.join(".lightdroid/index.db")).unwrap();
    match resolve_nav(&index, &root, &Nav::Rename("state".into()), Some((vm.into(), 4, 9)), HashMap::new()) {
        NavOutcome::Rename { note, .. } => assert!(note.contains("getState or setState (1 times)"), "{note}"),
        _ => panic!("not a rename"),
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_rename_counts_characters_not_bytes() {
    let root = project_of(
        "columns",
        &[("a/A.kt", "class A {\n    val state = 1\n    /* ééééééé */ val b = o.state.also { state }\n}\nclass O(val state: A)\n")],
    );
    let index = Index::open(&root.join(".lightdroid/index.db")).unwrap();
    let nav = Nav::Rename("state".into());
    match resolve_nav(&index, &root, &nav, Some(("a/A.kt".into(), 2, 9)), HashMap::new()) {
        NavOutcome::Rename { rows, .. } => {
            let spots: Vec<_> = rows.iter().map(|(r, on)| (r.line, r.col, *on)).collect();
            assert_eq!(spots, [(2, 9, true), (3, 29, false), (3, 42, true)]);
        }
        _ => panic!("not a rename"),
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn top_level_names_are_told_apart_from_members() {
    let root = project_of(
        "top-level",
        &[
            ("a/One.kt", "package a\n\nval limit = 1\nfun String.tidy() = this\nsealed interface A {\n  class Ok : A\n}\n"),
            ("b/Two.kt", "package b\n\nval limit = 2\nfun Int.tidy() = this\nsealed interface B {\n  class Ok : B\n}\nclass Box {\n  val limit = 3\n  fun f() = limit\n}\n"),
            ("c/Use.kt", "package c\n\nimport a.limit\nimport b.Box\n\nfun f(box: Box) {\n    limit\n    box.limit\n    A.Ok()\n    list.map(Int::tidy)\n    g(limit = 4)\n}\n"),
        ],
    );
    let usages = |rel: &str, needle: &str| looked_up(&root, Nav::Usages, rel, needle);
    assert_eq!(usages("a/One.kt", "limit"), ["c/Use.kt:3", "c/Use.kt:7"]);
    assert_eq!(usages("b/Two.kt", "limit"), Vec::<String>::new());
    assert_eq!(usages("b/Two.kt", "limit = 3"), ["b/Two.kt:10", "c/Use.kt:8"]);
    let go = |needle: &str| looked_up(&root, Nav::Definition, "c/Use.kt", needle);
    assert_eq!(go("Ok()"), ["jump a/One.kt:6"]);
    assert_eq!(go("tidy"), ["jump b/Two.kt:4"]);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_resource_is_followed_through_code_and_xml() {
    let root = project_of(
        "resources",
        &[
            ("app/src/main/res/values/strings.xml", "<resources>\n  <string name=\"title\">T</string>\n  <string name=\"other\">@string/title</string>\n  <style name=\"Theme.App\" />\n</resources>\n"),
            ("app/src/main/res/values-es/strings.xml", "<resources>\n  <string name=\"title\">T</string>\n</resources>\n"),
            ("app/src/main/res/layout/main.xml", "<View\n  android:text=\"@string/title\"\n  android:hint=\"@android:string/title\"\n  android:id=\"@+id/title\" />\n"),
            ("app/src/main/kotlin/Main.kt", "package app\n\nval title = 1\nval a = R.string.title\nval b = R.id.title\nval c = title\n"),
            ("app/src/main/java/Old.java", "class Old { int a = app.R.string.title; int s = R.style.Theme_App; }\n"),
            ("lib/src/main/res/values/strings.xml", "<resources>\n  <string name=\"title\">L</string>\n</resources>\n"),
            ("lib/src/main/kotlin/Lib.kt", "package lib\n\nval l = R.string.title\n"),
            ("far/src/main/kotlin/Far.kt", "package far\n\nimport app.R as AppR\n\nval f = AppR.string.title\n"),
        ],
    );
    let (values, layout) = ("app/src/main/res/values/strings.xml", "app/src/main/res/layout/main.xml");
    let main = "app/src/main/kotlin/Main.kt";
    let usages = |rel: &str, needle: &str| looked_up(&root, Nav::Usages, rel, needle);
    let expected = [
        "app/src/main/java/Old.java:1",
        "app/src/main/kotlin/Main.kt:4",
        "app/src/main/res/layout/main.xml:2",
        "app/src/main/res/values/strings.xml:3",
        "far/src/main/kotlin/Far.kt:5",
    ];
    assert_eq!(usages(values, "title"), expected);
    assert_eq!(usages(layout, "title"), expected, "asked from a use");
    assert_eq!(usages(main, "title\nval b"), expected);
    assert_eq!(usages(layout, "title\" />"), ["app/src/main/kotlin/Main.kt:5"], "an id");
    assert_eq!(usages(main, "title"), ["app/src/main/kotlin/Main.kt:6"], "the property by that name");
    assert_eq!(usages("app/src/main/java/Old.java", "Theme_App"), ["app/src/main/java/Old.java:1"]);
    assert_eq!(looked_up(&root, Nav::Definition, layout, "title"), [format!("jump {values}:2")]);

    let renamed = looked_up(&root, Nav::Rename, values, "title");
    let changed = [
        "x app/src/main/java/Old.java:1",
        "x app/src/main/kotlin/Main.kt:4",
        "x app/src/main/res/layout/main.xml:2",
        "x app/src/main/res/values-es/strings.xml:2",
        "x app/src/main/res/values/strings.xml:2",
        "x app/src/main/res/values/strings.xml:3",
        "- far/src/main/kotlin/Far.kt:5",
    ];
    assert_eq!(renamed, changed);
    assert!(looked_up(&root, Nav::Rename, values, "Theme").iter().all(|r| r.starts_with('-')), "dots in it");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn bazel_labels_are_followed_exactly() {
    let root = project_of(
        "bazel",
        &[
            ("MODULE.bazel", ""),
            ("a/BUILD", "load(\"//:defs.bzl\", \"my_lib\")\nmy_lib(name = \"lib\")\nmy_lib(name = \"my-app\", deps = [\":lib\"])\n"),
            ("b/BUILD", "java_library(name = \"lib\")\nx(\n  deps = [\":lib\"],\n  more = [\"//a:lib\"],\n  apk = \"//a:my-app\",\n  far = \"@maven//:gson\",\n  made = \"//a:generated\",\n)\n"),
            ("lib/BUILD", "x(name = \"lib\")\ny(deps = [\"//lib\", \"//lib:lib\"])\n"),
            ("defs.bzl", "def my_lib(name, deps = []):\n    pass\n"),
            ("a/Main.kt", "fun lib() {}\nval y = lib()\n"),
        ],
    );
    let go = |rel: &str, needle: &str| looked_up(&root, Nav::Definition, rel, needle);
    assert_eq!(go("b/BUILD", "lib\"],\n  more"), ["jump b/BUILD:1"]);
    assert_eq!(go("b/BUILD", "a:lib"), ["jump a/BUILD:2"]);
    assert_eq!(go("b/BUILD", "app"), ["jump a/BUILD:3"], "a name with a dash in it");
    assert_eq!(go("a/BUILD", "my_lib(name = \"lib"), ["jump defs.bzl:1"], "a macro");
    assert_eq!(go("a/BUILD", "my_lib\")"), ["jump defs.bzl:1"], "where it is loaded");
    assert_eq!(go("a/BUILD", "defs.bzl"), ["jump defs.bzl:1"]);
    assert!(go("b/BUILD", "gson")[0].contains("@maven"));
    assert!(go("b/BUILD", "generated")[0].contains("macro"));
    // On the declaration itself: its usages, not those of b's own `lib`.
    assert_eq!(go("a/BUILD", "lib\")\nmy_lib(name = \"my"), ["a/BUILD:3", "b/BUILD:4"]);
    assert_eq!(looked_up(&root, Nav::Usages, "b/BUILD", "lib\"],\n  more"), ["b/BUILD:3"]);

    let rename = |rel: &str, needle: &str| looked_up(&root, Nav::Rename, rel, needle);
    assert_eq!(rename("b/BUILD", "a:lib"), Vec::<String>::new(), "the cursor is on the package");
    assert_eq!(rename("b/BUILD", "lib\"],\n  apk"), ["x a/BUILD:2", "x a/BUILD:3", "x b/BUILD:4"]);
    assert_eq!(
        rename("lib/BUILD", "lib\")"),
        ["x lib/BUILD:1", "- lib/BUILD:2", "x lib/BUILD:2"],
        "`//lib` is the folder"
    );
    assert_eq!(rename("b/BUILD", "app"), Vec::<String>::new(), "only a part of the name");
    // Kotlin's `lib` is none of Bazel's business, nor the other way round.
    assert_eq!(looked_up(&root, Nav::Usages, "a/Main.kt", "lib"), ["a/Main.kt:2"]);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn changed_lines_in_a_row_make_one_bar() {
    use edit::Change::{Added as A, Modified as M, RemovedAbove as R, Same as S};
    let marks = [S, A, A, A, M, M, S, R, A, S];
    assert_eq!(change_runs(&marks, 0, marks.len()), [(1, 4, A), (4, 6, M), (7, 7, R), (8, 9, A)]);
    // Only the rows on screen, a run cut where the screen ends.
    assert_eq!(change_runs(&marks, 2, 5), [(2, 4, A), (4, 5, M)]);
    assert_eq!(change_runs(&marks, 3, 99), [(3, 4, A), (4, 6, M), (7, 7, R), (8, 9, A)]);
    assert_eq!(change_runs(&[], 0, 10), []);
}

#[test]
fn the_blame_column_names_the_commit_of_a_row() {
    let commit = git::Blamed { id: "c".repeat(40), author: "Ana".to_string(), ..Default::default() };
    let shown = git::Blame { commits: vec![commit.clone()], lines: vec![Some(0), None] };
    let blame = BlameView { on: true, shown: Some(shown), ..Default::default() };
    assert_eq!(blamed(&blame, 0), Some(commit));
    assert_eq!(blamed(&blame, 1), None, "not committed yet");
    assert_eq!(blamed(&blame, 7), None, "past the end");
    assert_eq!(blamed(&BlameView::default(), 0), None);
}

#[test]
fn the_keyboard_and_a_pinch_change_the_size_of_the_text() {
    let ctx = egui::Context::default();
    let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0));
    let frame = |size: &mut f32, events: Vec<egui::Event>| {
        let input = egui::RawInput { screen_rect: Some(area), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            text_keys(ui.ctx(), size);
            pinch_text(ui, area.with_max_x(200.0), size);
        });
        out.textures_delta.clear();
    };
    let key =
        |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
    let mut size = 13.0;
    frame(&mut size, vec![key(Key::Plus)]);
    frame(&mut size, vec![key(Key::Equals)]);
    assert_eq!(size, 15.0);
    frame(&mut size, vec![key(Key::Minus)]);
    assert_eq!(size, 14.0);
    // A pinch counts where the text is, and not beside it.
    frame(&mut size, vec![egui::Event::PointerMoved(egui::pos2(300.0, 50.0))]);
    frame(&mut size, vec![egui::Event::Zoom(1.5)]);
    assert_eq!(size, 14.0);
    frame(&mut size, vec![egui::Event::PointerMoved(egui::pos2(100.0, 50.0))]);
    frame(&mut size, vec![egui::Event::Zoom(1.5)]);
    assert_eq!(size, 21.0);
    frame(&mut size, vec![egui::Event::Zoom(9.0)]);
    frame(&mut size, vec![key(Key::Plus)]);
    assert_eq!(size, 40.0, "no larger than this");
}

#[test]
fn the_editor_scrolls_only_for_text_that_does_not_fit() {
    // How far right and down the editor goes when asked to go as far as it can.
    let reach = |text: &str, size: f32, width: f32| {
        let ctx = egui::Context::default();
        setup_fonts(&ctx, "");
        let mut buf = Buffer::new(Path::new("/p/A.kt"), "A.kt".to_string(), text.to_string());
        let area = egui::Rect::from_min_size(egui::pos2(301.3, 40.0), egui::vec2(width, 300.0));
        let mut reached = egui::Vec2::ZERO;
        for turn in 0..6 {
            let mut events = vec![egui::Event::PointerMoved(area.center())];
            if turn > 1 {
                events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    source: egui::MouseWheelSource::Trackpad,
                    delta: egui::vec2(-500.0, -500.0),
                    modifiers: Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                });
            }
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 400.0));
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                    let bars = ui.make_persistent_id(egui::IdSalt::new(buf.id));
                    show_buffer(ui, &mut buf, size);
                    reached = egui::scroll_area::State::load(ui.ctx(), bars).unwrap().clamped_offset();
                });
            });
            out.textures_delta.clear();
        }
        reached
    };
    let short = "class A {\n    val a = 1\n}\n";
    for size in [6.0, 8.0, 11.5, 12.37, 13.0, 16.4, 20.0] {
        for width in [700.0, 700.3, 757.9063, 801.5, 899.97] {
            assert_eq!(reach(short, size, width), egui::Vec2::ZERO, "size {size}, width {width}");
        }
    }
    assert!(reach(&format!("val a = \"{}\"\n", "long ".repeat(60)), 13.0, 700.3).x > 100.0);
    assert!(reach(&"val a = 1\n".repeat(60), 13.0, 700.3).y > 100.0);
}

#[test]
fn search_finds_words_not_scattered_letters() {
    let root = project_of(
        "search",
        &[
            ("a/Feedback.kt", "package a\n\nclass Feedback {\n    val toneJob = 1\n    val toneVolume = 2\n    fun stopTone() {}\n}\nconst val TONE_BLOCK_FRAMES = 3\nfun ToneVolumeRow() {}\nclass SetToneVolume\nclass Baritone\n"),
            ("a/Metronome.kt", "package a\n\nclass Metronome { fun toneless() {} }\nclass MetronomeState\n"),
        ],
    );
    let index = Index::open(&root.join(".lightdroid/index.db")).unwrap();
    let found = |q: &str| -> Vec<String> { match_symbols(&index, q, 40).into_iter().map(|(_, h)| h.name).collect() };
    let tone = [
        "toneless",
        "ToneVolumeRow",
        "toneJob",
        "toneVolume",
        "TONE_BLOCK_FRAMES",
        "SetToneVolume",
        "stopTone",
        "Baritone",
    ];
    assert_eq!(found("Tone"), tone);
    assert_eq!(found("Tone."), tone, "a dot just typed");
    assert_eq!(found("Feedback.tone"), ["toneJob", "toneVolume", "stopTone"]);
    assert_eq!(found("mes"), ["MetronomeState", "TONE_BLOCK_FRAMES"], "anywhere in a name");
    assert_eq!(found("ms"), ["MetronomeState"], "by its words");
    assert_eq!((found("").len(), found(".").len(), found("..").len()), (0, 0, 0));
    let files = ["a/Metronome.kt", "a/TempoMarkingTest.kt", "a/VibrationDetector.kt", "a/ToneRow.kt"].map(String::from);
    assert_eq!(match_files(&files, "Tone", 9), [(1, &files[3])]);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn search_lists_classes_and_files_before_functions() {
    use tree::Icon::{Class, Function, Kotlin, Method, Property};
    let item = |rank, icon, title: &str| PaletteItem {
        rank,
        icon,
        title: title.to_string(),
        detail: String::new(),
        rel: String::new(),
        pos: (icon != Kotlin).then_some((1, 1)),
    };
    let mut items = [
        item(1, Kotlin, "MedianTest.kt"),
        item(1, Kotlin, "Median.kt"),
        item(1, Method, "median()"),
        item(1, Property, "mediaUsage"),
        item(2, Class, "LikelyMedia"),
        item(1, Class, "MedianTest"),
        item(0, Function, "media()"),
    ];
    items.sort_by_key(PaletteItem::order);
    assert_eq!(
        items.map(|i| i.title),
        ["media()", "Median.kt", "MedianTest", "MedianTest.kt", "median()", "mediaUsage", "LikelyMedia"]
    );
}

#[test]
fn search_results_are_replaced_at_once() {
    let file = |name: &str| PaletteItem {
        rank: 1,
        icon: tree::Icon::Kotlin,
        title: name.to_string(),
        detail: String::new(),
        rel: name.to_string(),
        pos: None,
    };
    let class = |name: &str| PaletteItem { icon: tree::Icon::Class, pos: Some((1, 1)), ..file(name) };
    let titles = |p: &Palette| p.items.iter().map(|i| i.title.clone()).collect::<Vec<_>>();
    let typed = || Palette {
        items: vec![class("Old")],
        waiting: vec![file("Tones.kt"), file("ToneRow.kt")],
        stale: true,
        pending: Some(Instant::now()),
        ..Default::default()
    };
    // What was there stays until all of it is in.
    let mut p = typed();
    assert_eq!(titles(&p), ["Old"]);
    p.arrived(vec![class("Tone")]);
    assert_eq!(titles(&p), ["Tone", "Tones.kt", "ToneRow.kt"]);
    assert!(p.pending.is_none() && !p.stale && p.waiting.is_empty());
    // A slow lookup shows the files meanwhile, and one reached with the arrow
    // keys stays selected.
    let mut p = typed();
    p.show_waiting();
    assert_eq!(titles(&p), ["Tones.kt", "ToneRow.kt"]);
    p.selected = 1;
    p.show_waiting();
    p.arrived(vec![class("Tone")]);
    assert_eq!((titles(&p)[p.selected].as_str(), p.items.len()), ("ToneRow.kt", 3));
}

#[test]
fn tabs_keep_to_their_side_of_a_split() {
    let sides = [false, true, false, true, true];
    assert_eq!(next_tab(&sides, 1, 1), Some(3));
    assert_eq!(next_tab(&sides, 4, 1), Some(1));
    assert_eq!(next_tab(&sides, 0, -1), Some(2));
    assert_eq!(next_tab(&[], 0, 1), None);
    // The place of a tab that closed: the one before, else the one after.
    assert_eq!(nearest_tab(&sides, 3, true), Some(1));
    assert_eq!(nearest_tab(&sides, 1, true), Some(1));
    assert_eq!(nearest_tab(&sides, 9, false), Some(2));
    assert_eq!(nearest_tab(&[false, false], 1, true), None);
}

#[test]
fn a_project_has_a_name_and_initials() {
    for (name, two) in [
        ("JamTuner", "JT"),
        ("franjam guitartuner", "FG"),
        ("light-ide-for-android", "LI"),
        ("nowinandroid", "N"),
        ("HTTPKit", "H"),
        ("", ""),
        ("ñu", "Ñ"),
    ] {
        assert_eq!(initials(name), two, "{name}");
    }
    let dir = std::env::temp_dir().join(format!("lightdroid-name-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let folder = dir.file_name().unwrap().to_string_lossy().to_string();
    let named = |text: &str| {
        std::fs::write(dir.join("settings.gradle.kts"), text).unwrap();
        project_name(&dir)
    };
    assert_eq!(named("include(\":app\")\nrootProject.name = \"JamTuner\"\n"), "JamTuner");
    assert_eq!(named("rootProject.name='x y' // it\n"), "x y");
    for none in
        ["", "rootProject.name = name", "rootProject.name = \"$a-b\"", "rootProject.name = \"\"", "rootProject.name ="]
    {
        assert_eq!(named(none), folder, "{none}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_class_stands_for_its_file_in_a_search() {
    let item = |title: &str, pos, icon| PaletteItem {
        rank: 2,
        icon,
        title: title.to_string(),
        detail: String::new(),
        rel: "a/LoopRepo.kt".to_string(),
        pos,
    };
    use tree::Icon::{Class, Function, Kotlin};
    let titles = |symbols: Vec<PaletteItem>| -> Vec<String> {
        let mut p = Palette { items: vec![item("LoopRepo.kt", None, Kotlin)], ..Default::default() };
        p.arrived(symbols);
        p.items.into_iter().map(|i| i.title).collect()
    };
    assert_eq!(titles(vec![item("LoopRepo", Some((3, 7)), Class)]), ["LoopRepo"]);
    assert_eq!(titles(vec![item("LoopRepo", Some((3, 5)), Function)]), ["LoopRepo.kt", "LoopRepo"]);
    assert_eq!(titles(vec![item("LoopRepoImpl", Some((3, 7)), Class)]), ["LoopRepo.kt", "LoopRepoImpl"]);
}

#[test]
fn a_window_opens_where_it_was() {
    let place = window_place("10 20.5 800 600").unwrap();
    assert_eq!((place.min, place.size()), (egui::pos2(10.0, 20.5), egui::vec2(800.0, 600.0)));
    for bad in ["", "1 2 3", "0 0 10 10", "NaN 0 800 600", "a b c d"] {
        assert_eq!(window_place(bad), None, "{bad}");
    }
}

#[test]
fn the_names_in_the_toolbar_share_its_width() {
    let wants = [80.0, 40.0, 100.0, 320.0, 150.0];
    assert_eq!(toolbar_shares(900.0, wants), wants, "there is room for all");
    assert_eq!(toolbar_shares(500.0, wants), [80.0, 40.0, 100.0, 220.0, 60.0], "the least telling are cut first");
    for left in [-200.0, 0.0, 30.0, 90.0, 200.0, 333.0, 689.0] {
        let given = toolbar_shares(left, wants);
        assert!(given.iter().sum::<f32>() <= f32::max(left, 0.0) + 0.1, "{left}: {given:?}");
        assert!(given.iter().zip(wants).all(|(g, w)| (0.0..=w).contains(g)), "{left}: {given:?}");
    }
    let short = toolbar_shares(120.0, [30.0, 20.0, 40.0, 90.0, 0.0]);
    assert!(short.iter().all(|w| *w >= 0.0), "{short:?}");
}

#[test]
fn the_panel_has_the_keys_after_a_click_in_it() {
    let ctx = egui::Context::default();
    let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0));
    let panel = area.with_min_y(120.0);
    let frame = |last: &mut bool, events: Vec<egui::Event>| {
        let input = egui::RawInput { screen_rect: Some(area), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| clicked_in(ui, panel, last));
        out.textures_delta.clear();
    };
    let click = |last: &mut bool, y: f32| {
        let pos = egui::pos2(50.0, y);
        frame(last, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let button = egui::PointerButton::Primary;
            frame(last, vec![egui::Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]);
        }
    };
    let mut last = false;
    click(&mut last, 150.0);
    assert!(last);
    // The pointer going elsewhere is no click.
    frame(&mut last, vec![egui::Event::PointerMoved(egui::pos2(50.0, 20.0))]);
    assert!(last);
    click(&mut last, 20.0);
    assert!(!last);
}

#[test]
fn a_key_after_the_pointer_is_for_the_code() {
    let moved = egui::Event::PointerMoved(egui::pos2(5.0, 5.0));
    let key = |key, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    let typed = egui::Event::Text("a".to_string());
    assert_eq!(pointed_last(&[]), None);
    assert_eq!(pointed_last(&[typed.clone(), moved.clone()]), Some(true));
    assert_eq!(pointed_last(&[moved.clone(), typed]), Some(false));
    assert_eq!(pointed_last(&[moved.clone(), key(Key::ArrowDown, Modifiers::NONE)]), Some(false));
    // The shortcut itself says nothing, ⌘ on its way down included.
    assert_eq!(pointed_last(&command_delete()), None);
    assert_eq!(pointed_last(&[vec![moved.clone()], command_delete()].concat()), Some(true));
    let command = Modifiers { command: true, mac_cmd: true, ..Default::default() };
    assert_eq!(pointed_last(&[moved, key(Key::Backspace, command)]), Some(true));
    assert_eq!(pointed_last(&[key(Key::Backspace, command)]), None);
}

#[test]
fn zooming_keeps_the_cursor_line_in_place() {
    use super::code_view::zoomed_scroll;
    // The cursor's line is 300 points down the text and 100 points down the view.
    // At twice the size it's 600 points down the text, so scroll to 500.
    assert_eq!(zoomed_scroll(200.0, 300.0, 800.0, 2.0), 500.0);
    // Out of view: the top line stays at the top.
    assert_eq!(zoomed_scroll(200.0, 5000.0, 800.0, 2.0), 400.0);
    assert_eq!(zoomed_scroll(0.0, 300.0, 800.0, 0.5), 0.0);
}

#[test]
fn implementations_of_a_method_are_its_overrides() {
    let repository = "package r\n\ninterface Repo {\n    fun addLayer(offset: Double?)\n}\n";
    let real = "package d\n\nimport r.Repo\n\nclass RealRepo(\n    val id: Int,\n) : Repo {\n    override fun addLayer(offset: Double?) {}\n}\n";
    let fake = "package t\n\nclass FakeRepo : r.Repo {\n    override fun addLayer(offset: Double?) {}\n    fun other() {}\n}\n";
    let caller = "package v\n\nclass Model(val repo: r.Repo) {\n    fun tap() = repo.addLayer(null)\n}\n";
    let root = project_of(
        "method-impls",
        &[("r/Repo.kt", repository), ("d/RealRepo.kt", real), ("t/FakeRepo.kt", fake), ("v/Model.kt", caller)],
    );
    let mut from_interface = looked_up(&root, Nav::Implementations, "r/Repo.kt", "addLayer");
    from_interface.sort();
    assert_eq!(from_interface, ["d/RealRepo.kt:8", "t/FakeRepo.kt:4"]);
    let mut from_call = looked_up(&root, Nav::Implementations, "v/Model.kt", "addLayer");
    from_call.sort();
    assert_eq!(from_call, ["d/RealRepo.kt:8", "t/FakeRepo.kt:4"]);
    std::fs::remove_dir_all(&root).unwrap();
}

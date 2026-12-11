use super::*;

#[test]
fn icons_follow_the_declaration() {
    assert_eq!(declared("package a\n\ninterface Repo {\n}", "Repo", Icon::Kotlin), Icon::Interface);
    assert_eq!(declared("data class Item(val id: Int)", "Item", Icon::Kotlin), Icon::Class);
    assert_eq!(declared("enum class Mode { A }", "Mode", Icon::Kotlin), Icon::Enum);
    assert_eq!(declared("public enum Mode { A }", "Mode", Icon::Java), Icon::Enum);
    assert_eq!(declared("internal object Registry", "Registry", Icon::Kotlin), Icon::Object);
    assert_eq!(declared("import a.b.Theme\nfun AppTheme() {}", "Theme", Icon::Kotlin), Icon::Kotlin);
    assert_eq!(folder_icon("java/com/app", Path::new("/nowhere")), Icon::Sources);
    assert_eq!(folder_icon("androidTest/java", Path::new("/nowhere")), Icon::Tests);
    assert_eq!(folder_icon("res", Path::new("/nowhere")), Icon::Folder);
}

#[test]
fn folders_without_files_are_left_out() {
    let root = std::env::temp_dir().join(format!("lightdroid-tree-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("java/com/app/core/dsp")).unwrap();
    std::fs::create_dir_all(root.join("java/dev/app/core")).unwrap();
    std::fs::write(root.join("java/dev/app/core/Fft.kt"), "").unwrap();
    // A hidden file does not make a folder worth showing.
    std::fs::write(root.join("java/com/app/.DS_Store"), "").unwrap();
    let nodes = load(&root, &[]);
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].name, "java/dev/app/core");
    std::fs::remove_dir_all(&root).unwrap();
}

/// A directory of this test's own, empty, under the system's temporary one.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lightdroid-tree-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn touch(root: &Path, rel: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "").unwrap();
}

fn names(nodes: &[Node]) -> Vec<&str> {
    nodes.iter().map(|n| n.name.as_str()).collect()
}

#[test]
fn folders_first_then_by_name_whatever_the_case() {
    let root = scratch("order");
    for file in
        ["zeta.kt", "Alpha.kt", "beta.KT", "_x", "10.txt", "9.txt", "émile.txt", "src/A.kt", "Docs/a.md", "app/a"]
    {
        touch(&root, file);
    }
    let listed = entries(&root, &[]);
    let shown: Vec<(&str, bool)> = listed.iter().map(|(name, _, is_dir)| (name.as_str(), *is_dir)).collect();
    assert_eq!(
        shown,
        [
            ("app", true),
            ("Docs", true),
            ("src", true),
            ("10.txt", false),
            ("9.txt", false),
            ("_x", false),
            ("Alpha.kt", false),
            ("beta.KT", false),
            ("zeta.kt", false),
            ("émile.txt", false),
        ]
    );
    assert!(listed.iter().all(|(name, path, _)| *path == root.join(name)));
    assert_eq!(entries(&root.join("missing"), &[]), [], "a folder that is not there has nothing in it");
    assert_eq!(entries(&root.join("zeta.kt"), &[]), [], "nor has a file");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn hidden_always_or_only_until_asked_for() {
    // The one test that changes the setting: the others list nothing it decides on.
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            SHOW_HIDDEN.store(false, Ordering::Relaxed);
        }
    }
    let _restore = Restore;
    let root = scratch("hidden");
    let always = [".git/HEAD", ".DS_Store", ".lightdroid/index.db", ".adx/index.db", "sub/.DS_Store", "sub/.git"];
    let until_asked =
        [".gradle/8.0/x", ".idea/misc.xml", ".kotlin/sessions/x", "node_modules/a/index.js", "build/out.apk"];
    let never = [
        ".gitignore",
        ".github/workflows/ci.yml",
        ".editorconfig",
        "build.gradle.kts",
        "sub/build/Notes.kt",
        "sub/keep.txt",
        "gradle/wrapper/gradle-wrapper.properties",
    ];
    for file in always.iter().chain(&until_asked).chain(&never) {
        touch(&root, file);
    }
    // Files with the names of the folders that are left out are just files.
    for file in ["files/build", "files/node_modules", "files/.gradle", "files/.idea"] {
        touch(&root, file);
    }
    touch(&root, "files/build.gradle");

    SHOW_HIDDEN.store(false, Ordering::Relaxed);
    let top: Vec<String> = entries(&root, &[]).into_iter().map(|e| e.0).collect();
    assert_eq!(top, [".github", "files", "gradle", "sub", ".editorconfig", ".gitignore", "build.gradle.kts"]);
    let files: Vec<String> = entries(&root.join("files"), &[]).into_iter().map(|e| e.0).collect();
    assert_eq!(files, [".gradle", ".idea", "build", "build.gradle", "node_modules"]);
    // `build` is build output only beside a build file.
    let sub: Vec<String> = entries(&root.join("sub"), &[]).into_iter().map(|e| e.0).collect();
    assert_eq!(sub, ["build", "keep.txt"]);
    assert!(
        hidden(&root, "build", true) && !hidden(&root, "build", false) && !hidden(&root.join("sub"), "build", true)
    );
    assert!(!hidden(&root, "Build", true) && !hidden(&root, "builds", true) && !hidden(&root, ".gradlew", true));

    SHOW_HIDDEN.store(true, Ordering::Relaxed);
    let top: Vec<String> = entries(&root, &[]).into_iter().map(|e| e.0).collect();
    assert_eq!(
        top,
        [
            ".github",
            ".gradle",
            ".idea",
            ".kotlin",
            "build",
            "files",
            "gradle",
            "node_modules",
            "sub",
            ".editorconfig",
            ".gitignore",
            "build.gradle.kts"
        ]
    );
    for name in [".git", ".DS_Store", ".lightdroid", ".adx"] {
        assert!(hidden(&root, name, true) && hidden(&root, name, false), "{name} is never listed");
    }
    // A folder holding only what is never listed is as good as empty.
    let sub: Vec<String> = entries(&root.join("sub"), &[]).into_iter().map(|e| e.0).collect();
    assert_eq!(sub, ["build", "keep.txt"]);
    std::fs::remove_file(root.join(".adx/index.db")).unwrap();
    touch(&root, "only/.git/config");
    touch(&root, "only/.DS_Store");
    assert!(!has_files(&root.join("only")));
    assert!(!entries(&root, &[]).iter().any(|e| e.0 == "only"));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn single_folders_fold_into_one_row() {
    let root = scratch("fold");
    touch(&root, "src/main/java/com/example/app/Main.kt");
    touch(&root, "src/main/java/com/example/app/ui/Screen.kt");
    touch(&root, "src/main/res/values/strings.xml");
    touch(&root, "lib/build.gradle.kts");
    touch(&root, "lib/src/test/kotlin/a/FooTest.kt");
    touch(&root, "docs/guide/intro.md");
    touch(&root, "docs/guide/empty/deeper/.DS_Store");
    let top = load(&root, &[]);
    assert_eq!(
        names(&top),
        ["docs/guide", "lib", "src/main"],
        "a folder with a file beside its folder stops the chain"
    );
    assert_eq!(top[0].path, root.join("docs/guide"));
    assert_eq!(top.iter().map(|n| n.icon).collect::<Vec<_>>(), [Icon::Folder, Icon::Module, Icon::Folder]);
    assert!(top.iter().all(|n| n.is_dir && !n.open && n.children.is_none()), "nothing is read before it is opened");
    let main = load(&root.join("src/main"), &[]);
    assert_eq!(names(&main), ["java/com/example/app", "res/values"]);
    assert_eq!((main[0].icon, main[1].icon), (Icon::Sources, Icon::Folder));
    let app = load(&main[0].path, &[]);
    assert_eq!(names(&app), ["ui", "Main.kt"]);
    let lib = load(&root.join("lib"), &[]);
    assert_eq!(names(&lib), ["src/test/kotlin/a", "build.gradle.kts"]);
    assert_eq!(lib[0].icon, Icon::Folder, "named for where the chain starts");
    assert_eq!(folder_icon("test/kotlin/a", &root), Icon::Tests);
    assert_eq!(folder_icon("testDebug", &root), Icon::Tests);
    assert_eq!(folder_icon("kotlin", &root), Icon::Sources);
    assert_eq!(folder_icon("javascript", &root), Icon::Folder);
    assert_eq!(folder_icon("anything", &root.join("lib")), Icon::Module);
    // A new, empty folder shows only while it is pinned, and does not fold what is above it away.
    let fresh = root.join("docs/guide/empty/deeper/new");
    std::fs::create_dir_all(&fresh).unwrap();
    assert_eq!(names(&load(&root.join("docs/guide"), &[])), ["intro.md"]);
    let pinned = load(&root.join("docs/guide"), std::slice::from_ref(&fresh));
    assert_eq!(names(&pinned), ["empty/deeper/new", "intro.md"]);
    assert_eq!(pinned[0].path, fresh);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn file_icons_read_the_top_of_the_file() {
    let root = scratch("icons");
    let write = |name: &str, text: &str| {
        std::fs::write(root.join(name), text).unwrap();
        file_icon(&root.join(name))
    };
    assert_eq!(write("Repo.kt", "package a\n\nimport b.C\n\n/** Docs. */\ninterface Repo\n"), Icon::Interface);
    assert_eq!(write("Mode.java", "package a;\npublic enum Mode { A }\n"), Icon::Enum);
    assert_eq!(write("Point.java", "public record Point(int x) {}\n"), Icon::Class);
    assert_eq!(write("Utils.kt", "fun helper() = 1\n"), Icon::Kotlin);
    assert_eq!(write("Main.java", ""), Icon::Java);
    assert_eq!(write("日本.kt", "sealed class 日本\n"), Icon::Class);
    assert_eq!(write("notes.md", "class notes"), Icon::Other);
    assert_eq!(write("Makefile", "class Makefile"), Icon::Other);
    assert_eq!(write("Raw.kt", "\u{feff}object Raw"), Icon::Object);
    std::fs::write(
        root.join("Bytes.kt"),
        [0xff, 0xfe, b'\n', b'c', b'l', b'a', b's', b's', b' ', b'B', b'y', b't', b'e', b's'],
    )
    .unwrap();
    assert_eq!(file_icon(&root.join("Bytes.kt")), Icon::Class, "bytes that are not text do not stop the reading");
    // Only the start is read: a declaration far down is not found.
    assert_eq!(write("Late.kt", &format!("{}\nclass Late", "// x\n".repeat(4000))), Icon::Kotlin);
    assert_eq!(file_icon(&root.join("Missing.kt")), Icon::Kotlin);
    // The name has to be the declared one, as a whole word.
    assert_eq!(declared("class RepoImpl : Repo", "Repo", Icon::Kotlin), Icon::Kotlin);
    assert_eq!(declared("class Outer { interface Repo }", "Repo", Icon::Kotlin), Icon::Interface);
    assert_eq!(declared("annotation class Tag", "Tag", Icon::Kotlin), Icon::Class);
    assert_eq!(declared("@interface Tag", "Tag", Icon::Java), Icon::Interface);
    assert_eq!(declared("companion object Tag", "Tag", Icon::Kotlin), Icon::Object);
    assert_eq!(declared("", "", Icon::Java), Icon::Java);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn open_folders_survive_a_refresh() {
    let root = scratch("refresh");
    touch(&root, "app/src/Main.kt");
    touch(&root, "app/build.gradle");
    touch(&root, "lib/a/One.kt");
    touch(&root, "lib/b/Two.kt");
    touch(&root, "README.md");
    let mut tree = Tree::new(&root);
    assert_eq!(names(&tree.nodes), ["app", "lib", "README.md"]);
    // Revealing a file opens every folder on the way and nothing else.
    tree.reveal(&root.join("lib/b/Two.kt"));
    assert!(tree.scroll_to_selected);
    assert!(!tree.nodes[0].open && tree.nodes[0].children.is_none());
    let lib = &tree.nodes[1];
    assert!(lib.open);
    let inside = lib.children.as_ref().unwrap();
    assert_eq!(names(inside), ["a", "b"]);
    assert!(!inside[0].open && inside[1].open);
    assert_eq!(names(inside[1].children.as_ref().unwrap()), ["Two.kt"]);
    // A path that is not in the project, or not there, opens nothing more.
    tree.reveal(Path::new("/nowhere/at/all.kt"));
    tree.reveal(&root.join("app2/x.kt"));
    assert!(!tree.nodes[0].open, "app2 is not inside app");

    // Files come and go on disk; what was open stays open.
    touch(&root, "lib/b/Three.kt");
    touch(&root, "lib/c/Four.kt");
    std::fs::remove_file(root.join("README.md")).unwrap();
    std::fs::remove_dir_all(root.join("lib/a")).unwrap();
    tree.refresh();
    assert_eq!(names(&tree.nodes), ["app", "lib"]);
    let lib = &tree.nodes[1];
    assert!(lib.open);
    let inside = lib.children.as_ref().unwrap();
    assert_eq!(names(inside), ["b", "c"]);
    assert!(inside[0].open && !inside[1].open);
    assert_eq!(names(inside[0].children.as_ref().unwrap()), ["Three.kt", "Two.kt"]);

    // A new empty folder is shown at once, and stays through a refresh.
    let fresh = root.join("app/src/data");
    std::fs::create_dir_all(&fresh).unwrap();
    tree.pin(&fresh);
    let app = &tree.nodes[0];
    assert!(app.open && app.icon == Icon::Module);
    let src = &app.children.as_ref().unwrap()[0];
    assert_eq!((src.name.as_str(), src.open), ("src", true));
    assert_eq!(names(src.children.as_ref().unwrap()), ["data", "Main.kt"]);
    tree.refresh();
    assert_eq!(names(tree.nodes[0].children.as_ref().unwrap()[0].children.as_ref().unwrap()), ["data", "Main.kt"]);

    tree.collapse_all();
    fn all_closed(nodes: &[Node]) -> bool {
        nodes.iter().all(|n| !n.open && all_closed(n.children.as_deref().unwrap_or_default()))
    }
    assert!(all_closed(&tree.nodes));
    // The project folder going away leaves an empty tree, not a crash.
    std::fs::remove_dir_all(&root).unwrap();
    tree.refresh();
    assert!(tree.nodes.is_empty());
    tree.reveal(&root.join("lib/b/Two.kt"));
    assert!(Tree::new(&root).nodes.is_empty());
}

#[test]
fn git_is_asked_about_each_row_once() {
    let node = |path: &str, children: Option<Vec<Node>>| Node {
        icon: Icon::Folder,
        name: path.rsplit('/').next().unwrap().to_string(),
        path: PathBuf::from(path),
        is_dir: children.is_some(),
        open: children.is_some(),
        children,
    };
    let nodes = vec![
        node(
            "/p/app",
            Some(vec![node("/p/app/build", Some(vec![node("/p/app/build/out.apk", None)])), node("/p/app/A.kt", None)]),
        ),
        node("/p/local.properties", None),
    ];
    let paths = |asked: &[&str], ignored: &[&str]| {
        let asked: HashSet<PathBuf> = asked.iter().map(PathBuf::from).collect();
        let ignored: HashSet<PathBuf> = ignored.iter().map(PathBuf::from).collect();
        let mut out = Vec::new();
        unasked(&nodes, &asked, &ignored, &mut out);
        out.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>()
    };
    assert_eq!(
        paths(&[], &[]),
        ["/p/app", "/p/app/build", "/p/app/build/out.apk", "/p/app/A.kt", "/p/local.properties"]
    );
    // What is inside an ignored folder is ignored with it: no need to ask.
    assert_eq!(paths(&["/p/app", "/p/app/build"], &["/p/app/build"]), ["/p/app/A.kt", "/p/local.properties"]);
    assert_eq!(paths(&[], &["/p/app"]), ["/p/app", "/p/local.properties"]);
    assert_eq!(
        paths(&["/p/app", "/p/app/build", "/p/app/build/out.apk", "/p/app/A.kt", "/p/local.properties"], &[]),
        [""; 0]
    );
    // No more than a batch at a time, however many rows there are.
    let many: Vec<Node> = (0..IGNORE_BATCH + 50).map(|i| node(&format!("/p/f{i}"), None)).collect();
    let wide = vec![node("/p/dir", Some(many)), node("/p/last", None)];
    let mut out = Vec::new();
    unasked(&wide, &HashSet::new(), &HashSet::new(), &mut out);
    assert_eq!(out.len(), IGNORE_BATCH);
    assert_eq!((out[0].as_path(), out[IGNORE_BATCH - 1].as_path()), (Path::new("/p/dir"), Path::new("/p/f298")));
    // The next batch carries on where that one stopped.
    let asked: HashSet<PathBuf> = out.drain(..).collect();
    unasked(&wide, &asked, &HashSet::new(), &mut out);
    assert_eq!(out.len(), 52);
    assert_eq!((out[0].as_path(), out[51].as_path()), (Path::new("/p/f299"), Path::new("/p/last")));
}

#[test]
fn asking_again_after_a_reload() {
    let root = scratch("forget");
    touch(&root, "a.txt");
    let mut tree = Tree::new(&root);
    tree.asked.insert(root.join("a.txt"));
    tree.ignored.lock().unwrap().insert(root.join("a.txt"));
    tree.forget_ignored();
    assert!(tree.asked.is_empty() && tree.ignored.lock().unwrap().is_empty());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn paths_are_shown_from_home() {
    assert_eq!(from_home(Path::new("/nowhere-at-all/x y/é")), "/nowhere-at-all/x y/é");
    assert_eq!(from_home(Path::new("")), "");
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute()) {
        assert_eq!(from_home(&home.join("dev/app")), "~/dev/app");
        // A folder that only starts with the same letters is not inside it.
        let beside = PathBuf::from(format!("{}-old/app", home.display()));
        assert_eq!(from_home(&beside), beside.display().to_string());
    }
}

#[test]
fn colours_follow_the_extension() {
    assert_eq!(file_color("Main.kt"), theme().icon_purple);
    assert_eq!(file_color("build.gradle.kts"), theme().icon_purple);
    assert_eq!(file_color("Old.java"), theme().icon_orange);
    assert_eq!(file_color("gradle.properties"), theme().icon_green);
    assert_eq!(file_color("strings.xml"), theme().icon_yellow);
    assert_eq!(file_color("README"), theme().icon_grey);
    assert_eq!(file_color("Main.KT"), theme().icon_grey);
    assert_eq!(file_color(""), theme().icon_grey);
}

use super::*;
use crate::app::DeleteLookup;
use lightdroid_core::query::Index;

/// Where the first file, or the folder `rel`, is still used: `file:line tag`.
fn found(name: &str, files: &[(&str, &str)], rel: &str, also: Also) -> Vec<String> {
    let root = std::env::temp_dir().join(format!("lightdroid-delete-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (rel, text) in files {
        std::fs::create_dir_all(root.join(rel).parent().unwrap()).unwrap();
        std::fs::write(root.join(rel), text).unwrap();
    }
    lightdroid_core::index::index(&root, &root.join(".lightdroid/index.db"), |_, _| {}).unwrap();
    let index = Index::open(&root.join(".lightdroid/index.db")).unwrap();
    let all: Vec<String> = files.iter().map(|f| f.0.to_string()).collect();
    let lookup = DeleteLookup { index: &index, root: &root };
    let out = uses(&root, &all, rel, also, &lookup, &AtomicBool::new(false));
    std::fs::remove_dir_all(&root).unwrap();
    out.into_iter().map(|u| format!("{}:{} {}", u.rel, u.line, u.tag)).collect()
}

fn places(name: &str, files: &[(&str, &str)], rel: &str) -> Vec<String> {
    let found = found(name, files, rel, Also::default());
    found.into_iter().map(|f| f.split(' ').next().unwrap().to_string()).collect()
}

const DEMO: (&str, &str) = ("a/Demo.kt", "package a\n\ninterface Demo {\n    fun doStuff()\n    val me: Demo\n}\n");

#[test]
fn an_unused_class_has_no_uses() {
    // Not its own file, nor a class of the same name elsewhere.
    let files = [
        DEMO,
        ("b/Demo.kt", "package b\n\nclass Demo\n"),
        ("b/Other.kt", "package b\n\nval x = Demo()\n"),
        ("c/Third.kt", "package c\n\nimport b.Demo\n\nval y = Demo()\n"),
    ];
    assert_eq!(places("unused", &files, "a/Demo.kt"), Vec::<String>::new());
    assert_eq!(places("used", &files, "b/Demo.kt"), ["b/Other.kt:3", "c/Third.kt:3", "c/Third.kt:5"]);
}

#[test]
fn uses_are_found_however_the_class_is_reached() {
    let files = [
        DEMO,
        ("a/DemoImpl.kt", "package a\n\nclass DemoImpl : Demo\n"),
        ("b/Star.kt", "package b\n\nimport a.*\n\nfun f(d: Demo) = d\n"),
        ("b/Full.java", "package b;\n\nclass Full {\n    a.Demo d;\n}\n"),
    ];
    assert_eq!(places("reached", &files, "a/Demo.kt"), ["a/DemoImpl.kt:3", "b/Full.java:4", "b/Star.kt:5"]);
}

#[test]
fn functions_of_no_class_count_and_private_ones_do_not() {
    let files = [
        ("a/Text.kt", "package a\n\nfun shout(s: String) = s\n\nprivate fun quiet() = 1\n"),
        ("b/Use.kt", "package b\n\nimport a.shout\n\nval x = shout(\"\")\n"),
        ("b/Own.kt", "package b\n\nfun quiet() = 2\n\nval y = quiet()\n"),
    ];
    assert_eq!(places("functions", &files, "a/Text.kt"), ["b/Use.kt:3", "b/Use.kt:5"]);
}

#[test]
fn xml_names_classes_by_their_package() {
    let files = [
        ("app/a/ui/Home.kt", "package a.ui\n\nclass Home\n"),
        (
            "app/AndroidManifest.xml",
            "<manifest>\n<activity android:name=\".ui.Home\"/>\n<activity android:name=\"b.Home\"/>\n\
             <activity android:name=\"a.ui.Home\"/>\n<x android:label=\"Home\"/>\n</manifest>\n",
        ),
    ];
    assert_eq!(places("xml", &files, "app/a/ui/Home.kt"), ["app/AndroidManifest.xml:2", "app/AndroidManifest.xml:4"]);
}

#[test]
fn resources_are_found_in_code_and_xml() {
    let files = [
        ("app/res/layout/row_user.xml", "<View/>\n"),
        (
            "app/res/layout/list.xml",
            "<x>\n<include layout=\"@layout/row_user\"/>\n<y a=\"@drawable/row_user\"/>\n</x>\n",
        ),
        (
            "app/A.kt",
            "package a\n\nval a = R.layout.row_user\nval b = R.string.row_user\nval c: RowUserBinding? = null\n",
        ),
    ];
    let expected = ["app/A.kt:3", "app/A.kt:5", "app/res/layout/list.xml:2"];
    assert_eq!(places("resources", &files, "app/res/layout/row_user.xml"), expected);
}

#[test]
fn comments_and_other_files_only_when_asked() {
    let files = [
        DEMO,
        ("a/Notes.kt", "package a\n\n// Like Demo.\nval s = \"Demo\"\nval demon = 1\n"),
        ("README.md", "Demo is here\n"),
    ];
    let with = |comments, text| found("options", &files, "a/Demo.kt", Also { comments, text });
    assert_eq!(with(false, false), Vec::<String>::new());
    assert_eq!(with(true, false), ["a/Notes.kt:3 comment or string", "a/Notes.kt:4 comment or string"]);
    assert_eq!(with(false, true), ["README.md:1 text"]);
}

#[test]
fn a_folder_is_used_only_from_outside_it() {
    let files = [DEMO, ("a/In.kt", "package a\n\nval d: Demo? = null\n"), ("b/Out.kt", "package b\n\nimport a.Demo\n")];
    assert_eq!(places("folder", &files, "a"), ["b/Out.kt:3"]);
}

#[test]
fn another_file_is_looked_for_by_its_name() {
    let files = [("assets/seed.json", "{}\n"), ("a/A.kt", "package a\n\nval f = \"seed.json\"\nval seed = 1\n")];
    assert_eq!(places("named", &files, "assets/seed.json"), ["a/A.kt:3"]);
}

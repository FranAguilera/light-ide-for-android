use super::*;
use std::path::PathBuf;

/// A project on disk with its index, removed when dropped.
struct Project {
    root: PathBuf,
    index: Index,
}

impl Project {
    fn new(name: &str, files: &[(&str, &str)]) -> Project {
        let root = std::env::temp_dir().join(format!("lightdroid-bazel-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (rel, text) in files {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let db = root.join(".lightdroid/index.db");
        lightdroid_core::index::index(&root, &db, |_, _| {}).unwrap();
        Project { index: Index::open(&db).unwrap(), root }
    }

    /// Where the string that holds `needle` in the file leads.
    fn at(&self, rel: &str, needle: &str) -> Option<Place> {
        let text = std::fs::read_to_string(self.root.join(rel)).unwrap();
        place_at(&self.index, &self.root, rel, &text, text.find(needle).unwrap())
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn target_in(dir: &str, name: &str) -> Option<Place> {
    Some(Place::Target { dir: dir.to_string(), name: name.to_string() })
}

#[test]
fn labels_lead_to_targets_and_files() {
    let p = Project::new(
        "labels",
        &[
            ("MODULE.bazel", "module(name = \"demo\")\n"),
            ("BUILD", "filegroup(name = \"top\")\n"),
            (
                "app/BUILD.bazel",
                "load(\"//tools:rules.bzl\", \"lib\")\nlib(\n    name = \"app\",\n    srcs = [\"Main.kt\", \"src/Deep.kt\"],\n    \
                 deps = [\":ui\", \"//core\", \"//:top\", \"@maven//:okio\", \"//gone:x\", \"plain\", \"../up\"],\n)\nlib(name = \"ui\")\nlib(name = \"Main.kt\")\n",
            ),
            ("app/Main.kt", "class Main\n"),
            ("app/src/Deep.kt", "class Deep\n"),
            ("core/BUILD", "lib(name = \"core\")\n"),
            ("tools/BUILD", ""),
            ("tools/rules.bzl", "def lib(name): native.filegroup(name = name, srcs = [\"//core:core\"])\n"),
            ("nested/MODULE.bazel", ""),
            ("nested/a/BUILD", "lib(name = \"a\", deps = [\"//b:b\"])\n"),
            ("nested/b/BUILD", "lib(name = \"b\")\n"),
        ],
    );
    let app = "app/BUILD.bazel";
    assert_eq!(p.at(app, "//tools:rules"), Some(Place::File("tools/rules.bzl".to_string())));
    assert_eq!(p.at(app, ":ui"), target_in("app", "ui"));
    assert_eq!(p.at(app, "//core"), target_in("core", "core"));
    assert_eq!(p.at(app, "//:top"), target_in("", "top"));
    assert_eq!(p.at(app, "@maven"), Some(Place::Elsewhere("maven".to_string())));
    assert_eq!(p.at(app, "src/Deep.kt"), Some(Place::File("app/src/Deep.kt".to_string())));
    assert_eq!(p.at(app, "app\""), target_in("app", "app"), "the name a target is declared by");
    assert_eq!(p.at(app, "Main.kt\", \"src"), Some(Place::File("app/Main.kt".to_string())));
    assert_eq!(p.at(app, "Main.kt\")"), target_in("app", "Main.kt"), "declared here, so not the file");
    assert_eq!(p.at(app, "plain"), None);
    assert_eq!(p.at(app, "../up"), None);
    assert_eq!(p.at(app, "deps"), None, "not a string");
    assert_eq!(p.at("tools/rules.bzl", "//core"), target_in("core", "core"));
    // `//` starts at the workspace the file is in.
    assert_eq!(p.at("nested/a/BUILD", "//b"), target_in("nested/b", "b"));

    assert_eq!(target(&p.index, &p.root, "app", "ui").map(|t| (t.path, t.line)), Some((app.to_string(), 7)));
    assert!(target(&p.index, &p.root, "gone", "x").is_none());
    assert!(target(&p.index, &p.root, "app", "nothing").is_none());
}

#[test]
fn a_label_names_one_target_only() {
    let p = Project::new("names", &[("a/BUILD", ""), ("b/BUILD", "")]);
    let text = "x(deps = [\"//a:lib\", \":lib\"])\n";
    let col = |needle: &str| text.find(needle).unwrap() as u32 + 1;
    let is = |at: u32, dir: &str| names(&p.root, "b/BUILD", text, (1, at), dir, "lib");
    assert!(is(col("lib\", "), "a") && !is(col("lib\", "), "b"));
    assert!(is(col("lib\"]"), "b") && !is(col("lib\"]"), "a"));
    assert!(!is(1, "a") && !is(500, "a"));
    assert!(!names(&p.root, "b/BUILD", text, (9, 9), "a", "lib"));
}

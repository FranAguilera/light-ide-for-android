use super::*;
use crate::fuzz::Rng;

const CATALOG: &str = r#"# versions
[versions]
kotlin = "2.1.0"
androidxCore  = "1.13.1" # a = "b"
test-runner = { strictly = "1.0" }

[libraries]
androidx-core = { module = "androidx.core:core", version.ref = "androidxCore" }
androidx-core-ktx = { group = "androidx.core", name = "core-ktx", version = { ref = "androidxCore" } }
junit = "junit:junit:4.13"
runner = { module = "a:b", version.ref = "test-runner" }

[bundles]
core = ["androidx-core", "junit"]
long = [
    "androidx_core_ktx",
]

[plugins]
kotlin-android = { id = "org.jetbrains.kotlin.android", version.ref = "kotlin" }
"#;

#[test]
fn accessors_find_their_line() {
    let line = |dotted: &str| accessor_line(CATALOG, dotted);
    assert_eq!(line("androidx.core"), Some(8));
    assert_eq!(line("androidx.core.ktx"), Some(9));
    assert_eq!(line("androidx.core.get"), Some(8), "`.get()` is Gradle's");
    assert_eq!(line("versions.kotlin.get"), Some(3));
    assert_eq!(line("versions.test.runner"), Some(5));
    assert_eq!(line("plugins.kotlin.android"), Some(20));
    assert_eq!(line("bundles.long"), Some(15));
    assert_eq!(line("androidx"), None, "a group of aliases, not one");
    assert_eq!(line("kotlin"), None, "a version is under `versions`");
}

#[test]
fn strings_of_a_catalog_lead_to_what_they_name() {
    let line = |needle: &str, skip: usize| {
        let byte = CATALOG.find(needle).unwrap() + skip;
        reference_line(CATALOG, CATALOG[..byte].chars().count())
    };
    assert_eq!(line("ref = \"androidxCore\" }\n", 9), Some(4));
    assert_eq!(line("{ ref = \"androidxCore", 12), Some(4), "the longer way to write it");
    assert_eq!(line("ref = \"test-runner", 8), Some(5));
    assert_eq!(line("\"androidx-core\",", 3), Some(8));
    assert_eq!(line("\"junit\"]", 3), Some(10));
    assert_eq!(line("\"androidx_core_ktx", 3), Some(9));
    assert_eq!(line("androidx.core:core", 3), None);
    assert_eq!(line("2.1.0", 1), None);
    assert_eq!(line("kotlin =", 1), None, "not in quotes");
}

#[test]
fn a_build_script_uses_the_nearest_catalog() {
    let root = std::env::temp_dir().join(format!("lightdroid-catalog-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for dir in ["gradle", "app", "inner/gradle", "inner/app"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(root.join("gradle/libs.versions.toml"), CATALOG).unwrap();
    std::fs::write(root.join("gradle/tools.versions.toml"), "[libraries]\nlint = \"a:b:1\"\n").unwrap();
    std::fs::write(root.join("inner/gradle/libs.versions.toml"), "[libraries]\njunit = \"x\"\n").unwrap();
    let text = "dependencies {\n    implementation(libs.androidx.core)\n    test(libs.junit)\n    lint(tools.lint)\n    é(project.name, extra.more)\n}\n";
    std::fs::create_dir_all(root.join("shared")).unwrap();
    std::fs::write(root.join("shared/extra.versions.toml"), "[libraries]\nmore = \"a:b:1\"\n").unwrap();
    let files = ["app/Main.kt".to_string(), "shared/extra.versions.toml".to_string()];
    let go = |file: &str, needle: &str| {
        let at = text[..text.find(needle).unwrap()].chars().count();
        let found = find(&root, &files, &root.join(file), text, at);
        found.map(|(p, line)| format!("{}:{line}", p.strip_prefix(&root).unwrap().display()))
    };
    let libs = |line: u32| Some(format!("gradle/libs.versions.toml:{line}"));
    assert_eq!(go("app/build.gradle.kts", "core)"), libs(8));
    assert_eq!(go("app/build.gradle", "androidx"), libs(8), "anywhere in the name");
    assert_eq!(go("inner/app/build.gradle.kts", "junit"), Some("inner/gradle/libs.versions.toml:2".to_string()));
    assert_eq!(go("app/build.gradle.kts", "lint)\n    é"), Some("gradle/tools.versions.toml:2".to_string()));
    assert_eq!(go("app/build.gradle.kts", "more"), Some("shared/extra.versions.toml:2".to_string()));
    assert_eq!(go("app/build.gradle.kts", "name"), None);
    assert_eq!(go("app/build.gradle.kts", "implementation"), None);
    assert_eq!(go("app/Main.kt", "junit"), None);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn fuzz_any_text_is_read_without_panicking() {
    let pieces = ["[", "]", "versions", "bundles", "\"", "=", "ref", ".", "-", "é", "\n", " ", "#", "libs.", "{", "}"];
    for seed in 0..500u64 {
        let text = Rng::new(seed).text(&pieces, 60);
        for at in 0..=text.chars().count() + 1 {
            reference_line(&text, at);
            if let Some(dotted) = dotted_at(&text, at) {
                accessor_line(&text, &dotted);
            }
        }
    }
}

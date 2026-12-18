use super::*;
use crate::fuzz::Rng;

const BOMS: &str = "#family\tcompose\tCompose\t1.5.4 1.7.8
#bom\t2023.10.01\t1.5.4\t1.1.2
#bom\t2024.09.00\t1.7.0\t1.3.0
";

fn found(texts: &[&str]) -> Vec<(&'static str, String)> {
    detect(texts, &Pack::parse(BOMS))
}

fn pairs(list: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    list.iter().map(|(f, v)| (*f, v.to_string())).collect()
}

#[test]
fn a_version_catalog_names_the_versions() {
    let catalog = r#"
[versions]
kotlin = "2.0.21"
coroutines = "1.8.1"
lifecycle = "2.8.7"
composeBom = "2024.09.00"

[libraries]
coroutines-android = { module = "org.jetbrains.kotlinx:kotlinx-coroutines-android", version.ref = "coroutines" }
lifecycle-viewmodel = { group = "androidx.lifecycle", name = "lifecycle-viewmodel-ktx", version.ref = "lifecycle" }
core-ktx = { module = "androidx.core:core-ktx", version = "1.13.1" }
activity-compose = "androidx.activity:activity-compose:1.9.3"
compose-bom = { group = "androidx.compose", name = "compose-bom", version.ref = "composeBom" }
compose-ui = { group = "androidx.compose.ui", name = "ui" }
serialization = { module = "org.jetbrains.kotlinx:kotlinx-serialization-json", version = "1.7.3" }

[plugins]
kotlin-android = { id = "org.jetbrains.kotlin.android", version.ref = "kotlin" }
"#;
    assert_eq!(
        found(&[catalog]),
        pairs(&[
            ("activity", "1.9.3"),
            ("compose", "1.7.0"),
            ("core", "1.13.1"),
            ("coroutines", "1.8.1"),
            ("kotlin", "2.0.21"),
            ("lifecycle", "2.8.7"),
            ("material3", "1.3.0"),
        ])
    );
}

#[test]
fn build_scripts_name_versions_too() {
    let kts = r#"
plugins {
    id("org.jetbrains.kotlin.android") version "1.9.25"
}
val coroutinesVersion = "1.7.3"
dependencies {
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-core:$coroutinesVersion")
    implementation(platform("androidx.compose:compose-bom:2023.10.01"))
    implementation("androidx.compose.material3:material3:1.2.1")
    implementation 'androidx.lifecycle:lifecycle-runtime-compose:2.7.0'
}
"#;
    assert_eq!(
        found(&[kts]),
        pairs(&[
            ("compose", "1.5.4"),
            ("coroutines", "1.7.3"),
            ("kotlin", "1.9.25"),
            ("lifecycle", "2.7.0"),
            ("material3", "1.2.1"),
        ])
    );
    let groovy =
        "buildscript {\n    ext.kotlin_version = '1.9.0'\n}\nplugins { kotlin(\"android\") version \"2.1.0\" }\n";
    assert_eq!(found(&[groovy]), pairs(&[("kotlin", "2.1.0")]));
}

#[test]
fn the_api_level_comes_from_compile_sdk() {
    let level = |text: &str| found(&[text]).into_iter().find(|(f, _)| *f == "android").map(|(_, v)| v);
    assert_eq!(level("android {\n    compileSdk = 35\n}").as_deref(), Some("35"));
    assert_eq!(level("android {\n    compileSdkVersion 33\n}").as_deref(), Some("33"));
    assert_eq!(level("compileSdk {\n    version = release(36)\n}").as_deref(), None, "on the next line");
    assert_eq!(level("compileSdk { version = release(36) }").as_deref(), Some("36"));
    let catalog = "[versions]\ncompile-sdk = \"34\"\n";
    let script = "android { compileSdk = libs.versions.compile.sdk.get().toInt() }";
    assert_eq!(
        found(&[catalog, script]).into_iter().find(|(f, _)| *f == "android").map(|(_, v)| v).as_deref(),
        Some("34")
    );
    assert_eq!(level("compileSdkPreview = \"Baklava\""), None);
    assert_eq!(level("minSdk = 24\ntargetSdk = 35"), None, "only compileSdk");
    // Modules that differ: the newest.
    assert_eq!(found(&["compileSdk = 33", "compileSdk = 35"]), [("android", "35".to_string())]);
}

#[test]
fn the_lowest_min_sdk_is_found_too() {
    let min = |texts: &[&str]| found(texts).into_iter().find(|(f, _)| *f == MIN_SDK).map(|(_, v)| v);
    assert_eq!(min(&["defaultConfig {\n    minSdk = 26\n}", "minSdkVersion 24"]).as_deref(), Some("24"));
    assert_eq!(min(&["minSdk { version = release(23) }"]).as_deref(), Some("23"));
    assert_eq!(
        min(&["[versions]\nminSdk = \"28\"\n", "minSdk = libs.versions.minSdk.get().toInt()"]).as_deref(),
        Some("28")
    );
    assert_eq!(min(&["minSdkPreview = \"Baklava\"", "defaultMinSdk = 21"]), None);
    assert_eq!(min(&["compileSdk = 35"]), None);
}

#[test]
fn the_newest_wins_and_unknown_versions_are_left_out() {
    let a = r#"implementation("androidx.core:core-ktx:1.10.1")"#;
    let b = r#"implementation("androidx.core:core:1.16.0")
implementation("androidx.core:core-splashscreen:1.2.0")
implementation("androidx.activity:activity-compose:$unknown")
implementation(libs.androidx.activity)"#;
    assert_eq!(found(&[a, b]), pairs(&[("core", "1.16.0")]));
    // A BOM older than any known says nothing.
    assert!(found(&[r#"platform("androidx.compose:compose-bom:2022.01.00")"#]).is_empty());
    assert!(found(&[]).is_empty());
}

#[test]
fn any_text_is_read_without_panicking() {
    let mut rng = Rng::new(51);
    let bits =
        ["\"", "'", ":", "=", "version", "version.ref", "module", "id(", "kotlin(", "$", "{", "}", "1.2", "\n", " "];
    for _ in 0..3000 {
        let text: String = (0..rng.below(30)).map(|_| *rng.pick(&bits)).collect();
        for (family, version) in found(&[&text]) {
            assert!(version.starts_with(|c: char| c.is_ascii_digit()), "{family} {version:?} from {text:?}");
        }
    }
}

#[test]
fn bazel_artifacts_name_the_versions() {
    let module = r#"
maven = use_extension("@rules_jvm_external//:extensions.bzl", "maven")
COROUTINES = "1.9.0"
maven.install(
    artifacts = [
        "androidx.compose.ui:ui:1.7.8",
        "org.jetbrains.kotlinx:kotlinx-coroutines-android:%s" % COROUTINES,
        "androidx.lifecycle:lifecycle-runtime:aar:2.8.7",
        "androidx.activity:activity-compose:" + ACTIVITY,
        "androidx.core:core-ktx:{}".format(CORE),
        "com.example:other:9.9.9",
    ],
)
"#;
    let defs = "ACTIVITY = \"1.9.3\"\nCORE = \"1.13.1\"\n";
    let want = pairs(&[
        ("activity", "1.9.3"),
        ("compose", "1.7.8"),
        ("core", "1.13.1"),
        ("coroutines", "1.9.0"),
        ("lifecycle", "2.8.7"),
    ]);
    assert_eq!(found(&[module, defs]), want);
    // A classifier too, and a path that only looks like one.
    assert_eq!(found(&["\"androidx.compose.ui:ui:jar:sources:1.5.4\""]), pairs(&[("compose", "1.5.4")]));
    assert_eq!(found(&["\"@maven//:androidx_compose_ui_ui\""]), []);
}

#[test]
fn a_maven_install_lock_names_the_versions() {
    let v2 = r#"{
  "__INPUT_ARTIFACTS_HASH": 1,
  "artifacts": {
    "androidx.compose.ui:ui": {
      "shasums": {
        "jar": "abc"
      },
      "version": "1.9.5"
    },
    "androidx.lifecycle:lifecycle-common": {"shasums": {"jar": "def"}, "version": "2.9.4"},
    "com.example:other": {
      "version": "3.0"
    },
    "org.jetbrains.kotlin:kotlin-stdlib": {
      "shasums": {},
      "version": "2.1.21"
    }
  }
}"#;
    let want = pairs(&[("compose", "1.9.5"), ("kotlin", "2.1.21"), ("lifecycle", "2.9.4")]);
    assert_eq!(found(&[v2]), want);
    // The older format names each as "coord".
    let v1 = r#"{"dependency_tree": {"dependencies": [
        {"coord": "org.jetbrains.kotlinx:kotlinx-coroutines-core:1.10.2", "dependencies": []}
    ]}}"#;
    assert_eq!(found(&[v1]), pairs(&[("coroutines", "1.10.2")]));
}

#[test]
fn bazel_and_manifests_name_the_api_levels() {
    let sdk = |texts: &[&str]| {
        let all = found(texts);
        let get = |key: &str| all.iter().find(|(f, _)| *f == key).map(|(_, v)| v.clone());
        (get("android"), get(MIN_SDK))
    };
    let workspace = "android_sdk_repository(\n    name = \"androidsdk\",\n    api_level = 35,\n)";
    let build = "android_binary(\n    name = \"app\",\n    min_sdk_version = 24,\n)";
    assert_eq!(sdk(&[workspace, build]), (Some("35".into()), Some("24".into())));
    let defs = "MIN_SDK = 23\n";
    let library = "android_library(\n    min_sdk_version = MIN_SDK,\n)";
    assert_eq!(sdk(&[defs, library]).1.as_deref(), Some("23"));
    let values = "    manifest_values = {\"minSdkVersion\": \"26\"},";
    assert_eq!(sdk(&[values]).1.as_deref(), Some("26"));
    let manifest =
        "<manifest>\n    <uses-sdk android:minSdkVersion=\"21\" android:targetSdkVersion=\"35\" />\n</manifest>";
    assert_eq!(sdk(&[manifest]), (None, Some("21".into())));
}

#[test]
fn the_build_files_are_read_from_the_top_and_one_folder_down() {
    let dir = std::env::temp_dir().join(format!("lightdroid-versions-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("gradle")).unwrap();
    std::fs::create_dir_all(dir.join("app/src")).unwrap();
    std::fs::write(dir.join("gradle/libs.versions.toml"), "[versions]\nkotlin = \"2.1.21\"\n").unwrap();
    std::fs::write(dir.join("app/build.gradle.kts"), "// app\n").unwrap();
    std::fs::write(dir.join("app/src/build.gradle.kts"), "// too deep\n").unwrap();
    std::fs::write(dir.join("gradle/notes.txt"), "not a catalog\n").unwrap();
    std::fs::create_dir_all(dir.join("lib/src/main")).unwrap();
    std::fs::write(dir.join("MODULE.bazel"), "// module\n").unwrap();
    std::fs::write(dir.join("versions.bzl"), "// bzl\n").unwrap();
    std::fs::write(dir.join("maven_install.json"), "// lock\n").unwrap();
    std::fs::write(dir.join("lib/BUILD.bazel"), "// lib build\n").unwrap();
    std::fs::write(dir.join("lib/src/main/AndroidManifest.xml"), "// manifest\n").unwrap();
    std::fs::write(dir.join("lib/src/main/BUILD"), "// too deep\n").unwrap();
    let mut read = build_files(&dir);
    read.sort();
    let want = [
        "// app\n",
        "// bzl\n",
        "// lib build\n",
        "// lock\n",
        "// manifest\n",
        "// module\n",
        "[versions]\nkotlin = \"2.1.21\"\n",
    ];
    assert_eq!(read, want);
    std::fs::remove_dir_all(&dir).unwrap();
}

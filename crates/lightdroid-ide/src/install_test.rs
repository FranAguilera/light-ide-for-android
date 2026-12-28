use super::*;

/// A project with these files, by their paths.
fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("lightdroid-install-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    root
}

fn guessed(name: &str, files: &[(&str, &str)]) -> Option<String> {
    let root = project(name, files);
    let got = guess(&root);
    std::fs::remove_dir_all(&root).unwrap();
    got
}

fn guess(root: &Path) -> Option<String> {
    choices(root).into_iter().next().map(|c| c.command)
}

/// Everything offered, with a `?` after what nothing seems to sign.
fn offered(name: &str, files: &[(&str, &str)]) -> Vec<String> {
    let root = project(name, files);
    let got = choices(&root);
    std::fs::remove_dir_all(&root).unwrap();
    got.iter().map(|c| format!("{} {}{}", c.app, c.name, if c.unsigned { "?" } else { "" })).collect()
}

#[test]
fn every_variant_is_offered() {
    let app = r#"plugins { id("com.android.application") }
android {
    flavorDimensions += "store"
    productFlavors {
        create("play") { dimension = "store" }
        create("amazon") { dimension = "store" }
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            signingConfig = signingConfigs.getByName("release")
        }
        create("staging") {
            isMinifyEnabled = false
        }
        val nightly by creating {
            initWith(getByName("release"))
        }
    }
}"#;
    let files = [("settings.gradle.kts", ""), ("app/build.gradle.kts", app), ("wear/build.gradle.kts", APP)];
    let want = [
        ":app amazonDebug",
        ":app amazonRelease",
        ":app amazonStaging?",
        ":app amazonNightly",
        ":app playDebug",
        ":app playRelease",
        ":app playStaging?",
        ":app playNightly",
        ":wear debug",
        ":wear release?",
    ];
    assert_eq!(offered("variants", &files), want);
    let root = project("commands", &files);
    let commands: Vec<String> = choices(&root).into_iter().map(|c| c.command).collect();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!((commands[1].as_str(), commands[9].as_str()), (":app:installAmazonRelease", ":wear:installRelease"));
    let bazel = [("WORKSPACE", ""), ("app/BUILD", "android_binary(name = \"app\")\nandroid_binary(name = \"dev\")")];
    assert_eq!(offered("targets", &bazel), ["//app app", "//app dev"]);
    let wrapped = [bazel[0], bazel[1], ("bazelw", "#!/bin/bash")];
    assert_eq!(guessed("wrapped", &wrapped).as_deref(), Some("./bazelw mobile-install //app:app --start_app"));
}

const APP: &str = "plugins { id(\"com.android.application\") }\nandroid { namespace = \"a\" }\n";

#[test]
fn a_plain_app_installs_debug() {
    let library = "plugins { id(\"com.android.library\") }";
    let files = [("settings.gradle.kts", ""), ("app/build.gradle.kts", APP), ("lib/build.gradle.kts", library)];
    assert_eq!(guessed("plain", &files).as_deref(), Some(":app:installDebug"));
    let groovy = [("settings.gradle", ""), ("apps/shop/build.gradle", "apply plugin: 'com.android.application'\n")];
    assert_eq!(guessed("groovy", &groovy).as_deref(), Some(":apps:shop:installDebug"));
    let one = [("settings.gradle", ""), ("build.gradle", "apply plugin: 'com.android.application'\n")];
    assert_eq!(guessed("one", &one).as_deref(), Some("installDebug"), "the app is the project itself");
}

#[test]
fn nothing_is_said_without_an_app() {
    let top = "plugins {\n alias(libs.plugins.android.application) apply false\n // id(\"com.android.application\")\n}";
    assert_eq!(guessed("none", &[("settings.gradle.kts", ""), ("build.gradle.kts", top)]), None);
    let library = "plugins { id(\"com.android.library\") }\ndescription = \"To add to your Android application\"";
    assert_eq!(guessed("words", &[("settings.gradle", ""), ("lib/build.gradle", library)]), None);
    assert_eq!(guessed("empty", &[("README.md", "")]), None);
    assert_eq!(guess(Path::new("/no/such/folder")), None);
}

#[test]
fn flavours_written_in_the_module_are_in_the_name() {
    let kotlin = r#"plugins { alias(libs.plugins.android.application) }
android {
    flavorDimensions += listOf("store", "tier")
    productFlavors {
        create("play") { dimension = "store" }
        create("amazon") {
            dimension = "store"
            buildConfigField("String", "X", "\"{\"")
        }
        register("free") { dimension = "tier" }
        register("paid") {
            isDefault = true
            dimension = "tier"
        }
    }
}"#;
    let files = [("settings.gradle.kts", ""), ("app/build.gradle.kts", kotlin)];
    assert_eq!(guessed("dimensions", &files).as_deref(), Some(":app:installAmazonPaidDebug"));

    let groovy = "apply plugin: 'com.android.application'\nandroid {\n  flavorDimensions 'env'\n  productFlavors {\n    \
                  prod { dimension 'env' }\n    // old { }\n    dev {\n      dimension 'env'\n      ndk { abiFilters 'x86' }\n    }\n  }\n}\n";
    let files = [("settings.gradle", ""), ("app/build.gradle", groovy)];
    assert_eq!(guessed("groovy-flavours", &files).as_deref(), Some(":app:installDevDebug"));

    let bare = format!("{APP}android {{ productFlavors {{\n create(\"two\")\n create(\"one\")\n }} }}");
    let files = [("settings.gradle.kts", ""), ("app/build.gradle.kts", bare.as_str())];
    assert_eq!(guessed("bare", &files).as_deref(), Some(":app:installOneDebug"));
}

/// As Now in Android has them: made from an enum, in the build's own code.
#[test]
fn flavours_of_a_convention_are_found_by_their_source_folders() {
    let convention = "enum class Flavor { demo, prod }\nfun flavors() { productFlavors { Flavor.entries.forEach { \
                      register(it.name) { } } } }";
    let app = "plugins {\n alias(libs.plugins.nia.android.application)\n alias(libs.plugins.nia.android.application.flavors)\n}";
    let catalog =
        "import a.Flavor\nplugins {\n alias(libs.plugins.nia.android.application)\n}\nandroid { defaultConfig {\n \
                   missingDimensionStrategy(\"content\", Flavor.demo.name)\n} }";
    let mut files = vec![
        ("settings.gradle.kts", "pluginManagement {\n includeBuild(\"build-logic\")\n}"),
        ("build-logic/settings.gradle.kts", ""),
        ("build-logic/convention/build.gradle.kts", ""),
        ("build-logic/convention/src/main/kotlin/a/Flavor.kt", convention),
        ("app/build.gradle.kts", app),
        ("app/src/main/A.kt", ""),
        ("app-catalog/build.gradle.kts", catalog),
        ("core/build.gradle.kts", ""),
        ("core/src/demo/B.kt", ""),
        ("core/src/prod/B.kt", ""),
        ("core/src/unrelated/B.kt", ""),
    ];
    assert_eq!(guessed("convention", &files).as_deref(), Some(":app:installDemoDebug"));
    files.retain(|(path, _)| !path.starts_with("app/"));
    assert_eq!(guessed("without", &files).as_deref(), Some(":app-catalog:installDebug"), "this app has none");
}

#[test]
fn the_app_is_preferred_to_the_samples() {
    let files = [
        ("settings.gradle.kts", ""),
        ("a-sample/build.gradle.kts", APP),
        ("features/pay/demo-app/build.gradle.kts", APP),
        ("mobile/app/build.gradle.kts", APP),
        ("wear/build.gradle.kts", APP),
        // Another build, with an app of its own.
        ("tools/settings.gradle.kts", ""),
        ("tools/app/build.gradle.kts", APP),
    ];
    assert_eq!(guessed("samples", &files).as_deref(), Some(":mobile:app:installDebug"));
}

#[test]
fn bazel_installs_its_android_binary() {
    let build = "# android_binary(name = \"old\")\nandroid_library(name = \"lib\")\nandroid_binary(\n    manifest = \"M.xml\",\n    name = \"shop\",\n)\n";
    let files =
        [("MODULE.bazel", ""), ("samples/x/BUILD", "android_binary(name = \"x\")"), ("apps/shop/BUILD.bazel", build)];
    let got = guessed("bazel", &files);
    assert_eq!(got.as_deref(), Some("bazel mobile-install //apps/shop:shop --start_app"));
    let both = [("WORKSPACE", ""), ("BUILD", "my_android_binary(name = \"app\")"), ("settings.gradle", "")];
    assert_eq!(guessed("both", &both).as_deref(), Some("bazel mobile-install //:app --start_app"));
}

#[test]
fn a_name_that_is_more_than_a_name_is_not_run() {
    for name in ["x; touch y", "x$(id)", "x`id`", "x&y", "x --run", "x|y", "x>y"] {
        let build = format!("android_binary(name = \"{name}\")");
        assert_eq!(guessed("unsafe", &[("WORKSPACE", ""), ("app/BUILD", &build)]), None, "{name}");
    }
    let dir = [("settings.gradle", ""), ("a;b/build.gradle", "apply plugin: 'com.android.application'")];
    assert_eq!(guessed("unsafe-dir", &dir), None);
}

/// What it says of real projects: LIGHTDROID_PROJECTS holds their folders,
/// with `:` between.
#[test]
#[ignore = "needs projects"]
fn real_projects() {
    for root in std::env::var("LIGHTDROID_PROJECTS").unwrap().split(':') {
        let start = std::time::Instant::now();
        let found = choices(Path::new(root));
        println!("{root}: {} in {:?}", found.len(), start.elapsed());
        found.iter().take(12).for_each(|c| println!("  {c:?}"));
    }
}

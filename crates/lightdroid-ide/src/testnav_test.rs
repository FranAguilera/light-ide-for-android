use super::*;

fn list(files: &[&str]) -> Vec<String> {
    files.iter().map(|f| f.to_string()).collect()
}

const MAIN: &str = "app/src/main/java/a/login";
const UNIT: &str = "app/src/test/java/a/login";

#[test]
fn a_class_finds_its_tests() {
    let files = list(&[
        &format!("{MAIN}/Login.kt"),
        &format!("{MAIN}/LoginForm.kt"),
        &format!("{MAIN}/LoginTest.kt"),
        &format!("{UNIT}/LoginErrorsTest.kt"),
        &format!("{UNIT}/LoginFormTest.kt"),
        &format!("{UNIT}/LoginTest.kt"),
        &format!("{UNIT}/LoginStateTest.kt"),
        &format!("{UNIT}/LoginFakes.kt"),
        &format!("{UNIT}/LoginsTest.kt"),
        "app/src/androidTest/java/a/login/LoginTest.kt",
    ]);
    let of = |rel: &str, names: &[&str]| {
        let found = tests_of(&files, rel, &list(names), |name| name == "LoginState");
        found.into_iter().map(|f| f.trim_start_matches("app/src/").to_string()).collect::<Vec<_>>()
    };
    // Its own name first, on the computer before on a device. Not the tests of
    // a longer name that is a class too, in a file of its own or not.
    assert_eq!(
        of(&format!("{MAIN}/Login.kt"), &["Login"]),
        [
            "test/java/a/login/LoginTest.kt",
            "androidTest/java/a/login/LoginTest.kt",
            "test/java/a/login/LoginErrorsTest.kt"
        ]
    );
    assert_eq!(of(&format!("{MAIN}/LoginForm.kt"), &["LoginForm"]), ["test/java/a/login/LoginFormTest.kt"]);
    // A type in a file called something else.
    assert_eq!(of(&format!("{MAIN}/Models.kt"), &["LoginState"]), ["test/java/a/login/LoginStateTest.kt"]);
    assert!(of(&format!("{MAIN}/Nothing.kt"), &[]).is_empty());
}

#[test]
fn a_namesake_in_another_module_keeps_its_own_tests() {
    let files = list(&[
        "a/src/main/java/a/Main.kt",
        "a/src/test/java/a/MainTest.kt",
        "b/src/main/java/b/Main.kt",
        "b/src/test/java/b/MainTest.kt",
        "c/src/main/java/c/Main.kt",
    ]);
    let of = |rel: &str| tests_of(&files, rel, &[], |_| false);
    assert_eq!(of("a/src/main/java/a/Main.kt"), ["a/src/test/java/a/MainTest.kt"]);
    assert_eq!(of("b/src/main/java/b/Main.kt"), ["b/src/test/java/b/MainTest.kt"]);
    assert!(of("c/src/main/java/c/Main.kt").is_empty());
    let back = classes_of(&files, "b/src/test/java/b/MainTest.kt", |_| Vec::new());
    assert_eq!(back, [("b/src/main/java/b/Main.kt".to_string(), None)]);
}

#[test]
fn a_test_finds_its_class() {
    let files = list(&[&format!("{MAIN}/Login.kt"), &format!("{MAIN}/Models.kt"), &format!("{UNIT}/LoginFakes.kt")]);
    let models = format!("{MAIN}/Models.kt");
    let of = |test: &str| {
        let declared = |name: &str| match name {
            "LoginState" => vec![(models.clone(), (7, 3)), (format!("{UNIT}/LoginFakes.kt"), (1, 1))],
            _ => Vec::new(),
        };
        classes_of(&files, &format!("{UNIT}/{test}.kt"), declared)
    };
    let login = [(format!("{MAIN}/Login.kt"), None)];
    for test in ["LoginTest", "LoginTests", "LoginIT", "LoginErrorsTest", "LoginInstrumentedTest", "TestLogin"] {
        assert_eq!(of(test), login, "{test}");
    }
    assert_eq!(of("LoginStateTest"), [(models.clone(), Some((7, 3)))]);
    assert!(of("OtherTest").is_empty());
    assert!(of("LoginFakes").is_empty());
}

#[test]
fn tests_are_told_from_code() {
    for test in ["a/src/test/java/ATest.kt", "a/src/commonTest/kotlin/ATest.kt", "javatests/a/ATest.java"] {
        assert!(is_test(test), "{test}");
    }
    for other in ["a/src/main/java/SpeedTest.kt", "a/src/test/java/Fake.kt", "a/src/test/java/Test.kt", "ATest.xml"] {
        assert!(!is_test(other), "{other}");
    }
}

#[test]
fn types_of_a_file_and_the_one_at_the_cursor() {
    let text = "package a\n\nimport b.C\n\n@Immutable data class User(val a: Int)\n\nsealed interface State {\n    \
                class Inner\n}\nfun helper() {}\npublic enum Mode { A }\nenum class Kind { B }\nfun interface Tap\n\
                abstract class Base<T>\nclassify()\n";
    let names: Vec<String> = types(text).into_iter().map(|(_, name)| name).collect();
    assert_eq!(names, ["User", "State", "Mode", "Kind", "Tap", "Base"]);
    assert_eq!(class_at("a/Models.kt", text, 1), "User");
    assert_eq!(class_at("a/State.kt", text, 1), "State");
    assert_eq!(class_at("a/Models.kt", text, 8), "State");
    assert_eq!(class_at("a/Util.kt", "fun x() {}", 1), "Util");
}

#[test]
fn a_new_test_goes_beside_its_source_set() {
    let root = std::env::temp_dir().join(format!("lightdroid-testnav-{}", std::process::id()));
    std::fs::create_dir_all(root.join("app/src/test/kotlin")).unwrap();
    std::fs::write(root.join("app/build.gradle.kts"), "plugins { id(\"com.android.library\") }").unwrap();
    let dirs = |rel: &str| places(&root, rel).into_iter().map(|p| p.dir).collect::<Vec<_>>();
    assert_eq!(dirs("app/src/main/java/a/b/Foo.kt"), ["app/src/test/kotlin/a/b", "app/src/androidTest/java/a/b"]);
    // Without Android there is no device to run on.
    assert_eq!(dirs("lib/src/main/java/a/Foo.kt"), ["lib/src/test/java/a"]);
    assert_eq!(dirs("src/main/kotlin/Foo.kt"), ["src/test/kotlin"]);
    assert_eq!(dirs("kmp/src/commonMain/kotlin/a/Foo.kt"), ["kmp/src/commonTest/kotlin/a"]);
    assert_eq!(dirs("java/com/a/Foo.java"), ["javatests/com/a"]);
    assert_eq!(dirs("scripts/Foo.kt"), ["scripts"]);
    // The annotation is the one the tests around use.
    let test = root.join("app/src/test/kotlin/FooTest.kt");
    std::fs::write(test, "import org.junit.jupiter.api.Test\n").unwrap();
    let files = list(&["app/src/test/kotlin/FooTest.kt"]);
    assert_eq!(annotation(&root, &files, "app/src/test/kotlin/a", false), "org.junit.jupiter.api.Test");
    assert_eq!(annotation(&root, &[], "app/src/test/kotlin/a", false), "org.junit.Test");
    assert_eq!(annotation(&root, &[], "kmp/src/commonTest/kotlin/a", false), "kotlin.test.Test");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn the_text_of_a_new_test() {
    let (text, (line, col)) = template("FooTest", "a.b", "org.junit.Test", false, false);
    assert_eq!(
        text,
        "package a.b\n\nimport org.junit.Test\n\nclass FooTest {\n\n    @Test\n    fun works() {\n        \
         TODO(\"Write this test\")\n    }\n}\n"
    );
    let at =
        |text: &str, line: u32, col: u32| text.lines().nth(line as usize - 1).unwrap()[col as usize - 1..].to_string();
    assert_eq!(at(&text, line, col), "works() {");
    let (text, (line, col)) = template("FooTest", "", "org.junit.Test", true, true);
    assert!(text.starts_with("import androidx.test.ext.junit.runners.AndroidJUnit4;\nimport org.junit.Test;\n"));
    assert!(text.contains("@RunWith(AndroidJUnit4.class)\npublic class FooTest {"));
    assert_eq!(at(&text, line, col), "works() {");
}

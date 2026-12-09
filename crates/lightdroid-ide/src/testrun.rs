//! Works out the command that runs the tests of the open file. The command is
//! a template the user can change, so the same button serves Gradle, Bazel or
//! anything else.

use std::path::{Path, PathBuf};

/// Default command for tests that run on the computer.
pub const UNIT: &str = "./gradlew {module}:{test} --tests {class}";
/// Default command for tests that run on a device.
pub const INSTRUMENTED: &str =
    "./gradlew {module}:connectedDebugAndroidTest -Pandroid.testInstrumentationRunnerArguments.class={class}";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Unit,
    Instrumented,
}

/// Whether a file (path relative to the project) holds tests, and which kind.
pub fn kind(rel: &str) -> Option<Kind> {
    let path = Path::new(rel);
    if !matches!(path.extension().and_then(|e| e.to_str()), Some("kt" | "java")) {
        return None;
    }
    let dirs: Vec<&str> = rel.split('/').collect();
    let source_set = dirs.iter().position(|d| *d == "src").and_then(|i| dirs.get(i + 1)).copied().unwrap_or("");
    if source_set.starts_with("androidTest") {
        return Some(Kind::Instrumented);
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let named = stem.ends_with("Test") || stem.ends_with("Tests");
    (source_set.starts_with("test") || named).then_some(Kind::Unit)
}

/// The directory of the module a file belongs to, relative to the project:
/// the nearest one above it with a build file.
pub fn module_dir(root: &Path, file: &Path) -> PathBuf {
    file.ancestors()
        .skip(1)
        .take_while(|d| d.starts_with(root))
        .find(|d| ["build.gradle.kts", "build.gradle", "BUILD.bazel", "BUILD"].iter().any(|f| d.join(f).is_file()))
        .and_then(|d| d.strip_prefix(root).ok())
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

/// The Gradle build a file belongs to: the nearest directory above it, inside
/// the project, with a settings file. Projects that keep their Gradle build
/// in a subfolder (beside Bazel or iOS code, say) have `gradlew` there and
/// name modules from there. The project folder itself when there is none.
pub fn gradle_root(root: &Path, file: &Path) -> PathBuf {
    file.ancestors()
        .skip(1)
        .take_while(|d| d.starts_with(root))
        .find(|d| ["settings.gradle.kts", "settings.gradle"].iter().any(|f| d.join(f).is_file()))
        .unwrap_or(root)
        .to_path_buf()
}

/// Folders in the project, a few levels down, that are Gradle builds of their
/// own: they have both `gradlew` and a settings file.
pub fn gradle_builds(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let is_build = dir.join("gradlew").is_file()
            && ["settings.gradle.kts", "settings.gradle"].iter().any(|f| dir.join(f).is_file());
        if is_build {
            out.push(dir.to_path_buf());
        }
        if depth == 0 {
            return;
        }
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let skip = name.starts_with('.')
                || name.starts_with("bazel-")
                || ["build", "node_modules", "target", "Pods"].contains(&name.as_str());
            if !skip && entry.file_type().is_ok_and(|t| t.is_dir()) {
                walk(&entry.path(), depth - 1, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, 4, &mut out);
    out.sort();
    out
}

/// Where to run Gradle tasks such as `:app:installDebug` from. The project
/// folder when it has `gradlew`. Otherwise, of the Gradle builds inside it:
/// the one that has the task's module, else the one the open file belongs to,
/// else the only one. `Err` lists the builds when none of those settles it.
pub fn gradle_build_for(root: &Path, open_file: Option<&Path>, tasks: &str) -> Result<PathBuf, Vec<PathBuf>> {
    if root.join("gradlew").is_file() {
        return Ok(root.to_path_buf());
    }
    let builds = gradle_builds(root);
    let module = tasks.split_whitespace().find_map(|t| t.strip_prefix(':')).and_then(|t| t.split(':').next());
    if let Some(module) = module.filter(|m| !m.is_empty()) {
        let mut with_module = builds.iter().filter(|b| b.join(module).is_dir());
        if let (Some(only), None) = (with_module.next(), with_module.next()) {
            return Ok(only.clone());
        }
    }
    if let Some(own) = open_file.map(|f| gradle_root(root, f)).filter(|own| builds.contains(own)) {
        return Ok(own);
    }
    match builds.as_slice() {
        [only] => Ok(only.clone()),
        _ => Err(builds),
    }
}

/// The class the file declares, with its package.
pub fn class_name(file: &Path, text: &str) -> String {
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    let package =
        text.lines().find_map(|l| l.trim().strip_prefix("package ")).map(|p| p.trim().trim_end_matches(';').trim());
    match package {
        Some(p) if !p.is_empty() => format!("{p}.{stem}"),
        _ => stem.to_string(),
    }
}

/// Fills in a command template for a test file. Placeholders: `{module}`
/// (Gradle path such as `:feature:login`), `{test}` (the unit test task of
/// that module), `{class}`, `{dir}` (module directory) and `{file}`. The
/// module is named from its Gradle build ([`gradle_root`]); `{dir}` and
/// `{file}` are from the project folder.
pub fn command(template: &str, root: &Path, file: &Path, text: &str) -> String {
    let dir = module_dir(root, file);
    let dir_text = dir.to_string_lossy().replace('\\', "/");
    let gradle = gradle_root(root, file);
    let in_gradle = root.join(&dir).strip_prefix(&gradle).map(Path::to_path_buf).unwrap_or_else(|_| dir.clone());
    let in_gradle = in_gradle.to_string_lossy().replace('\\', "/");
    let module = if in_gradle.is_empty() { String::new() } else { format!(":{}", in_gradle.replace('/', ":")) };
    // Android modules have a test task per build variant; plain JVM ones just `test`.
    let android = ["build.gradle.kts", "build.gradle"]
        .iter()
        .filter_map(|f| std::fs::read_to_string(root.join(&dir).join(f)).ok())
        .any(|build| build.contains("android"));
    let rel = file.strip_prefix(root).unwrap_or(file).to_string_lossy().replace('\\', "/");
    template
        .replace("{module}", &module)
        .replace("{test}", if android { "testDebugUnitTest" } else { "test" })
        .replace("{class}", &class_name(file, text))
        .replace("{dir}", &dir_text)
        .replace("{file}", &rel)
}

/// One test from a JUnit report.
#[derive(Debug, PartialEq)]
pub struct Case {
    pub name: String,
    pub seconds: String,
    /// `None` when it passed.
    pub failure: Option<String>,
    pub skipped: bool,
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    let end = start + tag[start..].find('"')?;
    Some(
        tag[start..end]
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&#10;", " ")
            .replace("&amp;", "&"),
    )
}

/// The tests of `class` in a JUnit XML report.
pub fn parse_report(xml: &str, class: &str) -> Vec<Case> {
    let mut cases = Vec::new();
    let mut rest = xml;
    while let Some(at) = rest.find("<testcase ") {
        rest = &rest[at..];
        let Some(tag_end) = rest.find('>') else { break };
        let tag = &rest[..tag_end];
        let body = if tag.ends_with('/') {
            ""
        } else {
            let end = rest.find("</testcase>").unwrap_or(rest.len());
            &rest[tag_end..end]
        };
        if attr(tag, "classname").is_none_or(|c| c == class) {
            let failure = ["<failure", "<error"].iter().find_map(|open| {
                let from = body.find(open)?;
                let failure_tag = &body[from..from + body[from..].find('>')?];
                Some(attr(failure_tag, "message").or_else(|| attr(failure_tag, "type")).unwrap_or_default())
            });
            cases.push(Case {
                name: attr(tag, "name").unwrap_or_default(),
                seconds: attr(tag, "time").unwrap_or_default(),
                failure,
                skipped: body.contains("<skipped"),
            });
        }
        rest = &rest[tag_end..];
    }
    cases
}

/// Lines summing up the last run of `class`, read from the reports the build
/// leaves under the module's `build` directory. Empty when there are none.
pub fn report(module: &Path, class: &str, since: std::time::SystemTime) -> Vec<String> {
    fn reports(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() && depth > 0 {
                reports(&path, depth - 1, out);
            } else if path.extension().is_some_and(|e| e == "xml") {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    reports(&module.join("build/test-results"), 3, &mut files);
    reports(&module.join("build/outputs/androidTest-results"), 4, &mut files);
    let own = format!("TEST-{class}.xml");
    let mut cases = Vec::new();
    for file in files {
        let fresh = std::fs::metadata(&file).and_then(|m| m.modified()).is_ok_and(|t| t >= since);
        if fresh || file.file_name().is_some_and(|n| n.to_string_lossy() == own) {
            if let Ok(xml) = std::fs::read_to_string(&file) {
                cases.extend(parse_report(&xml, class));
            }
        }
    }
    if cases.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![String::new(), class.to_string()];
    for case in &cases {
        lines.push(match (&case.failure, case.skipped) {
            (Some(why), _) => format!("✗ {}  —  {why}", case.name),
            (None, true) => format!("- {}  (skipped)", case.name),
            (None, false) => format!("✓ {}  ({}s)", case.name, case.seconds),
        });
    }
    let failed = cases.iter().filter(|c| c.failure.is_some()).count();
    let skipped = cases.iter().filter(|c| c.failure.is_none() && c.skipped).count();
    let mut total = format!("{} tests: {} passed, {failed} failed", cases.len(), cases.len() - failed - skipped);
    if skipped > 0 {
        total.push_str(&format!(", {skipped} skipped"));
    }
    lines.push(total);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind("app/src/test/java/a/FooTest.kt"), Some(Kind::Unit));
        assert_eq!(kind("app/src/testDebug/java/a/Helpers.kt"), Some(Kind::Unit));
        assert_eq!(kind("app/src/androidTest/java/a/FooTest.kt"), Some(Kind::Instrumented));
        assert_eq!(kind("lib/src/main/java/a/Foo.kt"), None);
        assert_eq!(kind("lib/src/main/java/a/Latest.kt"), None);
        assert_eq!(kind("app/src/test/resources/data.json"), None);
    }

    #[test]
    fn reports() {
        let xml = r#"<testsuite name="a.FooTest" tests="3">
  <testcase name="adds &amp; subtracts" classname="a.FooTest" time="0.012"/>
  <testcase name="fails" classname="a.FooTest" time="0.003">
    <failure message="expected:&lt;1&gt; but was:&lt;2&gt;" type="java.lang.AssertionError">trace</failure>
  </testcase>
  <testcase name="other class" classname="a.BarTest" time="0.1"/>
</testsuite>"#;
        let cases = parse_report(xml, "a.FooTest");
        assert_eq!(cases.len(), 2);
        assert_eq!(cases[0].name, "adds & subtracts");
        assert_eq!(cases[0].failure, None);
        assert_eq!(cases[1].failure.as_deref(), Some("expected:<1> but was:<2>"));
    }

    #[test]
    fn commands() {
        let root = std::env::temp_dir().join(format!("lightdroid-testrun-{}", std::process::id()));
        let src = root.join("feature/login/src/test/java/a/b");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(root.join("feature/login/build.gradle.kts"), "plugins { id(\"com.android.library\") }").unwrap();
        let file = src.join("LoginTest.kt");
        let text = "package a.b\n\nclass LoginTest";
        assert_eq!(
            command(UNIT, &root, &file, text),
            "./gradlew :feature:login:testDebugUnitTest --tests a.b.LoginTest"
        );
        assert_eq!(command("bazel test //{dir}:all", &root, &file, text), "bazel test //feature/login:all");
        std::fs::write(root.join("feature/login/build.gradle.kts"), "plugins { kotlin(\"jvm\") }").unwrap();
        assert_eq!(command(UNIT, &root, &file, text), "./gradlew :feature:login:test --tests a.b.LoginTest");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn gradle_build_in_a_subfolder() {
        let root = std::env::temp_dir().join(format!("lightdroid-gradle-root-{}", std::process::id()));
        let module = root.join("platform/jvm/capture");
        let file = module.join("src/test/kotlin/a/b/FooTest.kt");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(root.join("platform/jvm/settings.gradle.kts"), "").unwrap();
        std::fs::write(module.join("build.gradle.kts"), "android {}").unwrap();
        assert_eq!(gradle_root(&root, &file), root.join("platform/jvm"));
        assert_eq!(
            command(UNIT, &root, &file, "package a.b\n"),
            "./gradlew :capture:testDebugUnitTest --tests a.b.FooTest"
        );
        // Without a settings file the project folder is the Gradle build.
        std::fs::remove_file(root.join("platform/jvm/settings.gradle.kts")).unwrap();
        assert_eq!(gradle_root(&root, &file), root);
        assert_eq!(
            command(UNIT, &root, &file, "package a.b\n"),
            "./gradlew :platform:jvm:capture:testDebugUnitTest --tests a.b.FooTest"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn install_finds_the_gradle_build() {
        let root = std::env::temp_dir().join(format!("lightdroid-gradle-builds-{}", std::process::id()));
        for build in ["gradle", "platform/jvm"] {
            std::fs::create_dir_all(root.join(build)).unwrap();
            std::fs::write(root.join(build).join("gradlew"), "").unwrap();
            std::fs::write(root.join(build).join("settings.gradle.kts"), "").unwrap();
        }
        std::fs::create_dir_all(root.join("platform/jvm/test-app/src")).unwrap();
        std::fs::create_dir_all(root.join("build/x")).unwrap();
        std::fs::write(root.join("build/x/gradlew"), "").unwrap();
        std::fs::write(root.join("build/x/settings.gradle"), "").unwrap();
        let (a, b) = (root.join("gradle"), root.join("platform/jvm"));
        assert_eq!(gradle_builds(&root), [a.clone(), b.clone()]);
        // By the task's module, then by the open file, else it cannot tell.
        assert_eq!(gradle_build_for(&root, None, ":test-app:installDebug"), Ok(b.clone()));
        let file = root.join("platform/jvm/test-app/src/Foo.kt");
        assert_eq!(gradle_build_for(&root, Some(&file), ":app:installDebug"), Ok(b.clone()));
        assert_eq!(gradle_build_for(&root, None, ":app:installDebug"), Err(vec![a, b]));
        // A project with gradlew at the top is used as it is.
        std::fs::write(root.join("gradlew"), "").unwrap();
        assert_eq!(gradle_build_for(&root, None, ":app:installDebug"), Ok(root.clone()));
        std::fs::remove_dir_all(&root).unwrap();
    }
}

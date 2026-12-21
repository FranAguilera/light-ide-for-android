//! Works out the command that runs the tests of the open file. The command is
//! a template the user can change, so the same button serves Gradle, Bazel or
//! anything else.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// Whether tests are run from the editor at all: a setting.
pub static ENABLED: AtomicBool = AtomicBool::new(true);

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

/// The test source set a folder is in, or is: `src/test…` or
/// `src/androidTest…`, at any depth. With it, the package the folder stands
/// for, empty for the source set itself and its `kotlin` or `java` folder.
pub fn folder(path: &Path) -> Option<(Kind, String)> {
    let parts: Vec<String> = path.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    // The last one: a project can itself be kept in a folder called `src`.
    let set = (1..parts.len())
        .rev()
        .find(|i| parts[i - 1] == "src" && (parts[*i].starts_with("test") || parts[*i].starts_with("androidTest")))?;
    let kind = if parts[set].starts_with("androidTest") { Kind::Instrumented } else { Kind::Unit };
    let package = parts.get(set + 2..).unwrap_or_default().join(".");
    Some((kind, package))
}

/// The folders of tests around a test file, for running more than the file:
/// its package's, then its source set's, which is every test of the module.
/// Each comes with what the menu calls it.
pub fn wider(root: &Path, file: &Path) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    let Some(dir) = file.parent() else { return found };
    match folder(dir) {
        Some((_, package)) if !package.is_empty() => {
            found.push((format!("Tests in Package {package}"), dir.to_path_buf()));
        }
        Some(_) => {}
        None => return found,
    }
    let set = dir.ancestors().find(|d| d.parent().and_then(Path::file_name).is_some_and(|name| name == "src"));
    if let Some(set) = set {
        let module = module_dir(root, file).to_string_lossy().replace('/', ":");
        let what = if module.is_empty() { "the Project".to_string() } else { format!("Module :{module}") };
        found.push((format!("All Tests in {what}"), set.to_path_buf()));
    }
    found
}

/// What the tree's menu calls running the tests of a row, when it holds any.
pub fn run_label(path: &Path, is_dir: bool) -> Option<String> {
    let name = path.file_name()?.to_string_lossy();
    if is_dir {
        folder(path).map(|_| format!("Run 'Tests in '{name}''"))
    } else {
        let stem = path.file_stem()?.to_string_lossy();
        let code = matches!(path.extension().and_then(|e| e.to_str()), Some("kt" | "java"));
        let named = kind(&name).is_some();
        (code && (named || path.parent().and_then(folder).is_some())).then(|| format!("Run '{stem}'"))
    }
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
    // Only the name: a `;` or a comment after it is not part of it, and
    // nothing else on the line gets to be a word of the command.
    let package = text.lines().find_map(|l| l.trim().strip_prefix("package ")).map(|p| {
        let p = p.trim_start();
        &p[..p.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.')).unwrap_or(p.len())]
    });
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
    fill(template, root, file, &class_name(file, text))
}

/// The command that runs every test under a folder of a test source set,
/// with what it asks for in place of a class: `package.*`, or `*` for the
/// whole source set. Nothing when the folder holds no tests, or when the
/// template names no class, so there is nowhere to say which tests.
pub fn folder_command(template: &str, root: &Path, dir: &Path) -> Option<(String, String)> {
    let (_, package) = folder(dir)?;
    if !template.contains("{class}") {
        return None;
    }
    let tests = if package.is_empty() { "*".to_string() } else { format!("{package}.*") };
    // On a device the runner takes a package under another name, and
    // nothing at all for every test.
    const ON_DEVICE: &str = "RunnerArguments.class={class}";
    let line = if !template.contains(ON_DEVICE) {
        fill(template, root, dir, &quoted(&tests))
    } else if package.is_empty() {
        let kept: Vec<&str> = template.split(' ').filter(|word| !word.contains(ON_DEVICE)).collect();
        fill(&kept.join(" "), root, dir, "")
    } else {
        fill(&template.replace(ON_DEVICE, "RunnerArguments.package={class}"), root, dir, &quoted(&package))
    };
    Some((line, tests))
}

fn fill(template: &str, root: &Path, file: &Path, class: &str) -> String {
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
        .replace("{module}", &quoted(&module))
        .replace("{test}", if android { "testDebugUnitTest" } else { "test" })
        .replace("{class}", class)
        .replace("{dir}", &quoted(&dir_text))
        .replace("{file}", &quoted(&rel))
}

/// `value` as it goes into a command line: in quotes when it has a space in
/// it, so that [`words`] keeps it in one piece.
fn quoted(value: &str) -> String {
    let plain = !value.contains(|c: char| c.is_whitespace() || c == '"' || c == '\'');
    if plain {
        value.to_string()
    } else if !value.contains('"') {
        format!("\"{value}\"")
    } else if !value.contains('\'') {
        format!("'{value}'")
    } else {
        // Both kinds of quote in one name: nothing here can hold it.
        value.to_string()
    }
}

/// The words of a command line. Spaces part them, except inside single or
/// double quotes, which are taken off. No shell reads the line, so nothing
/// else in it has a meaning.
pub fn words(line: &str) -> Vec<String> {
    let (mut words, mut word, mut open, mut any) = (Vec::new(), String::new(), None, false);
    for c in line.chars() {
        match open {
            Some(quote) if c == quote => open = None,
            Some(_) => word.push(c),
            None if c == '"' || c == '\'' => {
                open = Some(c);
                any = true;
            }
            None if c.is_whitespace() => {
                if any {
                    words.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            None => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    words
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

/// The tests of `class` in a JUnit XML report. A `class` that ends in `*`
/// stands for every class that starts with what is before it, and each test
/// is then named with its class.
pub fn parse_report(xml: &str, class: &str) -> Vec<Case> {
    let many = class.strip_suffix('*');
    let mut cases = Vec::new();
    let mut rest = xml;
    while let Some(at) = rest.find("<testcase ") {
        rest = &rest[at..];
        let Some(tag_end) = rest.find('>') else { break };
        let tag = &rest[..tag_end];
        let body = if tag.ends_with('/') {
            ""
        } else {
            // From the end of the tag: a damaged report can name it earlier.
            let end = rest[tag_end..].find("</testcase>").map_or(rest.len(), |at| tag_end + at);
            &rest[tag_end..end]
        };
        let of = attr(tag, "classname");
        if of.as_ref().is_none_or(|c| many.map_or(c == class, |start| c.starts_with(start))) {
            let failure = ["<failure", "<error"].iter().find_map(|open| {
                let from = body.find(open)?;
                let failure_tag = &body[from..from + body[from..].find('>')?];
                Some(attr(failure_tag, "message").or_else(|| attr(failure_tag, "type")).unwrap_or_default())
            });
            cases.push(Case {
                name: match of.as_deref().filter(|_| many.is_some()).and_then(|c| c.rsplit('.').next()) {
                    Some(short) => format!("{short}.{}", attr(tag, "name").unwrap_or_default()),
                    None => attr(tag, "name").unwrap_or_default(),
                },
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
#[path = "./testrun_test.rs"]
mod testrun_test;

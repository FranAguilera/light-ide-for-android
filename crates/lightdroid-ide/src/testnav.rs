//! Goes from a class to its tests and back, by the names of the files: the
//! tests of `Login` are `LoginTest`, `LoginErrorsTest` and the like. Also
//! works out where a test that does not exist yet belongs, and its text.

use std::collections::HashSet;
use std::path::Path;

/// Line and column, from 1.
type Pos = (u32, u32);

fn is_code(rel: &str) -> bool {
    rel.ends_with(".kt") || rel.ends_with(".java")
}

pub fn stem(rel: &str) -> &str {
    let file = rel.rsplit('/').next().unwrap_or(rel);
    file.split('.').next().unwrap_or(file)
}

/// `main` in `app/src/main/java/…`, empty without a `src` folder.
fn source_set(rel: &str) -> &str {
    let mut dirs = rel.split('/');
    dirs.find(|d| *d == "src").and_then(|_| dirs.next()).unwrap_or("")
}

/// Whether the file is kept with the tests: a test, or what tests share.
fn among_tests(rel: &str) -> bool {
    let set = source_set(rel);
    if set.is_empty() {
        return rel.split('/').any(|d| ["javatests", "test", "tests", "androidTest"].contains(&d));
    }
    set.starts_with("test") || set.contains("Test")
}

/// What a test of this name is for: `Login` for `LoginTest`. `None` for a
/// name that is not a test's.
fn tested(stem: &str) -> Option<&str> {
    let end = ["TestCase", "Tests", "Test", "Spec"].iter().find_map(|end| stem.strip_suffix(end));
    let end = end.or_else(|| stem.strip_suffix("IT").filter(|s| s.ends_with(char::is_lowercase)));
    let start = || stem.strip_prefix("Test").filter(|s| s.starts_with(char::is_uppercase));
    end.filter(|s| !s.is_empty()).or_else(start)
}

pub fn is_test(rel: &str) -> bool {
    let set = source_set(rel);
    let app = set == "main" || set.ends_with("Main");
    is_code(rel) && !app && tested(stem(rel)).is_some()
}

fn is_source(rel: &str) -> bool {
    is_code(rel) && !among_tests(rel) && !is_test(rel)
}

/// `LoginErrors`, then `Login`: a name with fewer and fewer of its words.
fn shorter(name: &str) -> impl Iterator<Item = &str> {
    let cuts = name.char_indices().skip(1).filter(|(_, c)| c.is_uppercase() || *c == '_').map(|(i, _)| i);
    let mut ends: Vec<usize> = cuts.collect();
    ends.push(name.len());
    ends.into_iter().rev().map(move |end| &name[..end])
}

/// The folders of the package a file is in, below its source folder.
fn package_dir(rel: &str) -> &str {
    let dir = rel.rsplit_once('/').map_or("", |(dir, _)| dir);
    let below = ["java/", "kotlin/", "javatests/"].iter().filter_map(|root| {
        let at = if dir.starts_with(root) { Some(0) } else { dir.rfind(&format!("/{root}")).map(|i| i + 1) };
        at.map(|i| i + root.len())
    });
    below.max().map_or(dir, |i| &dir[i..])
}

/// How near two files are: the same package counts most, then the module.
fn closeness(a: &str, b: &str) -> u8 {
    let module = crate::android::module_dir;
    2 * u8::from(package_dir(a) == package_dir(b)) + u8::from(module(a) == module(b))
}

/// The types a file declares outside any other, with their lines.
pub fn types(text: &str) -> Vec<(u32, String)> {
    let mut found = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if !line.starts_with(|c: char| c.is_alphabetic() || c == '@') {
            continue;
        }
        let mut words = line.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '@')).filter(|w| !w.is_empty());
        let before = |w: &str| {
            const MODIFIERS: &str = " public internal private protected abstract final open sealed data inline value \
                                     annotation enum fun static expect actual strictfp ";
            w.starts_with('@') || MODIFIERS.contains(&format!(" {w} "))
        };
        let Some(word) = words.find(|w| !before(w)) else { continue };
        // Java writes `enum Name`, which reads as the name itself here.
        let name = match word {
            "class" | "interface" | "object" | "record" => words.next(),
            _ if line.contains(&format!("enum {word}")) => Some(word),
            _ => None,
        };
        if let Some(name) = name {
            found.push((i as u32 + 1, name.to_string()));
        }
    }
    found
}

/// The class to test with the cursor on `line`: the last one declared by
/// then, or the one the file is named after.
pub fn class_at(rel: &str, text: &str, line: u32) -> String {
    let types = types(text);
    let above = types.iter().rev().find(|(at, _)| *at <= line).map(|(_, name)| name.as_str());
    let named = types.iter().any(|(_, name)| name == stem(rel));
    let first = types.first().map(|(_, name)| name.as_str()).filter(|_| !named);
    above.or(first).unwrap_or(stem(rel)).to_string()
}

/// The tests of the file `rel`, which declares the types `names`, the
/// likeliest first. `declared` says whether the project has a type of that
/// name: `LoginFormTest` is not a test of `Login` where there is a `LoginForm`.
pub fn tests_of<'a>(
    files: &'a [String],
    rel: &str,
    names: &[String],
    declared: impl Fn(&str) -> bool,
) -> Vec<&'a String> {
    let own = stem(rel);
    let ours = |name: &str| name == own || names.iter().any(|n| n == name);
    let mut sources: HashSet<&str> = HashSet::new();
    let mut namesakes: Vec<&String> = Vec::new();
    for file in files.iter().filter(|f| is_source(f)) {
        sources.insert(stem(file));
        if stem(file) == own && file != rel {
            namesakes.push(file);
        }
    }
    let mut found: Vec<(bool, u8, bool, &String)> = Vec::new();
    for file in files.iter().filter(|f| *f != rel && is_test(f)) {
        let Some(name) = tested(stem(file)) else { continue };
        if !name.starts_with(own) && !names.iter().any(|n| name.starts_with(n.as_str())) {
            continue;
        }
        let whose = shorter(name).find(|n| ours(n) || sources.contains(n) || declared(n));
        let near = closeness(file, rel);
        let is_ours = whose.is_some_and(|whose| {
            if whose == own {
                // Another module can have a class of the same name.
                namesakes.iter().all(|other| closeness(file, other) <= near)
            } else {
                ours(whose) && !sources.contains(whose)
            }
        });
        if is_ours {
            found.push((whose != Some(name), 3 - near, source_set(file).starts_with("androidTest"), file));
        }
    }
    found.sort();
    found.into_iter().map(|(_, _, _, file)| file).collect()
}

/// What the test `rel` is for: the file of that name, or the place in
/// another file that `declared` knows. More than one when several modules
/// have it and none is nearer.
pub fn classes_of(
    files: &[String],
    rel: &str,
    declared: impl Fn(&str) -> Vec<(String, Pos)>,
) -> Vec<(String, Option<Pos>)> {
    let Some(name) = tested(stem(rel)) else { return Vec::new() };
    let nearest = |found: Vec<(String, Option<Pos>)>| {
        let best = found.iter().map(|(file, _)| closeness(file, rel)).max();
        found.into_iter().filter(|(file, _)| Some(closeness(file, rel)) == best).collect::<Vec<_>>()
    };
    for name in shorter(name) {
        let named = files.iter().filter(|f| stem(f) == name && is_source(f)).map(|f| (f.clone(), None)).collect();
        let named = nearest(named);
        if !named.is_empty() {
            return named;
        }
        let inside = declared(name).into_iter().filter(|(file, _)| is_source(file)).map(|(f, pos)| (f, Some(pos)));
        let inside = nearest(inside.collect());
        if !inside.is_empty() {
            return inside;
        }
    }
    Vec::new()
}

/// A folder a new test can go in.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub dir: String,
    pub on_device: bool,
}

/// Where a test of the file `rel` belongs: beside its kind of source set, in
/// the same package. The first is for tests that run on the computer.
pub fn places(root: &Path, rel: &str) -> Vec<Place> {
    let dir = rel.rsplit_once('/').map_or("", |(dir, _)| dir);
    let parts: Vec<&str> = dir.split('/').collect();
    let place = |dir: String, on_device| Place { dir, on_device };
    let Some(src) = parts.iter().position(|d| *d == "src").filter(|i| i + 1 < parts.len()) else {
        // Bazel's usual layout: `java/com/…` beside `javatests/com/…`.
        let Some(java) = parts.iter().position(|d| *d == "java") else { return vec![place(dir.to_string(), false)] };
        let mut parts = parts;
        parts[java] = "javatests";
        return vec![place(parts.join("/"), false)];
    };
    let set = parts[src + 1];
    // Multiplatform: `commonMain` is tested by `commonTest`.
    let platform = set.strip_suffix("Main");
    let (unit, device) = match platform {
        Some("android") => ("androidUnitTest".to_string(), Some("androidInstrumentedTest")),
        Some(platform) => (format!("{platform}Test"), None),
        None => ("test".to_string(), Some("androidTest")),
    };
    let module = root.join(parts[..src].join("/"));
    let in_set = |set: &str| {
        let base = parts[..=src].iter().chain([&set]).copied().collect::<Vec<_>>().join("/");
        let mut rest: Vec<&str> = parts[src + 2..].to_vec();
        if let Some(language) = rest.first_mut().filter(|l| ["java", "kotlin"].contains(l)) {
            // Tests can be kept under `kotlin` and the code under `java`.
            let has = |l: &str| root.join(&base).join(l).is_dir();
            if !has(language) {
                *language = ["kotlin", "java"].into_iter().find(|l| has(l)).unwrap_or(language);
            }
        }
        [&[base.as_str()], rest.as_slice()].concat().join("/")
    };
    let mut found = vec![place(in_set(&unit), false)];
    let is_android = || {
        module.join("src/androidTest").is_dir()
            || module.join("src/main/AndroidManifest.xml").is_file()
            || ["build.gradle.kts", "build.gradle"]
                .iter()
                .any(|f| std::fs::read_to_string(module.join(f)).is_ok_and(|text| text.contains("android")))
    };
    if let Some(device) = device.filter(|_| is_android()) {
        found.push(place(in_set(device), true));
    }
    found
}

/// The `Test` annotation the tests nearest to `dir` use.
pub fn annotation(root: &Path, files: &[String], dir: &str, java: bool) -> &'static str {
    const KNOWN: [&str; 3] = ["org.junit.jupiter.api.Test", "kotlin.test.Test", "org.junit.Test"];
    let at = format!("{dir}/A.kt");
    let mut tests: Vec<(bool, u8, &String)> = files
        .iter()
        .filter(|f| is_test(f))
        .map(|f| (source_set(f) != source_set(&at), 3 - closeness(f, &at), f))
        .collect();
    // The same module first, whatever the package.
    tests.sort_by_key(|(other_set, far, _)| (*far % 2, *other_set, *far));
    for (_, _, file) in tests.into_iter().take(12) {
        let text = std::fs::read_to_string(root.join(file)).unwrap_or_default();
        let used = KNOWN.into_iter().find(|name| {
            let import = format!("import {name}");
            text.lines().any(|l| l.trim_end().trim_end_matches(';') == import) && !(java && name.starts_with("kotlin"))
        });
        if let Some(used) = used {
            return used;
        }
    }
    if source_set(&at) == "commonTest" {
        "kotlin.test.Test"
    } else {
        "org.junit.Test"
    }
}

/// The text of a new test class, and where its first test is named. The test
/// fails until it is written, so that it is not taken for one that passes.
pub fn template(name: &str, package: &str, annotation: &str, on_device: bool, java: bool) -> (String, Pos) {
    let end = if java { ";" } else { "" };
    let mut text = String::new();
    if !package.is_empty() {
        text += &format!("package {package}{end}\n\n");
    }
    let runner = on_device && annotation == "org.junit.Test";
    if runner {
        text += &format!("import androidx.test.ext.junit.runners.AndroidJUnit4{end}\n");
    }
    text += &format!("import {annotation}{end}\n");
    if runner {
        text += &format!("import org.junit.runner.RunWith{end}\n");
    }
    text.push('\n');
    if runner {
        text += if java { "@RunWith(AndroidJUnit4.class)\n" } else { "@RunWith(AndroidJUnit4::class)\n" };
    }
    let (class, test) = if java {
        let test =
            "public void works() {\n        throw new UnsupportedOperationException(\"Write this test\");\n    }";
        (format!("public class {name}"), test)
    } else {
        (format!("class {name}"), "fun works() {\n        TODO(\"Write this test\")\n    }")
    };
    text += &format!("{class} {{\n\n    @Test\n    ");
    let line = text.lines().count() as u32;
    let col = 5 + test.find("works").unwrap_or(0) as u32;
    text += &format!("{test}\n}}\n");
    (text, (line, col))
}

#[cfg(test)]
#[path = "./testnav_test.rs"]
mod testnav_test;

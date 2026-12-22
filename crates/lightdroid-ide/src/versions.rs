//! The versions of the libraries in `library` a project uses, and the
//! Android API levels it compiles against and runs on, read from its build
//! files. For Gradle: the version catalogs in `gradle/`, and the build and
//! settings scripts at the top and one folder down. For Bazel: MODULE.bazel,
//! WORKSPACE, the .bzl files and BUILD files at the top and one folder down,
//! and the maven_install lock files. Android manifests there too. Neither
//! Gradle nor Bazel is asked, so a version set some other way (a convention
//! plugin, a constraint, a macro) is not found; the settings can name one
//! instead.

use crate::library::{version_key, Pack};
use std::collections::HashMap;
use std::path::Path;

/// A larger file is not read.
const LARGEST: u64 = 1_000_000;

/// A larger lock file is not read: they list every artifact.
const LARGEST_LOCK: u64 = 32_000_000;

/// The family of libraries a Gradle coordinate or plugin id is part of.
fn family_of(group: &str, artifact: &str) -> Option<&'static str> {
    let compose = ["runtime", "ui", "foundation", "animation", "material"];
    Some(match group {
        "org.jetbrains.kotlinx" if artifact.starts_with("kotlinx-coroutines") => "coroutines",
        "org.jetbrains.kotlinx" => return None,
        _ if group == "org.jetbrains.kotlin" || group.starts_with("org.jetbrains.kotlin.") => "kotlin",
        "androidx.compose.material3" if matches!(artifact, "material3" | "material3-android") => "material3",
        _ if group.strip_prefix("androidx.compose.").is_some_and(|g| compose.contains(&g)) => "compose",
        "androidx.lifecycle" => "lifecycle",
        "androidx.activity" => "activity",
        "androidx.core" if matches!(artifact, "core" | "core-ktx") => "core",
        _ => return None,
    })
}

/// The first quoted text in `s`, in single or double quotes.
fn quoted(s: &str) -> Option<&str> {
    let start = s.find(['"', '\''])?;
    let quote = s[start..].chars().next()?;
    let rest = &s[start + 1..];
    Some(&rest[..rest.find(quote)?])
}

/// The quoted value of `key = "…"` or `key "…"` in a line.
fn value_of<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = line[from..].find(key) {
        let at = from + i;
        from = at + key.len();
        let before = line[..at].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '.' || c == '_') {
            continue;
        }
        let rest = line[from..].trim_start();
        let rest = rest.strip_prefix('=').unwrap_or(rest).trim_start();
        if rest.starts_with(['"', '\'']) {
            return quoted(rest);
        }
    }
    None
}

/// A version as written, or the value of the name it refers to.
fn resolve(version: &str, names: &HashMap<String, String>) -> Option<String> {
    let name = version.trim_start_matches('$').trim_start_matches('{').trim_end_matches('}');
    let version = if version.starts_with('$') { names.get(name)?.as_str() } else { version };
    version.starts_with(|c: char| c.is_ascii_digit()).then(|| version.to_string())
}

/// The family and version of each library or plugin a line names.
fn coordinates(line: &str, names: &HashMap<String, String>) -> Vec<(&'static str, String)> {
    let mut found = Vec::new();
    let mut add = |group: &str, artifact: &str, version: Option<String>| {
        if let Some(version) = version {
            if group == "androidx.compose" && artifact == "compose-bom" {
                found.push(("bom", version));
            } else if let Some(family) = family_of(group, artifact) {
                found.push((family, version));
            }
        }
    };
    let catalog_version = || {
        value_of(line, "version.ref")
            .and_then(|k| names.get(k).cloned())
            .or_else(|| value_of(line, "version").map(str::to_string))
    };
    if let Some(module) = value_of(line, "module") {
        let (group, artifact) = module.split_once(':').unwrap_or((module, ""));
        add(group, artifact, catalog_version().and_then(|v| resolve(&v, names)));
    } else if let (Some(group), Some(artifact)) = (value_of(line, "group"), value_of(line, "name")) {
        add(group, artifact, catalog_version().and_then(|v| resolve(&v, names)));
    }
    // A plugin: `id = "…"` in a catalog, `id("…") version "…"` in a script.
    let id = value_of(line, "id").or_else(|| line.split_once("id(").and_then(|(_, rest)| quoted(rest)));
    if let Some(id) = id.filter(|id| id.starts_with("org.jetbrains.kotlin")) {
        add(id, "", catalog_version().and_then(|v| resolve(&v, names)));
    }
    if let Some((_, rest)) = line.split_once("kotlin(") {
        let version = rest.split_once(" version ").and_then(|(_, v)| quoted(v));
        add("org.jetbrains.kotlin", "", version.and_then(|v| resolve(v, names)));
    }
    // "group:artifact:version", anywhere, and Bazel's
    // "group:artifact:packaging:version" and "…:packaging:classifier:version".
    let mut rest = line;
    while let Some(text) = quoted(rest) {
        let Some(after) = rest.find(text).map(|i| i + text.len() + 1) else { break };
        let tail = rest.get(after..).unwrap_or("");
        let parts: Vec<&str> = text.split(':').collect();
        if let (&[group, artifact, ..], Some(version)) = (&parts[..], parts.get(2..).and_then(|p| p.last())) {
            if parts.len() <= 5 && !group.contains([' ', '/']) {
                let version = match *version {
                    "" | "%s" | "{}" => formatted(tail, names),
                    v => resolve(v, names),
                };
                add(group, artifact, version);
            }
        }
        rest = tail;
    }
    found
}

/// The version a Starlark string ending in its place gets from what follows
/// it: `"…:%s" % V`, `"…:" + V` or `"…:{}".format(V)`, with `V = "1.2.3"`.
fn formatted(tail: &str, names: &HashMap<String, String>) -> Option<String> {
    let tail = tail.trim_start();
    let tail = ["%", "+", ".format("].iter().find_map(|op| tail.strip_prefix(op))?.trim_start();
    let name: String = tail.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    resolve(names.get(&name)?, names)
}

/// The version a maven_install lock file gives an artifact: its key
/// `"group:artifact": {` and then, on that line or a later one, its
/// `"version": "1.2.3"`.
fn locked(line: &str, open: &mut Option<(String, String)>) -> Option<(String, String, String)> {
    let trimmed = line.trim_start();
    if let Some(key) = quoted(trimmed).filter(|_| trimmed.starts_with('"')) {
        let after = trimmed[key.len() + 2..].trim_start();
        if let (Some((group, artifact)), true) = (key.split_once(':'), after.starts_with(": {")) {
            if !artifact.contains(':') {
                *open = Some((group.to_string(), artifact.to_string()));
            }
        }
    }
    let version = value_after(line, "\"version\"")?;
    let (group, artifact) = open.take()?;
    Some((group, artifact, version.to_string()))
}

/// The quoted value after `key:` in a line of JSON.
fn value_after<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = line[line.find(key)? + key.len()..].trim_start().strip_prefix(':')?;
    quoted(rest)
}

/// What `detect` names the project's minSdk by, beside the families.
pub const MIN_SDK: &str = "android-min";

/// The API level a line's `key` (`compileSdk` or `minSdk`) names:
/// `compileSdk = 36`, `minSdkVersion 24`, `compileSdk { version =
/// release(36) }`, or a catalog version `libs.versions.minSdk.get().toInt()`.
/// Bazel's `min_sdk_version = 24`, `api_level = 35` and
/// `manifest_values = {"minSdkVersion": "24"}`, and a manifest's
/// `android:minSdkVersion="24"`, read the same way.
fn sdk_level(line: &str, key: &str, names: &HashMap<String, String>) -> Option<String> {
    let at = line.find(key)?;
    if line[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '.') {
        return None;
    }
    let rest = line[at + key.len()..].trim_start_matches("Version");
    if rest.starts_with("Preview") || rest.starts_with("Extension") || rest.starts_with(|c: char| c.is_alphanumeric()) {
        return None;
    }
    let rest = rest.trim_start_matches([' ', '\t', '=', '{', '"', '\'', ':']).trim_start();
    let rest = rest.strip_prefix("version").map_or(rest, |r| r.trim_start_matches([' ', '\t', '=']));
    let rest = rest.strip_prefix("release(").unwrap_or(rest);
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if !digits.is_empty() {
        return Some(digits);
    }
    // A variable: `min_sdk_version = MIN_SDK`, with `MIN_SDK = 24`.
    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    if let Some(level) = names.get(&name).filter(|v| v.chars().all(|c| c.is_ascii_digit())) {
        return Some(level.clone());
    }
    // A catalog's version: `libs.versions.compile.sdk` reads `compile-sdk`.
    let alias = rest.strip_prefix("libs.versions.")?;
    let alias: String = alias.chars().take_while(|c| c.is_alphanumeric() || *c == '.').collect();
    let alias = alias.trim_end_matches(".get").trim_end_matches('.');
    let same = |key: &str| key.replace(['-', '_'], ".") == alias;
    names.iter().find(|(key, _)| same(key)).map(|(_, v)| v.clone())
}

/// The version of each family that `texts`, a project's Gradle files, name:
/// the newest when several do. A Compose BOM gives Compose's and Material
/// 3's versions where no library names one. The lowest minSdk is there too,
/// as `MIN_SDK`.
pub fn detect(texts: &[&str], pack: &Pack) -> Vec<(&'static str, String)> {
    // `name = "1.2.3"`: a catalog's [versions], or a variable of a script.
    let mut names = HashMap::new();
    for line in texts.iter().flat_map(|t| t.lines()) {
        let line = line.trim().trim_start_matches("val ").trim_start_matches("def ").trim_start_matches("ext.");
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim().trim_matches('"');
            if key.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.')) && !key.is_empty() {
                let bare = value.trim().trim_end_matches(',');
                let level = (!bare.is_empty() && bare.chars().all(|c| c.is_ascii_digit())).then_some(bare);
                if let Some(value) = quoted(value).filter(|v| v.starts_with(|c: char| c.is_ascii_digit())).or(level) {
                    names.insert(key.to_string(), value.to_string());
                }
            }
        }
    }
    let mut newest: HashMap<&'static str, String> = HashMap::new();
    let mut open = None;
    for line in texts.iter().flat_map(|t| t.lines()) {
        let sdk = ["compileSdk", "api_level"].iter().find_map(|key| sdk_level(line, key, &names));
        let sdk = sdk.map(|level| ("android", level));
        let lock = locked(line, &mut open).and_then(|(g, a, v)| {
            let family = if g == "androidx.compose" && a == "compose-bom" { Some("bom") } else { family_of(&g, &a) };
            Some((family?, resolve(&v, &names)?))
        });
        for (family, version) in coordinates(line, &names).into_iter().chain(sdk).chain(lock) {
            let entry = newest.entry(family).or_insert_with(|| version.clone());
            if version_key(&version) > version_key(entry) {
                *entry = version;
            }
        }
        if let Some(level) = ["minSdk", "min_sdk_version"].iter().find_map(|key| sdk_level(line, key, &names)) {
            let entry = newest.entry(MIN_SDK).or_insert_with(|| level.clone());
            if version_key(&level) < version_key(entry) {
                *entry = level;
            }
        }
    }
    if let Some((compose, material3)) = newest.remove("bom").and_then(|bom| pack.bom(&bom)) {
        newest.entry("compose").or_insert_with(|| compose.to_string());
        if !material3.is_empty() {
            newest.entry("material3").or_insert_with(|| material3.to_string());
        }
    }
    let mut found: Vec<(&'static str, String)> = newest.into_iter().collect();
    found.sort();
    found
}

/// The Gradle and Bazel files of the project at `root` that name versions.
pub fn build_files(root: &Path) -> Vec<String> {
    use std::path::PathBuf;
    let top =
        ["settings.gradle", "settings.gradle.kts", "gradle.properties", "MODULE.bazel", "WORKSPACE", "WORKSPACE.bazel"];
    // Also one folder down, and a manifest in a module's src/main.
    let each = ["build.gradle", "build.gradle.kts", "BUILD", "BUILD.bazel", "AndroidManifest.xml"];
    let mut paths: Vec<PathBuf> = top.iter().chain(&each).map(|s| root.join(s)).collect();
    let listed = |dir: &Path, keep: &dyn Fn(&str) -> bool| -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
        entries.flatten().filter(|e| keep(&e.file_name().to_string_lossy())).map(|e| e.path()).collect()
    };
    paths.extend(listed(&root.join("gradle"), &|n| n.ends_with(".versions.toml")));
    paths.extend(listed(root, &|n| n.ends_with(".bzl")));
    let mut locks = listed(root, &|n| n == "maven_install.json" || n.ends_with("_install.json"));
    let others = lightdroid_core::checkout::inner_worktrees(root);
    if let Ok(dir) = std::fs::read_dir(root) {
        let folder = |e: &std::fs::DirEntry| e.file_type().is_ok_and(|t| t.is_dir()) && !others.contains(&e.path());
        for sub in dir.flatten().filter(folder) {
            if !sub.file_name().to_string_lossy().starts_with('.') {
                let sub = sub.path();
                paths.extend(each.iter().map(|s| sub.join(s)));
                paths.push(sub.join("src/main/AndroidManifest.xml"));
                paths.extend(listed(&sub, &|n| n.ends_with(".bzl")));
                locks.extend(listed(&sub, &|n| n == "maven_install.json" || n.ends_with("_install.json")));
            }
        }
    }
    let read = |p: PathBuf, largest: u64| {
        std::fs::metadata(&p)
            .is_ok_and(|m| m.is_file() && m.len() <= largest)
            .then(|| std::fs::read_to_string(&p).ok())?
    };
    let small = paths.into_iter().filter_map(|p| read(p, LARGEST));
    small.chain(locks.into_iter().filter_map(|p| read(p, LARGEST_LOCK))).collect()
}

#[cfg(test)]
#[path = "./versions_test.rs"]
mod versions_test;

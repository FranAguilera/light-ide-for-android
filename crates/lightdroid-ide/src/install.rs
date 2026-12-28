//! What Install should run in a project that has not been told: the task of
//! its app module, with the flavours it is built in, or for Bazel its
//! `android_binary`. Worked out from the build files alone; neither Gradle
//! nor Bazel is run, so a guess can be wrong, and typing over it settles it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Folders are looked into this far down for build files.
const DEEPEST: usize = 6;
/// And no more of them than this, so that nothing holds up a huge repository.
const MOST_FOLDERS: usize = 60_000;
const LARGEST: u64 = 1_000_000;
const MOST_CHOICES: usize = 300;

/// Something Install can run in a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub command: String,
    /// The module, as `:app`, or the package of a Bazel target.
    pub app: String,
    /// `demoDebug`, or the name of the target.
    pub name: String,
    /// Nothing was found that signs it, and Gradle has no task to install
    /// one that is not signed.
    pub unsigned: bool,
}

fn read(path: &Path) -> Option<String> {
    let small = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= LARGEST);
    small.then(|| std::fs::read_to_string(path).ok()).flatten()
}

fn first_file(dir: &Path, names: &[&str]) -> Option<PathBuf> {
    names.iter().map(|name| dir.join(name)).find(|path| path.is_file())
}

const SETTINGS: [&str; 2] = ["settings.gradle.kts", "settings.gradle"];
const BUILD: [&str; 2] = ["build.gradle.kts", "build.gradle"];
const WORKSPACE: [&str; 3] = ["MODULE.bazel", "WORKSPACE.bazel", "WORKSPACE"];

/// The folders of the project that can hold a module, from the top, each
/// with its path in the project.
fn folders(root: &Path, mut each: impl FnMut(&Path, &str)) {
    let mut level = vec![(root.to_path_buf(), String::new())];
    let mut seen = 0;
    for depth in 0..=DEEPEST {
        let mut next = Vec::new();
        for (dir, rel) in level {
            seen += 1;
            if seen > MOST_FOLDERS {
                return;
            }
            each(&dir, &rel);
            let Ok(entries) = std::fs::read_dir(&dir).map(|e| e.flatten()) else { continue };
            if depth == DEEPEST {
                continue;
            }
            for entry in entries {
                let name = entry.file_name().to_string_lossy().to_string();
                // Links are not followed: `bazel-out` and its like are links.
                let skip = name.starts_with('.') || matches!(name.as_str(), "src" | "build" | "out" | "node_modules");
                if !skip && entry.file_type().is_ok_and(|t| t.is_dir()) {
                    let rel = if rel.is_empty() { name } else { format!("{rel}/{name}") };
                    next.push((entry.path(), rel));
                }
            }
        }
        next.sort();
        level = next;
    }
}

/// The text without its comments; what is in strings stays.
fn code(text: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    let mut quote: Option<char> = None;
    while let Some(c) = rest.chars().next() {
        let mut step = c.len_utf8();
        match quote {
            Some(q) => {
                if c == '\\' {
                    step += rest[step..].chars().next().map_or(0, char::len_utf8);
                } else if c == q || c == '\n' {
                    quote = None;
                }
            }
            None if rest.starts_with("//") => {
                rest = &rest[rest.find('\n').unwrap_or(rest.len())..];
                continue;
            }
            None if rest.starts_with("/*") => {
                rest = rest.find("*/").map_or("", |end| &rest[end + 2..]);
                continue;
            }
            None if c == '"' || c == '\'' => quote = Some(c),
            None => {}
        }
        out.push_str(&rest[..step]);
        rest = &rest[step..];
    }
    out
}

/// Whether a build file makes its module an app: the plugin by its id, or a
/// catalogue's or convention's name for it, or an application id.
fn is_app(code: &str) -> bool {
    let applied = code.lines().any(|line| {
        // `com.android.application`, `android-application`, not two words.
        let plain: String = line.to_lowercase().chars().filter(|c| !".-_".contains(*c)).collect();
        plain.contains("androidapplication") && !plain.contains("apply false") && !plain.contains("apply(false)")
    });
    applied || crate::android::gradle_value(code, "applicationId").is_some()
}

/// What is between the braces of the first block called `name`.
fn block<'a>(code: &'a str, name: &str) -> Option<&'a str> {
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
    let mut from = 0;
    while let Some(at) = code[from..].find(name).map(|i| from + i) {
        from = at + name.len();
        let rest = code[from..].trim_start();
        if code[..at].ends_with(word) || !rest.starts_with('{') {
            continue;
        }
        return Some(body(&code[code.len() - rest.len()..]));
    }
    None
}

/// The inside of the braces `text` starts with.
fn body(text: &str) -> &str {
    let (mut depth, mut quote, mut escaped) = (0, None, false);
    for (i, c) in text.char_indices() {
        if let Some(q) = quote {
            if !escaped && (c == q || c == '\n') {
                quote = None;
            }
            escaped = !escaped && c == '\\';
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &text[1..i];
                }
            }
            _ => {}
        }
    }
    text.get(1..).unwrap_or("")
}

struct Flavour {
    name: String,
    dimension: String,
    first_choice: bool,
    /// Its block says what it is signed with, or takes that from another.
    signed: bool,
}

/// The first quoted word of `text`.
fn quoted(text: &str) -> Option<&str> {
    let at = text.find(['"', '\''])?;
    let quote = text[at..].chars().next()?;
    text[at + 1..].split(quote).next().filter(|s| !s.is_empty())
}

fn is_name(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// The flavours written out in a `productFlavors` block.
fn flavours(code: &str) -> Vec<Flavour> {
    entries(code, "productFlavors")
}

/// The build types written out in a `buildTypes` block.
fn build_types(code: &str) -> Vec<Flavour> {
    entries(code, "buildTypes")
}

fn entries(code: &str, of: &str) -> Vec<Flavour> {
    let Some(mut rest) = block(code, of) else { return Vec::new() };
    let mut found: Vec<Flavour> = Vec::new();
    // Each entry: `create("demo") {`, `register("demo") {`, `demo {`, or
    // `create("demo")` with nothing to say about it.
    while let Some(open) = rest.find('{') {
        let inside = body(&rest[open..]);
        let mut heads: Vec<&str> = rest[..open].lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let last = heads.pop().unwrap_or("");
        let named = |head: &str| {
            // `val staging by creating {`
            let head = match head.strip_prefix("val ").and_then(|h| h.split_once(" by ")) {
                Some((name, _)) => name.trim(),
                None => head,
            };
            let made = ["create", "register", "maybeCreate", "getByName", "named"].iter().any(|m| head.contains(m));
            let name = if made { quoted(head).unwrap_or("") } else { head };
            is_name(name).then(|| name.to_string())
        };
        for name in heads.into_iter().filter(|head| head.contains('(')).filter_map(named) {
            found.push(Flavour { name, dimension: String::new(), first_choice: false, signed: false });
        }
        if let Some(name) = named(last) {
            let line = |key: &str| inside.lines().map(str::trim).find(|l| l.starts_with(key));
            found.push(Flavour {
                name,
                dimension: line("dimension").and_then(quoted).unwrap_or("").to_string(),
                signed: inside.contains("signingConfig") || inside.contains("initWith"),
                first_choice: line("isDefault").or_else(|| line("getIsDefault")).is_some_and(|l| l.contains("true")),
            });
        }
        rest = &rest[(open + inside.len() + 2).min(rest.len())..];
    }
    for name in rest.lines().filter(|l| l.contains("create") || l.contains("register")).filter_map(quoted) {
        found.push(Flavour { name: name.to_string(), dimension: String::new(), first_choice: false, signed: false });
    }
    found
}

/// The dimensions in the order the variants' names have them.
fn dimensions(code: &str) -> Vec<String> {
    let Some(at) = code.find("flavorDimensions") else { return Vec::new() };
    let line = code[at..].split(['\n', ';', '{']).next().unwrap_or("");
    let mut parts = line.split(['"', '\'']);
    parts.next();
    parts.step_by(2).filter(|d| is_name(d)).map(str::to_string).collect()
}

/// Every combination of a flavour from each dimension, as `demoFree`. The
/// first is of the ones marked as the default, else the first by name, which
/// is the one Android Studio starts with too.
fn combined(flavours: &[Flavour], dimensions: &[String]) -> Vec<String> {
    let mut by_dimension: BTreeMap<usize, Vec<&Flavour>> = BTreeMap::new();
    for flavour in flavours {
        let at = dimensions.iter().position(|d| *d == flavour.dimension).unwrap_or(0);
        by_dimension.entry(at).or_default().push(flavour);
    }
    let mut out = vec![String::new()];
    for mut all in by_dimension.into_values() {
        all.sort_by_key(|f| (!f.first_choice, f.name.clone()));
        all.dedup_by_key(|f| &f.name);
        let with = |start: &String, f: &Flavour| match start.as_str() {
            "" => f.name.clone(),
            start => format!("{start}{}", capital(&f.name)),
        };
        out = out.iter().flat_map(|start| all.iter().map(move |f| with(start, f))).take(MOST_CHOICES).collect();
    }
    out
}

fn capital(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or(String::new(), |first| first.to_uppercase().collect::<String>() + chars.as_str())
}

fn names_in(dir: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir).map(|e| e.flatten().collect::<Vec<_>>()).unwrap_or_default();
    entries.into_iter().map(|e| e.file_name().to_string_lossy().to_string()).collect()
}

/// The code of the build itself, where conventions shared by modules are:
/// `buildSrc` and the folders the build includes, `build-logic` by habit.
fn shared_build_code(root: &Path) -> Vec<String> {
    let settings = first_file(root, &SETTINGS).and_then(|f| read(&f)).map(|t| code(&t)).unwrap_or_default();
    let included = settings.lines().filter(|l| l.contains("includeBuild")).filter_map(quoted);
    let mut places: Vec<&str> = included.collect();
    places.extend(["buildSrc", "build-logic"]);
    places.sort_unstable();
    places.dedup();
    let mut found = Vec::new();
    for place in places.into_iter().filter(|p| !p.contains("..")) {
        for entry in ignore::WalkBuilder::new(root.join(place)).max_depth(Some(16)).build().flatten().take(5_000) {
            let path = entry.path();
            if path.extension().is_some_and(|e| ["kt", "kts", "gradle", "groovy", "java"].iter().any(|x| e == *x)) {
                found.extend(
                    read(path).filter(|t| t.contains("roductFlavor") || t.contains("buildTypes")).map(|t| code(&t)),
                );
            }
        }
    }
    found
}

/// The flavours an app gets from the build's shared code: those written out
/// there, else the source folders of the project's modules that this code
/// names, as when it makes them from the entries of an enum.
fn shared_flavours(shared: &[String], app: &Path, build_file: &str, modules: &[PathBuf]) -> Vec<Flavour> {
    let shared: Vec<&String> = shared.iter().filter(|code| code.contains("roductFlavor")).collect();
    if shared.is_empty() {
        return Vec::new();
    }
    let written: Vec<Flavour> = shared.iter().flat_map(|code| flavours(code)).collect();
    let mut found = written;
    if found.is_empty() {
        let mut dirs: Vec<String> = modules.iter().flat_map(|m| names_in(&m.join("src"))).collect();
        dirs.sort();
        dirs.dedup();
        let usual = ["main", "test", "androidTest", "testFixtures", "debug", "release", "benchmark", "androidMain"];
        dirs.retain(|d| {
            !usual.contains(&d.as_str())
                && is_name(d)
                && shared.iter().any(|code| code.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == d))
        });
        found.extend(dirs.into_iter().map(|name| Flavour {
            name,
            dimension: String::new(),
            first_choice: false,
            signed: false,
        }));
    }
    // Not every app of the project need have them.
    let own = names_in(&app.join("src"));
    let asks = |line: &str| {
        // Which flavour of another module to use is no flavour of its own.
        let other = line.trim_start().starts_with("import ") || line.contains("missingDimensionStrategy");
        !other && line.to_lowercase().contains("flavor")
    };
    let has = build_file.lines().any(asks)
        || found.iter().any(|f| own.iter().any(|d| *d == f.name || d.ends_with(&capital(&f.name))));
    if has {
        found
    } else {
        Vec::new()
    }
}

/// How good a place is for the app people mean: one called `app` first, then
/// one with that in its name, the shallow before the deep.
fn rank(path: &str) -> (u8, usize, usize, String) {
    let last = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let lower = path.to_lowercase();
    let side = ["sample", "demo", "test", "benchmark", "catalog", "example"].iter().any(|w| lower.contains(w));
    let named = match last.as_str() {
        "app" => 0,
        l if !side && l.contains("app") => 1,
        _ if !side => 2,
        _ => 3,
    };
    (named, path.matches('/').count(), path.len(), path.to_string())
}

fn gradle(root: &Path) -> Vec<Choice> {
    if first_file(root, &SETTINGS).is_none() {
        return Vec::new();
    }
    let mut apps: Vec<(String, PathBuf, String)> = Vec::new();
    let mut modules = Vec::new();
    // Builds of their own inside this one: their tasks are not this one's.
    let mut others: Vec<String> = Vec::new();
    folders(root, |dir, rel| {
        if others.iter().any(|o| rel.starts_with(o.as_str())) {
            return;
        }
        if !rel.is_empty() && first_file(dir, &SETTINGS).is_some() {
            others.push(format!("{rel}/"));
            return;
        }
        let Some(file) = first_file(dir, &BUILD) else { return };
        modules.push(dir.to_path_buf());
        if let Some(text) = read(&file).map(|t| code(&t)).filter(|t| is_app(t)) {
            apps.push((rel.to_string(), dir.to_path_buf(), text));
        }
    });
    if apps.is_empty() {
        return Vec::new();
    }
    apps.sort_by_key(|(rel, ..)| rank(rel));
    let shared = shared_build_code(root);
    let mut out = Vec::new();
    for (rel, dir, text) in apps {
        let mut own = flavours(&text);
        let mut order = dimensions(&text);
        if own.is_empty() {
            own = shared_flavours(&shared, &dir, &text, &modules);
            order = shared.iter().map(|code| dimensions(code)).find(|d| !d.is_empty()).unwrap_or_default();
        }
        let module = if rel.is_empty() { String::new() } else { format!(":{}", rel.replace('/', ":")) };
        let task = if rel.is_empty() { String::new() } else { format!("{module}:") };
        for flavour in combined(&own, &order) {
            for (kind, signed) in kinds(&text, &shared) {
                let name = if flavour.is_empty() { kind.clone() } else { format!("{flavour}{}", capital(&kind)) };
                let command = format!("{task}install{}", capital(&name));
                out.push(Choice { command, app: module.clone(), name, unsigned: !signed });
            }
        }
        if out.len() >= MOST_CHOICES {
            break;
        }
    }
    out.truncate(MOST_CHOICES);
    out
}

/// The build types of an app, and whether each is signed: `debug` first,
/// which always is, and `release`, which every app has too.
fn kinds(build_file: &str, shared: &[String]) -> Vec<(String, bool)> {
    // Signing that is not in a build type goes for all of them.
    let says = |code: &str, name: &str| block(code, name).is_some_and(|b| b.contains("signingConfig"));
    let all = says(build_file, "defaultConfig") || says(build_file, "productFlavors");
    let all = all || shared.iter().any(|code| code.contains("signingConfig"));
    let mut out = vec![("debug".to_string(), true), ("release".to_string(), all)];
    for kind in std::iter::once(build_file).chain(shared.iter().map(String::as_str)).flat_map(build_types) {
        match out.iter_mut().find(|(name, _)| *name == kind.name) {
            Some((_, signed)) => *signed |= kind.signed,
            None => out.push((kind.name, kind.signed || all)),
        }
    }
    out
}

/// The names of the targets made by `android_binary`, or a macro around it
/// that is called something like it.
fn binaries(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let bare: String = text.lines().map(|l| l.split('#').next().unwrap_or("")).collect::<Vec<_>>().join("\n");
    for (at, _) in bare.match_indices("android_binary") {
        let after = bare[at + "android_binary".len()..].trim_start();
        let Some(arguments) = after.strip_prefix('(') else { continue };
        let name = arguments.split(',').map(str::trim).find_map(|a| {
            let value = a.strip_prefix("name")?.trim_start().strip_prefix('=')?;
            quoted(value)
        });
        found.extend(name.map(str::to_string));
    }
    found
}

fn bazel(root: &Path) -> Vec<Choice> {
    if first_file(root, &WORKSPACE).is_none() {
        return Vec::new();
    }
    let mut targets: Vec<(String, String)> = Vec::new();
    folders(root, |dir, rel| {
        let Some(text) = first_file(dir, &lightdroid_core::bazel::BUILD_FILES).and_then(|f| read(&f)) else { return };
        targets.extend(binaries(&text).into_iter().map(|name| (rel.to_string(), name)));
    });
    targets.sort_by_key(|(package, name)| {
        let by_name = rank(name).0;
        (by_name.min(rank(package).0), rank(package), name.clone())
    });
    // The project's own, when it has one: `bazel` may not be installed.
    let bazel = if root.join("bazelw").is_file() { "./bazelw" } else { "bazel" };
    let choice = |(package, name): (String, String)| Choice {
        command: format!("{bazel} mobile-install //{package}:{name} --start_app"),
        app: format!("//{package}"),
        name,
        unsigned: false,
    };
    targets.into_iter().take(MOST_CHOICES).map(choice).collect()
}

/// What can be installed from the project in `root`, the one to start with
/// first; nothing when its files do not say. The names in the commands come
/// from the project, and they are run when Install is pressed: one with
/// anything but the characters names have is not offered. That includes a
/// space, which would start another argument.
pub fn choices(root: &Path) -> Vec<Choice> {
    let plain = |name: &str| name.chars().all(|c| c.is_alphanumeric() || "_-.+/:".contains(c));
    let mut found = gradle(root);
    if found.is_empty() {
        found = bazel(root);
    }
    found.retain(|c| plain(&c.app) && plain(&c.name));
    found
}

#[cfg(test)]
#[path = "./install_test.rs"]
mod install_test;

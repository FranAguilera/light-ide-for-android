//! Where a Bazel label leads: to a target of a `BUILD` file or to a file.
//! Worked out from the folders and the index; Bazel itself is not asked.

use lightdroid_core::bazel::{self, Label, BUILD_FILES, TARGET};
use lightdroid_core::query::{Index, SymbolHit};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// A file of the project, by its path in it.
    File(String),
    /// A target: the folder of its package in the project, and its name.
    Target { dir: String, name: String },
    /// Something of another repository, which is not in the project.
    Elsewhere(String),
}

pub fn is_bazel(rel: &str) -> bool {
    bazel::File::from_path(Path::new(rel)).is_some()
}

fn join(dir: &str, name: &str) -> String {
    match (dir, name) {
        ("", _) => name.to_string(),
        (_, "") => dir.to_string(),
        _ => format!("{dir}/{name}"),
    }
}

/// The folder and those it is in, up to the project's own, which is `""`.
fn upwards(dir: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(dir), |d| (!d.is_empty()).then(|| d.rsplit_once('/').map_or("", |(up, _)| up)))
}

fn folder(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// The build file of the package in `dir`.
fn build_file(root: &Path, dir: &str) -> Option<String> {
    BUILD_FILES.iter().map(|name| join(dir, name)).find(|rel| root.join(rel).is_file())
}

/// The top of the workspace `dir` is in: the project may hold several, or be
/// a folder of one.
fn workspace<'a>(root: &Path, dir: &'a str) -> &'a str {
    let marks = ["MODULE.bazel", "WORKSPACE", "WORKSPACE.bazel"];
    upwards(dir).find(|d| marks.iter().any(|m| root.join(d).join(m).is_file())).unwrap_or("")
}

/// Where `label`, written in the file `rel`, leads.
fn resolve(root: &Path, rel: &str, label: &Label) -> Place {
    if let Some(repo) = label.repo {
        return Place::Elsewhere(repo.to_string());
    }
    let here = folder(rel);
    let dir = match label.package {
        Some(package) => join(workspace(root, here), package),
        None => upwards(here).find(|d| build_file(root, d).is_some()).unwrap_or(here).to_string(),
    };
    // A name with `..` in it is no label, and must not lead out of the project.
    let file = join(&dir, label.name);
    if !file.split('/').any(|part| part == "..") && root.join(&file).is_file() {
        Place::File(file)
    } else {
        Place::Target { dir, name: label.name.to_string() }
    }
}

/// What the string at byte `at` of the file `rel` names: a label, the name a
/// target is declared by, or a file of the package.
pub fn place_at(index: &Index, root: &Path, rel: &str, text: &str, at: usize) -> Option<Place> {
    let range = bazel::string_at(text, at)?;
    let string = &text[range.clone()];
    if let Some(label) = Label::parse(string) {
        return Some(resolve(root, rel, &label));
    }
    let local = Label { repo: None, package: None, name: string };
    let line = text[..range.start].matches('\n').count() as u32 + 1;
    let Place::Target { dir, name } = (match target(index, root, folder(rel), string) {
        // On the declaration, whatever file shares its name.
        Some(t) if t.path == rel && t.line == line => {
            Place::Target { dir: folder(rel).to_string(), name: string.to_string() }
        }
        _ => resolve(root, rel, &local),
    }) else {
        return Some(resolve(root, rel, &local));
    };
    // Any other string: only when there is such a target.
    target(index, root, &dir, &name)?;
    Some(Place::Target { dir, name })
}

/// The declaration of a target, if its `BUILD` file writes it out.
pub fn target(index: &Index, root: &Path, dir: &str, name: &str) -> Option<SymbolHit> {
    let found = index.outline(&build_file(root, dir)?).ok()?;
    found.into_iter().find(|s| s.kind == TARGET && s.name == name)
}

/// Whether the label at a place of the file `rel` names the target `name` of
/// the package in `dir`. `line` and `col` count from 1, `col` in bytes.
pub fn names(root: &Path, rel: &str, text: &str, (line, col): (u32, u32), dir: &str, name: &str) -> bool {
    let start: usize = text.split_inclusive('\n').take(line.saturating_sub(1) as usize).map(str::len).sum();
    let Some(range) = bazel::string_at(text, start + col.saturating_sub(1) as usize) else { return false };
    let Some(label) = Label::parse(&text[range]) else { return false };
    resolve(root, rel, &label) == Place::Target { dir: dir.to_string(), name: name.to_string() }
}

#[cfg(test)]
#[path = "./bazel_test.rs"]
mod bazel_test;

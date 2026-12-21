//! The projects opened lately, for the menu under the project's name.
//!
//! The menu shows what was known when it was last open, so it is there at
//! once. The names and branches are then read again on another thread: a
//! folder can be on a disk that has to wake up first.

use std::path::{Path, PathBuf};

/// How many are kept.
const MOST: usize = 15;

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub path: PathBuf,
    pub name: String,
    /// Empty outside git.
    pub branch: String,
    /// Its folder was not there when last looked for: left out of the menu,
    /// but not forgotten, as its disk may be back.
    pub missing: bool,
}

impl Project {
    /// What the folder says now. Reads two small files.
    pub fn read(path: &Path) -> Project {
        let missing = !path.is_dir();
        let (name, branch) =
            if missing { Default::default() } else { (crate::app::project_name(path), crate::app::read_branch(path)) };
        Project { path: path.to_path_buf(), name, branch, missing }
    }
}

/// Puts `project` first.
pub fn opened(list: &mut Vec<Project>, project: Project) {
    list.retain(|p| p.path != project.path);
    list.insert(0, project);
    list.truncate(MOST);
}

/// Takes over what was read about the projects still in the list.
pub fn refreshed(list: &mut [Project], found: Vec<Project>) {
    for new in found {
        if let Some(old) = list.iter_mut().find(|p| p.path == new.path) {
            if new.missing {
                old.missing = true;
            } else {
                *old = new;
            }
        }
    }
}

/// A line each, for the settings.
pub fn to_text(list: &[Project]) -> String {
    let clean = |s: &str| s.replace(['\t', '\n'], " ");
    let line = |p: &Project| format!("{}\t{}\t{}", p.path.display(), clean(&p.name), clean(&p.branch));
    // A folder with such a name could not be read back.
    let plain = |p: &&Project| p.path.to_str().is_some_and(|path| !path.contains(['\t', '\n']));
    list.iter().filter(plain).map(line).collect::<Vec<_>>().join("\n")
}

pub fn from_text(text: &str) -> Vec<Project> {
    let project = |line: &str| {
        let mut parts = line.split('\t');
        let path = parts.next().filter(|p| !p.is_empty())?;
        let name = parts.next()?.to_string();
        let branch = parts.next().unwrap_or_default().to_string();
        Some(Project { path: path.into(), name, branch, missing: false })
    };
    text.lines().filter_map(project).take(MOST).collect()
}

/// A folder as it is shown: `~` for the user's own.
pub fn shown(path: &Path, home: &str) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if !home.is_empty() && rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) if !home.is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

#[cfg(test)]
#[path = "./projects_test.rs"]
mod projects_test;

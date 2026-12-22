//! Where git keeps its files for a project, read without running git. In a
//! worktree `.git` is a file that names the folder, and the branches are in
//! the folder of the repository it belongs to.

use std::path::{Path, PathBuf};

/// The git folder of the checkout `root` is in; the project may be a folder
/// inside a bigger repository. None when the nearest `.git` leads nowhere:
/// one further up is another checkout's.
pub fn git_dir(root: &Path) -> Option<PathBuf> {
    let dir = root.ancestors().find(|dir| dir.join(".git").exists())?;
    let git = dir.join(".git");
    if git.is_dir() {
        return Some(git);
    }
    let text = std::fs::read_to_string(&git).ok()?;
    let named = text.strip_prefix("gitdir:").map(str::trim).filter(|named| !named.is_empty())?;
    let named = dir.join(named);
    named.is_dir().then(|| named.canonicalize().unwrap_or(named))
}

/// The folder with the branches, which all worktrees of a repository share:
/// `git` itself, except for a worktree's.
pub fn common_dir(git: &Path) -> PathBuf {
    let Ok(named) = std::fs::read_to_string(git.join("commondir")) else { return git.to_path_buf() };
    let named = git.join(named.trim());
    named.canonicalize().unwrap_or(named)
}

/// The other worktrees of the project's repository that are inside `root`:
/// the same code once more. None when `root` only holds worktrees and has no
/// files of its own checked out, as beside a bare repository.
pub fn inner_worktrees(root: &Path) -> Vec<PathBuf> {
    let Some(git) = git_dir(root).filter(|git| git.join("index").is_file()) else { return Vec::new() };
    let Ok(full) = root.canonicalize() else { return Vec::new() };
    let known = std::fs::read_dir(common_dir(&git).join("worktrees")).into_iter().flatten().flatten();
    known
        .filter_map(|entry| {
            // The path of the worktree's `.git` file, which may be relative.
            let named = std::fs::read_to_string(entry.path().join("gitdir")).ok()?;
            let file = entry.path().join(named.trim_end_matches(['\n', '\r'])).canonicalize().ok()?;
            let rel = file.parent()?.strip_prefix(&full).ok()?.to_path_buf();
            (file.is_file() && !rel.as_os_str().is_empty()).then(|| root.join(rel))
        })
        .collect()
}

#[cfg(test)]
#[path = "./checkout_test.rs"]
mod checkout_test;

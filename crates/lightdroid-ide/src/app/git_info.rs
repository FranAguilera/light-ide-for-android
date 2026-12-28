//! Reading branches, commits and file versions from git.

use super::*;

/// The file's contents on `branch`, if the branch has it.
pub(super) fn file_at(path: &Path, branch: &str) -> Option<String> {
    let (dir, name) = (path.parent()?, path.file_name()?.to_str()?);
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["show", "--no-textconv", &format!("{branch}:./{name}")])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8(out.stdout).ok()).flatten()
}

/// Parses `git diff --name-status -z`. Anything that isn't an addition or deletion counts as
/// modified.
pub(super) fn parse_name_status(out: &str) -> Vec<(char, String)> {
    let mut parts = out.split('\0').filter(|part| !part.is_empty());
    let mut files = Vec::new();
    while let (Some(status), Some(path)) = (parts.next(), parts.next()) {
        let status = match status.chars().next() {
            Some('A') => 'A',
            Some('D') => 'D',
            _ => 'M',
        };
        files.push((status, path.to_string()));
    }
    files
}

/// Files under `root` that differ from `branch`, as they are on disk, including uncommitted changes
/// and untracked files. Nothing is fetched: the branch is used as it is in this clone.
pub(super) fn changed_files(root: &Path, branch: &str) -> Result<Vec<(char, String)>, String> {
    let git = |args: &[&str]| {
        let out =
            std::process::Command::new("git").arg("-C").arg(root).args(args).output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).to_string())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("git could not compare").to_string())
        }
    };
    let mut files =
        parse_name_status(&git(&["diff", "--name-status", "--no-renames", "--relative", "-z", branch, "--"])?);
    let new = git(&["ls-files", "--others", "--exclude-standard", "-z"]).unwrap_or_default();
    files.extend(new.split('\0').filter(|path| !path.is_empty()).map(|path| ('A', path.to_string())));
    files.retain(|(_, rel)| in_project(rel));
    files.sort_by(|a, b| {
        a.1.rsplit_once('/').unwrap_or(("", a.1.as_str())).cmp(&b.1.rsplit_once('/').unwrap_or(("", b.1.as_str())))
    });
    files.dedup_by(|a, b| a.1 == b.1);
    files.truncate(5000);
    Ok(files)
}

/// Local branches of the repository `dir` is in, most recently committed first.
pub(super) fn branches(dir: &Path) -> Vec<(String, bool)> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["for-each-ref", "--sort=-committerdate", "--format=%(refname)", "refs/heads"])
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(out) = out else { return Vec::new() };
    let mut all = parse_branches(&String::from_utf8_lossy(&out.stdout));
    all.sort_by_key(|(_, remote)| *remote);
    all
}

/// Commits to offer for comparing, newest first: those that changed the file, or the latest in the
/// repository. Nothing is fetched.
pub(super) fn commits(path: &Path, whole: bool) -> Vec<(String, String, String)> {
    let dir = if whole { path } else { path.parent().unwrap_or(Path::new(".")) };
    let mut git = std::process::Command::new("git");
    git.arg("-C").arg(dir).args(["log", "-n", "100", "--format=%h%x09%cr%x09%s"]);
    if let Some(name) = path.file_name().filter(|_| !whole) {
        git.arg("--").arg(Path::new(".").join(name));
    }
    match git.stderr(std::process::Stdio::null()).output() {
        Ok(out) if out.status.success() => parse_commits(&String::from_utf8_lossy(&out.stdout)),
        _ => Vec::new(),
    }
}

/// Parses `git log --format=%h%x09%cr%x09%s`: id, relative date, and subject on each line.
pub(super) fn parse_commits(log: &str) -> Vec<(String, String, String)> {
    log.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let (id, when) = (parts.next()?.trim(), parts.next()?.trim());
            let ok = !id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit());
            ok.then(|| (id.to_string(), when.to_string(), parts.next().unwrap_or("").trim().to_string()))
        })
        .collect()
}

/// Whether typed text is safe to pass to git as a revision: not an option, not several arguments,
/// and not a range.
pub(super) fn is_revision(typed: &str) -> bool {
    !typed.is_empty()
        && !typed.starts_with('-')
        && !typed.contains("..")
        && !typed.chars().any(|c| c.is_whitespace() || c.is_control() || c == ':')
}

/// The short id of the commit a typed revision refers to (an id, a tag, `HEAD~2`), or `None` if git
/// doesn't know it.
pub(super) fn resolve_revision(dir: &Path, typed: &str) -> Option<String> {
    if !is_revision(typed) {
        return None;
    }
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--verify", "--quiet", "--short", &format!("{typed}^{{commit}}")])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let id = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit())).then_some(id)
}

pub(super) fn parse_branches(refs: &str) -> Vec<(String, bool)> {
    refs.lines()
        .filter_map(|r| match r.trim().strip_prefix("refs/heads/") {
            Some(local) => Some((local.to_string(), false)),
            // Skip origin/HEAD, which just points at another branch in the list.
            None => {
                r.trim().strip_prefix("refs/remotes/").filter(|b| !b.ends_with("/HEAD")).map(|b| (b.to_string(), true))
            }
        })
        .collect()
}

pub(super) fn committed(path: &Path) -> Option<String> {
    let (dir, name) = (path.parent()?, path.file_name()?.to_str()?);
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["show", "--no-textconv", &format!("HEAD:./{name}")])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8(out.stdout).ok()).flatten()
}

pub(crate) fn read_branch(root: &Path) -> String {
    git_dir(root)
        .and_then(|git| std::fs::read_to_string(git.join("HEAD")).ok())
        .map(|s| {
            s.trim().strip_prefix("ref: refs/heads/").map_or_else(|| s.trim().chars().take(8).collect(), str::to_string)
        })
        .unwrap_or_default()
}

/// A value that changes whenever HEAD moves (commit, checkout, pull). Read from `.git` directly,
/// without running git.
pub(super) fn head_id(root: &Path) -> String {
    let Some(git) = git_dir(root) else { return String::new() };
    let common = common_dir(&git);
    let head = std::fs::read_to_string(git.join("HEAD")).unwrap_or_default();
    let target = head.trim().strip_prefix("ref: ").map(|r| {
        std::fs::read_to_string(common.join(r)).unwrap_or_else(|_| {
            format!("{:?}", std::fs::metadata(common.join("packed-refs")).and_then(|m| m.modified()).ok())
        })
    });
    format!("{head}{}", target.unwrap_or_default())
}

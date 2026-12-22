use super::*;
use std::process::Command;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lightdroid-checkout-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn git(dir: &Path, args: &[&str]) {
    let who = ["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "protocol.file.allow=always"];
    let out = Command::new("git").arg("-C").arg(dir).args(who).args(args).output().unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A repository with one Kotlin file, in `dir`.
fn repository(dir: &Path) {
    std::fs::create_dir_all(dir.join("app/src")).unwrap();
    std::fs::write(dir.join("app/src/A.kt"), "class A\n").unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "one"]);
}

fn indexed(root: &Path, db: &Path) -> usize {
    crate::index::index(root, db, |_, _| {}).unwrap().files_seen
}

#[test]
fn a_worktree_has_its_own_git_folder_and_shares_the_branches() {
    let dir = scratch("folders");
    let main = dir.join("main");
    repository(&main);
    git(&main, &["worktree", "add", "-q", "-b", "fix/a", "../beside"]);
    git(&main, &["worktree", "add", "-q", "-b", "fix/b", "trees/b"]);
    let own = main.join(".git");
    assert_eq!(git_dir(&main), Some(own.clone()));
    assert_eq!(common_dir(&own), own);
    for (tree, name) in [(dir.join("beside"), "beside"), (main.join("trees/b"), "b")] {
        let git = own.join("worktrees").join(name);
        assert_eq!(git_dir(&tree), Some(git.clone()));
        assert_eq!(git_dir(&tree.join("app/src")), Some(git.clone()), "a project inside a worktree");
        assert_eq!(common_dir(&git), own);
    }
    assert_eq!(git_dir(&dir.join("beside/none/such")), Some(own.join("worktrees/beside")));
    // One that leads nowhere is not taken for the checkout around it.
    let odd = main.join("trees/odd");
    std::fs::create_dir_all(&odd).unwrap();
    assert_eq!(git_dir(&odd), Some(own.clone()));
    for text in ["", "gitdir:", "gitdir: ../gone\n", "hello"] {
        std::fs::write(odd.join(".git"), text).unwrap();
        assert_eq!(git_dir(&odd), None, "{text:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn worktrees_inside_the_project_are_not_indexed_again() {
    let dir = scratch("inner");
    let (main, db) = (dir.join("main"), dir.join("index.db"));
    repository(&main);
    git(&main, &["worktree", "add", "-q", "-b", "beside", "../beside"]);
    assert_eq!(inner_worktrees(&main), Vec::<PathBuf>::new(), "one beside it is not in the way");
    let tree = main.join("trees/ñ b");
    git(&main, &["worktree", "add", "-q", "-b", "inside", "trees/ñ b"]);
    std::fs::write(main.join("trees/B.kt"), "class B\n").unwrap();
    assert_eq!(inner_worktrees(&main), std::slice::from_ref(&tree));
    assert_eq!(indexed(&main, &db), 2, "A.kt once, and the file beside the worktree");
    // Opened itself, the worktree is a project like any other.
    assert_eq!(inner_worktrees(&tree), Vec::<PathBuf>::new());
    assert_eq!(indexed(&tree, &dir.join("tree.db")), 1);
    // Seen from a folder of the project, too, and through a link to it.
    assert_eq!(inner_worktrees(&main.join("trees")), std::slice::from_ref(&tree));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&main, dir.join("link")).unwrap();
        assert_eq!(inner_worktrees(&dir.join("link")), [dir.join("link/trees/ñ b")]);
    }
    // One whose folder was deleted without telling git.
    std::fs::remove_dir_all(&tree).unwrap();
    assert_eq!(inner_worktrees(&main), Vec::<PathBuf>::new());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn other_code_inside_the_project_is_still_indexed() {
    let dir = scratch("others");
    let (main, other) = (dir.join("main"), dir.join("other"));
    repository(&main);
    repository(&other);
    // A submodule's `.git` is a file as well, and a worktree of another
    // repository is not the same code.
    git(&main, &["submodule", "--quiet", "add", other.to_str().unwrap(), "libs/sub"]);
    assert!(main.join("libs/sub/.git").is_file());
    git(&other, &["worktree", "add", "-q", "-b", "x", main.join("libs/tree").to_str().unwrap()]);
    assert_eq!(inner_worktrees(&main), Vec::<PathBuf>::new());
    assert_eq!(indexed(&main, &dir.join("index.db")), 3);
    // A folder that only holds the worktrees of a bare repository.
    let holder = dir.join("holder");
    std::fs::create_dir_all(&holder).unwrap();
    git(&dir, &["clone", "-q", "--bare", other.to_str().unwrap(), "holder/.bare"]);
    std::fs::write(holder.join(".git"), "gitdir: ./.bare\n").unwrap();
    git(&holder, &["worktree", "add", "-q", "main"]);
    assert_eq!(inner_worktrees(&holder), Vec::<PathBuf>::new());
    assert_eq!(indexed(&holder, &dir.join("holder.db")), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

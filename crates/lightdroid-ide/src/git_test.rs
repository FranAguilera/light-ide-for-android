use super::*;
use crate::fuzz::Rng;

/// A new repository in a folder of its own, with a name to commit as.
fn repo(name: &str) -> Repo {
    let dir = std::env::temp_dir().join(format!("lightdroid-git-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let top = dir.canonicalize().unwrap();
    let extra = ["user.name=Test", "user.email=test@example.com", "commit.gpgsign=false", "core.hooksPath=/dev/null"]
        .iter()
        .flat_map(|setting| ["-c".to_string(), setting.to_string()])
        .collect();
    let repo = Repo { top: top.clone(), extra, bin: Some(top.join("../").join(format!("{name}-bin"))) };
    repo.run(&["init", "-q", "-b", "main"], None).unwrap();
    repo
}

fn write(repo: &Repo, path: &str, text: &str) {
    let file = repo.top.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn read(repo: &Repo, path: &str) -> Option<String> {
    std::fs::read_to_string(repo.top.join(path)).ok()
}

fn paths(changes: &[Change]) -> Vec<(&str, Kind)> {
    changes.iter().map(|c| (c.path.as_str(), c.kind)).collect()
}

/// Which commits, leaving out how long ago they were: that moves on.
fn ids(log: &[Commit]) -> Vec<&str> {
    log.iter().map(|c| c.id.as_str()).collect()
}

fn commit_all(repo: &Repo, message: &str) -> String {
    let all: Vec<String> = repo.status().unwrap().into_iter().map(|c| c.path).collect();
    repo.commit(&all, message).unwrap()
}

#[test]
fn a_folder_inside_a_repository_opens_the_whole_repository() {
    let repo = repo("open");
    write(&repo, "app/src/A.kt", "class A\n");
    let inner = Repo::open(&repo.top.join("app/src")).unwrap();
    assert_eq!(inner.top, repo.top);
    let outside = std::env::temp_dir().join(format!("lightdroid-git-none-{}", std::process::id()));
    std::fs::create_dir_all(&outside).unwrap();
    // The temporary folder is in no repository, unless the Mac's is.
    if Repo::open(&std::env::temp_dir()).is_none() {
        assert!(Repo::open(&outside).is_none());
    }
}

#[test]
fn the_first_commit_and_what_changed_after_it() {
    let repo = repo("status");
    assert_eq!(repo.log(10).unwrap(), Vec::new(), "no history before the first commit");
    assert_eq!(repo.head(), None);
    write(&repo, "a.kt", "class A\n");
    write(&repo, "dir/b.kt", "class B\n");
    assert_eq!(paths(&repo.status().unwrap()), [("a.kt", Kind::Added), ("dir/b.kt", Kind::Added)]);
    assert!(repo.status().unwrap().iter().all(|c| c.new));
    let first = commit_all(&repo, "First");
    assert_eq!(repo.branch(), "main");
    assert_eq!(repo.status().unwrap(), Vec::new());

    write(&repo, "a.kt", "class A2\n");
    std::fs::remove_file(repo.top.join("dir/b.kt")).unwrap();
    write(&repo, "c.kt", "class C\n");
    assert_eq!(
        paths(&repo.status().unwrap()),
        [("a.kt", Kind::Modified), ("c.kt", Kind::Added), ("dir/b.kt", Kind::Deleted)]
    );
    let log = repo.log(10).unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(
        (log[0].id.as_str(), log[0].subject.as_str(), log[0].author.as_str()),
        (first.as_str(), "First", "Test")
    );
    assert!(log[0].parents.is_empty());
    assert_eq!(paths(&repo.commit_files(&log[0]).unwrap()), [("a.kt", Kind::Added), ("dir/b.kt", Kind::Added)]);
}

#[test]
fn only_the_ticked_files_are_committed_and_the_rest_stay_as_they_were() {
    let repo = repo("ticked");
    write(&repo, "a.kt", "a\n");
    write(&repo, "b.kt", "b\n");
    commit_all(&repo, "First");
    write(&repo, "a.kt", "a2\n");
    write(&repo, "b.kt", "b2\n");
    write(&repo, "new.kt", "new\n");
    // Something staged by another tool, not ticked here.
    repo.run(&["add", "b.kt"], None).unwrap();
    let made = repo.commit(&["a.kt".to_string(), "new.kt".to_string()], "Second\n\nWith a body\n").unwrap();
    assert_eq!(repo.head().as_deref(), Some(made.as_str()));
    assert_eq!(paths(&repo.status().unwrap()), [("b.kt", Kind::Modified)]);
    assert_eq!(read(&repo, "b.kt").as_deref(), Some("b2\n"), "the file on disk is untouched");
    let log = repo.log(10).unwrap();
    assert_eq!(paths(&repo.commit_files(&log[0]).unwrap()), [("a.kt", Kind::Modified), ("new.kt", Kind::Added)]);
    assert_eq!(repo.message(&made), "Second\n\nWith a body");
    assert_eq!(log[0].parents, [log[1].id.clone()]);
}

#[test]
fn a_deleted_file_and_a_name_git_would_read_as_a_pattern_are_committed() {
    let repo = repo("odd-names");
    write(&repo, "gone.kt", "x\n");
    write(&repo, "[id]/page.kt", "x\n");
    write(&repo, "id/page.kt", "x\n");
    commit_all(&repo, "First");
    std::fs::remove_file(repo.top.join("gone.kt")).unwrap();
    write(&repo, "[id]/page.kt", "y\n");
    write(&repo, "id/page.kt", "y\n");
    repo.commit(&["gone.kt".to_string(), "[id]/page.kt".to_string()], "Second").unwrap();
    assert_eq!(paths(&repo.status().unwrap()), [("id/page.kt", Kind::Modified)], "[id] is a name, not a pattern");
}

#[test]
fn nothing_is_committed_without_a_summary_or_a_file() {
    let repo = repo("refused");
    write(&repo, "a.kt", "a\n");
    assert!(repo.commit(&[], "Message").is_err());
    assert!(repo.commit(&["a.kt".to_string()], "  \n ").is_err());
    assert_eq!(repo.head(), None);
}

#[test]
fn a_message_starting_with_a_hash_is_kept() {
    let repo = repo("hash");
    write(&repo, "a.kt", "a\n");
    let made = repo.commit(&["a.kt".to_string()], "#42 Fix the crash").unwrap();
    assert_eq!(repo.message(&made), "#42 Fix the crash");
}

#[test]
fn discarding_puts_back_the_last_commit_and_keeps_a_copy() {
    let repo = repo("discard");
    write(&repo, "a.kt", "a\n");
    write(&repo, "b.kt", "b\n");
    commit_all(&repo, "First");
    write(&repo, "a.kt", "my work\n");
    std::fs::remove_file(repo.top.join("b.kt")).unwrap();
    write(&repo, "new.kt", "new work\n");
    for change in repo.status().unwrap() {
        repo.discard(&change).unwrap();
    }
    assert_eq!(repo.status().unwrap(), Vec::new());
    assert_eq!(read(&repo, "a.kt").as_deref(), Some("a\n"));
    assert_eq!(read(&repo, "b.kt").as_deref(), Some("b\n"));
    assert_eq!(read(&repo, "new.kt"), None);
    let bin = repo.bin.clone().unwrap();
    assert_eq!(std::fs::read_to_string(bin.join("a.kt")).unwrap(), "my work\n");
    assert_eq!(std::fs::read_to_string(bin.join("new.kt")).unwrap(), "new work\n");
}

#[test]
fn many_files_are_discarded_at_once_and_kept_in_one_folder() {
    let repo = repo("discard-all");
    for name in ["app/a.kt", "lib/a.kt", "gone.kt", "with space.kt", "[odd]*.kt", "mine.kt"] {
        write(&repo, name, "old\n");
    }
    commit_all(&repo, "First");
    for name in ["app/a.kt", "lib/a.kt", "with space.kt", "[odd]*.kt", "mine.kt"] {
        write(&repo, name, &format!("work on {name}\n"));
    }
    std::fs::remove_file(repo.top.join("gone.kt")).unwrap();
    write(&repo, "new/new.kt", "new\n");
    write(&repo, "line\nbreak.kt", "odd\n");
    write(&repo, "staged.kt", "staged\n");
    repo.run(&["add", "staged.kt"], None).unwrap();
    // A new link is kept as a link, and what it leads to is left alone.
    std::os::unix::fs::symlink("mine.kt", repo.top.join("link.kt")).unwrap();
    let (mine, rest): (Vec<Change>, Vec<Change>) =
        repo.status().unwrap().into_iter().partition(|c| c.path == "mine.kt");
    assert_eq!(rest.len(), 9);
    assert_eq!(repo.discard_all(&rest), Ok(0));

    // Only the file left out is still changed.
    assert_eq!(repo.status().unwrap(), mine);
    assert_eq!(read(&repo, "mine.kt").as_deref(), Some("work on mine.kt\n"));
    for name in ["app/a.kt", "lib/a.kt", "gone.kt", "with space.kt", "[odd]*.kt"] {
        assert_eq!(read(&repo, name).as_deref(), Some("old\n"), "{name}");
    }
    for name in ["new/new.kt", "line\nbreak.kt", "staged.kt", "link.kt"] {
        assert_eq!(read(&repo, name), None, "{name}");
    }
    let top = repo.top.file_name().unwrap().to_string_lossy();
    let kept = repo.bin.clone().unwrap().join(format!("Discarded changes in {top}"));
    let copy = |name: &str| std::fs::read_to_string(kept.join(name)).unwrap();
    assert_eq!(copy("app/a.kt"), "work on app/a.kt\n");
    assert_eq!(copy("lib/a.kt"), "work on lib/a.kt\n");
    assert_eq!(copy("new/new.kt"), "new\n");
    assert_eq!(copy("staged.kt"), "staged\n");
    assert_eq!(std::fs::read_link(kept.join("link.kt")).unwrap(), Path::new("mine.kt"));
}

#[test]
fn nothing_is_discarded_without_a_copy_in_the_trash() {
    let mut repo = repo("discard-no-bin");
    write(&repo, "a.kt", "a\n");
    commit_all(&repo, "First");
    write(&repo, "a.kt", "my work\n");
    write(&repo, "new.kt", "new work\n");
    // A file where the Trash should be: nothing can go there.
    repo.bin = Some(repo.top.join("a.kt"));
    let changes = repo.status().unwrap();
    assert!(repo.discard_all(&changes).unwrap_err().contains("nothing was discarded"));
    assert_eq!(repo.status().unwrap(), changes);
    assert_eq!(read(&repo, "a.kt").as_deref(), Some("my work\n"));
    assert_eq!(read(&repo, "new.kt").as_deref(), Some("new work\n"));
}

#[test]
fn a_repository_inside_is_left_alone_when_discarding_all() {
    let repo = repo("discard-nested");
    write(&repo, "a.kt", "a\n");
    commit_all(&repo, "First");
    write(&repo, "a.kt", "b\n");
    write(&repo, "inner/x.kt", "x\n");
    repo.run(&["init", "-q", "inner"], None).unwrap();
    assert_eq!(repo.discard_all(&repo.status().unwrap()), Ok(1));
    assert_eq!(read(&repo, "a.kt").as_deref(), Some("a\n"));
    assert_eq!(read(&repo, "inner/x.kt").as_deref(), Some("x\n"));
}

#[test]
fn a_staged_new_file_is_discarded_too() {
    let repo = repo("discard-staged");
    write(&repo, "a.kt", "a\n");
    commit_all(&repo, "First");
    write(&repo, "staged.kt", "s\n");
    repo.run(&["add", "staged.kt"], None).unwrap();
    let change = repo.status().unwrap().remove(0);
    assert_eq!((change.kind, change.new), (Kind::Added, false));
    repo.discard(&change).unwrap();
    assert_eq!(repo.status().unwrap(), Vec::new());
}

#[test]
fn reverting_makes_a_commit_that_takes_back_an_older_one() {
    let repo = repo("revert");
    write(&repo, "a.kt", "one\n");
    write(&repo, "b.kt", "b\n");
    commit_all(&repo, "First");
    write(&repo, "a.kt", "two\n");
    write(&repo, "new.kt", "new\n");
    commit_all(&repo, "Second");
    write(&repo, "c.kt", "c\n");
    commit_all(&repo, "Third");
    // Work in progress elsewhere stays as it is.
    write(&repo, "b.kt", "my work\n");
    write(&repo, "mine.kt", "mine\n");
    let (before, log) = (repo.status().unwrap(), repo.log(10).unwrap());
    let made = repo.revert(&log[1]).unwrap();
    let after = repo.log(10).unwrap();
    assert_eq!((after.len(), &after[0].id, after[0].subject.as_str()), (4, &made, "Revert \"Second\""));
    assert_eq!(ids(&after[1..]), ids(&log), "the history before it is as it was");
    assert_eq!(read(&repo, "a.kt").as_deref(), Some("one\n"));
    assert_eq!(read(&repo, "new.kt"), None);
    assert_eq!(read(&repo, "c.kt").as_deref(), Some("c\n"));
    assert_eq!(repo.status().unwrap(), before);
    assert_eq!(read(&repo, "b.kt").as_deref(), Some("my work\n"));
    // Once more: there is nothing left to take back.
    assert!(repo.revert(&log[1]).unwrap_err().contains("nothing left"));
    // And the revert can itself be reverted.
    repo.revert(&after[0]).unwrap();
    assert_eq!(read(&repo, "a.kt").as_deref(), Some("two\n"));
    assert_eq!(repo.status().unwrap(), before);
}

#[test]
fn a_revert_that_cannot_be_made_changes_nothing() {
    let repo = repo("revert-clash");
    write(&repo, "b.kt", "b\n");
    for n in 1..=3 {
        write(&repo, "a.kt", &format!("{n}\n"));
        commit_all(&repo, &format!("Commit {n}"));
    }
    write(&repo, "b.kt", "my work\n");
    let (before, log) = (repo.status().unwrap(), repo.log(10).unwrap());
    let same = |text: &str| {
        assert_eq!(repo.status().unwrap(), before);
        assert_eq!(ids(&repo.log(10).unwrap()), ids(&log));
        assert_eq!(read(&repo, "a.kt").as_deref(), Some(text));
        assert_eq!(read(&repo, "b.kt").as_deref(), Some("my work\n"));
        assert!(repo.run(&["rev-parse", "-q", "--verify", "REVERT_HEAD"], None).is_err(), "none left under way");
    };
    // The next commit changed the same line.
    assert!(repo.revert(&log[1]).unwrap_err().contains("same lines of a.kt"));
    same("3\n");

    // Unsaved to git, in a file it has to touch; then the same, staged.
    write(&repo, "a.kt", "mine\n");
    assert!(repo.revert(&log[0]).unwrap_err().contains("files you have changed"));
    assert_eq!(read(&repo, "a.kt").as_deref(), Some("mine\n"));
    repo.run(&["add", "a.kt"], None).unwrap();
    assert!(repo.revert(&log[0]).unwrap_err().contains("files you have changed"));
    assert_eq!(read(&repo, "a.kt").as_deref(), Some("mine\n"));
    assert_eq!(ids(&repo.log(10).unwrap()), ids(&log));
}

#[test]
fn a_revert_whose_commit_fails_puts_the_files_back() {
    let mut repo = repo("revert-unsigned");
    write(&repo, "b.kt", "b\n");
    for n in 1..=2 {
        write(&repo, "a.kt", &format!("{n}\n"));
        commit_all(&repo, &format!("Commit {n}"));
    }
    write(&repo, "b.kt", "my work\n");
    let (before, log) = (repo.status().unwrap(), repo.log(10).unwrap());
    // A signature that cannot be made.
    for setting in ["commit.gpgsign=true", "gpg.program=/usr/bin/false"] {
        repo.extra.extend(["-c".to_string(), setting.to_string()]);
    }
    let why = repo.revert(&log[0]).unwrap_err();
    assert!(why.contains("could not be made"), "{why}");
    assert_eq!(repo.status().unwrap(), before);
    assert_eq!(ids(&repo.log(10).unwrap()), ids(&log));
    assert_eq!(read(&repo, "a.kt").as_deref(), Some("2\n"));
    assert_eq!(read(&repo, "b.kt").as_deref(), Some("my work\n"));
}

#[test]
fn a_revert_under_way_elsewhere_is_left_alone() {
    let repo = repo("revert-other");
    for n in 1..=3 {
        write(&repo, "a.kt", &format!("{n}\n"));
        commit_all(&repo, &format!("Commit {n}"));
    }
    let log = repo.log(10).unwrap();
    // Started in a terminal, with a conflict being worked on.
    assert!(repo.run(&["revert", "--no-edit", &log[1].id], None).is_err());
    let text = read(&repo, "a.kt");
    assert!(repo.revert(&log[0]).unwrap_err().contains("under way"));
    assert_eq!(read(&repo, "a.kt"), text);
    assert!(repo.run(&["rev-parse", "-q", "--verify", "REVERT_HEAD"], None).is_ok());
    let merge = Commit { parents: vec!["a".into(), "b".into()], ..log[0].clone() };
    assert!(repo.revert(&merge).unwrap_err().contains("merge"));
}

#[test]
fn squashing_the_latest_commits_leaves_the_files_alone_and_can_be_undone() {
    let repo = repo("squash");
    write(&repo, "a.kt", "1\n");
    commit_all(&repo, "One");
    for n in 2..=4 {
        write(&repo, "a.kt", &format!("{n}\n"));
        commit_all(&repo, &format!("Commit {n}"));
    }
    // Work in progress, staged and not, stays as it was.
    write(&repo, "a.kt", "5\n");
    write(&repo, "wip.kt", "wip\n");
    repo.run(&["add", "wip.kt"], None).unwrap();
    let before = repo.status().unwrap();
    let log = repo.log(10).unwrap();
    let messages: Vec<String> = log[..3].iter().map(|c| repo.message(&c.id)).collect();
    let message = squash_message(&messages);
    assert_eq!(message, "Commit 2\n\nCommit 3\n\nCommit 4");
    let (old, new) = repo.squash(&log, 3, &message).unwrap();
    assert_eq!(old, log[0].id);
    let after = repo.log(10).unwrap();
    assert_eq!(after.len(), 2);
    assert_eq!(after[0].id, new);
    assert_eq!(after[0].parents, [log[3].id.clone()]);
    assert_eq!(repo.message(&new), message);
    assert_eq!(repo.file_at("HEAD", "a.kt").as_deref(), Some(&b"4\n"[..]));
    assert_eq!(repo.status().unwrap(), before);
    assert_eq!(read(&repo, "a.kt").as_deref(), Some("5\n"));

    repo.move_head(&new, &old).unwrap();
    assert_eq!(ids(&repo.log(10).unwrap()), ids(&log));
    assert_eq!(repo.status().unwrap(), before);
    // Undoing twice does nothing: HEAD is no longer where the squash left it.
    assert!(repo.move_head(&new, &old).is_err());
}

#[test]
fn the_whole_history_down_to_the_first_commit_can_be_squashed() {
    let repo = repo("squash-root");
    write(&repo, "a.kt", "1\n");
    commit_all(&repo, "One");
    write(&repo, "a.kt", "2\n");
    commit_all(&repo, "Two");
    let log = repo.log(10).unwrap();
    repo.squash(&log, 2, "Both").unwrap();
    let after = repo.log(10).unwrap();
    assert_eq!(after.len(), 1);
    assert!(after[0].parents.is_empty());
    assert_eq!(after[0].subject, "Both");
}

#[test]
fn commits_already_on_a_remote_branch_are_not_squashed() {
    let repo = repo("squash-remote");
    write(&repo, "a.kt", "1\n");
    commit_all(&repo, "One");
    write(&repo, "a.kt", "2\n");
    commit_all(&repo, "Two");
    // What a fetch would leave: a remote branch at the first commit.
    let first = repo.log(10).unwrap()[1].id.clone();
    repo.run(&["update-ref", "refs/remotes/origin/main", &first], None).unwrap();
    write(&repo, "a.kt", "3\n");
    commit_all(&repo, "Three");
    let log = repo.log(10).unwrap();
    let refused = repo.squash(&log, 3, "All").unwrap_err();
    assert!(refused.contains("origin/main"), "{refused}");
    assert_eq!(ids(&repo.log(10).unwrap()), ids(&log));
    // The two after it are this Mac's only.
    repo.squash(&log, 2, "Two and three").unwrap();
}

#[test]
fn a_squash_must_be_a_straight_run_from_the_newest_commit() {
    let commit = |id: &str, parents: &[&str]| Commit {
        id: id.repeat(8),
        short: id.to_string(),
        author: String::new(),
        when: String::new(),
        parents: parents.iter().map(|p| p.repeat(8)).collect(),
        subject: String::new(),
    };
    let straight = [commit("c", &["b"]), commit("b", &["a"]), commit("a", &[])];
    assert!(squashable(&straight, 1).is_err());
    assert!(squashable(&straight, 2).is_ok());
    assert!(squashable(&straight, 3).is_ok());
    assert!(squashable(&straight, 4).is_err());
    let merge = [commit("d", &["c"]), commit("c", &["b", "x"]), commit("b", &["a"])];
    assert!(squashable(&merge, 2).unwrap_err().contains("merge"));
    // Two lines of work shown one after the other in the log.
    let side = [commit("d", &["b"]), commit("c", &["a"]), commit("b", &["a"])];
    assert!(squashable(&side, 2).is_err());
}

#[test]
fn messages_are_cleaned_as_git_would() {
    assert_eq!(clean_message("\n\nTitle  \n\n\n\nBody\n\n"), "Title\n\nBody\n");
    assert_eq!(clean_message("#7 Title"), "#7 Title\n");
    assert_eq!(squash_message(&["Newer\n".into(), "  ".into(), "Older".into()]), "Older\n\nNewer");
}

#[test]
fn what_git_prints_is_read() {
    let status = parse_status(" M a.kt\0?? new dir/b.kt\0D  gone.kt\0UU both.kt\0A  staged.kt\0 D del.kt\0AA c\0");
    assert_eq!(
        paths(&status),
        [
            ("a.kt", Kind::Modified),
            ("new dir/b.kt", Kind::Added),
            ("gone.kt", Kind::Deleted),
            ("both.kt", Kind::Conflict),
            ("staged.kt", Kind::Added),
            ("del.kt", Kind::Deleted),
            ("c", Kind::Conflict)
        ]
    );
    assert_eq!(status.iter().filter(|c| c.new).count(), 1);
    let log = parse_log(
        "0123456789abcdef\x1f0123456\x1fAda\x1f2 days ago\x1f\x1fFirst\x1e\n\
         fedcba9876543210\x1ffedcba9\x1fBo\x1fnow\x1fa1b2c3d e4f5a6b\x1fMerge: a \x1f b\x1e\n",
    );
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].parents, Vec::<String>::new());
    assert_eq!(log[1].parents, ["a1b2c3d", "e4f5a6b"]);
    assert_eq!(log[1].subject, "Merge: a \x1f b", "a separator in the subject stays in it");
    assert_eq!(
        paths(&parse_name_status("M\0a\0A\0b c\0D\0d\0")),
        [("a", Kind::Modified), ("b c", Kind::Added), ("d", Kind::Deleted)]
    );
}

#[test]
fn a_file_unstaged_by_another_tool_is_one_change() {
    let repo = repo("rm-cached");
    write(&repo, "a.kt", "a\n");
    commit_all(&repo, "First");
    write(&repo, "a.kt", "a2\n");
    repo.run(&["rm", "-q", "--cached", "a.kt"], None).unwrap();
    assert_eq!(paths(&repo.status().unwrap()), [("a.kt", Kind::Modified)]);
    repo.commit(&["a.kt".to_string()], "Second").unwrap();
    assert_eq!(repo.status().unwrap(), Vec::new());
    assert_eq!(repo.file_at("HEAD", "a.kt").as_deref(), Some(&b"a2\n"[..]));
    let merged = merge_status(parse_status("UU c\0?? b\0D  b\0 M a\0"));
    assert_eq!(paths(&merged), [("a", Kind::Modified), ("b", Kind::Modified), ("c", Kind::Conflict)]);
}

#[test]
fn only_text_is_shown() {
    assert_eq!(as_text(Some(b"fun main()".to_vec())), Ok("fun main()".to_string()));
    assert_eq!(as_text(None), Ok(String::new()));
    assert!(as_text(Some(vec![0x89, b'P', b'N', b'G', 0, 0])).is_err());
    assert!(as_text(Some(vec![0xff, 0xfe, b'a'])).is_err());
}

#[test]
fn what_git_prints_never_breaks_the_readers() {
    let mut rng = Rng::new(0x617);
    let pieces = [" M ", "?? ", "UU ", "\0", "\x1f", "\x1e", "\n", "a.kt", "0123456789abcdef", "M", "D", " ", "é"];
    for _ in 0..3000 {
        let out = rng.text(&pieces, 24);
        let _ = parse_status(&out);
        let _ = parse_log(&out);
        let _ = parse_name_status(&out);
        let _ = clean_message(&out);
        let _ = as_text(Some(rng.bytes(40)));
    }
}

#[test]
fn blame_names_who_last_changed_each_line_and_leaves_unsaved_lines_blank() {
    let repo = repo("blame");
    write(&repo, "a.kt", "one\ntwo\nthree\n");
    let first = commit_all(&repo, "First");
    write(&repo, "a.kt", "one\nTWO\nthree\n");
    let second = commit_all(&repo, "Second change");
    // The editor's text, with a line typed and not saved.
    let blame = repo.blame("a.kt", "one\nTWO\nnew\nthree\n").unwrap();
    let ids: Vec<Option<&str>> = blame.lines.iter().map(|l| l.map(|i| blame.commits[i].id.as_str())).collect();
    assert_eq!(ids, [Some(first.as_str()), Some(second.as_str()), None, Some(first.as_str())]);
    let last = &blame.commits[blame.lines[1].unwrap()];
    assert_eq!((last.author.as_str(), last.summary.as_str()), ("Test", "Second change"));
    assert_eq!(last.date().len(), 10);
    assert_eq!(repo.find_commit(&second).map(|c| c.subject), Some("Second change".to_string()));
    // A file git does not know has no blame.
    write(&repo, "b.kt", "x\n");
    assert!(repo.blame("b.kt", "x\n").is_err());
}

#[test]
fn blame_output_is_read_line_by_line() {
    let a = "a".repeat(40);
    let zero = "0".repeat(40);
    let out = format!(
        "{a} 1 1 2\nauthor Ana Ruiz\nauthor-time 1760400000\nauthor-tz -0700\nsummary Fix it\nfilename f\n\tx\n\
         {a} 2 2\n\ty\n{zero} 3 3 1\nauthor Not Committed Yet\nsummary Version of f\nfilename f\n\tz\n"
    );
    let blame = parse_blame(&out);
    assert_eq!(blame.lines, [Some(0), Some(0), None]);
    let c = &blame.commits[0];
    assert_eq!((c.author.as_str(), c.summary.as_str(), c.short()), ("Ana Ruiz", "Fix it", "aaaaaaaa"));
    // 2025-10-14 00:00 UTC is still the 13th seven hours west.
    assert_eq!(c.date(), "2025-10-13");
    assert_eq!(parse_blame("nonsense\n\tline\n"), Blame::default());
}

#[test]
fn a_filter_takes_words_of_the_title_and_author_and_the_start_of_an_id() {
    let commit = Commit {
        id: "7b1bad5c6f00".to_string(),
        short: "7b1bad5c6".to_string(),
        author: "Ana Pérez".to_string(),
        when: "2 days ago".to_string(),
        parents: Vec::new(),
        subject: "fix(crypto): Keep the Key".to_string(),
    };
    let has = |filter: &str| matches(&commit, &filter_words(filter));
    for filter in ["", "  ", "crypto", "KEEP", "ana crypto", "crypto PÉREZ", "7b1bad5", "7B1B", "7b1bad5c6f00"] {
        assert!(has(filter), "{filter:?}");
    }
    // Every word has to be there; an id is matched from its start, and not
    // by a word so short that it would be by chance.
    for filter in ["crypto login", "bad5c6", "7b1", "7b1bad5c6f000"] {
        assert!(!has(filter), "{filter:?}");
    }
}

#[test]
fn the_history_is_walked_from_where_the_list_ends_and_stops_when_told() {
    let repo = repo("walk");
    for n in 0..6 {
        write(&repo, "a.kt", &format!("{n}\n"));
        commit_all(&repo, &format!("Commit {n}"));
    }
    let log = repo.log(100).unwrap();
    let tip = &log[0];
    let walk = |skip: usize, most: usize, stop: bool| {
        let mut seen = Vec::new();
        let ended = repo.walk_log(tip, skip, &AtomicBool::new(stop), |c| {
            seen.push(c.subject);
            seen.len() < most
        });
        (seen, ended)
    };
    let all = ["Commit 3", "Commit 2", "Commit 1", "Commit 0"].map(str::to_string);
    assert_eq!(walk(2, 100, false), (all.to_vec(), Ok(())));
    assert_eq!(walk(2, 2, false), (all[..2].to_vec(), Ok(())));
    assert_eq!(walk(2, 100, true), (Vec::new(), Ok(())));
    assert_eq!(walk(50, 100, false), (Vec::new(), Ok(())));
    let mut same = Vec::new();
    repo.walk_log(tip, 0, &AtomicBool::new(false), |c| {
        same.push(c);
        true
    })
    .unwrap();
    let ids = |log: &[Commit]| log.iter().map(|c| (c.id.clone(), c.short.clone())).collect::<Vec<_>>();
    assert_eq!(ids(&same), ids(&log), "short ids too");
    let none = Commit { id: "0".repeat(40), ..tip.clone() };
    let ended = repo.walk_log(&none, 0, &AtomicBool::new(false), |_| true);
    assert!(ended.is_err(), "no such commit");
}

#[test]
fn a_staged_rename_and_a_staged_removal_can_be_committed() {
    let repo = repo("staged-rename");
    write(&repo, "ui/looper/Fader.kt", "class Fader\n");
    write(&repo, "Old.kt", "class Old\n");
    commit_all(&repo, "Add files");
    repo.run(&["mv", "ui/looper/Fader.kt", "Fader.kt"], None).unwrap();
    write(&repo, "Fader.kt", "class Fader(val level: Float)\n");
    repo.run(&["rm", "-q", "Old.kt"], None).unwrap();
    commit_all(&repo, "Move the fader");
    assert_eq!(repo.status().unwrap(), Vec::new());
    assert_eq!(repo.file_at("HEAD", "Fader.kt").as_deref(), Some(&b"class Fader(val level: Float)\n"[..]));
    assert_eq!(repo.file_at("HEAD", "ui/looper/Fader.kt"), None);
    assert_eq!(repo.file_at("HEAD", "Old.kt"), None);
}

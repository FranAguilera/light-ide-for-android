//! The local repository, through the `git` command the Mac already has: what
//! changed, the history, committing, discarding, reverting and squashing. Nothing here
//! talks to a remote; the only question asked about one is whether a commit
//! is already on it, read from what this Mac has.

use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

/// What happened to a file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Added,
    Modified,
    Deleted,
    /// Left half-merged: both sides changed it.
    Conflict,
}

/// A file that differs: in the working copy, or in a commit.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Change {
    /// From the top of the repository, with `/`.
    pub path: String,
    pub kind: Kind,
    /// Not tracked by git yet.
    pub new: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Commit {
    pub id: String,
    pub short: String,
    pub author: String,
    /// How long ago, as git says it.
    pub when: String,
    pub parents: Vec<String>,
    pub subject: String,
}

/// A commit as `git blame` names it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Blamed {
    pub id: String,
    pub author: String,
    /// Seconds since 1970, and the author's offset from UTC in seconds.
    pub time: i64,
    pub zone: i64,
    pub summary: String,
}

impl Blamed {
    pub fn short(&self) -> &str {
        &self.id[..self.id.len().min(8)]
    }

    /// The day it was made, where it was made: `2026-10-14`.
    pub fn date(&self) -> String {
        let (y, m, d) = civil((self.time + self.zone).div_euclid(86_400));
        format!("{y:04}-{m:02}-{d:02}")
    }
}

/// Who last changed each line of a file.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Blame {
    pub commits: Vec<Blamed>,
    /// For each line, from the first, its commit in `commits`; nothing for
    /// a line not committed yet.
    pub lines: Vec<Option<usize>>,
}

/// A repository, by its top folder.
#[derive(Clone, Debug)]
pub struct Repo {
    pub top: PathBuf,
    /// Settings put before every command; the tests give a name to commit as.
    pub extra: Vec<String>,
    /// Where discarded work goes in place of the Trash: for the tests.
    pub bin: Option<PathBuf>,
}

/// What `log` prints of a commit, for `parse_log`.
const LOG_FORMAT: &str = "--format=%H%x1f%h%x1f%an%x1f%ar%x1f%P%x1f%s%x1e";

/// The most of a file shown as text.
const LARGEST: usize = 4 * 1024 * 1024;

impl Repo {
    /// The repository `dir` is in, if any.
    pub fn open(dir: &Path) -> Option<Repo> {
        let repo = Repo { top: dir.to_path_buf(), extra: Vec::new(), bin: None };
        let top = repo.run(&["rev-parse", "--show-toplevel"], None).ok()?;
        let top = PathBuf::from(top.trim_end_matches(['\n', '\r']));
        top.is_dir().then_some(Repo { top, extra: Vec::new(), bin: None })
    }

    fn command(&self) -> Command {
        let mut git = Command::new("git");
        git.arg("-C").arg(&self.top).args(&self.extra);
        // Reading must not lock or rewrite the index behind another tool's
        // back, and nothing may stop to ask for a password or open an editor.
        git.env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_EDITOR", "true")
            .env("LC_ALL", "C")
            .stdin(Stdio::null());
        git
    }

    /// Runs git and gives what it printed, or the first line of its complaint.
    fn run(&self, args: &[&str], input: Option<&[u8]>) -> Result<String, String> {
        self.run_bytes(args, input).map(|out| String::from_utf8_lossy(&out).into_owned())
    }

    fn run_bytes(&self, args: &[&str], input: Option<&[u8]>) -> Result<Vec<u8>, String> {
        let mut git = self.command();
        git.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
        if input.is_some() {
            git.stdin(Stdio::piped());
        }
        let mut child = git.spawn().map_err(|e| format!("git could not start: {e}"))?;
        if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
            // Written from a thread: git may print before it has read it all.
            let input = input.to_vec();
            std::thread::spawn(move || stdin.write_all(&input));
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            let said = String::from_utf8_lossy(&out.stderr);
            let line = said.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("hint:"));
            Err(line.unwrap_or("git could not do that").trim_start_matches("fatal: ").to_string())
        }
    }

    /// The branch checked out, or the commit when none is.
    pub fn branch(&self) -> String {
        match self.run(&["symbolic-ref", "--short", "-q", "HEAD"], None) {
            Ok(name) if !name.trim().is_empty() => name.trim().to_string(),
            _ => match self.run(&["rev-parse", "--short", "HEAD"], None) {
                Ok(id) => format!("detached at {}", id.trim()),
                Err(_) => String::new(),
            },
        }
    }

    /// The commit HEAD is on; nothing before the first commit.
    pub fn head(&self) -> Option<String> {
        self.run(&["rev-parse", "--verify", "-q", "HEAD"], None).ok().map(|id| id.trim().to_string())
    }

    /// Every file that differs from the last commit, new ones included.
    pub fn status(&self) -> Result<Vec<Change>, String> {
        let out = self.run(&["status", "--porcelain=v1", "-z", "--untracked-files=all", "--no-renames"], None)?;
        Ok(merge_status(parse_status(&out)))
    }

    /// The folder git keeps its own files in: `.git`, or elsewhere for a
    /// worktree.
    pub fn git_dir(&self) -> Option<PathBuf> {
        let dir = self.run(&["rev-parse", "--absolute-git-dir"], None).ok()?;
        Some(PathBuf::from(dir.trim_end_matches(['\n', '\r'])))
    }

    /// Who last changed each line of `text`, the file `path` (from `top`)
    /// as the editor has it, unsaved edits included: lines not committed
    /// yet have nobody.
    pub fn blame(&self, path: &str, text: &str) -> Result<Blame, String> {
        let out = self.run(&["blame", "--porcelain", "--contents", "-", "--", path], Some(text.as_bytes()))?;
        Ok(parse_blame(&out))
    }

    /// One commit by its id, as `log` gives them.
    pub fn find_commit(&self, id: &str) -> Option<Commit> {
        let out = self.run(&["log", "-1", LOG_FORMAT, id, "--"], None).ok()?;
        parse_log(&out).into_iter().next()
    }

    /// The latest commits, newest first: empty before the first one.
    pub fn log(&self, most: usize) -> Result<Vec<Commit>, String> {
        let most = format!("-n{most}");
        match self.run(&["log", &most, LOG_FORMAT], None) {
            Ok(out) => Ok(parse_log(&out)),
            Err(_) if self.head().is_none() => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    /// Hands over the commits behind `tip`, newest first and without the
    /// first `skip`, one at a time as git finds them: a long history is
    /// never held whole. Ends early when `stop` is set or `each` says no.
    /// The short ids are cut to the length of `tip`'s: git looking for the
    /// shortest that will do takes nearly as long as all the rest.
    pub fn walk_log(
        &self,
        tip: &Commit,
        skip: usize,
        stop: &AtomicBool,
        mut each: impl FnMut(Commit) -> bool,
    ) -> Result<(), String> {
        let mut git = self.command();
        let format = LOG_FORMAT.replace("%h", "%H");
        git.args(["log", &format!("--skip={skip}"), &format, &tip.id, "--"]);
        let mut each = |mut commit: Commit| {
            commit.short.truncate(tip.short.len());
            each(commit)
        };
        let mut child = git
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("git could not start: {e}"))?;
        let mut early = false;
        if let Some(out) = child.stdout.take() {
            let mut out = std::io::BufReader::new(out);
            let mut record = Vec::new();
            while out.read_until(0x1e, &mut record).is_ok_and(|n| n > 0) {
                early = stop.load(Ordering::Relaxed)
                    || !parse_log(&String::from_utf8_lossy(&record)).into_iter().all(&mut each);
                if early {
                    let _ = child.kill();
                    break;
                }
                record.clear();
            }
        }
        let ended = child.wait().map_err(|e| e.to_string())?;
        if early || ended.success() {
            Ok(())
        } else {
            Err("git could not read the whole history".to_string())
        }
    }

    /// The files a commit changed, against its first parent.
    pub fn commit_files(&self, commit: &Commit) -> Result<Vec<Change>, String> {
        let base = ["diff-tree", "-r", "--no-renames", "--no-commit-id", "--name-status", "-z"];
        let out = match commit.parents.first() {
            Some(parent) => self.run(&[&base[..], &[parent.as_str(), commit.id.as_str()]].concat(), None)?,
            None => self.run(&[&base[..], &["--root", commit.id.as_str()]].concat(), None)?,
        };
        Ok(parse_name_status(&out))
    }

    /// The whole message of a commit.
    pub fn message(&self, id: &str) -> String {
        self.run(&["log", "-1", "--format=%B", id], None).map(|m| m.trim_end().to_string()).unwrap_or_default()
    }

    /// A file as a commit has it; nothing when the commit has no such file.
    pub fn file_at(&self, rev: &str, path: &str) -> Option<Vec<u8>> {
        self.run_bytes(&["cat-file", "blob", &format!("{rev}:{path}")], None).ok()
    }

    /// A file as it is on disk.
    pub fn file_now(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(self.top.join(path)).ok()
    }

    /// Commits these files as they are on disk, whatever else is staged, and
    /// gives the new commit.
    pub fn commit(&self, paths: &[String], message: &str) -> Result<String, String> {
        if paths.is_empty() {
            return Err("No files are ticked".to_string());
        }
        if message.trim().is_empty() {
            return Err("A commit needs a summary".to_string());
        }
        let list = nul_list(paths);
        let from_stdin = ["--pathspec-from-file=-", "--pathspec-file-nul"];
        // `git add` fails on a path gone from both the disk and the index, such as the old
        // name of a staged rename. Its removal is already staged, so leave it out here.
        let addable = self.addable(paths)?;
        if !addable.is_empty() {
            self.run(&[&["--literal-pathspecs", "add", "-A"][..], &from_stdin].concat(), Some(&nul_list(&addable)))?;
        }
        let commit = ["--literal-pathspecs", "commit", "--quiet", "--only", "--cleanup=whitespace", "-m", message];
        self.run(&[&commit[..], &from_stdin].concat(), Some(&list))?;
        self.head().ok_or_else(|| "The commit was not made".to_string())
    }

    fn addable(&self, paths: &[String]) -> Result<Vec<String>, String> {
        let on_disk = |path: &String| std::fs::symlink_metadata(self.top.join(path.trim_end_matches('/'))).is_ok();
        let gone: Vec<&str> = paths.iter().filter(|path| !on_disk(path)).map(String::as_str).collect();
        let mut indexed = HashSet::new();
        for chunk in gone.chunks(500) {
            let ls = [&["--literal-pathspecs", "ls-files", "-z", "--cached", "--"][..], chunk].concat();
            indexed.extend(self.run(&ls, None)?.split('\0').filter(|p| !p.is_empty()).map(str::to_string));
        }
        Ok(paths.iter().filter(|path| on_disk(path) || indexed.contains(*path)).cloned().collect())
    }

    /// Puts a file back as the last commit has it. What was on disk goes to
    /// the Trash first, so it can be got back.
    pub fn discard(&self, change: &Change) -> Result<(), String> {
        let file = self.top.join(&change.path);
        let committed = self.head().is_some() && self.file_at("HEAD", &change.path).is_some();
        if !committed {
            // A file new since the last commit: it goes to the Trash itself.
            if file.exists() {
                self.throw_away(&file).map_err(|e| format!("Could not move it to the Trash: {e}"))?;
            }
            let _ = self
                .run(&["--literal-pathspecs", "rm", "--cached", "-q", "--ignore-unmatch", "--", &change.path], None);
            return Ok(());
        }
        if let Ok(text) = std::fs::read(&file) {
            self.keep_copy(&file, &text)?;
        }
        self.run(&["--literal-pathspecs", "checkout", "-q", "HEAD", "--", &change.path], None).map(|_| ())
    }

    /// Puts many files back at once. What was on disk goes to the Trash
    /// first, as one folder with the files at their paths, so all of it can
    /// be got back; without that copy, nothing is touched. Gives how many
    /// were left alone: folders that are repositories of their own.
    pub fn discard_all(&self, changes: &[Change]) -> Result<usize, String> {
        let is_dir = |c: &Change| {
            std::fs::symlink_metadata(self.top.join(c.path.trim_end_matches('/'))).is_ok_and(|m| m.is_dir())
        };
        let (folders, files): (Vec<&Change>, Vec<&Change>) = changes.iter().partition(|c| is_dir(c));
        let paths: Vec<String> = files.iter().map(|c| c.path.clone()).collect();
        let committed = self.committed(&paths)?;
        self.keep_copies(&paths)?;
        let (old, new): (Vec<String>, Vec<String>) = paths.into_iter().partition(|p| committed.contains(p));
        let from_stdin = ["--pathspec-from-file=-", "--pathspec-file-nul"];
        if !new.is_empty() {
            for path in &new {
                match std::fs::remove_file(self.top.join(path)) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        return Err(format!("{path}: {e}. The files as they were are in the Trash"));
                    }
                    _ => {}
                }
            }
            let forget = ["--literal-pathspecs", "rm", "--cached", "-q", "--ignore-unmatch"];
            let _ = self.run(&[&forget[..], &from_stdin].concat(), Some(&nul_list(&new)));
        }
        if !old.is_empty() {
            let restore = ["--literal-pathspecs", "checkout", "-q", "HEAD"];
            self.run(&[&restore[..], &from_stdin].concat(), Some(&nul_list(&old)))?;
        }
        Ok(folders.len())
    }

    /// Which of these paths the last commit has.
    fn committed(&self, paths: &[String]) -> Result<HashSet<String>, String> {
        if self.head().is_none() {
            return Ok(HashSet::new());
        }
        // One question a line, so a name with a line break is asked alone.
        let (odd, plain): (Vec<&String>, Vec<&String>) = paths.iter().partition(|p| p.contains('\n'));
        let mut found: HashSet<String> =
            odd.into_iter().filter(|p| self.file_at("HEAD", p).is_some()).cloned().collect();
        if plain.is_empty() {
            return Ok(found);
        }
        let asked: String = plain.iter().map(|p| format!("HEAD:{p}\n")).collect();
        let out = self.run(&["cat-file", "--batch-check=%(objecttype)"], Some(asked.as_bytes()))?;
        let answers: Vec<&str> = out.lines().collect();
        if answers.len() != plain.len() {
            return Err("git did not say which files are in the last commit".to_string());
        }
        found.extend(plain.into_iter().zip(answers).filter(|(_, said)| *said == "blob").map(|(p, _)| p.clone()));
        Ok(found)
    }

    /// The remote branches this Mac knows of that have the commit.
    pub fn remote_branches_with(&self, id: &str) -> Vec<String> {
        self.run(&["branch", "-r", "--contains", id, "--format=%(refname:short)"], None)
            .map(|out| out.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect())
            .unwrap_or_default()
    }

    /// Makes the newest `count` commits one, with this message. The files,
    /// staged or not, are left as they are: the new commit has exactly what
    /// the newest one had. Gives HEAD before and after, for undoing.
    pub fn squash(&self, log: &[Commit], count: usize, message: &str) -> Result<(String, String), String> {
        squashable(log, count)?;
        if message.trim().is_empty() {
            return Err("A commit needs a message".to_string());
        }
        let (newest, oldest) = (&log[0], &log[count - 1]);
        if self.head().as_deref() != Some(newest.id.as_str()) {
            return Err("The branch moved since the history was read".to_string());
        }
        if let Some(remote) = self.remote_branches_with(&oldest.id).first() {
            return Err(format!("{} is already on {remote}: squashing would rewrite it there", oldest.short));
        }
        let tree = format!("{}^{{tree}}", newest.id);
        let mut args = vec!["commit-tree", tree.as_str(), "-F", "-"];
        if let Some(base) = oldest.parents.first() {
            args.extend(["-p", base.as_str()]);
        }
        let made = self.run(&args, Some(clean_message(message).as_bytes()))?.trim().to_string();
        let what = format!("Light IDE: squash {count} commits");
        self.run(&["update-ref", "-m", &what, "HEAD", &made, &newest.id], None)?;
        Ok((newest.id.clone(), made))
    }

    /// Makes a new commit that takes back what one commit did; that commit
    /// stays in the history, so this is safe for one already pushed. When it
    /// does not apply cleanly, everything is put back as it was. Gives the
    /// new commit.
    pub fn revert(&self, commit: &Commit) -> Result<String, String> {
        if commit.parents.len() > 1 {
            return Err(format!("{} is a merge: there are two sides to go back to", commit.short));
        }
        let under_way = || self.run(&["rev-parse", "-q", "--verify", "REVERT_HEAD"], None).is_ok();
        if under_way() {
            return Err("Another revert is under way in this repository: finish it or abort it first".to_string());
        }
        const IN_THE_WAY: &str =
            "it would touch files you have changed, or something is staged. Commit or discard that first";
        // With nothing staged before, all that is staged after is the revert's.
        if !self.run(&["diff", "--cached", "--name-only", "-z"], None)?.is_empty() {
            return Err(IN_THE_WAY.to_string());
        }
        let Err(why) = self.run(&["revert", "--no-edit", &commit.id], None) else {
            return self.head().ok_or_else(|| "The commit was not made".to_string());
        };
        if !under_way() {
            if why.contains("local changes") || why.contains("untracked working tree files") {
                return Err(IN_THE_WAY.to_string());
            }
            let staged = self.run(&["diff", "--cached", "--name-only", "-z"], None)?;
            if staged.is_empty() {
                return Err("there is nothing left of it to take back. Nothing was changed".to_string());
            }
            // The files were ready and the commit failed: a signature, or a
            // hook that said no. Files with other changes are left alone.
            self.run(&["reset", "-q", "--merge", "HEAD"], None)
                .map_err(|e| format!("{why}. The files it changed are staged, and could not be put back: {e}"))?;
            return Err(format!("the commit could not be made ({why}). Nothing was changed"));
        }
        let clash = self.run(&["diff", "--name-only", "--diff-filter=U", "-z"], None).unwrap_or_default();
        self.run(&["revert", "--abort"], None)
            .map_err(|e| format!("it does not apply cleanly, and the revert could not be taken back: {e}"))?;
        let files: Vec<&str> = clash.split('\0').filter(|f| !f.is_empty()).collect();
        Err(match files[..] {
            [] => format!("{why}. Nothing was changed"),
            [file] => format!("later commits changed the same lines of {file}. Nothing was changed"),
            [file, ..] => {
                format!(
                    "later commits changed the same lines of {file} and {} more. Nothing was changed",
                    files.len() - 1
                )
            }
        })
    }

    /// Moves HEAD back from `now` to `before`, if it is still on `now`:
    /// undoes a commit or a squash. The files are not touched, so what the
    /// commit had shows as changes again.
    pub fn move_head(&self, now: &str, before: &str) -> Result<(), String> {
        self.run(&["update-ref", "-m", "Light IDE: undo", "HEAD", before, now], None).map(|_| ())
    }
}

/// Paths for `--pathspec-file-nul`.
fn nul_list(paths: &[String]) -> Vec<u8> {
    let mut list = Vec::new();
    for path in paths {
        list.extend_from_slice(path.as_bytes());
        list.push(0);
    }
    list
}

impl Repo {
    /// Moves a file to the Trash.
    fn throw_away(&self, file: &Path) -> Result<(), String> {
        match &self.bin {
            Some(bin) => {
                let name = file.file_name().unwrap_or_default();
                std::fs::create_dir_all(bin)
                    .and_then(|_| std::fs::rename(file, bin.join(name)))
                    .map_err(|e| e.to_string())
            }
            None => trash::delete(file).map_err(|e| e.to_string()),
        }
    }

    /// Keeps copies of the files there are in the Trash, in one folder.
    fn keep_copies(&self, paths: &[String]) -> Result<(), String> {
        let stamp =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let temp = std::env::temp_dir().join(format!("lightdroid-discarded-{}-{stamp}", std::process::id()));
        let name = self.top.file_name().unwrap_or_default().to_string_lossy();
        let folder = temp.join(format!("Discarded changes in {name}"));
        let copy = |path: &String| -> std::io::Result<()> {
            let (from, to) = (self.top.join(path), folder.join(path));
            let Ok(kind) = std::fs::symlink_metadata(&from) else { return Ok(()) };
            if let Some(dir) = to.parent() {
                std::fs::create_dir_all(dir)?;
            }
            if kind.is_symlink() {
                std::os::unix::fs::symlink(std::fs::read_link(&from)?, to)
            } else {
                std::fs::copy(&from, to).map(|_| ())
            }
        };
        let kept = paths.iter().try_for_each(|path| copy(path).map_err(|e| format!("{path}: {e}"))).and_then(|_| {
            if folder.exists() {
                self.throw_away(&folder)
            } else {
                Ok(())
            }
        });
        // Empty once the folder is in the Trash; copies of ours otherwise.
        let _ = std::fs::remove_dir_all(&temp);
        kept.map_err(|e| format!("Could not keep copies in the Trash, so nothing was discarded: {e}"))
    }

    /// Keeps a copy of a file's text in the Trash, under its own name.
    fn keep_copy(&self, file: &Path, text: &[u8]) -> Result<(), String> {
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let stamp =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("lightdroid-discarded-{}-{stamp}", std::process::id()));
        let copy = dir.join(&name);
        let kept = std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(&copy, text))
            .map_err(|e| e.to_string())
            .and_then(|_| self.throw_away(&copy));
        let _ = std::fs::remove_dir(&dir);
        kept.map_err(|e| format!("Could not keep a copy in the Trash, so nothing was discarded: {e}"))
    }
}

/// A message as git would keep it: no blank lines at the ends, no spaces at
/// the ends of lines, and one line break at the end. Lines starting with `#`
/// stay: `#123` is a ticket here, not a comment.
pub fn clean_message(message: &str) -> String {
    let lines: Vec<&str> = message.lines().map(str::trim_end).collect();
    let mut text = lines.join("\n").trim_matches('\n').to_string();
    while text.contains("\n\n\n") {
        text = text.replace("\n\n\n", "\n\n");
    }
    text.push('\n');
    text
}

/// Whether the newest `count` commits of `log` can be made one: two or
/// more, one after another, with no merge among them.
pub fn squashable(log: &[Commit], count: usize) -> Result<(), String> {
    if count < 2 {
        return Err("Pick two or more commits".to_string());
    }
    if count > log.len() {
        return Err("Those commits are not all in the history".to_string());
    }
    for (i, commit) in log[..count].iter().enumerate() {
        if commit.parents.len() > 1 {
            return Err(format!("{} is a merge: only a straight run of commits can be squashed", commit.short));
        }
        let next = log.get(i + 1).filter(|_| i + 1 < count);
        if let Some(next) = next {
            if commit.parents.first() != Some(&next.id) {
                return Err("Only commits that follow one another can be squashed".to_string());
            }
        }
    }
    Ok(())
}

/// The message offered for a squash: each commit's, oldest first.
pub fn squash_message(messages: &[String]) -> String {
    messages.iter().rev().map(|m| m.trim()).filter(|m| !m.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// What `git status --porcelain=v1 -z --no-renames` says.
pub fn parse_status(out: &str) -> Vec<Change> {
    out.split('\0')
        .filter_map(|entry| {
            // Two flags and a space, then the path.
            let (code, path) = (entry.get(..2)?, entry.get(3..).filter(|p| !p.is_empty())?);
            let mut flags = code.chars();
            let (x, y) = (flags.next()?, flags.next()?);
            let conflict = matches!((x, y), ('D', 'D') | ('A', 'A') | ('U', _) | (_, 'U'));
            let kind = if conflict {
                Kind::Conflict
            } else if x == '?' || x == 'A' {
                Kind::Added
            } else if x == 'D' || y == 'D' {
                Kind::Deleted
            } else {
                Kind::Modified
            };
            Some(Change { path: path.to_string(), kind, new: x == '?' })
        })
        .collect()
}

/// One row per file, in order. A file that is staged as deleted but is on
/// disk shows twice in git's list, deleted and new; here, where a commit
/// takes files as they are on disk, it is one changed file.
pub fn merge_status(mut changes: Vec<Change>) -> Vec<Change> {
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    let mut out: Vec<Change> = Vec::with_capacity(changes.len());
    for change in changes {
        match out.last_mut() {
            Some(last) if last.path == change.path => {
                if last.kind != change.kind && last.kind != Kind::Conflict && change.kind != Kind::Conflict {
                    *last = Change { path: change.path, kind: Kind::Modified, new: false };
                }
            }
            _ => out.push(change),
        }
    }
    out
}

/// What `git diff-tree --name-status -z` says: a status, a path, and so on.
pub fn parse_name_status(out: &str) -> Vec<Change> {
    let mut parts = out.split('\0').filter(|part| !part.is_empty());
    let mut files = Vec::new();
    while let (Some(status), Some(path)) = (parts.next(), parts.next()) {
        let kind = match status.chars().next() {
            Some('A') => Kind::Added,
            Some('D') => Kind::Deleted,
            Some('U') => Kind::Conflict,
            _ => Kind::Modified,
        };
        files.push(Change { path: path.to_string(), kind, new: false });
    }
    files
}

/// What the `git log` format of `Repo::log` says.
pub fn parse_log(out: &str) -> Vec<Commit> {
    out.split('\x1e')
        .filter_map(|record| {
            let mut field = record.trim_start_matches(['\n', '\r']).splitn(6, '\x1f');
            let id = field.next()?.to_string();
            if id.len() < 7 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            Some(Commit {
                id,
                short: field.next()?.to_string(),
                author: field.next()?.to_string(),
                when: field.next()?.to_string(),
                parents: field.next()?.split_whitespace().map(str::to_string).collect(),
                subject: field.next().unwrap_or("").trim_end().to_string(),
            })
        })
        .collect()
}

/// The words of a filter, as `matches` wants them.
pub fn filter_words(filter: &str) -> Vec<String> {
    filter.split_whitespace().map(str::to_lowercase).collect()
}

/// Whether a commit has every word, in any case: in its title or its author,
/// or as the start of its id. A word needs four characters to count as an id:
/// shorter ones would match commits by chance.
pub fn matches(commit: &Commit, words: &[String]) -> bool {
    let (subject, author) = (commit.subject.to_lowercase(), commit.author.to_lowercase());
    words.iter().all(|w| subject.contains(w) || author.contains(w) || (w.len() >= 4 && commit.id.starts_with(w)))
}

/// What `git blame --porcelain` says.
pub fn parse_blame(out: &str) -> Blame {
    let mut blame = Blame::default();
    let mut known: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    let mut current: Option<(usize, usize)> = None;
    for line in out.lines() {
        if line.starts_with('\t') {
            continue;
        }
        let mut words = line.split(' ');
        let first = words.next().unwrap_or("");
        if first.len() == 40 && first.bytes().all(|b| b.is_ascii_hexdigit()) {
            let Some(at) = words.nth(1).and_then(|n| n.parse::<usize>().ok()).filter(|n| *n > 0) else { continue };
            let next = blame.commits.len();
            let index = *known.entry(first).or_insert(next);
            if index == next {
                blame.commits.push(Blamed { id: first.to_string(), ..Default::default() });
            }
            if blame.lines.len() < at {
                blame.lines.resize(at, None);
            }
            blame.lines[at - 1] = Some(index);
            current = Some((index, at));
            continue;
        }
        let Some((index, _)) = current else { continue };
        let commit = &mut blame.commits[index];
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        match key {
            "author" => commit.author = value.to_string(),
            "author-time" => commit.time = value.parse().unwrap_or(0),
            "author-tz" => commit.zone = zone_seconds(value),
            "summary" => commit.summary = value.to_string(),
            _ => {}
        }
    }
    // Lines not committed yet carry git's id of all zeros.
    if let Some(zero) = blame.commits.iter().position(|c| c.id.bytes().all(|b| b == b'0')) {
        for line in &mut blame.lines {
            if *line == Some(zero) {
                *line = None;
            }
        }
    }
    blame
}

/// `+0200` as seconds.
fn zone_seconds(zone: &str) -> i64 {
    let (sign, digits) = match zone.as_bytes().first() {
        Some(b'-') => (-1, &zone[1..]),
        Some(b'+') => (1, &zone[1..]),
        _ => (1, zone),
    };
    let n: i64 = digits.parse().unwrap_or(0);
    sign * (n / 100 * 3600 + n % 100 * 60)
}

/// The calendar day `days` after 1970-01-01.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// A file's bytes as text to show, or why they are not shown.
pub fn as_text(bytes: Option<Vec<u8>>) -> Result<String, &'static str> {
    let bytes = bytes.unwrap_or_default();
    if bytes.len() > LARGEST {
        return Err("This file is too large to show");
    }
    if bytes[..bytes.len().min(8000)].contains(&0) {
        return Err("This is a binary file");
    }
    String::from_utf8(bytes).map_err(|_| "This file is not UTF-8 text")
}

#[cfg(test)]
#[path = "./git_test.rs"]
mod git_test;

# Privacy and security

It is meant for code that is not allowed to leave the machine, so it has no
network code: no telemetry, no account, no update check, no AI service. Below
is what it does, with a way to check each point yourself, so a reviewer does
not have to take any of it on trust.

| Area | What it does | How to check |
|---|---|---|
| Network | Opens no connections: no telemetry, no update checks, no accounts, no AI service. It never starts a browser, and the library that could is left out of the build: a web link clicked in a Markdown file is copied to the clipboard. | `grep -rn "std::net" crates` finds nothing, and `cargo tree --target aarch64-apple-darwin` lists no HTTP, TLS, socket or browser-launching library. Or watch the app in a network monitor. |
| Your code | Read, indexed and searched on your Mac only. The index is a SQLite file in `.lightdroid/` inside the project, which git ignores and which is safe to delete. | `git status` in your project after a session shows only your own edits. |
| Files it writes | Only what you edit, that index, and its settings in the usual per-user application folder, with a copy of any colour scheme you import. Paths taken from the index are refused unless they stay inside the project. | Search the code for `in_project`. |
| Programs it starts | Gradle or your build command when you build, install or test; `adb`, `emulator` and `aapt2` from the Android SDK; `git`, never to fetch, pull or push; macOS `open` when you ask. Each one, and when, is listed in [Every program it starts](#every-program-it-starts). | Search the code for `Command::new`. |
| Files it reads outside the project | When you click the project's name: the name (`settings.gradle`) and branch (`.git/HEAD`) of the projects you opened before, whose folders are kept in its settings. When you open **Import Colour Scheme…**: the names of the colour scheme files in the settings folders of Android Studio and IntelliJ IDEA, and the one you pick. In a git worktree, or a project inside a bigger repository: that repository's `.git` folder, for the branch and the latest commit. | Search the code for `refresh_projects`, `schemes_in_ides` and `git_dir`. |
| Git | Local only. Branches and commits are compared as they are on this Mac; remote branches are not listed. Commits that a remote branch on this Mac already has are never squashed. | |
| Supply chain | You build it yourself from source. Every dependency is pinned by version and checksum in `Cargo.lock`, and checked against the [RustSec advisory database](https://rustsec.org) on every pull request and every merge to `main`. The same check also runs once a week, to catch advisories published when nothing changed. | The **Dependency audit** badge at the top, or `cargo audit` locally. |
| Releases | A release is the tagged source and its notes; no built app is attached. With it come the source as an archive, the list of every dependency (an SPDX SBOM), their SHA-256 checksums, and GitHub's signed statement that the archive was made by this repository's release workflow. The release build, which proves the tag compiles, downloads its dependencies first and then compiles with the network refused. | [Checking that a build was not tampered with](#checking-that-a-build-was-not-tampered-with) |
| Updates | None are downloaded. You update by pulling the repository and running `./install.sh`, or with `brew upgrade`. | |

Gradle, adb and the emulator use the network as they always do.

## Every program it starts

Nothing else is started: these are all the `Command::new` calls in the code.

| Program | When | What for |
|---|---|---|
| The project's `./gradlew`, or the command set beside Install | Install, Build or Test | Building, installing and running tests |
| `adb devices -l` | Once a project with an Android SDK is open: every 3 seconds while the device menu or Logcat is open, an emulator started from the menu is booting, or a build is running; otherwise every 30 seconds; and at once when the device menu opens or Install finds no device | Keeping the device menu current |
| `adb -s <device> emu avd name` | With each of those checks, for each running emulator | The emulator's name for the menu |
| `emulator -list-avds` | On every tenth of those checks, and when the device menu opens | The emulators that can be started |
| `emulator -avd <name>` | When you start an emulator from the device menu | Starting it |
| `adb -s <device> logcat` | While the Logcat tab is on screen, not paused, with a device selected | Streaming its log |
| `adb -s <device> shell ps` | While Logcat is streaming, at most once a second, when it meets a process it has not named yet | Naming the app each log line comes from |
| `aapt2 dump packagename` | After an install | The app id, to start the app |
| `adb -s <device> shell monkey -p <app id> …` | After an install | Starting the app that was installed |
| `git` to read: `status`, `log`, `diff`, `diff-tree`, `show`, `cat-file`, `blame`, `rev-parse`, `symbolic-ref`, `branch`, `for-each-ref`, `check-ignore` | While a project in a git repository is open, mostly when a file changes, or when you open the Changes and History window or search in it | What changed, the history, blame, branches, and which files git ignores |
| `git` to change: `add`, `commit`, `commit-tree`, `checkout`, `rm --cached`, `revert`, `reset --merge`, `update-ref` | Only when you commit, discard, revert, squash or undo in the Changes and History window | Doing what you asked |
| `open` (macOS) | When you choose Reveal in Finder, Open in Terminal or Open in Android Studio | Handing the file to that app |

`git` runs with `GIT_TERMINAL_PROMPT=0`, so it can never stop to ask for a
password, and `GIT_OPTIONAL_LOCKS=0`, so reading never locks the repository
behind another tool's back. `branch -r` lists the remote branches this Mac
already knows about, without going online.

As with any tool that runs git, a repository's own settings apply when it is
opened. A repository from someone you do not trust can set options, such as
`core.fsmonitor`, that make `git status` run a program of its choosing. That is
true of Android Studio and of git in a terminal too; open only repositories you
would also trust there.

## Checking that a build was not tampered with

The release is the source, and the strongest check is to build it yourself:
`./install.sh` and Homebrew both compile the tagged commit on your machine.
What goes into that build is fixed: the Rust version in `rust-toolchain.toml`
(used by `install.sh`, CI and the Homebrew formula), and every dependency
at the exact version and checksum recorded in `Cargo.lock`, which the build
refuses to change (`--locked`). The release workflow goes one step further:
it downloads the dependencies first, then builds with the network refused
(`--frozen --offline`).

A release has no app to download: macOS refuses to open a downloaded app
that Apple has not signed off, and one built on your own Mac opens without
that question. No checksum of a built app is published either: two Macs do
not produce the same bytes, so it would match nobody's build.

What a release does carry can be checked without trusting its page. With the
[GitHub CLI](https://cli.github.com), for version 0.4.0:

```bash
gh release download v0.4.0 -R FranAguilera/light-ide-for-android
```

```bash
shasum -a 256 -c checksums.txt
```

```bash
gh attestation verify light-ide-for-android-0.4.0.tar.gz -R FranAguilera/light-ide-for-android
```

The first fetches the source archive, `light-ide-for-android-0.4.0.spdx.json`
(every dependency with its version and licence) and `checksums.txt`. The last
asks GitHub's public record whether that exact archive was made by this
repository's release workflow. The Homebrew formula has a check of its own:
it names the commit the tag must be on.

To sign a build with your own Developer ID, name the identity when installing,
then notarize the app with Apple's `notarytool`:

```bash
CODESIGN_IDENTITY="Developer ID Application: Your Name (TEAMID)" ./install.sh
```

The version lives in one place, `[workspace.package]` in `Cargo.toml`.

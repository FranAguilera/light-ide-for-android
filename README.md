# Light IDE for Android

[![CI](https://github.com/FranAguilera/light-ide-for-android/actions/workflows/ci.yml/badge.svg)](https://github.com/FranAguilera/light-ide-for-android/actions/workflows/ci.yml)
[![Dependency audit](https://github.com/FranAguilera/light-ide-for-android/actions/workflows/audit.yml/badge.svg)](https://github.com/FranAguilera/light-ide-for-android/actions/workflows/audit.yml)
[![Release](https://img.shields.io/github/v/release/FranAguilera/light-ide-for-android)](https://github.com/FranAguilera/light-ide-for-android/releases/latest)
[![License](https://img.shields.io/github/license/FranAguilera/light-ide-for-android)](LICENSE)

A small, fast editor and code navigator for Android projects, for macOS. It
opens big Kotlin and Java repositories in seconds because it never runs a
Gradle sync, and it has no network code at all.

It is designed for big Android repositories, where a full IDE takes a long
time to sync and index before you can do anything. Reading code, jumping
around and making small changes should not have to wait for that. It keeps
the Android Studio keys (double Shift, ⌘O, ⌘B, ⌥F7), so there is nothing new
to learn.

![The editor with a Kotlin class open, the project tree on the left and the usages of an interface listed below](docs/screenshots/editor-usages.png)

Opening [Now in Android](https://github.com/android/nowinandroid) with no
index yet, in real time: the 310 files are indexed before the first second is
over, then go to class and find usages. The clip is a GIF at 12 frames a
second, so the app itself moves more smoothly than it does here.

![The project opens, "Indexing…" in the status bar turns into "310 files · 37 modules" at once, a class is found by name and opened, and its interface's usages are listed](docs/screenshots/open-project.gif)

| Hover a name for its declaration | Compare the project with a branch |
|---|---|
| ![A card under a type name showing its declaration and module](docs/screenshots/hover-card.png) | ![A changed file beside its version on another branch, with the list of changed files on the left](docs/screenshots/compare-branch.png) |
| Vector drawables and SVG next to their code | Go to class or function |
| ![A vector drawable's XML beside its picture](docs/screenshots/drawable-preview.png) | ![The go-to-class search box](docs/screenshots/go-to-class.png) |
| IDE Light | Evergreen, or the colour scheme you use in Android Studio |
| ![The editor in the IDE Light theme](docs/screenshots/theme-light.png) | ![The editor in the Evergreen theme](docs/screenshots/theme-evergreen.png) |

<sub>The project in the screenshots is [Now in Android](https://github.com/android/nowinandroid) (© Google, Apache 2.0).</sub>

## What it does

- Search everywhere, go to class, file and declaration, find usages and
  implementations, file structure, back and forward. The answers come from a
  local index, so they never wait for a build.
- Rename across the project, find and replace in files, split view, change
  marks in the gutter, and a card with a name's declaration when you hover it.
- Install and start the app on a device or emulator, run the tests of a file
  or of a whole folder, and read Logcat with filters like `tag:`, `package:`
  and `is:crash`.
- Compare a file, or the whole project, with a local branch or commit.
- Commit, look through the history and squash commits in a window of its
  own (⌘0), for the repository on your Mac only: it never fetches, pulls or
  pushes.
- Red underlines in Kotlin and Java files: brackets without a partner and
  other broken syntax as you type, and the compiler's errors from the last
  build on the names they are about.
- Names are suggested as you type in Kotlin and Java files (experimental):
  those of the file, keywords and the project's classes and top-level
  functions, with the import added. Dart, Rust and Swift files get the same
  list from their own language's files, without the import.
- Rust, Swift, Objective-C and Dart files are indexed too, more lightly: go
  to a type or a function by name, find usages, file structure. This is for
  the iOS, Flutter and native code that sits beside the Android code in a
  shared repository.
- Bazel files are indexed: ⌘B on a label such as `//app:lib` opens the target
  in its `BUILD` file, on a macro or a rule its `.bzl` file, and find usages
  lists the labels that name a target.
- Version catalogs: ⌘B on `libs.androidx.core` opens its line in
  `libs.versions.toml`, and from there the version it refers to.
- All of these are coloured, and so are shell scripts, JSON, TOML, YAML
  (`pubspec.yaml`) and HTML.
- PNG files, vector drawables and SVG files are shown as pictures.
- Three colour themes, and the editor colour scheme you use in Android Studio
  can be imported.
- Navigation does not care what builds the project: Gradle, Bazel, Buck or
  nothing at all. A backend or plain JVM project works too, with the Android
  buttons unused.

About 12,800 source files are indexed in around 3 seconds on a 2021 MacBook
Pro (M1 Pro, 16 GB). After an edit only the changed files are read again,
which takes well under a second.

## What it is not

It does not replace Android Studio. Code completion is by name only, with no
knowledge of types; there is no type checking, no debugger and no Compose
preview. A wrong type or a name that does not exist is only underlined after
a build has said so. Names are matched from the text, so find usages can list
a same-named function of another class that Android Studio would rule out.
For an exact answer, Android Studio is still the tool. [What it gets wrong](#what-it-gets-wrong) has the details.

## How it works

Every `.kt` and `.java` file is parsed with tree-sitter into a local SQLite
file. Rust, Swift, Objective-C and Dart files (`.rs`, `.swift`, `.m`, `.mm`,
`.dart`) go
into the same index through a small scanner of their own, written for this
project, which reads declarations and usages from the words of the file.
Bazel's files (`BUILD`, `.bzl`, `MODULE.bazel`) have another such reader.
Indexing never runs Gradle or Bazel and never resolves types, which is why it is
quick. Two parts do know about Gradle: the module dependency graph is read
from `build.gradle(.kts)` files, and the Install and Test buttons run
`./gradlew` unless you point them at something else.

## Privacy and security

It is meant for code that is not allowed to leave the machine, so it has no
network code: no telemetry, no account, no update check, no AI service. Below
is what it does, with a way to check each point yourself, so a reviewer does
not have to take any of it on trust.

| Area | What it does | How to check |
|---|---|---|
| Network | Opens no connections: no telemetry, no update checks, no accounts, no AI service. It never starts a browser, and the library that could is left out of the build: a web link clicked in a Markdown file is copied to the clipboard. | `grep -rn "std::net" crates` finds nothing, and `cargo tree --target aarch64-apple-darwin` lists no HTTP, TLS, socket or browser-launching library. Or watch the app in a network monitor. |
| Your code | Read, indexed and searched on your Mac only. The index is a SQLite file in `.lightdroid/` inside the project, which git ignores and which is safe to delete. | `git status` in your project after a session shows only your own edits. |
| Files it writes | Only what you edit, that index, and its settings in the usual per-user application folder, with a copy of any colour scheme you import. Paths taken from the index are refused unless they stay inside the project. | Search the code for `in_project`. |
| Programs it starts | The project's `./gradlew` (or the command you configured) for Install and Test; `adb`, `emulator` and `aapt2` from the Android SDK; `git` to read committed files, branches and what is ignored, and to commit, discard and squash when you ask in the Changes and History window, never to fetch, pull or push; macOS `open` for Reveal in Finder, Open in Terminal and Open in Android Studio. | Search the code for `Command::new`. |
| Files it reads outside the project | Only when you open **Import Colour Scheme…**: the names of the colour scheme files in the settings folders of Android Studio and IntelliJ IDEA, and the one you pick. | Search the code for `schemes_in_ides`. |
| Git | Local only. Branches and commits are compared as they are on this Mac; remote branches are not listed. Commits that a remote branch on this Mac already has are never squashed. | |
| Supply chain | You build it yourself from source. Every dependency is pinned by version and checksum in `Cargo.lock`, and checked against the [RustSec advisory database](https://rustsec.org) on every pull request and every merge to `main`. The same check also runs once a week, to catch advisories published when nothing changed. | The **Dependency audit** badge at the top, or `cargo audit` locally. |
| Releases | A release is the tagged source and its notes; no built app is attached. With it come the source as an archive, the list of every dependency (an SPDX SBOM), their SHA-256 checksums, and GitHub's signed statement that the archive was made by this repository's release workflow. The release build, which proves the tag compiles, downloads its dependencies first and then compiles with the network refused. | [Checking that a build was not tampered with](#checking-that-a-build-was-not-tampered-with) |
| Updates | None are downloaded. You update by pulling the repository and running `./install.sh`, or with `brew upgrade`. | |

Gradle, adb and the emulator use the network as they always do.

## Quick start

You need macOS (built and tested on Apple silicon), [Rust](https://rustup.rs)
and, for the Install button, the Android SDK.

```bash
./install.sh
```

Then open **Light IDE for Android** from `~/Applications`, the Applications
folder inside your home folder, not the main one (in Finder: **Go → Go to
Folder…** and type `~/Applications`), or from Spotlight. Then choose **File → Open Project…** and pick your Android project's folder. It is
indexed straight away, and reopened the next time you start the app. The
project's name at the top left of the window opens another one.

The first build takes a few minutes; the Rust version is pinned in
`rust-toolchain.toml` and rustup fetches it automatically. To update later,
pull and run `./install.sh` again.

From a terminal, `lightdroid path/to/android/repo` opens the same app on that
project, and `lightdroid` alone reopens the last one.

### With Homebrew

The repository is its own tap. Homebrew builds the tagged source on your Mac,
so no prebuilt app is downloaded. The formula names the release's tag and the
commit it is on, and Homebrew refuses the tag if it has been moved. The
compiler is the Rust version pinned in `rust-toolchain.toml`, the same one
`./install.sh` and CI use: Homebrew installs `rustup`, which fetches and
verifies that version into the build folder. It also asks for up-to-date
Xcode Command Line Tools. `./install.sh` above needs only Rust.

```bash
brew tap franaguilera/lightdroid https://github.com/FranAguilera/light-ide-for-android
```

Homebrew refuses formulae from a tap it does not know until you say you trust
it. The formula is [Formula/lightdroid.rb](Formula/lightdroid.rb), about 40
lines, if you want to read it first:

```bash
brew trust franaguilera/lightdroid
```

```bash
brew install lightdroid
```

Then `lightdroid path/to/android/repo`. `brew upgrade lightdroid` updates it.

## Using the editor

- Project tree, tabbed editor with syntax colours, and Build, Find and Logcat
  panels. The tree leaves out what git ignores; its "•••" menu shows it again.
- The menu bar has the same actions as the keys, under File, Edit, View,
  Navigate, Code, Refactor, Build, Run and Git.
- The index is built when a project opens and updated on every save. It lives
  in `.lightdroid/` inside the project; that folder ignores itself, so git never lists
  it as a change, and deleting it is safe.
- The project tree follows the editor: it expands and scrolls to the open file.
- A Kotlin or Java file opens at its first declaration: the licence comment
  and the imports are a scroll up.
- Experimental: two letters of a name bring up a list of what they could
  start. First the names written in the file, then keywords, then the
  project's classes, objects and top-level functions with their package.
  ↑ and ↓ choose, Tab or Enter takes the choice and adds its import, Esc
  closes the list, and ⌃Space brings it up after one letter. Nothing knows
  the type of what is left of a dot, so after a dot only the names this file
  already uses after a dot are offered. Classes of the Android SDK and of
  libraries are not in the index, so they are offered only once the file
  names them. It can be turned off under ⚙ Settings.
- A red underline marks a problem, and the line's number turns red; point at
  it to read what is wrong. There are two kinds. Syntax, a moment after you
  stop typing: a string or comment that is never closed, a bracket that is
  never closed or that nothing opens, and what the parser cannot read. When
  the mistake is in a change since the last commit, the mark is put on that
  change. And the errors of the last Build, Install or Run
  Test, taken from the compiler's own output, so they are exact but only as
  new as that build: a mark follows its line when you add lines above it and
  goes when you change the line. An error line in the Build panel opens the
  file at that place when clicked.
- Device menu lists connected devices and starts emulators; Install runs the
  command in the toolbar (default `:app:installDebug`), then starts the app.

| Key | Action |
|---|---|
| ⇧⇧ (double Shift) | Search everywhere (files and symbols) |
| ⌘O | Go to class, function or property |
| ⌘⇧O | Go to file (any file; `upvm` finds `UserProfileViewModel.kt`) |
| ⌘E | Recent files |
| ⌘F12 | File structure |
| ⌘L | Go to line (`120` or `120:8`) |
| ⌘B / ⌘-click | Go to declaration (on `R.drawable.icon` and the like, the resource; on a Bazel label, the target; on `libs.…` in a Gradle file, the catalog line) |
| ⌥F7 | Find usages |
| ⇧F6 | Rename a class, function or property across the project |
| ⌘N | New file, with a choice of kind |
| ⌘⌥B | Find implementations |
| ⌘F | Find in this file (Enter next, ⇧Enter previous, Esc close) |
| ⌘R | Replace in this file |
| ⌘⇧F | Find in files (match case, whole words, file mask, one folder) |
| ⌘⇧R | Replace in files: find, review the results, then Replace all |
| ⌘[ / ⌘] (or ⌘⌥← / ⌘⌥→) | Back / forward |
| ⌘⇧[ / ⌘⇧] (or ⌃⇧Tab / ⌃Tab) | Previous / next tab |
| ⌘/ | Comment or uncomment the line |
| ⌘D | Duplicate the line |
| ⌘⌫ | Delete the line |
| ⌃R (or ⇧F10) | Install: build, install and start the app |
| ⌃⇧R | Run the tests in the open test file |
| ⌘F2 | Stop the build |
| ⌘1 / ⌘3 / ⌘4 / ⌘6 | Project / Find / Build / Logcat panel |
| ⌘0 | Changes and History window |
| ⇧Esc | Hide the bottom panel |
| ⌘ + scroll wheel (or pinch) | Text size, of the code or of the bottom panel, whichever the pointer is over |
| ⌘S | Save (closing a tab or quitting also saves) |
| ⌘W | Close tab |

Right-click a tab for Close, Close Other Tabs, Close All Tabs, Close Tabs to
the Left/Right, **Split Right** and **Split Down** (a test beside the class it
tests), Copy Path, Reveal in Finder and Rename File. A file shows in one pane
at a time; clicking a pane, or the tab of its file, moves the keyboard there.

There are three colour themes under ⚙ Settings (also **Settings…**, ⌘, in the
menu bar). **IDE Dark**, the one it starts with and the one in the
screenshots above, and **IDE Light** follow the classic dark and light
colours of JetBrains-style IDEs. **Evergreen** has One Dark's colours with
green properties, set in Monaco with more room between the lines.

**Import Colour Scheme…** there takes an `.icls` editor colour scheme from
Android Studio or IntelliJ IDEA: the schemes found on this Mac are listed by
name, or pick a file. The scheme's colours, font and line spacing are used for
the code, and what is around the code stays IDE Dark or IDE Light. The file is
copied beside the editor's settings and nothing is sent anywhere.

The field beside **Install** (also under ⚙ Settings) says what Install runs.
Gradle tasks such as `:app:installDebug` go to the project's `./gradlew`, and
the app is started afterwards. Anything else is run as a whole command, so a
Bazel project can use `bazel mobile-install //app:app --start_app`. The device
picked in the toolbar is passed along as `ANDROID_SERIAL`.

While a test file is open a **Test** button sits next to Install. For Gradle it
runs `./gradlew {module}:{test} --tests {class}` for the file's module and
class (`connectedDebugAndroidTest` for files under `androidTest`), then lists
each test as passed or failed from the JUnit reports the build writes. The commands
are templates under ⚙ Settings, so they can be pointed at Bazel
(`bazel test //{dir}:all`) or switched off.

Right-click a folder of a test source set in the project tree and **Run
'Tests in …'** runs every test under it: the same command with the folder's
package in place of the class (`--tests com.example.ui.*`), or every test of
the module for `src/test` itself. On a test file it runs that file without
opening it. A command of your own needs `{class}` in it for this.

Git is never run on the UI thread: the committed version behind the gutter
marks is read in the background, and only again when HEAD moves.

Right-click a file or folder in the project tree for:

- **New**: Kotlin class, interface, data class, enum class, object or file;
  Java class, interface or enum; Android resource or XML file; plain file;
  package or directory. Source files get their `package` line from the folder.
- **Rename**: renames the file and, for a Kotlin or Java file named after its
  class, every whole-word use of that class name (matched by name).
- **Delete**: moves it to the Trash.
- **Copy Path**, **Find in Files** and **Replace in Files** for that folder,
  **Find Usages**, **Open In** Finder, Terminal or (when it is installed)
  Android Studio, and
  **Reload from Disk**.

In the editor:

- Enter keeps the indentation, one step deeper after `{`, `(` or `[`.
- The gutter marks what changed since the last commit (files git does not
  track yet show no marks): green for new lines,
  orange for edited lines and for places where lines were removed.
- Switching to another app saves open files.
- The project folder is watched: when another program (git, a script, an AI
  agent) changes files, open tabs reload, tabs of deleted files close, and the
  tree and index follow within a second. A tab with unsaved edits is left alone.
- Markdown files open rendered (headings, lists, tables, code blocks, links);
  the Read / Edit switch above the text shows the source.
- PNG files open as pictures. A vector drawable or an SVG file shows its
  picture beside the code, with a divider to drag; text in SVG files and
  gradients are not drawn yet.
- **Git → Compare File with Branch or Commit** shows the open file beside
  its version on a local branch or in a commit, in a tab of its own; `»`
  takes one difference across. The list has the branches and the commits that changed the file,
  searched by name, message or id; anything else typed is read as a revision
  (a commit id, a tag, `HEAD~2`). **Compare Project with Branch or Commit**
  lists every file that differs in the Project panel, and Previous File /
  Next File step through them.
- **Git → Changes and History** (⌘0) opens a window beside the editor.
  **Changes** lists what differs from the last commit, each file side by side
  with how the last commit has it. Tick the files, write a summary and
  commit; Undo in the bar that follows puts the commit back into changes.
  Right-click a file to discard its changes: your version goes to the Trash.
  **History** lists the commits, with the files each one changed. ⇧-click
  to pick the newest few and squash them into one: the files on disk and
  anything staged are left alone, and Undo brings the commits back. Double-
  click a line of a changed file to open it there in the editor. The lists
  update on their own when files change, or when git is used elsewhere (a
  commit, a checkout, staging in a terminal); git runs in the background,
  so a large repository does not stop the window.
- Resting the pointer on a name shows its declaration, and for a drawable its
  picture.

The keys follow Android Studio's macOS keymap. Kotlin, Java, Gradle, XML,
Rust, Swift, Objective-C, Dart, Bazel, shell scripts, JSON, TOML, YAML and
HTML are coloured. Code is set in JetBrains Mono and the interface in Inter when they
are on the Mac (Android Studio ships both), otherwise in the system fonts.
Ligatures are off, so `!=`, `>=` and `->` show as typed.

Find usages and go to declaration work out which class a member belongs to
from the text: `repo.syncWith()` is about `NewsRepository.syncWith` when the file
declares `repo: NewsRepository` or `repo = NewsRepository(…)`. Subclasses and
interfaces count as the same member. There is no type inference, so a call
whose receiver type is not written in the file is listed as "maybe" (it may
be another class's member of that name), and a file that never names the
class is not searched. ⌘B on a declaration lists
its usages.

Install and Test use the JDK bundled with Android Studio when it is installed, because
Gradle often fails on a newer system Java. Set `LIGHTDROID_JAVA_HOME` to use another.

## Command line (optional)

The `lightdroid` command that opens the editor also answers the same lookups
in a terminal, for scripts and quick questions. Nothing in the editor depends
on your using it. Run these inside the Android repository (the examples are from
[Now in Android](https://github.com/android/nowinandroid)):

```bash
lightdroid index                                 # build or update the index (.lightdroid/index.db)
lightdroid def NewsRepository                    # where is it declared?
lightdroid def 'Offline*Repository'              # wildcard
lightdroid def ForYouViewModel.updateTopicSelection  # member of a specific type
lightdroid impls NewsRepository                  # who extends or implements it?
lightdroid impls -r Syncable                     # the whole subtype tree
lightdroid refs NewsRepository                   # usages (as a type, call, name or import)
lightdroid refs updateTopicSelection -k call -m :feature:foryou:impl
lightdroid outline path/to/File.kt               # declarations in a file
lightdroid modules foryou                        # Gradle modules matching "foryou"
lightdroid deps :feature:foryou:impl             # what a module depends on
lightdroid rdeps :core:data                      # who depends on a module
```

Output is `path:line:col`, so terminals and editors can jump to it.
Run `lightdroid index` again after pulling or editing; only changed files are parsed.

To install only the lookups, without the editor:

```bash
cargo install --locked --path crates/lightdroid-cli
```

## How it scales

The first index of a project is the only slow step, and it happens once.
Measured on a 2021 14-inch MacBook Pro (M1 Pro, 8 cores, 16 GB of memory):

| Project | Files | First index | Opening it again |
|---|---|---|---|
| [Now in Android](https://github.com/android/nowinandroid), a sample app | 310 in 37 modules | 0.1 s | instant |
| An open-source Android app in production | 12,800 in 400 modules | 3 s, 165 MB peak memory | 0.2 s |
| [androidx](https://github.com/androidx/androidx), the Jetpack libraries | 30,809 in 1,012 modules | 9 s, 350 MB peak memory | 0.7 s |

No Gradle sync runs at any point. The index takes roughly 0.6 times the size
of the source it covers, so leave disk space for it. Nearly all of the first
index is tree-sitter parsing on every core.

The androidx row is a plain `git clone` from GitHub, at commit `c47d3d80479`.
Once it is indexed, finding the declaration of `CarContext`, or all 384 of
its usages, takes under a tenth of a second. To try it:

```bash
git clone https://github.com/androidx/androidx.git
```

```bash
lightdroid androidx
```

![androidx open in the editor: the status bar reads 30794 files and 1012 modules, CarContext.java is open at its declaration, and the Find panel lists its 384 usages](docs/screenshots/androidx.png)

It is also an example of code you can read without being able to build it.
That clone does not sync in Android Studio: its Gradle wrapper points at a
Gradle distribution kept outside the repository, in the full AOSP checkout
androidx is developed in. Light IDE for Android needs only the source files,
so the same goes for an old release, a branch whose build is broken, or a
project for a build tool you have not set up. What it cannot show without a
build is generated code, such as Dagger components or view bindings.

## Building, checking and releasing

Everything is built on your own machine; CI only repeats the same steps.

| Script | What it does |
|---|---|
| `./install.sh` | Builds the release binaries and installs `lightdroid` and the app |
| `./bundle.sh` | Wraps a built editor binary in the macOS app bundle; used by `install.sh`, the release workflow and the Homebrew formula |
| `./check.sh` | Format, lint, tests and (if `cargo-audit` is installed) dependency advisories |
| `./release.sh minor` | Raises the version (`patch`, `minor`, `major`, or an exact one such as `0.2.0`), moves the **Unreleased** notes in `CHANGELOG.md` under it, runs `check.sh`, commits and tags, points the Homebrew formula at the new tag and its commit in a second commit, then runs `install.sh`. It does not push |
| `./changelog.sh` | Used by the release: `stamp` a version, or print its `notes` |

On GitHub, every pull request and every push to `main` runs `./check.sh`
(`.github/workflows/ci.yml`), dependency advisories included. The advisories
alone are also checked on every push to `main` and once a week
(`.github/workflows/audit.yml`), so one published while nothing changes is
still seen, and has a badge of its own at the top.

To release, open **Actions → Release → Run workflow** on GitHub, on `main`,
and choose `patch`, `minor` or `major` (`.github/workflows/release.yml`). It
runs `release.sh` there, builds the app, and only if everything passed pushes
the tag and creates the release page, with that version's section of
[CHANGELOG.md](CHANGELOG.md) as the notes. It then opens a pull request,
"Release x.y.z", that brings the version bump, and the Homebrew formula
pointed at the new tag and its commit, to `main`: merge it with a
merge commit, since Homebrew reads the formula from `main`. When you change
something, add a line under **Unreleased** there; a release with nothing
listed is refused. Running `./release.sh` on a Mac and pushing the tag does
the same through the same workflow.

### Checking that a build was not tampered with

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

## What it gets wrong

Matching is by simple name, not by resolved type:

- Two classes with the same name in different packages are treated as one.
- Find usages (`lightdroid refs`) finds types, calls, imports and capitalised names. It does not find
  plain property reads (`x.foo`) or callable references (`::foo`).
- Module dependencies are read from `build.gradle(.kts)` text. Dependencies
  added by convention plugins or custom DSLs are not seen.
- Module names come from directories. Where Gradle project paths differ, the
  nearest module with a matching name ending is used.

Rust, Swift, Objective-C and Dart get less than Kotlin and Java do:

- Types, functions, methods, constants and properties are found by name;
  fields of a Rust struct, enum cases and what is declared inside a function
  are not.
- "Implementations" knows a Swift type's protocols and an Objective-C class's
  superclass, and a Rust trait's supertraits, but not which Rust types
  `impl` a trait.
- In Dart, constructors and enum values are not listed as declarations, and
  a name is matched only within Dart files: a platform channel's Kotlin side
  is not linked to its Dart side.
- Objective-C headers (`.h`) are coloured but not indexed: in an Android
  repository most `.h` files are C or C++. A class is found at its
  `@implementation`.
- No red underlines. Name suggestions add no import (Dart imports a file,
  Rust a path, Swift a module), and Objective-C gets none. Colours
  do not tell a parameter from a local.
- Shell scripts, JSON, TOML, YAML and HTML are coloured only; inside `<script>` and
  `<style>` the text is left plain.

Bazel's files are read, never run:

- A target is known when its `name = "…"` is written out in a `BUILD` file.
  One that a macro creates, or whose name is put together from parts, is not.
- Labels into other repositories (`@maven//:gson`) are not followed.
- A label inside a longer text, as in `$(location :lib)`, is neither listed
  by find usages nor changed by a rename.

The Changes and History window does the everyday local steps only:

- A file is committed whole: single lines or hunks cannot be picked.
- Only the newest commits of the branch can be squashed, and only a straight
  run of them with no merge in it.
- No switching branches, stash, merge, rebase or amend; use git or another
  tool for those. Renamed files show as one deleted and one added.

Use Android Studio when you need exact, type-checked answers; use Light IDE for
Android when you need them fast.

## Layout

- `crates/lightdroid-core` — parser, index and queries (a library, so an editor or a
  language server can be built on it)
- `crates/lightdroid-ide` — the editor, Light IDE for Android
- `crates/lightdroid-cli` — the `lightdroid` command line

## License

Apache License 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).

Android and Android Studio are trademarks of Google LLC. This project is not
affiliated with or endorsed by Google.

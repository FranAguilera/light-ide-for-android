# Light IDE for Android

[![CI](https://github.com/FranAguilera/light-ide-for-android/actions/workflows/ci.yml/badge.svg)](https://github.com/FranAguilera/light-ide-for-android/actions/workflows/ci.yml)

**Open a large Android repository in seconds, with no Gradle sync, in an editor
that never touches the network.**

Light IDE for Android is a native macOS editor for Kotlin and Java projects,
on the Android Studio keymap. Go to declaration, find usages, find
implementations, rename and search answer in milliseconds, from an index the
editor builds itself in a few seconds. It is open source, built from source on
your own Mac, and has no account, no telemetry and no update checks.

![The editor with a Kotlin class open, the project tree on the left and the usages of an interface listed below](docs/screenshots/editor-usages.png)

| | |
|---|---|
| **Fast** | About 12,800 source files are indexed in around 3 seconds on a 2021 MacBook Pro, and a re-index after an edit takes well under a second. There is nothing to sync first. |
| **Private** | The app has no network code. Your source is read, indexed and searched on your machine and goes nowhere else. [Every claim can be checked](#private-and-secure-by-design). |
| **Familiar** | Double Shift, ⌘O, ⌘B, ⌥F7, ⇧F6, ⌃R: the keys you already use. Install on a device, run a test, read Logcat and compare with a branch without leaving the window. |

| Hover a name for its declaration | Compare the project with a branch |
|---|---|
| ![A card under a type name showing its declaration and module](docs/screenshots/hover-card.png) | ![A changed file beside its version on another branch, with the list of changed files on the left](docs/screenshots/compare-branch.png) |
| **Vector drawables and SVG, drawn as you type** | **Go to class or function** |
| ![A vector drawable's XML beside its picture](docs/screenshots/drawable-preview.png) | ![The go-to-class search box](docs/screenshots/go-to-class.png) |

<sub>The project in the screenshots is [Now in Android](https://github.com/android/nowinandroid) (© Google, Apache 2.0).</sub>

## What you get

- **Navigation that keeps up.** Search everywhere, go to class or file, go to
  declaration, find usages and implementations, file structure, back and
  forward. Results come from a local index, so they do not wait for a build.
- **Editing.** Syntax colours for Kotlin, Java, Gradle and XML, rename across
  the project, find and replace in files with a live preview, split view,
  change markers in the gutter, and a hover card with a name's declaration.
- **Android.** Install and start the app on a device or emulator, run the
  tests of the open file with per-test results, and a Logcat panel that names
  each line's app and filters with `tag:`, `package:` and `is:crash`.
- **Git, read-only.** Compare a file, or the whole project, with a local
  branch, side by side, and take single differences across. The editor never
  fetches, pushes or commits.
- **Resources.** PNG files open in a tab, and vector drawables and SVG files
  show their picture beside the code.
- **Any build system.** The index only needs the source files, so navigation
  works the same with Gradle, Bazel, Buck or nothing at all.

It is built for Android, but a backend or plain JVM project in Kotlin or Java
opens and navigates the same way, with the Android buttons unused.

### How it is this fast

It parses every `.kt` and `.java` file with tree-sitter into a local SQLite
file. Indexing never runs Gradle and never resolves types, which is why
thousands of files are indexed per second and lookups take milliseconds.

## Private and secure by design

The editor was written for codebases that must not leave the building. This
describes how it behaves, with a way to check each point yourself. It has not
had an independent security review.

| Area | What it does | How to check |
|---|---|---|
| Network | Opens no connections: no telemetry, no update checks, no accounts, no AI service. It never starts a browser: a web link clicked in a Markdown file is copied to the clipboard. | `grep -rn "std::net" crates` finds nothing, and `cargo tree --target aarch64-apple-darwin` lists no HTTP, TLS or socket library. Or watch the app in a network monitor. |
| Your code | Read, indexed and searched on your Mac only. The index is a SQLite file in `.lightdroid/` inside the project, which git ignores and which is safe to delete. | `git status` in your project after a session shows only your own edits. |
| Files it writes | Only what you edit, that index, and its settings in the usual per-user application folder. Paths taken from the index are refused unless they stay inside the project. | Search the code for `in_project`. |
| Programs it starts | The project's `./gradlew` (or the command you configured) for Install and Test; `adb`, `emulator` and `aapt2` from the Android SDK; `git` to read committed files, branches and what is ignored, never to fetch or push; macOS `open` for Reveal in Finder, Open in Terminal and Open in Android Studio. | Search the code for `Command::new`. |
| Git | Local only. Branches are compared as they are on this Mac; remote branches are not listed. | |
| Supply chain | You build it yourself from source. Every dependency is pinned by version and checksum in `Cargo.lock`, and checked against the [RustSec advisory database](https://rustsec.org) on every change and every Monday. | The CI badge at the top, or `cargo audit` locally. |
| Releases | The release build downloads its dependencies first, then compiles with the network refused, and is published with a SHA-256 checksum and a provenance statement. | [Checking that a build was not tampered with](#checking-that-a-build-was-not-tampered-with) |
| Updates | None are downloaded. You update by pulling the repository and running `./install.sh`, or with `brew upgrade`. | |

Gradle, adb and the emulator use the network as they always do.

## Why it is different

- **No sync.** It reads `.kt`, `.java` and `.xml` files directly. There is no
  Gradle sync, no Bazel query and no build to wait for before you can navigate.
- **Fast.** A full index of about 12,800 source files takes around 3 seconds on
  a 2021 MacBook Pro (M1 Pro, 16 GB), and a re-index after edits well under a
  second, because only changed files are read again.
- **Private.** Nothing is uploaded, because there is no code in it that could.
- **Build-system agnostic navigation.** Go to declaration, find usages, find
  implementations, file search and text search work the same whatever builds
  the project: Gradle, Bazel, Buck or nothing at all.
- **Light.** One native window, no background daemons.

The trade-off: names are matched from the text, without type inference, so
results can include same-named symbols that Android Studio would rule out. Two
parts do know about Gradle: the module dependency graph is read from
`build.gradle(.kts)` files, and the Install and Test buttons drive `./gradlew`
unless you point them elsewhere.

## Quick start

You need macOS (built and tested on Apple silicon), [Rust](https://rustup.rs)
and, for the Install button, the Android SDK.

```bash
./install.sh
```

Then open **Light IDE for Android** from `~/Applications` (or Spotlight),
choose **File → Open Project…** and pick your Android project's folder. It is
indexed straight away, and reopened the next time you start the app. The
project's name at the top left of the window opens another one.

The first build takes a few minutes; the Rust version is pinned in
`rust-toolchain.toml` and rustup fetches it automatically. To update later,
pull and run `./install.sh` again.

From a terminal, `lightdroid path/to/android/repo` opens the same app on that
project, and `lightdroid` alone reopens the last one.

### With Homebrew

The repository is its own tap. Homebrew builds the tagged source on your Mac
(it installs Rust for the build if you do not have it), so nothing prebuilt is
downloaded:

```bash
brew tap franaguilera/lightdroid https://github.com/FranAguilera/light-ide-for-android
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
| ⌘B / ⌘-click | Go to declaration |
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
| ⇧Esc | Hide the bottom panel |
| ⌘ + scroll wheel (or pinch) | Code size |
| ⌘S | Save (closing a tab or quitting also saves) |
| ⌘W | Close tab |

Right-click a tab for Close, Close Other Tabs, Close All Tabs, Close Tabs to
the Left/Right, **Split Right** and **Split Down** (a test beside the class it
tests), Copy Path, Reveal in Finder and Rename File. A file shows in one pane
at a time; clicking a pane, or the tab of its file, moves the keyboard there.

There are three colour themes under ⚙ Settings (also **Settings…**, ⌘, in the
menu bar): the default dark one shown above, **IDE Dark** and **IDE Light**,
which follow the classic dark and light colours of JetBrains-style IDEs.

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
  **Find Usages**, **Open In** Finder, Terminal or Android Studio, and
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
- **Git → Compare File with Branch** shows the open file beside its version
  on a local branch; `»` takes one difference across. **Compare Project with
  Branch** lists every file that differs in the Project panel, and Previous
  File / Next File step through them.
- Resting the pointer on a name shows its declaration, and for a drawable its
  picture.

The keys follow Android Studio's macOS keymap. Kotlin, Java, Gradle and XML are
coloured. Code is set in JetBrains Mono and the interface in Inter when they are
on the Mac (Android Studio ships both), otherwise in the system fonts.
Ligatures are off, so `!=`, `>=` and `->` show as typed.

Find usages and go to declaration work out which class a member belongs to
from the text: `repo.syncWith()` is about `NewsRepository.syncWith` when the file
declares `repo: NewsRepository` or `repo = NewsRepository(…)`. Subclasses and
interfaces count as the same member. There is no type inference, so a call
whose receiver type is not written in the file is listed as "maybe", and a
file that never names the class is not searched. ⌘B on a declaration lists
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

No Gradle sync runs at any point. The index takes roughly 0.6 times the size
of the source it covers, so leave disk space for it. Nearly all of the first
index is tree-sitter parsing on every core.

## Building, checking and releasing

Everything is built on your own machine; CI only repeats the same steps.

| Script | What it does |
|---|---|
| `./install.sh` | Builds the release binaries and installs `lightdroid` and the app |
| `./bundle.sh` | Wraps a built editor binary in the macOS app bundle; used by `install.sh`, the release workflow and the Homebrew formula |
| `./check.sh` | Format, lint, tests and (if `cargo-audit` is installed) dependency advisories |
| `./release.sh minor` | Raises the version (`patch`, `minor`, `major`, or an exact one such as `0.2.0`), moves the **Unreleased** notes in `CHANGELOG.md` under it, runs `check.sh` and `install.sh`, packs the app into `dist/`, points the Homebrew formula at the new tag, commits and tags. It does not push |
| `./changelog.sh` | Used by the release: `stamp` a version, or print its `notes` |

On GitHub, every pull request and every push to `main` runs `./check.sh`
(`.github/workflows/ci.yml`, also weekly for new advisories).

To release, open **Actions → Release → Run workflow** on GitHub, on `main`,
and choose `patch`, `minor` or `major` (`.github/workflows/release.yml`). It
runs `release.sh` there, builds the app, and only if everything passed pushes
the release commit and tag and creates the release page, with that version's
section of [CHANGELOG.md](CHANGELOG.md) as the notes. When you change
something, add a line under **Unreleased** there; a release with nothing
listed is refused. Running `./release.sh` on a Mac and pushing the tag does
the same through the same workflow.

### Checking that a build was not tampered with

The release is the source, and the strongest check is to build it yourself:
`./install.sh` and Homebrew both compile the tagged commit on your machine.
What goes into that build is fixed: the Rust version in `rust-toolchain.toml`
(used by `install.sh` and CI; Homebrew uses its own Rust), and every dependency
at the exact version and checksum recorded in `Cargo.lock`, which the build
refuses to change (`--locked`). The release workflow goes one step further:
it downloads the dependencies first, then builds with the network refused
(`--frozen --offline`).

The release workflow also attaches the app it built from the tag, with a
SHA-256 checksum and, while the repository is public, a signed provenance
statement saying which workflow and commit produced the file:

```bash
shasum -a 256 -c Light-IDE-for-Android-0.1.0-macos-arm64.zip.sha256
```

```bash
gh attestation verify Light-IDE-for-Android-0.1.0-macos-arm64.zip --repo FranAguilera/light-ide-for-android
```

Two limits. The builds have not been shown to be bit-for-bit reproducible, so
a build of your own may differ from the attached file even though the source is
the same. And the attached app is not signed with an Apple Developer ID or
notarized, so macOS blocks it when downloaded; it is there to be inspected or
re-signed, and building from source avoids the question.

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

Use Android Studio when you need exact, type-checked answers; use Light IDE for
Android when you need them fast.

## Layout

- `crates/lightdroid-core` — parser, index and queries (a library, so an editor or a
  language server can be built on it)
- `crates/lightdroid-ide` — the editor, Light IDE for Android
- `crates/lightdroid-cli` — the `lightdroid` command line

## License

MIT. See [LICENSE](LICENSE).

Not affiliated with or endorsed by Google. Android is a trademark of Google
LLC.

# Changelog

What changed in each release of Light IDE for Android. New entries go under
**Unreleased**; `./release.sh` moves them under the new version and they become
the notes on the GitHub release page.

## [Unreleased]
[Unreleased]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.2.0...HEAD

### Added

### Changed

### Fixed

## [0.2.0] - 2026-12-10
[0.2.0]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.1.1...v0.2.0

### Added

- Logcat panel: each line shows its app, with a level menu, "Only this app",
  and filters such as `tag:`, `package:`, `message:`, `-word` and `is:crash`.
- Compare a file with a local branch, side by side, and take single
  differences from the branch. Compare the whole project with a branch: the
  Project panel lists every file that differs and steps from one to the next.
- Rename (⇧F6) for classes, functions and properties across the project.
- Hover card on a name: its declaration and documentation, and for a
  drawable its picture.
- Pictures: PNG files open in a tab; vector drawables and SVG files show the
  code and the drawing side by side, redrawn as you type. Text in SVG files
  and gradients are not drawn yet.
- New file with ⌘N, with a choice of kind.
- Build button that assembles without installing.
- Find in Files shows the matching file as you move through the results.
- A menu bar with File, Edit, View, Navigate, Code, Refactor, Build, Run and
  Git, for what the editor does.
- Install with Homebrew, which builds the tagged source on your Mac.
- Release builds are attached to the GitHub release with a SHA-256 checksum
  and a provenance statement. The release build runs with the network refused
  and the lock file frozen.
- This changelog; its entries become the release notes.

### Changed

- The Project panel starts with the project and its path, hides what git
  ignores (the "•••" menu shows it again), and scrolls sideways when narrow.
- Panels are rounded surfaces with space between them; dialogs and Settings
  have more room; the gutter is wider.
- The Default theme's colours follow One Dark more closely.
- A web link clicked in a Markdown file is copied, not opened: the editor
  never starts a browser.
- `./release.sh` accepts `patch`, `minor` or `major` as well as an exact
  version.
- The licence is now Apache 2.0. Versions 0.1.0 and 0.1.1 were MIT.

### Fixed

- The toolbar no longer shifts when a file is saved.
- With Search Everywhere open, the shortcut of another search now switches
  to it.

### Security

- Paths read from the index are refused unless they stay inside the project.
- The index database is opened with untrusted schema features off.
- `./check.sh` checks every dependency against the RustSec advisories when
  `cargo-audit` is installed; `serde` moved off a withdrawn version.
- The library that starts the web browser is no longer compiled in. The
  editor never called it; now it is not in the build at all, along with 30
  other crates that came with it.

## [0.1.1] - 2026-12-10
[0.1.1]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.1.0...v0.1.1

### Added

- Build output can be copied: a Copy button in the Build panel, and Copy Line
  and Copy All Output on right-click.

### Changed

- Go to class and wildcard `def` searches stay under a second on very large
  repositories. On a generated test repository with thousands of modules they
  took up to 6 seconds before.

### Fixed

- Install and Test no longer stop at "task is ambiguous" in projects with
  product flavours: the Build panel offers the matching tasks, such as
  `:app:installDemoDebug`, and remembers the choice for Test.
- Install and Test now work when the Gradle build is in a subfolder of the
  project: they run that folder's `gradlew`, and Test names the module from
  there. With several Gradle builds, Install uses the one that has the task's
  module, or the one the open file belongs to.
- The tab bar's scroll bar no longer covers the tabs when the pointer is over
  them. The bar now follows the active tab.

## [0.1.0] - 2026-12-08
[0.1.0]: https://github.com/FranAguilera/light-ide-for-android/releases/tag/v0.1.0

First version.

### Added

- Editor for Android projects that indexes Kotlin and Java sources into a local
  database, with no Gradle sync.
- Go to declaration, find usages, implementations, go to class and file, recent
  files, and text search and replace across the project, on the IntelliJ keymap.
- Project tree, tabs, split view, Markdown preview, and Git change markers.
- Install and Test buttons that run the project's own `./gradlew` (or a command
  you set), a device menu, and per-test results in the Build panel.
- Three themes: Default, IDE Dark and IDE Light.
- `lightdroid` command: opens the editor, and answers `def`, `refs`, `impls`,
  `outline`, `modules`, `deps` and `rdeps` from the terminal.
- Install with `./install.sh`, which builds from source.

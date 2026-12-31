# Changelog

What changed in each release of Light IDE for Android. New entries go under
**Unreleased**; `./release.sh` moves them under the new version and they become
the notes on the GitHub release page.

## [Unreleased]
[Unreleased]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.11.1...HEAD

### Added

### Changed

### Fixed

## [0.11.1] - 2026-12-31
[0.11.1]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.11.0...v0.11.1

### Fixed

- Committing works when a file was moved or removed with `git mv` or `git rm`
  before, instead of failing with "pathspec did not match any files".

## [0.11.0] - 2026-12-31
[0.11.0]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.10.0...v0.11.0

### Fixed

- Zooming the code keeps the cursor's line where it was on screen, instead of
  scrolling somewhere else.
- Find Implementations on a method lists the methods that override it in
  classes implementing its interface, from the declaration or from a call.

## [0.10.0] - 2026-12-28
[0.10.0]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.9.1...v0.10.0

### Added

- **Implement Methods** (Control+I) lists what a Kotlin or Java class still
  has to implement, and writes the ones you tick with their types and imports.
  **Override Methods** (Control+O) does the same for anything it may override.
- A class that misses something its interfaces or abstract parents ask for is
  underlined in red. Nothing is marked when a parent is in a library, since
  its code can't be seen.

- Deleting a file or folder looks for its usages first, in code, layouts and
  the manifest, and lists them if there are any. Comments, strings and other
  files can be searched too.

### Changed

- In a project with product flavors, the Test button runs the same variant as
  Install (`testDemoDebugUnitTest` with `installDemoDebug`) instead of stopping
  at Gradle's "ambiguous task" error.
- Install starts with the task the project's build files point to, such as
  `:app:installDemoDebug`, or its `android_binary` with Bazel (through the
  project's `bazelw` when it has one), instead of
  always `:app:installDebug`. A command you typed yourself stays.
- What Install runs is a menu in the toolbar, with every app, flavour and
  build type found in the build files. **Edit…** in it is for typing a command.
- The editor, the bottom panel and the review windows each have a text size of
  their own. ⌘+ and ⌘− change the one you clicked last.

### Fixed

- In a narrow window, as in macOS's Split View, the toolbar's names are
  shortened instead of drawn over each other, and so is the path at the bottom.
  The shortcuts of an empty editor are no longer cut off.
- ⌘⌫ on a file in the project tree asks to delete that file. It deleted a line
  of the open one.
- Going from one build variant to another and back starts the one that was
  installed. It could start the app built last.

## [0.9.1] - 2026-12-22
[0.9.1]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.9.0...v0.9.1

### Added

- **Show the branch on the Dock icon** in Settings gives each branch a colour
  and a short name, on the icon and in the toolbar, to tell the windows of
  several clones or worktrees apart. A ticket's number is used when there is
  one.

### Fixed

- A git worktree shows its own branch in the top bar. It showed none, or the
  main checkout's when the worktree was inside the project.
- Worktrees inside the project are no longer indexed with it, so each class is
  found once.
- Change marks and blame follow a commit made in a worktree, or in a project
  inside a bigger repository, without opening the file again.
- Windows open at the same time no longer undo each other's settings: recent
  projects, the theme and Run tasks are kept from all of them.

## [0.9.0] - 2026-12-22
[0.9.0]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.8.0...v0.9.0

### Added

- **Open in Window** on a comparison with a branch or commit moves it to a
  window of its own, beside the editor. The next ones open there too, until
  **Move to Tab**.
- History in Changes and History has a box to filter the commits by title,
  author or SHA (⌘F). **Search all history…** looks further back than the
  latest 1,000.

### Changed

- The device menu shows what is plugged in the moment it opens, and Install
  looks again before saying there is no device, so a phone just connected is
  not missed.
- Lighter in the background: the device list is checked every 30 seconds, and
  every 3 only while the device menu or Logcat is open, an emulator is booting
  or a build is running.
- Find in Files skips `.7z` and other archives by name instead of reading them,
  and a file too large to open is refused without reading it first.
- Tooltips wait a second before they show, and no longer follow the pointer from
  one row to the next. In the Find panel they only say what is not on screen.
- **Copy Commit ID** in History is now **Copy SHA**.
- [Privacy and security](docs/security.md) lists every program the editor
  starts, when, and what for.

### Fixed

- Install without the Android SDK says the SDK was not found and how to set it
  up, instead of asking to start an emulator.
- Reformat changes only the selected lines when there are any. It always did
  the whole file.
- Reformat keeps the indentation a file already uses, such as two spaces or
  tabs, and its line endings, instead of changing every line to four spaces.
- Suggestions close once a whole keyword is typed: `var` no longer offers
  `vararg`, which Enter would have taken.
- Enter after a bracket goes one step deeper by the file's own indentation. It
  always added four spaces.
- Tab indents by that step too, instead of typing a tab character, and with
  several lines selected it moves them instead of replacing them. ⇧Tab moves
  them back.

## [0.8.0] - 2026-12-21
[0.8.0]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.7.0...v0.8.0

### Added

- Build and Logcat lines can be selected with the mouse, over as many lines as
  needed, and copied with ⌘C: drag, double-click a word, triple-click a line,
  ⇧-click to extend, ⌘A for everything. Lines that arrive meanwhile do not move
  what is being read. The Copy buttons are gone; the right-click menu still
  copies everything.
- A menu beside the Test button runs the open file's tests, those of its
  package, or every test of the module.
- Reviews can have a theme of their own, so they can be light while the editor
  is dark: the Changes and History window, and comparing a file with a branch.
  It is picked at the top right of either, or under Settings.
- **Review Light**, a light theme for reading changes, for reviews or for
  the whole editor.
- C, C++, JavaScript and TypeScript files are coloured, JSX included. Colours
  only: their types and functions are not indexed yet.
- History reverts a commit: right-click it and **Revert Commit…** makes a new one
  that takes its changes back. When that would conflict, nothing is changed.
- Local Changes discards all the selected files at once. They go to the Trash
  first, in one folder that keeps their paths.
- Find usages, rename and ⌘B follow Android resources through code and XML:
  `R.string.title`, `@string/title` and the declaration, translations included.
- Go to class finds a name by the first letters of its words: `FYVM` for
  `ForYouViewModel`.
- Search results and the file structure show an icon for what each one is: a
  class, an interface, a function, a method, a property or a file. In search
  results the letters that match are highlighted.
- ⌘⇧T goes from a class to its test and back. With several it lists them, and
  with none it offers to create one, as a local or a device test.
- The top bar shows the project, with a badge of its initials, and its branch.
  Clicking it lists the recent projects, each with its branch and folder, to go
  straight to one. The arrow keys and Enter work there too.
- A strip of icons at the left shows and hides the project, the Changes and
  History window, and the Build, Find and Logcat panel. What is open is lit.
- Find shows at the bottom only while it has results, and × closes them. Before
  that, ⌘3 asks what to find.

### Changed

- The top bar is taller and has no boxes: the device and the task are plain text
  until pointed at, Build is a hammer and Install a green ▶. Everything in it is
  on one line, the window's own buttons included.
- The shortcuts for Install (Control+R) and Run Tests (Control+Shift+R) are
  spelled out, shown in the Run menu, and work from the Changes and History
  window too.
- The Build, Find and Logcat panel uses the editor's text size, and ⌘ + scroll
  wheel over either changes both.
- ⌘+ and ⌘− change the size of that text. They used to scale the whole
  interface.
- Each side of a split has its own row of tabs. **Move to the Other Side** in a
  tab's menu moves a file across; closing the last tab of a side ends the split.
- A project opened before can be searched at once, with the index of last time,
  while that is brought up to date. Going to another project no longer waits for
  the indexing of the one before.
- The toolbar is part of the title bar, and the active tab is a rounded pill.
- A new or deleted file takes the whole width in the Changes and History window.

### Fixed

- The editor no longer shows scroll bars when the whole file fits.
- The Find panel no longer keeps the title of a search made in another project.
- Search everywhere and Go to file no longer list names that only have the
  letters scattered in them: `Tone` found `Metronome.kt`. Names that start with
  what was typed come first, then those with a word that does, and files are
  ordered with classes. A dot at the end no longer hides classes and functions.
- Parts of any words in a name find it: `RepoImpl` finds
  `AudioInputRepositoryImpl`. It used to work from the first word only.
- The search window stays still while typing: its results are replaced in one go.
- Find usages of a property lists where it is read, and renaming one changes
  those places too. It used to change only the declaration. Callable
  references (`viewModel::update`) and named arguments count as well. The
  index is rebuilt once, the first time a project is opened.
- ⌘B on a constructor parameter that is not a property goes to it. In
  `val state = other.state` the second name goes to the other class, not to the
  usages of the first.
- Renaming a parameter or a local variable changes exactly its own uses, those
  in string templates and the calls that name it included.
- ⌘ + scroll wheel (or a pinch) changes the text size while comparing files and
  in the Changes and History window too.
- ⌘/, ⌘D and ⌘⌫ act on every selected line, not only on the first. Commented
  lines stay selected, so ⌘/ again undoes it.
- A difference already on screen takes the colours of a newly picked theme.

## [0.7.0] - 2026-12-18
[0.7.0]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.6.0...v0.7.0

### Added

- Kotlin completion offers the public names of the Kotlin standard library,
  kotlinx.coroutines and the common androidx libraries (Compose, Material 3,
  lifecycle, activity, core), with their import: types and functions where
  a name starts, extensions such as `collectLatest` or `padding` after a dot,
  and those of a scope or a view model, such as `launch` or
  `viewModelScope`, without one. After a dot, when the file shows the type
  before it (a declared type, a constructor, a library function, a class, a
  number), the dot alone lists that type's members and extensions, its
  supertypes' included. Hovering one of these names says which library and
  version it is from.
- The names are those of the version the project's build files name, from
  Kotlin 1.9, coroutines 1.7, Compose 1.5, Material 3 1.1, lifecycle 2.6,
  activity 1.7 and core 1.10 on; Settings → Library versions can pick
  another. For Gradle: version catalogs, build scripts and a Compose BOM.
  For Bazel: `maven_install` artifacts in MODULE.bazel, WORKSPACE and .bzl
  files (variables and `%s`, `+` and `.format()` included), the
  maven_install lock file, `api_level`, `min_sdk_version` and
  `manifest_values`. An Android manifest's `minSdkVersion` counts too. This
  reading is a guess from the files, not the build, so it is marked
  experimental: Settings → Completion → Library names turns all of this
  off, and a library can be set to None there on its own.
- The Android SDK's classes and members, with the parts of Java Android has
  (`System.out`, `Build.VERSION.SDK_INT`, `Manifest.permission.CAMERA`,
  `java.util`, `java.time`…), are offered too, at the API level of the
  project's `compileSdk` (21 to 37). Java getters are offered as Kotlin
  reads them, `packageName` beside `getPackageName()`, and `java.lang`
  needs no import. Names removed or deprecated at an API level are not
  offered from that level on, and Settings → Completion can turn any of
  these libraries off (None). A name newer than the project's `minSdk` is
  marked "API 26+" in the list, and its hover says to check
  `Build.VERSION.SDK_INT` first. That list is generated from the Android
  public API stub sources and their api-versions.xml.
- The lists are built into the app, one file for each family of libraries,
  generated from the libraries' public sources ahead of a release. The app
  downloads nothing for them and reads nothing outside the open folder.
  NOTICE credits the projects whose public API names they hold.

- Code → Reformat File (⌘⌥L, as in Android Studio, or ⌘⇧L) lays out the
  indentation, line ends and blank lines of a Kotlin, Java, Gradle,
  Swift, Objective-C, Dart or JSON file, without a formatter to install. It
  follows brackets, chained calls, wrapped declarations, accessors and
  `case` labels, Java's 8-space continuation included, and leaves strings,
  comments and the spaces inside a line as they are.
- Blame beside the line numbers: right-click them → Show blame (or Git →
  Show Blame in the editor's menu) to see who last changed each line and
  when. Hovering a line gives the commit's summary, clicking it opens the
  commit on its own in Changes and History (⌘0 brings the list back), and
  right-clicking copies its hash. Lines not committed yet are left blank.
  It runs the local `git blame` on the text as it is in the editor, off the
  UI thread.

### Changed

- Changes and History opens at once and asks git for the changes, the
  history and the branch side by side, not one after another. A commit,
  or a file of one, is read on another thread while the window says it is
  loading, so a large one never holds the window up.

### Fixed

- The gutter's change marks are one bar for each run of changed lines,
  without gaps between the lines.

## [0.6.0] - 2026-12-15
[0.6.0]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.5.0...v0.6.0

### Added

- Dart files are indexed, for Flutter: classes, mixins, enums, extensions,
  functions, getters and fields are found by name, and find usages, file
  structure and implementations work in them.
- Dart and YAML (`pubspec.yaml`) are coloured, and ⌘/ comments a line in them.
- Names are suggested as you type in Dart, Rust and Swift files too: those of
  the file, keywords, and the project's declarations in the same language.
  Picking one adds no import there.
- A Changes and History window (Git → Changes and History, or ⌘0), for the
  local repository only. Changes shows each changed file side by side with
  the last commit, commits the ticked files, and discards a file's changes
  into the Trash. History shows each commit's files and squashes the newest
  commits into one, leaving the files on disk alone. A commit or a squash
  can be undone from the bar that follows it.

## [0.5.0] - 2026-12-14
[0.5.0]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.4.1...v0.5.0

### Added

- Rust, Swift and Objective-C files are indexed: go to a type or a function
  by name, find usages and implementations, and file structure work in them,
  in the editor and in `lightdroid`. It is lighter than what Kotlin and Java
  get, and the README says where.
- Bazel files are indexed: targets, macros, rules and constants are found by
  name. ⌘B on a label opens the target or the file it names, find usages on a
  target lists exactly the labels that mean it, and rename changes them.
- ⌘B on `libs.androidx.core` in a Gradle file opens its line in the version
  catalog. In the catalog, ⌘B on a `version.ref` opens the version, and on a
  name in a bundle the library.
- Rust, Swift, Objective-C, Bazel files, shell scripts, JSON, TOML and HTML
  are coloured, and ⌘/ comments a line where the language has line comments.

### Changed

- The file count of a project now includes its `.rs`, `.swift`, `.m`, `.mm`
  and Bazel files. The first index after updating reads them in.
- Go to declaration, find usages and rename stay within the language they are
  asked in: renaming a Kotlin class leaves a Swift class of the same name be.

### Fixed

- `./install.sh` failed with "No such file or directory" when
  `~/Applications` held a link to a Homebrew copy that had been removed. It
  now replaces the link with the app it built.

## [0.4.1] - 2026-12-11
[0.4.1]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.4.0...v0.4.1

### Fixed

- The command Homebrew prints after installing, for putting the app in
  `~/Applications`, failed with "Operation not permitted" when a copy from
  `./install.sh` was already there. It now replaces that copy.

## [0.4.0] - 2026-12-11
[0.4.0]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.3.0...v0.4.0

### Added

- Experimental: names are suggested as you type in Kotlin and Java files. The
  list has the names written in the file, keywords, and the project's
  classes, objects and top-level functions; taking one of those adds its
  import. After a dot only the names the file already uses after a dot are
  offered, as nothing knows the type on the left. It can be turned off in
  Settings.
- Compare takes a commit as well as a branch. The list has the commits that
  changed the file, or the latest of the project, searched by message or id;
  anything else typed is read as a revision: a commit id, a tag, `HEAD~2`.
  Only what this Mac has is read: nothing is fetched.
- **Import Colour Scheme…** under ⚙ Settings → Theme takes an `.icls` editor
  colour scheme from Android Studio or IntelliJ IDEA: the ones found on this
  Mac are listed by name, or pick a file. Its colours, font and line spacing
  are used for the code; what is around the code stays IDE Dark or IDE Light.
- Go to declaration on `R.drawable.icon`, `R.layout.…`, `R.string.…` and the
  like opens the resource in the module's `res` folders.
- ⌘ + scroll wheel (or a pinch) over the Build, Find and Logcat panel changes
  the size of its text.
- Right-click a folder of a test source set in the Project panel and
  **Run 'Tests in …'** runs every test under it; on a test file it runs that
  file. It uses the test command from Settings with the folder's package in
  place of the class, and lists each test with its class in the Build panel.

### Changed

- The tab of the open file stands out: its name is brighter and has a line
  under it. Every tab has its file's icon, the cross shows only on the open
  tab and the one pointed at, and a middle click closes a tab.
- A comparison opens in a tab of its own beside the file's tab, and stays
  until it is closed.
- A new installation starts in the IDE Dark theme. The theme it used to
  start in is now called Evergreen, and whoever had it keeps it. Its code is
  set in Monaco with more room between the lines.
- **Open In → Android Studio** is offered only when Android Studio is
  installed.
- In the Find panel, pointing at a "maybe" result says what is unsure.
- The Index button is gone from the toolbar. The index already updates on
  open, on save and when files change on disk, and the status bar says how
  far it is. **Code → Update Index** is still there to ask for it.
- A Kotlin or Java file opens at its first declaration, with the licence
  comment, the package and the imports scrolled out above it. Opening a file
  at a place, as go to declaration does, is as before.

### Fixed

- A name still being typed after a dot is no longer coloured as a property.
- The list of Search Everywhere, Go to Class and Go to File showed only two
  or three results at a time.

### Security

- A release now carries its source as an archive, the list of every
  dependency in it (an SPDX SBOM), their SHA-256 checksums, and GitHub's
  signed statement that the archive was made by this repository's release
  workflow.
  The README says how to check them.
- The Homebrew formula names the commit its tag is on, so a tag moved after
  the release is refused, and builds with the Rust version pinned in
  `rust-toolchain.toml`, as `./install.sh` and CI do.
- Dependency advisories have a workflow and a badge of their own.

## [0.3.0] - 2026-12-11
[0.3.0]: https://github.com/FranAguilera/light-ide-for-android/compare/v0.2.0...v0.3.0

### Added

- Red underlines for broken syntax in Kotlin and Java files, a moment after
  you stop typing: a string or comment that is never closed, a bracket that
  is never closed or that nothing opens, and what the parser cannot read.
  When the mistake is in a change since the last commit, the mark is put on
  that change. The line's number turns red, and pointing
  at the underline says what is wrong.
- The compiler's errors from the last Build, Install or Run Test are
  underlined in the editor, on the name the compiler pointed at. They are
  read from the build's own output (Kotlin, KSP, kapt and javac), so there is
  still no compiler in the editor. A mark follows its line when lines are
  added above it, and goes when the line is changed or the next build starts.
- An error line in the Build panel opens the file at that line and column
  when clicked.

### Changed

- Many more tests, 471 where there were 68, among them tests that feed
  random and damaged input to the parsers, the index, the comparison and the
  editing commands. They need no new dependency and run with `cargo test`.
- Tests live beside the code they test, in `<name>_test.rs` files.
- Releases no longer attach a built app. It was not signed by Apple, so
  macOS refused to open it once downloaded. Install with `./install.sh` or
  Homebrew, which build it on your Mac.

### Fixed

- Compare: a line removed after lines were added could be shown, and taken
  across, at the wrong place; a lone carriage return counted as a line break.
- Find usages: a name declared in backticks now matches its uses, and
  annotations used in Java files are found.
- A half-typed declaration or import no longer puts a nameless entry in the
  index, and an index file that is damaged is rebuilt instead of failing.
- Duplicating or deleting the last line of a file with Windows line endings
  left a broken line ending.
- Colouring: an unfinished string no longer affects the line after it; Kotlin
  block comments inside each other end where they should; a string with a
  quote inside `${…}` is one string, also when the `${…}` runs over several
  lines; a raw string that ends in more than three quotes ends at the last
  one; a name in backticks is one name, whatever is in it; a backslash at
  the end of a line no longer carries a string into the next line.
- Run Test: a folder or file name with a space in it stays one word of the
  command. Quotes in a command of your own now group words the same way.
- Previews: a rectangle with a negative size stopped the preview; `#+ff` was
  taken for a colour and `1e+3` for 1.
- Logcat: `package:mine` matches an application id that has capitals.
- A damaged test report could stop the results from being read.

### Security

- A new folder cannot be made outside the folder it is asked for in: names
  such as `..` or an absolute path are refused.
- Run Test takes only the package name from a source file. Before, the rest
  of that line could add words to the test command.
- A link in a Markdown file opens files of the project only.
- A file that is a symbolic link to somewhere outside the project, or lies
  in a linked folder that is, is not opened: a cloned project could carry
  one to any file on the machine.
- A damaged index file can no longer overflow a counter while it is read.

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
- An index file that came with a cloned project is treated as untrusted:
  SQLite is told not to run views, triggers or functions embedded in it.
- `./check.sh` checks every dependency against the RustSec advisories when
  `cargo-audit` is installed; `serde` moved off a withdrawn version.
- The UI library's optional browser-opening component is no longer compiled
  in. The editor never used it; removing it also dropped 30 other crates.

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

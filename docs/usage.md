# Using Light IDE for Android

## Installing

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
it. The formula is [Formula/lightdroid.rb](../Formula/lightdroid.rb), about 40
lines, if you want to read it first:

```bash
brew trust franaguilera/lightdroid
```

```bash
brew install lightdroid
```

Then `lightdroid path/to/android/repo`. `brew upgrade lightdroid` updates it.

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
- Commit, look through the history, revert and squash commits in a window of
  its own (⌘0), for the repository on your Mac only: it never fetches, pulls
  or pushes.
- Red underlines in Kotlin and Java files: brackets without a partner and
  other broken syntax as you type, and the compiler's errors from the last
  build on the names they are about.
- Names are suggested as you type in Kotlin and Java files (experimental):
  those of the file, keywords and the project's classes and top-level
  functions, with the import added. Dart, Rust and Swift files get the same
  list from their own language's files, without the import.
- Kotlin files are also offered the public names of the libraries most
  Android code uses: the Kotlin standard library, kotlinx.coroutines, and
  androidx's Compose runtime, UI, foundation, Material 3 and animation,
  lifecycle, activity and core, and the Android SDK with the parts of Java
  it has (`System.out`, `Build.VERSION.SDK_INT`, `Manifest.permission`,
  `java.time`…), at the project's `compileSdk`; a name newer than its
  `minSdk` is marked "API 26+". That covers `StateFlow`, `remember`,
  `LazyColumn`, `viewModelScope` and, after a dot, `collectLatest`, `padding`
  or `dp`. When the file shows the type before a dot (`flow: StateFlow<Int>`,
  `= MutableStateFlow(0)`, `= listOf(1)`, `Dispatchers`, `16`), the dot alone
  lists that type's members and extensions, its supertypes' included. There
  is no type inference: a type the file doesn't spell out, such as what a
  project function returns, isn't followed. The names are offered at the
  versions the project's Gradle or Bazel files name (version catalogs, build
  scripts, a Compose BOM, `maven_install` and its lock file), shown beside
  each name; Settings can pick another, set a library to None, or turn
  library names off. The
  lists are built into the app from those libraries' sources, at the
  versions most projects are on since 2023. Nothing is downloaded and
  nothing outside the open folder is read for them.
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
- Four colour themes, and the editor colour scheme you use in Android Studio
  can be imported.
- Navigation does not care what builds the project: Gradle, Bazel, Buck or
  nothing at all. A backend or plain JVM project works too, with the Android
  buttons unused.

About 12,800 source files are indexed in around 3 seconds on a 2021 MacBook
Pro (M1 Pro, 16 GB). After an edit only the changed files are read again,
which takes well under a second.

## The editor

![The editor with a Kotlin class open, the project tree on the left and the usages of an interface listed below](screenshots/editor-usages.png)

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
  closes the list, and Control+Space brings it up after one letter. It stays
  away from a keyword typed in full, such as `var`. Nothing knows
  the type of what is left of a dot, so after a dot only the names this file
  already uses after a dot are offered. Classes of the Android SDK and of
  libraries are not in the index, so they are offered only once the file
  names them. It can be turned off under ⚙ Settings.
- **Implement Methods** (Control+I) and **Override Methods** (Control+O), also
  under Code and on a right-click, list the members of the interfaces and
  classes the one at the cursor extends. Tick with Space or the mouse, Enter
  writes them with their types and imports. Parents that are in a library
  can't be read, and the list says which those are.
- A class that misses something it has to implement is underlined in red.
  Parents are matched by name, so it is left alone whenever something about it
  is not certain: a parent in a library or found twice, `by` delegation,
  members a tool generates, code half typed. No mark is not a promise that it
  compiles.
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
| ⌘⇧T | Go to the class's test, or from a test to its class; offers to create a missing test |
| ⌘F | Find in this file (Enter next, ⇧Enter previous, Esc close) |
| ⌘R | Replace in this file |
| ⌘⇧F | Find in files (match case, whole words, file mask, one folder) |
| ⌘⇧R | Replace in files: find, review the results, then Replace all |
| ⌘[ / ⌘] (or ⌘⌥← / ⌘⌥→) | Back / forward |
| ⌘⇧[ / ⌘⇧] (or Control+Shift+Tab / Control+Tab) | Previous / next tab |
| ⌘/ | Comment or uncomment the line, or the selected lines |
| ⌘D | Duplicate the line, or the selected lines |
| ⌘⌫ | Delete the line, or the selected lines; in the project tree, the file or folder |
| ⌘⌥L (or ⌘⇧L) | Reformat the selected lines, or the whole file: indentation, line ends and blank lines |
| Control+I | Implement methods: what the class at the cursor still has to |
| Control+O | Override methods: anything the class at the cursor may |
| Control+R (or ⇧F10) | Install: build, install and start the app |
| Control+Shift+R | Run the tests in the open test file |
| ⌘F2 | Stop the build |
| ⌘1 / ⌘3 / ⌘4 / ⌘6 | Project / Find / Build / Logcat panel |
| ⌘0 | Changes and History window |
| ⇧Esc | Hide the bottom panel |
| ⌘+ / ⌘−, ⌘ + scroll wheel, or pinch | Text size, separate for the editor, the bottom panel and the review windows |
| ⌘S | Save (closing a tab or quitting also saves) |
| ⌘W | Close tab |

The icons down the left edge open and close the project tree, the Changes and
History window, and the Build, Find and Logcat panel; one is lit while what it
opens is open.
Find is there only while it has results: × closes them, and ⌘3 before any
search asks what to find.

Click the project's name at the top left to open another folder or go back to a
recent project; ✕ takes one off the list and leaves its files alone.

Right-click a tab for Close, Close Other Tabs, Close All Tabs, Close Tabs to
the Left/Right, **Split Right** and **Split Down** (a test beside the class it
tests), Copy Path, Reveal in Finder and Rename File. Each side of a split has
its own tabs, and a file is on one side at a time: **Move to the Other Side**
takes it across, and **Unsplit** puts all the tabs back in one row.

There are four colour themes under ⚙ Settings (also **Settings…**, ⌘, in the
menu bar). **IDE Dark**, the one it starts with and the one in the
README's screenshots, and **IDE Light** follow the classic dark and light
colours of JetBrains-style IDEs. **Review Light** is a
light theme for reading changes, set in the system's font for code. **Evergreen** has One Dark's colours with
green properties, set in Monaco with more room between the lines. Reviews
(the Changes and History window, and comparing a file with a branch) follow the
editor, or have a theme of their own: **Reviews** there, or the menu at their
top right.

| IDE Light | Evergreen |
|---|---|
| ![The editor in the IDE Light theme](screenshots/theme-light.png) | ![The editor in the Evergreen theme](screenshots/theme-evergreen.png) |

**Import Colour Scheme…** there takes an `.icls` editor colour scheme from
Android Studio or IntelliJ IDEA: the schemes found on this Mac are listed by
name, or pick a file. The scheme's colours, font and line spacing are used for
the code, and what is around the code stays IDE Dark or IDE Light. The file is
copied beside the editor's settings and nothing is sent anywhere.

**Show the branch on the Dock icon** there is for having several clones or
worktrees of a project open: each branch gets a colour and a short name, on the
icon and in the toolbar. The name is the ticket's number when the branch has
one (`1232-2` for `feature/PROJ-1232-part-2-logic`), and otherwise its first
words, without the likes of `add` and `fix` (`login` for `feature/add-login`).
It is off to begin with.

The green ▶ at the top is **Install**, and the hammer beside it is **Build**: the
same without installing. The text next to them (also under ⚙ Settings) says what
Install runs. Click it to pick another app, flavour or build type, such as
`demoRelease`, or **Edit…** to type a command. The list comes from reading the
build files, without running Gradle or Bazel, so one added by a plugin can be
missing. It starts on the app module's debug build and, when the app has
flavours, on the default one or the first by name (`:app:installDemoDebug`), or
on the `android_binary` of a Bazel project. Gradle can only install what is
signed: a build type for which no signing was found says so. What you choose is
kept for that project, and **Project defaults** in Settings goes back.
Gradle tasks such as `:app:installDebug` go to the project's `./gradlew`, and
the app is started afterwards. Anything else is run as a whole command, so a
Bazel project can use `bazel mobile-install //app:app --start_app`. The device
picked in the toolbar is passed along as `ANDROID_SERIAL`.

While a test file is open a **Test** button sits left of the device. For Gradle it
runs `./gradlew {module}:{test} --tests {class}` for the file's module and
class (`connectedDebugAndroidTest` for files under `androidTest`), then lists
each test as passed or failed from the JUnit reports the build writes. The commands
are templates under ⚙ Settings, so they can be pointed at Bazel
(`bazel test //{dir}:all`) or switched off.

The arrow beside the button runs more: the tests of the file's package, or all
of the module's.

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
- **Delete** (⌘⌫): moves it to the Trash. With **Safe delete** ticked it first
  looks for usages, matched by name, of the classes, functions and properties
  it declares, or of the layout, drawable or other resource it is. If there are
  any it lists them and asks again.
- **Copy Path**, **Find in Files** and **Replace in Files** for that folder,
  **Find Usages**, **Open In** Finder, Terminal or (when it is installed)
  Android Studio, and
  **Reload from Disk**.

In the editor:

- Enter keeps the indentation, one step deeper after `{`, `(` or `[`. Tab and
  ⇧Tab move the selected lines a step in or out. The step is the one the file
  already uses.
- The gutter marks what changed since the last commit (files git does not
  track yet show no marks): green for new lines,
  orange for edited lines and for places where lines were removed.
- Right-click the line numbers → Show blame for who last changed each line
  and when. Hover a line for the commit's summary, click it to open the
  commit on its own in Changes and History (⌘0 brings the list back), or
  right-click to copy its hash.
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
  takes one difference across. **Open in Window** moves it to a window of its
  own, beside the editor, where the file can be edited and saved too, and
  **Move to Tab** brings it back; the next comparison opens wherever the last
  one was put. The list has the branches and the commits that changed the file,
  searched by name, message or id; anything else typed is read as a revision
  (a commit id, a tag, `HEAD~2`). **Compare Project with Branch or Commit**
  lists every file that differs in the Project panel, and Previous File /
  Next File step through them.
- **Git → Changes and History** (⌘0) opens a window beside the editor.
  **Changes** lists what differs from the last commit, each file side by side
  with how the last commit has it. Tick the files, write a summary and
  commit; Undo in the bar that follows puts the commit back into changes.
  Right-click a file to discard its changes, or use **Discard All…** above the
  list for every selected file: your versions go to the Trash.
  **History** lists the latest 1,000 commits, with the files each one changed.
  Type in the box above them (⌘F) to keep those with every word in the title
  or author, or a SHA starting with it; Esc clears it. **Search all history…**
  at the end of a filtered list looks through the older ones. ⇧-click
  to pick the newest few and squash them into one: the files on disk and
  anything staged are left alone, and Undo brings the commits back.
  Right-click a commit to revert it: a new commit takes its changes back, or
  nothing changes if that would conflict. Double-
  click a line of a changed file to open it there in the editor. The lists
  update on their own when files change, or when git is used elsewhere (a
  commit, a checkout, staging in a terminal); git runs in the background,
  so a large repository does not stop the window.
- Resting the pointer on a name shows its declaration, and for a drawable its
  picture.

The keys follow Android Studio's macOS keymap. Kotlin, Java, Gradle, XML,
Rust, Swift, Objective-C, C, C++, Dart, JavaScript, TypeScript, Bazel, shell
scripts, JSON, TOML, YAML and HTML are coloured. Code is set in JetBrains Mono and the interface in Inter when they
are on the Mac (Android Studio ships both), otherwise in the system fonts.
Ligatures are off, so `!=`, `>=` and `->` show as typed.

Find usages and go to declaration work out which class a member belongs to
from the text: `repo.syncWith()` is about `NewsRepository.syncWith` when the file
declares `repo: NewsRepository` or `repo = NewsRepository(…)`. Subclasses and
interfaces count as the same member. There is no type inference, so a call
whose receiver type is not written in the file is listed as "maybe" (it may
be another class's member of that name). A file that never names the class is
searched only when no other class has a member by that name. ⌘B on a
declaration lists its usages.

The same three work on Android resources, from code (`R.string.title`) or
XML (`@string/title`): ⌘B goes to the declaration, and find usages and rename
cover both, translations included. ⌘O also takes the first letters of the words
in a name: `FYVM` finds `ForYouViewModel`.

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
lightdroid refs NewsRepository                   # usages (as a type, call, name, import, read or argument)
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

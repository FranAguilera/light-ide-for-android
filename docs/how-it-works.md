# How it works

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

![androidx open in the editor: the status bar reads 30794 files and 1012 modules, CarContext.java is open at its declaration, and the Find panel lists its 384 usages](screenshots/androidx.png)

It is also an example of code you can read without being able to build it.
That clone does not sync in Android Studio: its Gradle wrapper points at a
Gradle distribution kept outside the repository, in the full AOSP checkout
androidx is developed in. Light IDE for Android needs only the source files,
so the same goes for an old release, a branch whose build is broken, or a
project for a build tool you have not set up. What it cannot show without a
build is generated code, such as Dagger components or view bindings.

## Known limits

It does not replace Android Studio. Code completion is by name only, with no
knowledge of types; there is no type checking, no debugger and no Compose
preview. A wrong type or a name that does not exist is only underlined after
a build has said so. Names are matched from the text, so find usages can list
a same-named function of another class that Android Studio would rule out.
For an exact answer, Android Studio is still the tool.

Matching is by simple name, not by resolved type:

- Two classes with the same name in different packages are treated as one.
- A use of a property or function is listed as "maybe" when the file does not
  say what it is read from, as in `it.title`. A rename lists those unticked,
  and says how many uses of the name are in files it left out.
- Java calls of a Kotlin property's getter or setter are not listed. A rename
  mentions them and does not change them.
- Renaming a resource changes its name in code and XML. A resource that is a
  file, such as a drawable, is not renamed, nor are the names view binding
  makes from an id.
- Library sources cannot be opened: ⌘B on a library's name says where it comes
  from.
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
- C, C++, JavaScript and TypeScript are coloured only, by the shape of the
  words: text between two JSX tags can pick up a keyword's colour.
- Headers (`.h`) are coloured but not indexed: in an Android repository most
  are C or C++. An Objective-C class is found at its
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

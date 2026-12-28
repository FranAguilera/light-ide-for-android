# Light IDE for Android

[![CI](https://github.com/FranAguilera/light-ide-for-android/actions/workflows/ci.yml/badge.svg)](https://github.com/FranAguilera/light-ide-for-android/actions/workflows/ci.yml)
[![Dependency audit](https://github.com/FranAguilera/light-ide-for-android/actions/workflows/audit.yml/badge.svg)](https://github.com/FranAguilera/light-ide-for-android/actions/workflows/audit.yml)
[![Release](https://img.shields.io/github/v/release/FranAguilera/light-ide-for-android)](https://github.com/FranAguilera/light-ide-for-android/releases/latest)
[![License](https://img.shields.io/github/license/FranAguilera/light-ide-for-android)](LICENSE)

A fast code navigator and editor for big Android repos, on macOS. Open a
project and you can search and jump around right away: no Gradle sync, no
waiting for indexing. It uses Android Studio's shortcuts and never touches
the network.

![The project opens, "Indexing…" in the status bar turns into "310 files · 37 modules" at once, a class is found by name and opened, and its interface's usages are listed](docs/screenshots/open-project.gif)

<sub>Opening [Now in Android](https://github.com/android/nowinandroid) with no index yet, in real time.</sub>

| Hover a name for its declaration | Compare the project with a branch |
|---|---|
| ![A card under a type name showing its declaration and module](docs/screenshots/hover-card.png) | ![A changed file beside its version on another branch, with the list of changed files on the left](docs/screenshots/compare-branch.png) |
| Vector drawables and SVG next to their code | Go to class or function |
| ![A vector drawable's XML beside its picture](docs/screenshots/drawable-preview.png) | ![The go-to-class search box](docs/screenshots/go-to-class.png) |

<sub>The project in the screenshots is [Now in Android](https://github.com/android/nowinandroid) (© Google, Apache 2.0).</sub>

## Why

Android Studio is the right tool for building and debugging an app. But in a
big repo you often just want to read code, follow a call or make a small
change, and the sync and indexing get in the way. This is for that.

## What it does

- Search everywhere, go to class, file or declaration, find usages and
  implementations, rename across the project.
- Hover a name to see its declaration.
- Completion with imports, including the Kotlin standard library,
  coroutines, Compose and other AndroidX libraries, and the Android SDK, at
  the versions your build files use (experimental).
- Implement or override methods (⌃I / ⌃O). A class with unimplemented methods
  is underlined in red.
- Reformat Code (⌘⌥L), for the selected lines or the whole file.
- Install and start the app on a device or emulator, run tests, read Logcat.
- Local git: compare with a branch, commit, browse history, revert, squash. It
  never fetches or pushes.
- Works with Gradle, Bazel or no build at all. Rust, Swift, Objective-C and
  Dart files are indexed too.
- Previews for vector drawables, SVG and PNG. Four themes, or import your
  Android Studio colour scheme.

The [androidx](https://github.com/androidx/androidx) repo, 30,000+ files,
indexes in about 9 seconds on an M1 Pro and reopens in under one.

## Compared with Android Studio

On a generated Gradle project with 803 modules and 20,009 Kotlin files:

| | Android Studio 2026.1 | Light IDE |
|---|---|---|
| From launch to ready, first time | 3 min 4 s | **2.2 s** |
| Find 3,200 usages, first time | 20.2 s | **0.1 s** |
| Find them again (median of 5) | 8.7 s | **0.09 s** |
| Memory after searching | 4.7 GB | **143 MB** |

Both found the same usages. Android Studio's sync also sets up building and
debugging. When you only want to read and search the code, you can skip that
wait.

<sub>M1 Pro, 16 GB, short on free memory during the test, which slows Android
Studio more. Gradle offline with everything downloaded, one sync. Search times
leave out drawing the results; Light IDE's are from its command line. Gradle's
own memory is not counted.</sub>

## What it isn't

- A replacement for Android Studio. There's no type checking, debugger or
  Compose preview.
- Exact. Navigation and completion match names, not resolved types, so now
  and then they're wrong. See [known limits](docs/how-it-works.md#known-limits).
- A way into library code. It says which library a name comes from, but can't
  open its source yet.
- Cross-platform. It's macOS only for now.

## Install

With Homebrew. It builds the tagged source on your Mac, so no prebuilt app
is downloaded:

```bash
brew tap franaguilera/lightdroid https://github.com/FranAguilera/light-ide-for-android
```

```bash
brew trust franaguilera/lightdroid
```

```bash
brew install lightdroid
```

Or from source, with [Rust](https://rustup.rs) installed:

```bash
./install.sh
```

Then open **Light IDE for Android** from `~/Applications`, or run
`lightdroid path/to/repo`.

## Shortcuts

The keys follow Android Studio's macOS keymap. The ones you'll use most:

| Key | Action |
|---|---|
| ⇧⇧ | Search everywhere |
| ⌘O / ⌘⇧O | Go to class / file |
| ⌘B or ⌘-click | Go to declaration |
| ⌥F7 | Find usages |
| ⇧F6 | Rename |
| ⌘⇧F | Find in files |
| ⌘⌥L | Reformat the selection or the file |
| Control+R | Install and run |

All of them are in [Using the editor](docs/usage.md).

## Privacy

There's no network code at all: no telemetry, accounts, update checks or AI
services. Your code and its index stay on your Mac, in `.lightdroid/` inside
the project, which git ignores. [Privacy and security](docs/security.md)
lists everything it reads, writes and runs, and how to check each point.

## Docs

- [Using the editor](docs/usage.md): every feature, setting and shortcut,
  and the `lightdroid` command line
- [How it works](docs/how-it-works.md): the index, performance and known
  limits
- [Privacy and security](docs/security.md): what it touches, and how to
  verify a release
- [Building and releasing](docs/releasing.md)
- [Contributing](CONTRIBUTING.md)

## License

Apache License 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE), which also
credits the libraries whose public API names the completion lists contain.

Android and Android Studio are trademarks of Google LLC. This project is not
affiliated with or endorsed by Google.

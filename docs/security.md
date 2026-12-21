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
| Programs it starts | The project's `./gradlew` (or the command you configured) for Install and Test; `adb`, `emulator` and `aapt2` from the Android SDK; `git` to read committed files, branches and what is ignored, and to commit, discard, revert and squash when you ask in the Changes and History window, never to fetch, pull or push; macOS `open` for Reveal in Finder, Open in Terminal and Open in Android Studio. | Search the code for `Command::new`. |
| Files it reads outside the project | When you click the project's name: the name (`settings.gradle`) and branch (`.git/HEAD`) of the projects you opened before, whose folders are kept in its settings. When you open **Import Colour Scheme…**: the names of the colour scheme files in the settings folders of Android Studio and IntelliJ IDEA, and the one you pick. | Search the code for `refresh_projects` and `schemes_in_ides`. |
| Git | Local only. Branches and commits are compared as they are on this Mac; remote branches are not listed. Commits that a remote branch on this Mac already has are never squashed. | |
| Supply chain | You build it yourself from source. Every dependency is pinned by version and checksum in `Cargo.lock`, and checked against the [RustSec advisory database](https://rustsec.org) on every pull request and every merge to `main`. The same check also runs once a week, to catch advisories published when nothing changed. | The **Dependency audit** badge at the top, or `cargo audit` locally. |
| Releases | A release is the tagged source and its notes; no built app is attached. With it come the source as an archive, the list of every dependency (an SPDX SBOM), their SHA-256 checksums, and GitHub's signed statement that the archive was made by this repository's release workflow. The release build, which proves the tag compiles, downloads its dependencies first and then compiles with the network refused. | [Checking that a build was not tampered with](#checking-that-a-build-was-not-tampered-with) |
| Updates | None are downloaded. You update by pulling the repository and running `./install.sh`, or with `brew upgrade`. | |

Gradle, adb and the emulator use the network as they always do.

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

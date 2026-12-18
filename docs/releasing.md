# Building, checking and releasing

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
[CHANGELOG.md](../CHANGELOG.md) as the notes. It then opens a pull request,
"Release x.y.z", that brings the version bump, and the Homebrew formula
pointed at the new tag and its commit, to `main`: merge it with a
merge commit, since Homebrew reads the formula from `main`. When you change
something, add a line under **Unreleased** there; a release with nothing
listed is refused. Running `./release.sh` on a Mac and pushing the tag does
the same through the same workflow.

How a release can be checked is in [Privacy and security](security.md#checking-that-a-build-was-not-tampered-with).

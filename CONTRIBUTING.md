# Contributing

Thanks for your interest in Light IDE for Android. Bug reports, ideas and
pull requests are welcome.

## Principles: privacy and security first

This tool reads source code, which is often proprietary. Every change is
reviewed against these rules, and a pull request that breaks one will not be
merged, however useful the feature:

- **Your code stays on your machine.** No telemetry, analytics, crash
  reporting or update checks. The app makes no network connections of its own.
- **No surprises.** The app only runs external tools (such as Gradle or adb)
  when the user explicitly asks it to, for example by pressing Run.
- **Few dependencies.** Every new crate is code that runs on users' machines.
  Add one only when it's clearly needed, prefer well-maintained crates, and
  explain the choice in the pull request.
- **Least access.** The app reads only the project the user opened and writes
  only where the user asked it to.

If a feature needs an exception to any of these, open an issue to discuss it
before writing code.

## Reporting security issues

Please don't open a public issue for a vulnerability. Use GitHub's private
reporting instead: the "Report a vulnerability" button under the Security tab.

## Reporting bugs and suggesting features

Open an issue. For bugs, include your macOS version, the app version (shown
in the status bar), and steps to reproduce. Remove any proprietary code or
paths from logs and screenshots before posting.

## Submitting changes

1. Fork the repository and create a branch from `main`.
2. Make your change. Keep each pull request focused on one thing.
3. Check that it builds and the tests pass:

   ```sh
   cargo build
   cargo test
   ```

4. Open a pull request against `main`. Describe what changed and why, and
   list any new dependency, network access, file access or external command.

## How pull requests are handled

- `main` is protected: all changes land through pull requests, and direct
  pushes and force pushes are blocked.
- The maintainer reviews and merges every pull request. This is a
  one-maintainer project, so reviews can take a few days.
- Automated workflows on pull requests from forks only run after the
  maintainer approves them.

## Code guidelines

- Run `cargo fmt` and fix `cargo clippy` warnings before submitting.
- Match the style of the surrounding code.
- Add tests with a change. They go beside the code, in `<name>_test.rs`, and
  must give the same result every run: no sleeping, no network, files only in
  a temporary folder. `fuzz.rs` has a seeded generator for random input.
- Only contribute code you have the right to share. Don't include material
  from proprietary codebases, in source, tests or samples.

## License

By contributing, you agree that your contributions are licensed under the
Apache License 2.0 that covers this project.

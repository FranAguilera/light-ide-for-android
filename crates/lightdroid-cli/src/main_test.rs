use super::*;

fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
    Cli::try_parse_from(std::iter::once("lightdroid").chain(args.iter().copied()))
}

fn cmd(args: &[&str]) -> Cmd {
    match parse(args) {
        Ok(cli) => cli.cmd,
        Err(e) => panic!("{args:?}: {e}"),
    }
}

fn refused(args: &[&str]) -> clap::error::ErrorKind {
    match parse(args) {
        Ok(_) => panic!("{args:?} was accepted"),
        Err(e) => e.kind(),
    }
}

fn printer(root: &str, cwd: &str, color: bool) -> Printer {
    Printer {
        root: PathBuf::from(root),
        cwd: PathBuf::from(cwd),
        color,
        out: std::io::BufWriter::new(std::io::stdout()),
        lines: HashMap::new(),
    }
}

#[test]
fn command_line_definition_is_consistent() {
    Cli::command().debug_assert();
}

#[test]
fn def_arguments_and_defaults() {
    match cmd(&["def", "Foo"]) {
        Cmd::Def { name, kind, module, limit } => {
            assert_eq!((name.as_str(), kind, module, limit), ("Foo", None, None, 200));
        }
        _ => panic!("not def"),
    }
    match cmd(&["def", "Owner.member", "-k", "fun", "-m", ":core:model", "-n", "5"]) {
        Cmd::Def { name, kind, module, limit } => {
            assert_eq!(name, "Owner.member");
            assert_eq!((kind.as_deref(), module.as_deref(), limit), (Some("fun"), Some(":core:model"), 5));
        }
        _ => panic!("not def"),
    }
    // Long names, in any order, and `=`.
    match cmd(&["def", "--limit=7", "--module", "app", "*Repo*", "--kind=class"]) {
        Cmd::Def { name, kind, module, limit } => {
            assert_eq!(name, "*Repo*");
            assert_eq!((kind.as_deref(), module.as_deref(), limit), (Some("class"), Some("app"), 7));
        }
        _ => panic!("not def"),
    }
    // A name that starts with a dash goes after `--`.
    match cmd(&["def", "--", "-odd"]) {
        Cmd::Def { name, .. } => assert_eq!(name, "-odd"),
        _ => panic!("not def"),
    }
}

#[test]
fn refs_arguments_and_defaults() {
    match cmd(&["refs", "pay"]) {
        Cmd::Refs { name, kind, module, limit } => {
            assert_eq!((name.as_str(), kind, module, limit), ("pay", None, None, 500));
        }
        _ => panic!("not refs"),
    }
    match cmd(&["refs", "pay", "-k", "call", "-m", "feature", "-n", "0"]) {
        Cmd::Refs { kind, module, limit, .. } => {
            assert_eq!((kind.as_deref(), module.as_deref(), limit), (Some("call"), Some("feature"), 0));
            // The kind is checked when the command runs.
            assert_eq!(RefKind::parse(kind.as_deref().unwrap()), Some(RefKind::Call));
        }
        _ => panic!("not refs"),
    }
}

#[test]
fn impls_arguments() {
    match cmd(&["impls", "Base"]) {
        Cmd::Impls { name, recursive, module } => {
            assert_eq!((name.as_str(), recursive, module), ("Base", false, None))
        }
        _ => panic!("not impls"),
    }
    match cmd(&["impls", "-r", "Base", "--module", "app"]) {
        Cmd::Impls { name, recursive, module } => {
            assert_eq!((name.as_str(), recursive, module.as_deref()), ("Base", true, Some("app")));
        }
        _ => panic!("not impls"),
    }
    assert!(matches!(cmd(&["impls", "Base", "--recursive"]), Cmd::Impls { recursive: true, .. }));
}

#[test]
fn commands_with_a_path_or_a_module() {
    match cmd(&["index"]) {
        Cmd::Index { path } => assert_eq!(path, PathBuf::from(".")),
        _ => panic!("not index"),
    }
    match cmd(&["index", "some dir/ñ"]) {
        Cmd::Index { path } => assert_eq!(path, PathBuf::from("some dir/ñ")),
        _ => panic!("not index"),
    }
    match cmd(&["outline", "app/src/Main.kt"]) {
        Cmd::Outline { file } => assert_eq!(file, PathBuf::from("app/src/Main.kt")),
        _ => panic!("not outline"),
    }
    assert!(matches!(cmd(&["modules"]), Cmd::Modules { filter: None }));
    assert!(matches!(cmd(&["modules", "pay"]), Cmd::Modules { filter: Some(f) } if f == "pay"));
    assert!(matches!(cmd(&["deps", ":app"]), Cmd::Deps { module } if module == ":app"));
    assert!(matches!(cmd(&["rdeps", "core/model"]), Cmd::Rdeps { module } if module == "core/model"));
    assert!(matches!(cmd(&["stats"]), Cmd::Stats));
    // Hidden from the help, but there.
    assert!(matches!(cmd(&["tree", "A.kt"]), Cmd::Tree { file } if file == Path::new("A.kt")));
}

#[test]
fn index_file_can_be_named_before_or_after_the_command() {
    for args in [["--db", "x/index.db", "stats"], ["stats", "--db", "x/index.db"]] {
        match parse(&args) {
            Ok(cli) => assert_eq!(cli.db, Some(PathBuf::from("x/index.db")), "{args:?}"),
            Err(e) => panic!("{args:?}: {e}"),
        }
    }
    match parse(&["def", "Foo", "--db=other.db", "-n", "3"]) {
        Ok(cli) => {
            assert_eq!(cli.db, Some(PathBuf::from("other.db")));
            assert!(matches!(cli.cmd, Cmd::Def { limit: 3, .. }));
        }
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn wrong_command_lines_are_refused() {
    use clap::error::ErrorKind;
    assert_eq!(refused(&["nonsense"]), ErrorKind::InvalidSubcommand);
    assert_eq!(refused(&["def"]), ErrorKind::MissingRequiredArgument);
    assert_eq!(refused(&["refs"]), ErrorKind::MissingRequiredArgument);
    assert_eq!(refused(&["impls"]), ErrorKind::MissingRequiredArgument);
    assert_eq!(refused(&["outline"]), ErrorKind::MissingRequiredArgument);
    assert_eq!(refused(&["deps"]), ErrorKind::MissingRequiredArgument);
    assert_eq!(refused(&["rdeps"]), ErrorKind::MissingRequiredArgument);
    assert_eq!(refused(&["def", "Foo", "-n", "many"]), ErrorKind::ValueValidation);
    assert_eq!(refused(&["def", "Foo", "-n", "-1"]), ErrorKind::UnknownArgument);
    assert_eq!(refused(&["def", "Foo", "-n"]), ErrorKind::InvalidValue);
    assert_eq!(refused(&["def", "Foo", "Bar"]), ErrorKind::UnknownArgument);
    assert_eq!(refused(&["def", "Foo", "--recursive"]), ErrorKind::UnknownArgument);
    assert_eq!(refused(&["stats", "extra"]), ErrorKind::UnknownArgument);
    assert_eq!(refused(&["stats", "--db"]), ErrorKind::InvalidValue);
    assert_eq!(refused(&["--help"]), ErrorKind::DisplayHelp);
    assert_eq!(refused(&["--version"]), ErrorKind::DisplayVersion);
    assert_eq!(refused(&["def", "--help"]), ErrorKind::DisplayHelp);
}

#[test]
fn every_command_is_known_by_name_so_a_folder_of_that_name_does_not_open_the_editor() {
    let command = Cli::command();
    for name in ["index", "def", "impls", "refs", "outline", "modules", "deps", "rdeps", "stats", "tree"] {
        assert!(command.find_subcommand(name).is_some(), "{name}");
    }
    for name in ["src", "app", "Index", "", ".", "defs"] {
        assert!(command.find_subcommand(name).is_none(), "{name}");
    }
}

#[test]
fn index_file_given_explicitly_is_used_as_is() {
    // Whether or not it exists: opening it reports that.
    let given = Path::new("no such dir/ñ/index.db");
    assert_eq!(find_db(Some(given)).unwrap(), given);
}

#[test]
fn paths_are_shown_relative_to_where_the_user_is() {
    let rel = |parts: &[&str]| parts.iter().collect::<PathBuf>().display().to_string();
    let p = printer("/repo", "/repo", false);
    assert_eq!(p.shown("app/src/Main.kt"), rel(&["app", "src", "Main.kt"]));
    // From inside a folder of the repository.
    let p = printer("/repo", "/repo/app", false);
    assert_eq!(p.shown("app/src/Main.kt"), rel(&["src", "Main.kt"]));
    assert_eq!(p.shown("core/Model.kt"), rel(&["/repo", "core", "Model.kt"]));
    // From outside it, and from a folder whose name only starts the same.
    let p = printer("/repo", "/elsewhere", false);
    assert_eq!(p.shown("app/Main.kt"), rel(&["/repo", "app", "Main.kt"]));
    let p = printer("/repo", "/rep", false);
    assert_eq!(p.shown("app/Main.kt"), rel(&["/repo", "app", "Main.kt"]));
    // From above it.
    let p = printer("/work/repo", "/work", false);
    assert_eq!(p.shown("app/Main.kt"), rel(&["repo", "app", "Main.kt"]));
    let p = printer("/my repo/ñ", "/my repo", false);
    assert_eq!(p.shown("dir with space/Ñandú.kt"), rel(&["ñ", "dir with space", "Ñandú.kt"]));
}

#[test]
fn colour_is_added_only_when_asked_for() {
    let plain = printer("/repo", "/repo", false);
    assert_eq!(plain.paint("35", "text"), "text");
    assert_eq!(plain.paint("1", ""), "");
    let coloured = printer("/repo", "/repo", true);
    assert_eq!(coloured.paint("35", "text"), "\x1b[35mtext\x1b[0m");
    assert_eq!(coloured.paint("1", "ñ é"), "\x1b[1mñ é\x1b[0m");
}

#[test]
fn locations_read_path_line_column() {
    let plain = printer("/repo", "/repo", false);
    assert_eq!(plain.location("Main.kt", 3, 7), "Main.kt:3:7");
    assert_eq!(plain.location("Main.kt", 0, 0), "Main.kt:0:0");
    assert_eq!(plain.location("Main.kt", u32::MAX, u32::MAX), "Main.kt:4294967295:4294967295");
    let outside = printer("/repo", "/elsewhere", false);
    assert_eq!(outside.location("Main.kt", 12, 1), format!("{}:12:1", Path::new("/repo").join("Main.kt").display()));
    // Path and line are coloured, the column is not.
    let coloured = printer("/repo", "/repo", true);
    assert_eq!(coloured.location("Main.kt", 3, 7), "\x1b[35mMain.kt\x1b[0m:\x1b[32m3\x1b[0m:7");
}

#[test]
fn source_lines_are_read_trimmed_and_remembered() {
    let dir = std::env::temp_dir().join(format!("lightdroid-cli-test-{}-lines", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub dir")).unwrap();
    std::fs::write(dir.join("sub dir/Ñ.kt"), "package a\r\n\r\n\tclass  Ñandú {  \r\n    val x = 1\n}").unwrap();
    std::fs::write(dir.join("bytes.kt"), b"class A // \xff\n").unwrap();
    let mut p = printer(dir.to_str().unwrap(), "/", false);
    assert_eq!(p.source_line("sub dir/Ñ.kt", 1), "package a");
    assert_eq!(p.source_line("sub dir/Ñ.kt", 2), "");
    assert_eq!(p.source_line("sub dir/Ñ.kt", 3), "class  Ñandú {");
    assert_eq!(p.source_line("sub dir/Ñ.kt", 4), "val x = 1");
    // The last line needs no line end.
    assert_eq!(p.source_line("sub dir/Ñ.kt", 5), "}");
    // Past the end, and a file that is gone or not text: nothing to show.
    assert_eq!(p.source_line("sub dir/Ñ.kt", 6), "");
    assert_eq!(p.source_line("sub dir/Ñ.kt", u32::MAX), "");
    assert_eq!(p.source_line("missing.kt", 1), "");
    assert_eq!(p.source_line("bytes.kt", 1), "");
    // Lines count from one; zero is taken as the first.
    assert_eq!(p.source_line("sub dir/Ñ.kt", 0), "package a");
    // A file is read once: later changes are not seen by this printer.
    std::fs::write(dir.join("sub dir/Ñ.kt"), "changed\n").unwrap();
    assert_eq!(p.source_line("sub dir/Ñ.kt", 1), "package a");
    assert_eq!(printer(dir.to_str().unwrap(), "/", false).source_line("sub dir/Ñ.kt", 1), "changed");
    std::fs::remove_dir_all(&dir).unwrap();
}

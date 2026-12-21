use anyhow::{bail, Context, Result};
use clap::{CommandFactory, Parser, Subcommand};
use lightdroid_core::extract::{self, Lang, RefKind};
use lightdroid_core::index::{self, DEFAULT_DB};
use lightdroid_core::query::{Index, SymbolHit};
use std::collections::HashMap;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

/// Fast code navigation for Android repositories, without Gradle sync.
#[derive(Parser)]
#[command(
    name = "lightdroid",
    version,
    override_usage = "lightdroid [PROJECT_DIR]    open the editor\n       lightdroid <COMMAND>        query the index"
)]
struct Cli {
    /// Index file to use. Defaults to the nearest `.lightdroid/index.db` at or above
    /// the current directory.
    #[arg(long, global = true, env = "LIGHTDROID_DB")]
    db: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Build or update the index (only changed files are parsed again)
    Index {
        /// Repository root
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Find where a class, interface, function or property is declared
    Def {
        /// Name; `*` is a wildcard and `Owner.member` narrows by enclosing type
        name: String,
        /// class, interface, object, enum, fun, property, typealias, ...
        #[arg(short, long)]
        kind: Option<String>,
        /// Only inside this Gradle module (and its submodules)
        #[arg(short, long)]
        module: Option<String>,
        #[arg(short = 'n', long, default_value_t = 200)]
        limit: usize,
    },
    /// Find classes and objects that extend or implement a type
    Impls {
        name: String,
        /// Follow subtypes of subtypes and print them as a tree
        #[arg(short, long)]
        recursive: bool,
        #[arg(short, long)]
        module: Option<String>,
    },
    /// Find usages of a name
    Refs {
        name: String,
        /// type, call, name, import, read or argument
        #[arg(short, long)]
        kind: Option<String>,
        #[arg(short, long)]
        module: Option<String>,
        #[arg(short = 'n', long, default_value_t = 500)]
        limit: usize,
    },
    /// List the declarations in a file
    Outline { file: PathBuf },
    /// List Gradle modules, optionally filtered by a substring
    Modules { filter: Option<String> },
    /// Show the modules a module depends on
    Deps { module: String },
    /// Show the modules that depend on a module
    Rdeps { module: String },
    /// Show index size
    Stats,
    /// Print a file's syntax tree (for debugging the parser)
    #[command(hide = true)]
    Tree { file: PathBuf },
}

/// The arguments, when they ask for the editor and not a query: no arguments
/// at all, or a folder to open. A subcommand wins over a folder of its name.
fn editor_args() -> Option<Vec<std::ffi::OsString>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let wanted = match args.first() {
        None => true,
        Some(first) => {
            Path::new(first).is_dir()
                && first.to_str().is_none_or(|name| Cli::command().find_subcommand(name).is_none())
        }
    };
    wanted.then_some(args)
}

/// Starts the editor, which the installer puts beside this command.
fn open_editor(args: Vec<std::ffi::OsString>) -> Result<()> {
    let exe = std::env::current_exe()?;
    let editor = exe.with_file_name(if cfg!(windows) { "lightdroid-ide.exe" } else { "lightdroid-ide" });
    if !editor.exists() {
        bail!("the editor is not installed next to this command (run ./install.sh from the repository)");
    }
    let status =
        std::process::Command::new(&editor).args(args).status().with_context(|| format!("{}", editor.display()))?;
    std::process::exit(status.code().unwrap_or(1));
}

fn main() {
    if let Some(args) = editor_args() {
        if let Err(e) = open_editor(args) {
            eprintln!("lightdroid: {e:#}");
            std::process::exit(1);
        }
    }
    let cli = Cli::parse();
    if let Err(e) = run(cli) {
        eprintln!("lightdroid: {e:#}");
        std::process::exit(1);
    }
}

fn find_db(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(p) = explicit {
        return Ok(p.to_path_buf());
    }
    let cwd = std::env::current_dir()?;
    for dir in cwd.ancestors() {
        let candidate = dir.join(DEFAULT_DB);
        if candidate.exists() {
            return Ok(candidate);
        }
    }
    bail!("no index found here or in any parent directory (run `lightdroid index` in the repository root)")
}

struct Printer {
    root: PathBuf,
    cwd: PathBuf,
    color: bool,
    out: std::io::BufWriter<std::io::Stdout>,
    lines: HashMap<String, Vec<String>>,
}

impl Printer {
    fn new(root: &Path) -> Printer {
        Printer {
            root: root.to_path_buf(),
            cwd: std::env::current_dir().and_then(|d| d.canonicalize()).unwrap_or_default(),
            color: std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
            out: std::io::BufWriter::new(std::io::stdout()),
            lines: HashMap::new(),
        }
    }

    /// Path as the user can open it from where they are.
    fn shown(&self, rel: &str) -> String {
        let abs = self.root.join(rel);
        match abs.strip_prefix(&self.cwd) {
            Ok(p) => p.display().to_string(),
            Err(_) => abs.display().to_string(),
        }
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    fn location(&self, rel: &str, line: u32, col: u32) -> String {
        format!("{}:{}:{}", self.paint("35", &self.shown(rel)), self.paint("32", &line.to_string()), col)
    }

    fn symbol(&mut self, indent: usize, hit: &SymbolHit) {
        let loc = self.location(&hit.path, hit.line, hit.col);
        let kind = self.paint("36", &hit.kind);
        let _ = writeln!(
            self.out,
            "{}{loc}: {kind} {}  {}",
            "  ".repeat(indent),
            self.paint("1", &hit.qualified()),
            self.paint("2", &format!("[{}]", hit.module)),
        );
    }

    fn source_line(&mut self, rel: &str, line: u32) -> String {
        let root = &self.root;
        let lines = self.lines.entry(rel.to_string()).or_insert_with(|| {
            std::fs::read_to_string(root.join(rel)).map(|s| s.lines().map(str::to_string).collect()).unwrap_or_default()
        });
        lines.get(line.saturating_sub(1) as usize).map(|l| l.trim().to_string()).unwrap_or_default()
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.cmd {
        Cmd::Index { path } => {
            let root = path.canonicalize().with_context(|| format!("no such directory: {}", path.display()))?;
            let db = cli.db.unwrap_or_else(|| root.join(DEFAULT_DB));
            let tty = std::io::stderr().is_terminal();
            let stats = index::index(&root, &db, |done, total| {
                if tty {
                    eprint!("\rparsing {done}/{total}");
                }
            })?;
            if tty && stats.files_parsed > 0 {
                eprintln!();
            }
            println!(
                "{} files in {} modules: parsed {}, removed {}, unchanged {}",
                stats.files_seen,
                stats.modules,
                stats.files_parsed,
                stats.files_removed,
                stats.files_seen - stats.files_parsed,
            );
            println!("added {} declarations and {} references", stats.symbols, stats.refs);
            println!(
                "scan {:.2}s, parse {:.2}s, finish {:.2}s",
                stats.scan.as_secs_f64(),
                stats.parse.as_secs_f64(),
                stats.finish.as_secs_f64()
            );
            println!("index: {}", db.display());
            return Ok(());
        }
        Cmd::Tree { file } => {
            let lang = Lang::from_path(&file).context("not a .kt or .java file")?;
            let src = std::fs::read(&file)?;
            print!("{}", extract::dump_tree(lang, &src));
            return Ok(());
        }
        _ => {}
    }

    let idx = Index::open(&find_db(cli.db.as_deref())?)?;
    let mut p = Printer::new(&idx.root);
    match cli.cmd {
        Cmd::Index { .. } | Cmd::Tree { .. } => unreachable!(),
        Cmd::Def { name, kind, module, limit } => {
            let mut hits = idx.defs(&name, kind.as_deref(), module.as_deref(), limit)?;
            if hits.is_empty() && !name.contains('*') {
                // Nothing exact: fall back to a case-insensitive substring match.
                hits = idx.defs(&format!("*{name}*"), kind.as_deref(), module.as_deref(), limit)?;
                if !hits.is_empty() {
                    eprintln!("no exact match for `{name}`; showing names that contain it");
                }
            }
            if hits.is_empty() {
                bail!("no declaration named `{name}`");
            }
            for h in &hits {
                p.symbol(0, h);
            }
            if hits.len() == limit {
                eprintln!("stopped at {limit} results (raise with -n)");
            }
        }
        Cmd::Impls { name, recursive, module } => {
            let hits: Vec<(usize, SymbolHit)> = if recursive {
                idx.impls_transitive(&name, module.as_deref())?
            } else {
                idx.impls(&name, module.as_deref())?.into_iter().map(|h| (0, h)).collect()
            };
            if hits.is_empty() {
                bail!("nothing extends or implements `{name}`");
            }
            for (depth, h) in &hits {
                p.symbol(*depth, h);
            }
        }
        Cmd::Refs { name, kind, module, limit } => {
            let kind = match kind.as_deref() {
                None => None,
                Some(k) => Some(RefKind::parse(k).context("kind must be type, call, name, import, read or argument")?),
            };
            let (hits, total) = idx.refs(&name, kind, module.as_deref(), limit)?;
            if hits.is_empty() {
                bail!("no references to `{name}`");
            }
            for h in &hits {
                let loc = p.location(&h.path, h.line, h.col);
                let text = p.source_line(&h.path, h.line);
                let kind = p.paint("2", h.kind.label());
                let _ = writeln!(p.out, "{loc}: {kind}  {text}");
            }
            let _ = p.out.flush();
            if total as usize > hits.len() {
                eprintln!("showing {} of {total} (raise with -n, or narrow with -m / -k)", hits.len());
            }
        }
        Cmd::Outline { file } => {
            let abs = file.canonicalize().with_context(|| format!("no such file: {}", file.display()))?;
            let rel = abs
                .strip_prefix(&idx.root)
                .with_context(|| format!("{} is outside the indexed repository", file.display()))?
                .to_string_lossy()
                .replace('\\', "/");
            let hits = idx.outline(&rel)?;
            if hits.is_empty() {
                bail!("no declarations indexed for {rel}");
            }
            for h in &hits {
                let depth = if h.container.is_empty() { 0 } else { h.container.split('.').count() };
                let _ = writeln!(
                    p.out,
                    "{:>5}  {}{} {}",
                    h.line,
                    "  ".repeat(depth),
                    p.paint("36", &h.kind),
                    p.paint("1", &h.name)
                );
            }
        }
        Cmd::Modules { filter } => {
            let mods = idx.modules(filter.as_deref())?;
            if mods.is_empty() {
                bail!("no modules match");
            }
            for m in &mods {
                let _ = writeln!(p.out, "{:<60} {:>6} files", m.name, m.files);
            }
        }
        Cmd::Deps { module } => print_deps(&idx, &mut p, &module, false)?,
        Cmd::Rdeps { module } => print_deps(&idx, &mut p, &module, true)?,
        Cmd::Stats => {
            let s = idx.stats()?;
            println!("root          {}", idx.root.display());
            println!("files         {}", s.files);
            println!("declarations  {}", s.symbols);
            println!("references    {}", s.refs);
            println!("modules       {}", s.modules);
            println!("module deps   {}", s.module_deps);
        }
    }
    let _ = p.out.flush();
    Ok(())
}

fn print_deps(idx: &Index, p: &mut Printer, module: &str, reverse: bool) -> Result<()> {
    let resolved = idx.resolve_module(module)?;
    let _ = writeln!(p.out, "{}", p.paint("1", &resolved));
    let rows = if reverse { idx.rdeps(module)? } else { idx.deps(module)? };
    if rows.is_empty() {
        eprintln!("{}", if reverse { "no module depends on it" } else { "no module dependencies found" });
    }
    for (m, config) in rows {
        let _ = writeln!(p.out, "  {m:<58} {}", p.paint("2", &config));
    }
    Ok(())
}

#[cfg(test)]
#[path = "./main_test.rs"]
mod main_test;

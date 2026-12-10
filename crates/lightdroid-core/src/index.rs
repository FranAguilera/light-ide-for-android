//! Builds and incrementally updates the SQLite index for a repository.

use crate::extract::{Lang, Parsers, Symbol};
use crate::gradle;
use crate::packed;
use anyhow::{Context, Result};
use rayon::prelude::*;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

pub const SCHEMA_VERSION: &str = "4";
pub const DEFAULT_DB: &str = ".lightdroid/index.db";

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS files(
    id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, module TEXT NOT NULL,
    package TEXT NOT NULL, mtime INTEGER NOT NULL, size INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS symbols(
    id INTEGER PRIMARY KEY, file_id INTEGER NOT NULL, name TEXT NOT NULL, kind TEXT NOT NULL,
    line INTEGER NOT NULL, col INTEGER NOT NULL, container TEXT NOT NULL, signature TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS supertypes(symbol_id INTEGER NOT NULL, file_id INTEGER NOT NULL, name TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS names(id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
CREATE TABLE IF NOT EXISTS file_refs(file_id INTEGER PRIMARY KEY, data BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS name_files(name_id INTEGER PRIMARY KEY, data BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS modules(name TEXT PRIMARY KEY, dir TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS module_deps(module TEXT NOT NULL, dep TEXT NOT NULL, config TEXT NOT NULL);
";

const INDEXES: &str = "
CREATE INDEX IF NOT EXISTS symbols_name ON symbols(name);
CREATE INDEX IF NOT EXISTS symbols_file ON symbols(file_id);
CREATE INDEX IF NOT EXISTS symbols_owner ON symbols(name, container);
CREATE INDEX IF NOT EXISTS supertypes_name ON supertypes(name);
CREATE INDEX IF NOT EXISTS supertypes_file ON supertypes(file_id);
CREATE INDEX IF NOT EXISTS files_module ON files(module);
CREATE INDEX IF NOT EXISTS deps_dep ON module_deps(dep);
CREATE INDEX IF NOT EXISTS deps_module ON module_deps(module);
";

#[derive(Debug, Default)]
pub struct IndexStats {
    pub files_seen: usize,
    pub files_parsed: usize,
    pub files_removed: usize,
    pub symbols: usize,
    pub refs: usize,
    pub modules: usize,
    pub scan: Duration,
    pub parse: Duration,
    pub finish: Duration,
}

/// What the parsing threads hand to the writer for one file.
#[derive(Default)]
struct Parsed {
    package: String,
    symbols: Vec<Symbol>,
    refs: Vec<packed::Group>,
}

/// `(name_id, file_id, count)`; a count of zero takes the file off the name.
type Change = (u32, u32, u32);

/// Writes the collected changes into each name's list of files.
fn flush(conn: &Connection, changes: &mut Vec<Change>) -> Result<()> {
    if changes.is_empty() {
        return Ok(());
    }
    // Sorted by name, then file, with a removal ahead of a new count.
    changes.par_sort_unstable();
    let mut get = conn.prepare_cached("SELECT data FROM name_files WHERE name_id=?1")?;
    let mut put = conn.prepare_cached("INSERT OR REPLACE INTO name_files(name_id, data) VALUES(?1,?2)")?;
    let mut del = conn.prepare_cached("DELETE FROM name_files WHERE name_id=?1")?;
    let mut of_name: Vec<(u32, u32)> = Vec::new();
    for chunk in changes.chunk_by(|a, b| a.0 == b.0) {
        let name_id = chunk[0].0;
        let old: Option<Vec<u8>> = get.query_row([name_id], |r| r.get(0)).optional()?;
        let old = old.map(|d| packed::unpack_files(&d)).unwrap_or_default();
        of_name.clear();
        of_name.extend(chunk.iter().map(|c| (c.1, c.2)));
        let merged = packed::merge(&old, &of_name);
        if merged.is_empty() {
            del.execute([name_id])?;
        } else {
            put.execute(params![name_id, packed::pack_files(&merged)])?;
        }
    }
    changes.clear();
    Ok(())
}

struct Found {
    rel: String,
    mtime: i64,
    size: i64,
}

#[derive(Default)]
struct Scan {
    sources: Vec<Found>,
    build_files: Vec<String>,
}

fn rel_string(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    Some(rel.to_string_lossy().replace('\\', "/"))
}

fn is_build_file(name: &str) -> bool {
    name == "build.gradle" || name == "build.gradle.kts"
}

fn scan(root: &Path) -> Scan {
    let mut builder = ignore::WalkBuilder::new(root);
    builder.hidden(true).follow_links(false).filter_entry(|e| {
        let name = e.file_name().to_string_lossy();
        if !e.file_type().is_some_and(|t| t.is_dir()) {
            return true;
        }
        match name.as_ref() {
            "node_modules" => false,
            // Gradle output, when .gitignore does not already cover it.
            "build" => !e
                .path()
                .parent()
                .is_some_and(|p| p.join("build.gradle.kts").exists() || p.join("build.gradle").exists()),
            _ => true,
        }
    });
    enum Item {
        Source(Found),
        Build(String),
    }
    let (tx, rx) = crossbeam_channel::unbounded::<Item>();
    builder.build_parallel().run(|| {
        let tx = tx.clone();
        Box::new(move |entry| {
            let Ok(entry) = entry else { return ignore::WalkState::Continue };
            if !entry.file_type().is_some_and(|t| t.is_file()) {
                return ignore::WalkState::Continue;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy();
            if is_build_file(&name) {
                if let Some(rel) = rel_string(root, path) {
                    let _ = tx.send(Item::Build(rel));
                }
            } else if Lang::from_path(path).is_some() {
                if let (Some(rel), Ok(md)) = (rel_string(root, path), entry.metadata()) {
                    let mtime = md
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_nanos() as i64);
                    let _ = tx.send(Item::Source(Found { rel, mtime, size: md.len() as i64 }));
                }
            }
            ignore::WalkState::Continue
        })
    });
    drop(tx);
    let mut out = Scan::default();
    for item in rx {
        match item {
            Item::Source(f) => out.sources.push(f),
            Item::Build(b) => out.build_files.push(b),
        }
    }
    // Deterministic order regardless of walker thread timing.
    out.sources.sort_by(|a, b| a.rel.cmp(&b.rel));
    out.build_files.sort();
    out
}

fn parent_dir(rel: &str) -> &str {
    rel.rfind('/').map_or("", |i| &rel[..i])
}

fn module_for<'a>(rel: &str, module_dirs: &'a HashSet<String>) -> &'a str {
    let mut dir = parent_dir(rel);
    loop {
        if let Some(found) = module_dirs.get(dir) {
            return found;
        }
        if dir.is_empty() {
            return "";
        }
        dir = parent_dir(dir);
    }
}

pub fn open(db_path: &Path) -> Result<Connection> {
    // The index is a file in the project folder, so it is not trusted:
    // views and triggers in it may not call anything with side effects.
    let conn = Connection::open(db_path).with_context(|| format!("opening {}", db_path.display()))?;
    // Another window may be indexing the same project: wait for it.
    conn.busy_timeout(Duration::from_secs(30))?;
    conn.execute_batch(
        "PRAGMA trusted_schema=OFF; PRAGMA journal_mode=WAL; PRAGMA synchronous=OFF; PRAGMA temp_store=MEMORY; \
         PRAGMA cache_size=-200000;",
    )?;
    Ok(conn)
}

fn prepare_db(db_path: &Path) -> Result<Connection> {
    if let Some(dir) = db_path.parent() {
        std::fs::create_dir_all(dir)?;
        // The index folder ignores itself, so it never shows up as a change
        // and the project's own .gitignore stays untouched.
        let ignore = dir.join(".gitignore");
        if dir.file_name().is_some_and(|n| n == ".lightdroid") && !ignore.exists() {
            let _ = std::fs::write(ignore, "# Index of Light IDE for Android. Safe to delete.\n*\n");
        }
    }
    if db_path.exists() {
        let conn = open(db_path)?;
        let version: Option<String> =
            conn.query_row("SELECT value FROM meta WHERE key='schema'", [], |r| r.get(0)).ok();
        if version.as_deref() == Some(SCHEMA_VERSION) {
            return Ok(conn);
        }
        drop(conn);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{}", db_path.display(), suffix));
        }
    }
    let conn = open(db_path)?;
    conn.execute_batch(TABLES)?;
    conn.execute("INSERT OR REPLACE INTO meta VALUES('schema', ?1)", [SCHEMA_VERSION])?;
    Ok(conn)
}

/// Indexes `root` into `db_path`. Only files whose size or modification time
/// changed since the last run are parsed again.
pub fn index(root: &Path, db_path: &Path, mut progress: impl FnMut(usize, usize)) -> Result<IndexStats> {
    let root = root.canonicalize().with_context(|| format!("no such directory: {}", root.display()))?;
    let mut stats = IndexStats::default();

    let t = Instant::now();
    let found = scan(&root);
    stats.scan = t.elapsed();
    stats.files_seen = found.sources.len();

    let module_dirs: HashSet<String> = found.build_files.iter().map(|b| parent_dir(b).to_string()).collect();
    stats.modules = module_dirs.len();

    let conn = prepare_db(db_path)?;
    conn.execute("INSERT OR REPLACE INTO meta VALUES('root', ?1)", [root.to_string_lossy().as_ref()])?;

    // What the index already has.
    let mut known: HashMap<String, (i64, i64, i64, String)> = HashMap::new();
    {
        let mut stmt = conn.prepare("SELECT path, id, mtime, size, module FROM files")?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get::<_, String>(4)?)))
        })?;
        for row in rows {
            let (path, v) = row?;
            known.insert(path, v);
        }
    }
    let fresh = known.is_empty();

    let mut to_parse: Vec<(&Found, String)> = Vec::new();
    let mut stale_ids: Vec<i64> = Vec::new();
    let mut moved: Vec<(i64, String)> = Vec::new();
    for f in &found.sources {
        let module = gradle::module_name(module_for(&f.rel, &module_dirs));
        match known.remove(&f.rel) {
            Some((id, mtime, size, old_module)) => {
                if mtime != f.mtime || size != f.size {
                    stale_ids.push(id);
                    to_parse.push((f, module));
                } else if old_module != module {
                    moved.push((id, module));
                }
            }
            None => to_parse.push((f, module)),
        }
    }
    stats.files_removed = known.len();
    stale_ids.extend(known.values().map(|v| v.0));

    conn.execute_batch("BEGIN")?;
    let mut changes: Vec<Change> = Vec::new();
    {
        // A file's record says which names listed it.
        let mut old = conn.prepare("SELECT data FROM file_refs WHERE file_id=?1")?;
        for id in &stale_ids {
            let record: Option<Vec<u8>> = old.query_row([id], |r| r.get(0)).optional()?;
            if let Some(record) = record {
                changes.extend(packed::groups(&record).map(|(name_id, _)| (name_id, *id as u32, 0)));
            }
        }
        let mut del = [
            conn.prepare("DELETE FROM file_refs WHERE file_id=?1")?,
            conn.prepare("DELETE FROM supertypes WHERE file_id=?1")?,
            conn.prepare("DELETE FROM symbols WHERE file_id=?1")?,
            conn.prepare("DELETE FROM files WHERE id=?1")?,
        ];
        for id in &stale_ids {
            for stmt in del.iter_mut() {
                stmt.execute([id])?;
            }
        }
        let mut mv = conn.prepare("UPDATE files SET module=?2 WHERE id=?1")?;
        for (id, module) in &moved {
            mv.execute(params![id, module])?;
        }
    }

    // Parse on all cores, write on this thread.
    let t = Instant::now();
    let total = to_parse.len();
    stats.files_parsed = total;
    let (tx, rx) = crossbeam_channel::bounded::<(usize, Parsed)>(1024);
    let write_result: Result<()> = std::thread::scope(|scope| {
        let to_parse = &to_parse;
        let root = &root;
        scope.spawn(move || {
            to_parse.par_iter().enumerate().for_each_init(Parsers::new, |parsers, (i, (f, _))| {
                let path: PathBuf = root.join(&f.rel);
                let idx = match (Lang::from_path(&path), std::fs::read(&path)) {
                    (Some(lang), Ok(src)) => {
                        let idx = parsers.extract(lang, &src);
                        Parsed { refs: packed::group(&idx.refs), package: idx.package, symbols: idx.symbols }
                    }
                    _ => Parsed::default(),
                };
                let _ = tx.send((i, idx));
            });
        });

        let mut ins_file =
            conn.prepare("INSERT INTO files(path, module, package, mtime, size) VALUES(?1,?2,?3,?4,?5)")?;
        let mut ins_sym = conn.prepare(
            "INSERT INTO symbols(file_id, name, kind, line, col, container, signature) VALUES(?1,?2,?3,?4,?5,?6,?7)",
        )?;
        let mut ins_super = conn.prepare("INSERT INTO supertypes(symbol_id, file_id, name) VALUES(?1,?2,?3)")?;
        // Each name is stored once and usages hold its number.
        let mut name_ids: HashMap<String, u32> = HashMap::new();
        {
            let mut known = conn.prepare("SELECT name, id FROM names")?;
            let rows = known.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?)))?;
            for row in rows {
                let (name, id) = row?;
                name_ids.insert(name, id);
            }
        }
        let mut ins_name = conn.prepare("INSERT INTO names(name) VALUES(?1)")?;
        let mut ins_refs = conn.prepare("INSERT INTO file_refs(file_id, data) VALUES(?1,?2)")?;
        let mut record: Vec<u8> = Vec::new();
        let mut done = 0usize;
        for (i, idx) in rx {
            let (f, module) = &to_parse[i];
            ins_file.execute(params![f.rel, module, idx.package, f.mtime, f.size])?;
            let file_id = conn.last_insert_rowid();
            for s in &idx.symbols {
                ins_sym.execute(params![file_id, s.name, s.kind, s.line, s.col, s.container, s.signature])?;
                if !s.supers.is_empty() {
                    let sym_id = conn.last_insert_rowid();
                    for sup in &s.supers {
                        ins_super.execute(params![sym_id, file_id, sup])?;
                    }
                }
            }
            record.clear();
            for g in idx.refs {
                let name_id = match name_ids.get(&g.name) {
                    Some(id) => *id,
                    None => {
                        ins_name.execute([&g.name])?;
                        let id = conn.last_insert_rowid() as u32;
                        name_ids.insert(g.name, id);
                        id
                    }
                };
                packed::push_group(&mut record, name_id, &g.body);
                changes.push((name_id, file_id as u32, g.count));
                stats.refs += g.count as usize;
            }
            if !record.is_empty() {
                ins_refs.execute(params![file_id, record])?;
            }
            stats.symbols += idx.symbols.len();
            // Bounds memory on a huge first run.
            if changes.len() >= 4_000_000 {
                flush(&conn, &mut changes)?;
            }
            done += 1;
            // Committing as it goes keeps the journal small on a huge first run.
            if done.is_multiple_of(2000) {
                conn.execute_batch("COMMIT; BEGIN")?;
            }
            if done.is_multiple_of(500) || done == total {
                progress(done, total);
            }
        }
        flush(&conn, &mut changes)
    });
    write_result?;
    stats.parse = t.elapsed();

    // Modules and their dependencies are cheap: rebuild them every time.
    let t = Instant::now();
    conn.execute_batch("DELETE FROM modules; DELETE FROM module_deps;")?;
    {
        let names: Vec<(String, &String)> = module_dirs.iter().map(|d| (gradle::module_name(d), d)).collect();
        let resolver = gradle::Resolver::new(names.iter().map(|n| n.0.as_str()));
        let mut ins_mod = conn.prepare("INSERT OR IGNORE INTO modules(name, dir) VALUES(?1,?2)")?;
        for (name, dir) in &names {
            ins_mod.execute(params![name, dir])?;
        }
        let mut ins_dep = conn.prepare("INSERT INTO module_deps(module, dep, config) VALUES(?1,?2,?3)")?;
        let parsed: Vec<(String, Vec<gradle::RawDep>)> = found
            .build_files
            .par_iter()
            .map(|b| {
                let text = std::fs::read_to_string(root.join(b)).unwrap_or_default();
                (gradle::module_name(parent_dir(b)), gradle::parse_deps(&text))
            })
            .collect();
        for (module, deps) in parsed {
            let mut seen = HashSet::new();
            for d in deps {
                let dep = resolver.resolve(&module, &d.target);
                if dep != module && seen.insert((dep.clone(), d.config.clone())) {
                    ins_dep.execute(params![module, dep, d.config])?;
                }
            }
        }
    }
    conn.execute_batch("COMMIT")?;
    if fresh || total > 0 {
        conn.execute_batch(INDEXES)?;
        conn.execute_batch("PRAGMA optimize;")?;
    }
    stats.finish = t.elapsed();
    Ok(stats)
}

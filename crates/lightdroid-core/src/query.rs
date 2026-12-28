//! Read-side queries over the index.

use crate::extract::RefKind;
use crate::packed;
use anyhow::{bail, Context, Result};
use rusqlite::OptionalExtension;
use rusqlite::{params_from_iter, types::Value, Connection, Row};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct SymbolHit {
    pub path: String,
    pub module: String,
    pub package: String,
    pub name: String,
    pub kind: String,
    pub line: u32,
    pub col: u32,
    pub container: String,
    pub signature: String,
}

impl SymbolHit {
    pub fn qualified(&self) -> String {
        if self.container.is_empty() {
            self.name.clone()
        } else {
            format!("{}.{}", self.container, self.name)
        }
    }
}

#[derive(Debug, Clone)]
pub struct RefHit {
    pub path: String,
    pub module: String,
    pub kind: RefKind,
    pub line: u32,
    pub col: u32,
}

#[derive(Debug, Clone)]
pub struct ModuleInfo {
    pub name: String,
    pub dir: String,
    pub files: u64,
}

#[derive(Debug, Default)]
pub struct Stats {
    pub files: u64,
    pub symbols: u64,
    pub refs: u64,
    pub modules: u64,
    pub module_deps: u64,
}

/// `(file_id, usages in that file)`, in file order.
type FileCounts = Vec<(u32, u32)>;

pub struct Index {
    conn: Connection,
    pub root: PathBuf,
}

const SYMBOL_COLS: &str = "f.path, f.module, f.package, s.name, s.kind, s.line, s.col, s.container, s.signature";

fn symbol_hit(r: &Row) -> rusqlite::Result<SymbolHit> {
    Ok(SymbolHit {
        path: r.get(0)?,
        module: r.get(1)?,
        package: r.get(2)?,
        name: r.get(3)?,
        kind: r.get(4)?,
        line: r.get(5)?,
        col: r.get(6)?,
        container: r.get(7)?,
        signature: r.get(8)?,
    })
}

/// `core:network` and `:core:network` both mean `:core:network`.
pub fn normalize_module(m: &str) -> String {
    let m = m.trim().replace('/', ":");
    let m = m.trim_end_matches(':');
    if m.starts_with(':') {
        m.to_string()
    } else {
        format!(":{m}")
    }
}

fn like_pattern(glob: &str) -> String {
    let mut out = String::new();
    for c in glob.chars() {
        match c {
            '*' => out.push('%'),
            '%' | '_' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

impl Index {
    pub fn open(db_path: &Path) -> Result<Index> {
        if !db_path.exists() {
            bail!("no index at {} (run `lightdroid index` in the repository first)", db_path.display());
        }
        let conn = Connection::open_with_flags(db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .with_context(|| format!("opening {}", db_path.display()))?;
        // Read-only, and nothing stored in the file is trusted to run.
        conn.execute_batch("PRAGMA trusted_schema=OFF;")?;
        let root: String = conn
            .query_row("SELECT value FROM meta WHERE key='root'", [], |r| r.get(0))
            .context("index is incomplete; run `lightdroid index` again")?;
        Ok(Index { conn, root: PathBuf::from(root) })
    }

    /// Whether this is the index of `root`, made by this version: one from
    /// before is about to be built anew.
    pub fn is_current(&self, root: &Path) -> bool {
        let schema = self.conn.query_row("SELECT value FROM meta WHERE key='schema'", [], |r| r.get::<_, String>(0));
        self.root == root && schema.is_ok_and(|v| v == crate::index::SCHEMA_VERSION)
    }

    /// Turns what the user typed into an indexed module name: an exact name,
    /// or the only module whose name ends with it (`pay-impl` for
    /// `:feature:pay:pay-impl`).
    pub fn resolve_module(&self, module: &str) -> Result<String> {
        let m = normalize_module(module);
        let exact: i64 = self.conn.query_row(
            "SELECT (SELECT COUNT(*) FROM modules WHERE name = ?1 OR name LIKE ?2 ESCAPE '\\') + \
                    (SELECT COUNT(*) FROM module_deps WHERE dep = ?1)",
            [m.clone(), format!("{}:%", like_pattern(&m))],
            |r| r.get(0),
        )?;
        if exact > 0 {
            return Ok(m);
        }
        let mut stmt = self.conn.prepare("SELECT name FROM modules WHERE name LIKE ? ESCAPE '\\' ORDER BY name")?;
        let found: Vec<String> =
            stmt.query_map([format!("%{}", like_pattern(&m))], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        match found.len() {
            0 => bail!("no module `{module}` (see `lightdroid modules`)"),
            1 => Ok(found.into_iter().next().unwrap()),
            _ => bail!("`{module}` matches several modules:\n  {}", found.join("\n  ")),
        }
    }

    fn module_filter(&self, module: Option<&str>) -> Result<Option<String>> {
        module.map(|m| self.resolve_module(m)).transpose()
    }

    fn symbols(&self, where_sql: &str, args: Vec<Value>, limit: usize) -> Result<Vec<SymbolHit>> {
        let sql = format!(
            "SELECT {SYMBOL_COLS} FROM symbols s JOIN files f ON f.id = s.file_id \
             WHERE {where_sql} ORDER BY f.path, s.line LIMIT {limit}"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(args), symbol_hit)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Declarations by name. `*` is a wildcard; `Owner.member` narrows by the
    /// enclosing type.
    pub fn defs(
        &self,
        pattern: &str,
        kind: Option<&str>,
        module: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SymbolHit>> {
        let (owner, name) = match pattern.rsplit_once('.') {
            Some((o, n)) if !o.is_empty() && !n.is_empty() => (Some(o), n),
            _ => (None, pattern),
        };
        let mut clauses = Vec::new();
        let mut args = Vec::new();
        if name.contains('*') {
            // Matched on the name index alone, which is a fraction of the
            // table: on a very large repository, filtering the joined rows
            // took seconds when few names matched. With no other filter the
            // scan also stops once it has enough names, for patterns that
            // match a large share of the repository.
            let enough = if owner.is_none() && kind.is_none() && module.is_none() {
                format!(" LIMIT {limit}")
            } else {
                String::new()
            };
            clauses.push(format!(
                "s.id IN (SELECT id FROM symbols INDEXED BY symbols_name WHERE name LIKE ? ESCAPE '\\'{enough})"
            ));
            args.push(Value::Text(like_pattern(name)));
        } else if owner.is_none() && kind.is_none() && module.is_none() {
            // A name declared in a large share of the classes (`update`,
            // `invoke`): stop at enough of them, as above, so that they are
            // not all fetched and sorted to show the first few.
            clauses
                .push(format!("s.id IN (SELECT id FROM symbols INDEXED BY symbols_name WHERE name = ? LIMIT {limit})"));
            args.push(Value::Text(name.to_string()));
        } else {
            clauses.push("s.name = ?".to_string());
            args.push(Value::Text(name.to_string()));
        }
        if let Some(owner) = owner {
            clauses.push("(s.container = ? OR s.container LIKE ? ESCAPE '\\')".to_string());
            args.push(Value::Text(owner.to_string()));
            args.push(Value::Text(format!("%.{}", like_pattern(owner))));
        }
        if let Some(kind) = kind {
            clauses.push("s.kind = ?".to_string());
            args.push(Value::Text(kind.to_string()));
        }
        push_module(&mut clauses, &mut args, self.module_filter(module)?.as_deref());
        self.symbols(&clauses.join(" AND "), args, limit)
    }

    /// Declarations whose name has the letters of `letters` in that order, in
    /// either case, and that `rank` gives a place: the lowest come first.
    pub fn defs_spelled(
        &self,
        letters: &str,
        rank: impl Fn(&str) -> Option<u8>,
        limit: usize,
    ) -> Result<Vec<SymbolHit>> {
        if letters.is_empty() {
            return Ok(Vec::new());
        }
        let pattern: String = "*".chars().chain(letters.chars().flat_map(|c| [c, '*'])).collect();
        // Read from the name index alone, never the table.
        let sql = "SELECT DISTINCT name FROM symbols INDEXED BY symbols_name WHERE name LIKE ?1 ESCAPE '\\'";
        let mut stmt = self.conn.prepare(sql)?;
        let mut names = Vec::new();
        for name in stmt.query_map([&like_pattern(&pattern)], |r| r.get::<_, String>(0))? {
            let name = name?;
            if let Some(rank) = rank(&name) {
                names.push((rank, name.len(), name));
            }
        }
        names.sort();
        let mut names: Vec<String> = names.into_iter().map(|(_, _, name)| name).collect();
        names.truncate(limit.min(400));
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let marks = vec!["?"; names.len()].join(",");
        self.symbols(&format!("s.name IN ({marks})"), names.into_iter().map(Value::Text).collect(), limit)
    }

    /// Top-level declarations whose name starts with `prefix`, whichever
    /// case its first letter is in, in name order: what can be written at
    /// that point of a file and imported, in files with one of the
    /// `extensions`. Members and nested types are left out, as they are
    /// reached through their owner.
    pub fn names_starting(&self, prefix: &str, extensions: &[&str], limit: usize) -> Result<Vec<SymbolHit>> {
        let Some(first) = prefix.chars().next() else { return Ok(Vec::new()) };
        let rest = &prefix[first.len_utf8()..];
        let mut spellings: Vec<String> =
            [first.to_uppercase().to_string(), first.to_lowercase().to_string()].map(|f| f + rest).into();
        spellings.dedup();
        // A range of the name index, read in order, so that a prefix a large
        // share of the names have stops at enough of them.
        // Only letters: they go into the query as they are.
        let files: Vec<String> = extensions
            .iter()
            .filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()))
            .map(|e| format!("f.path LIKE '%.{e}'"))
            .collect();
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let files = format!("({})", files.join(" OR "));
        let sql = format!(
            "SELECT {SYMBOL_COLS} FROM symbols s INDEXED BY symbols_owner JOIN files f ON f.id = s.file_id \
             WHERE s.name >= ?1 AND s.name < ?2 AND s.container = '' \
             AND {files} ORDER BY s.name LIMIT {limit}"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut hits = Vec::new();
        for from in spellings {
            // Past every name that starts with it.
            let to = format!("{from}{}", char::MAX);
            let rows = stmt.query_map([&from, &to], symbol_hit)?;
            hits.extend(rows.collect::<rusqlite::Result<Vec<_>>>()?);
        }
        Ok(hits)
    }

    /// The classes, interfaces and the like called `name` whose package and
    /// the types around them make up `around`, as `a.b` or `a.b.Outer`.
    pub fn types_in(&self, around: &str, name: &str) -> Result<Vec<SymbolHit>> {
        let full = "CASE WHEN s.container = '' THEN f.package WHEN f.package = '' THEN s.container \
                    ELSE f.package || '.' || s.container END";
        let kinds = "'class', 'interface', 'enum', 'object', 'companion object', 'annotation', 'record'";
        self.symbols(
            &format!("s.name = ? AND s.kind IN ({kinds}) AND {full} = ?"),
            vec![Value::Text(name.to_string()), Value::Text(around.to_string())],
            20,
        )
    }

    /// Types that name `name` as a direct supertype.
    pub fn impls(&self, name: &str, module: Option<&str>) -> Result<Vec<SymbolHit>> {
        let mut clauses = vec!["s.id IN (SELECT symbol_id FROM supertypes WHERE name = ?)".to_string()];
        let mut args = vec![Value::Text(name.to_string())];
        push_module(&mut clauses, &mut args, self.module_filter(module)?.as_deref());
        self.symbols(&clauses.join(" AND "), args, 100_000)
    }

    /// Every direct and indirect subtype, with its depth below `name`.
    pub fn impls_transitive(&self, name: &str, module: Option<&str>) -> Result<Vec<(usize, SymbolHit)>> {
        let mut out = Vec::new();
        let mut seen: HashSet<String> = HashSet::from([name.to_string()]);
        let module = self.module_filter(module)?;
        self.descend(name, 0, module.as_deref(), &mut seen, &mut out)?;
        Ok(out)
    }

    fn descend(
        &self,
        name: &str,
        depth: usize,
        module: Option<&str>,
        seen: &mut HashSet<String>,
        out: &mut Vec<(usize, SymbolHit)>,
    ) -> Result<()> {
        // The module filter applies to what is reported, not to the walk.
        for hit in self.impls(name, None)? {
            let shown = module.is_none_or(|m| hit.module == m || hit.module.starts_with(&format!("{m}:")));
            let child = hit.name.clone();
            if shown {
                out.push((depth, hit));
            }
            if child != crate::extract::ANONYMOUS && depth < 64 && seen.insert(child.clone()) {
                self.descend(&child, depth + 1, module, seen, out)?;
            }
        }
        Ok(())
    }

    /// Direct supertypes of every type called `name`.
    pub fn supers(&self, name: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT st.name FROM supertypes st JOIN symbols s ON s.id = st.symbol_id \
             WHERE s.name = ? ORDER BY st.name",
        )?;
        let rows = stmt.query_map([name], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn name_id(&self, name: &str) -> Result<Option<u32>> {
        Ok(self.conn.query_row("SELECT id FROM names WHERE name = ?1", [name], |r| r.get(0)).optional()?)
    }

    /// The files that mention a name, with how often, in file order.
    fn files_of(&self, name: &str) -> Result<Option<(u32, FileCounts)>> {
        let Some(id) = self.name_id(name)? else { return Ok(None) };
        let data: Option<Vec<u8>> =
            self.conn.query_row("SELECT data FROM name_files WHERE name_id = ?1", [id], |r| r.get(0)).optional()?;
        Ok(Some((id, data.map(|d| packed::unpack_files(&d)).unwrap_or_default())))
    }

    /// Reads the usages of `name_id` in each of `files`. `each` returns false
    /// to stop early.
    fn usages_in(
        &self,
        name_id: u32,
        files: impl Iterator<Item = u32>,
        mut each: impl FnMut(&str, &str, RefKind, u32, u32) -> bool,
    ) -> Result<()> {
        let mut stmt = self.conn.prepare(
            "SELECT f.path, f.module, r.data FROM file_refs r JOIN files f ON f.id = r.file_id WHERE r.file_id = ?1",
        )?;
        for file in files {
            let row: Option<(String, String, Vec<u8>)> =
                stmt.query_row([file], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
            let Some((path, module, record)) = row else { continue };
            for (_, body) in packed::groups(&record).filter(|g| g.0 == name_id) {
                for (kind, line, col) in packed::usages(body) {
                    if !each(&path, &module, kind, line, col) {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }

    /// References by simple name. Returns the hits and the untruncated count.
    pub fn refs(
        &self,
        name: &str,
        kind: Option<RefKind>,
        module: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<RefHit>, u64)> {
        // Names are stored once; an unknown name has no references.
        let Some((name_id, mut files)) = self.files_of(name)? else { return Ok((Vec::new(), 0)) };
        if let Some(module) = self.module_filter(module)? {
            let (mut clauses, mut args) = (Vec::new(), Vec::new());
            push_module(&mut clauses, &mut args, Some(&module));
            let mut stmt = self.conn.prepare(&format!("SELECT f.id FROM files f WHERE {}", clauses[0]))?;
            let inside: HashSet<u32> =
                stmt.query_map(params_from_iter(args), |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            files.retain(|f| inside.contains(&f.0));
        }
        // A name such as `update` can have millions of references. Each name
        // keeps a count per file, so the total is a sum and only enough files
        // to fill `limit` are read. Filtering by kind has to read them all.
        let mut hits: Vec<RefHit> = Vec::new();
        let mut total: u64 = 0;
        if kind.is_none() {
            total = files.iter().map(|f| u64::from(f.1)).sum();
        }
        self.usages_in(name_id, files.iter().map(|f| f.0), |path, module, k, line, col| {
            if kind.is_some_and(|want| want != k) {
                return true;
            }
            if kind.is_some() {
                total += 1;
            }
            if hits.len() < limit {
                hits.push(RefHit { path: path.to_string(), module: module.to_string(), kind: k, line, col });
            }
            kind.is_some() || hits.len() < limit
        })?;
        hits.sort_by(|a, b| (&a.path, a.line, a.col).cmp(&(&b.path, b.line, b.col)));
        Ok((hits, total))
    }

    /// References to `name` in files that also mention one of `owners` (by
    /// declaring it or referring to it): the candidates for uses of a member
    /// of those types.
    pub fn refs_near(&self, name: &str, owners: &[String], limit: usize) -> Result<Vec<RefHit>> {
        if owners.is_empty() {
            return Ok(Vec::new());
        }
        let Some((name_id, files)) = self.files_of(name)? else { return Ok(Vec::new()) };
        let mut near: HashSet<u32> = HashSet::new();
        for owner in owners {
            if let Some((_, mentions)) = self.files_of(owner)? {
                near.extend(mentions.iter().map(|f| f.0));
            }
        }
        let marks = vec!["?"; owners.len()].join(",");
        let mut stmt = self.conn.prepare(&format!("SELECT DISTINCT file_id FROM symbols WHERE name IN ({marks})"))?;
        for id in stmt.query_map(params_from_iter(owners.iter()), |r| r.get::<_, u32>(0))? {
            near.insert(id?);
        }
        let mut hits: Vec<RefHit> = Vec::new();
        let files = files.iter().map(|f| f.0).filter(|f| near.contains(f));
        self.usages_in(name_id, files, |path, module, kind, line, col| {
            hits.push(RefHit { path: path.to_string(), module: module.to_string(), kind, line, col });
            true
        })?;
        hits.sort_by(|a, b| (&a.path, a.line, a.col).cmp(&(&b.path, b.line, b.col)));
        hits.truncate(limit);
        Ok(hits)
    }

    /// `name`, everything it extends or implements, and everything that
    /// extends or implements it: the types a member of `name` can be reached
    /// through.
    pub fn family(&self, name: &str) -> Result<Vec<String>> {
        let mut out = vec![name.to_string()];
        let mut seen: HashSet<String> = HashSet::from([name.to_string()]);
        let mut level = vec![name.to_string()];
        for _ in 0..8 {
            let mut above = Vec::new();
            for n in &level {
                for sup in self.supers(n)? {
                    if seen.insert(sup.clone()) {
                        above.push(sup);
                    }
                }
            }
            if above.is_empty() {
                break;
            }
            out.extend(above.iter().cloned());
            level = above;
        }
        for (_, hit) in self.impls_transitive(name, None)? {
            if hit.name != crate::extract::ANONYMOUS && seen.insert(hit.name.clone()) {
                out.push(hit.name);
            }
        }
        Ok(out)
    }

    /// Indexed files whose file name contains `text` (case-insensitive),
    /// shortest names first.
    pub fn files(&self, text: &str, limit: usize) -> Result<Vec<String>> {
        let mut stmt =
            self.conn.prepare("SELECT path FROM files WHERE path LIKE ? ESCAPE '\\' ORDER BY length(path)")?;
        let needle = text.to_lowercase();
        let rows = stmt.query_map([format!("%{}%", like_pattern(text))], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for path in rows {
            let path = path?;
            let name = path.rsplit('/').next().unwrap_or(&path).to_lowercase();
            if name.contains(&needle) {
                out.push(path);
                if out.len() >= limit {
                    break;
                }
            }
        }
        Ok(out)
    }

    /// Declarations in one file, in source order. `rel_path` is relative to the root.
    pub fn outline(&self, rel_path: &str) -> Result<Vec<SymbolHit>> {
        self.symbols("f.path = ?", vec![Value::Text(rel_path.to_string())], 100_000)
    }

    pub fn modules(&self, filter: Option<&str>) -> Result<Vec<ModuleInfo>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.name, m.dir, (SELECT COUNT(*) FROM files f WHERE f.module = m.name) \
             FROM modules m WHERE m.name LIKE ? ESCAPE '\\' ORDER BY m.name",
        )?;
        let pattern = format!("%{}%", like_pattern(filter.unwrap_or("")));
        let rows = stmt.query_map([pattern], |r| {
            Ok(ModuleInfo { name: r.get(0)?, dir: r.get(1)?, files: r.get::<_, i64>(2)? as u64 })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Modules that `module` depends on, as `(module, configuration)`.
    pub fn deps(&self, module: &str) -> Result<Vec<(String, String)>> {
        self.dep_query("SELECT dep, config FROM module_deps WHERE module = ? ORDER BY dep, config", module)
    }

    /// Modules that depend on `module`, as `(module, configuration)`.
    pub fn rdeps(&self, module: &str) -> Result<Vec<(String, String)>> {
        self.dep_query("SELECT module, config FROM module_deps WHERE dep = ? ORDER BY module, config", module)
    }

    fn dep_query(&self, sql: &str, module: &str) -> Result<Vec<(String, String)>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([self.resolve_module(module)?], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn stats(&self) -> Result<Stats> {
        let count = |table: &str| -> Result<u64> {
            Ok(self.conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get::<_, i64>(0))? as u64)
        };
        let mut refs = 0u64;
        let mut stmt = self.conn.prepare("SELECT data FROM name_files")?;
        for data in stmt.query_map([], |r| r.get::<_, Vec<u8>>(0))? {
            refs += packed::unpack_files(&data?).iter().map(|f| u64::from(f.1)).sum::<u64>();
        }
        Ok(Stats {
            files: count("files")?,
            symbols: count("symbols")?,
            refs,
            modules: count("modules")?,
            module_deps: count("module_deps")?,
        })
    }
}

fn push_module(clauses: &mut Vec<String>, args: &mut Vec<Value>, module: Option<&str>) {
    if let Some(m) = module {
        let m = m.to_string();
        clauses.push("(f.module = ? OR f.module LIKE ? ESCAPE '\\')".to_string());
        args.push(Value::Text(m.clone()));
        args.push(Value::Text(format!("{}:%", like_pattern(&m))));
    }
}

#[cfg(test)]
#[path = "./query_test.rs"]
mod query_test;

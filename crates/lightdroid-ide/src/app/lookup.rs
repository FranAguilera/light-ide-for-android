//! Finding where a name is declared and used, using the index.

use super::*;

/// Languages that refer to each other's declarations by name (Kotlin and Java, for example). `None`
/// for other files.
pub(super) fn language_group(rel: &str) -> Option<u8> {
    if bazel::is_bazel(rel) {
        return Some(3);
    }
    match Path::new(rel).extension()?.to_str()? {
        "kt" | "kts" | "java" | "gradle" | "xml" => Some(0),
        "swift" | "m" | "mm" | "h" => Some(1),
        "rs" => Some(2),
        "dart" => Some(4),
        _ => None,
    }
}

/// Resolves a Bazel label at `line` of `rel`. Returns `None` to fall back to the lookup by name.
pub(super) fn resolve_label(
    index: &Index,
    root: &Path,
    nav: &Nav,
    (rel, line): (&str, u32),
    place: bazel::Place,
    text_of: &mut dyn FnMut(&str) -> String,
) -> Option<NavOutcome> {
    let (dir, name) = match place {
        bazel::Place::File(file) => return matches!(nav, Nav::Definition(_)).then_some(NavOutcome::Jump(file, (1, 1))),
        bazel::Place::Elsewhere(repo) => {
            let note = format!("It is in the repository @{repo}, which is not part of this project.");
            return matches!(nav, Nav::Definition(_)).then_some(NavOutcome::Note(note));
        }
        bazel::Place::Target { dir, name } => (dir, name),
    };
    let decl = bazel::target(index, root, &dir, &name);
    let on_decl = decl.as_ref().is_some_and(|d| d.path == rel && d.line == line);
    match nav {
        Nav::Definition(_) if !on_decl => {
            return Some(match decl {
                Some(d) => NavOutcome::Jump(d.path, (d.line, d.col)),
                None => {
                    let package = if dir.is_empty() { "the top folder" } else { &dir };
                    NavOutcome::Note(format!(
                        "No target called {name} is written out in the BUILD file of {package}: a macro may create it."
                    ))
                }
            });
        }
        Nav::Definition(_) | Nav::Usages(_) | Nav::Rename(_) => {}
        _ => return None,
    }
    if let Nav::Rename(asked) = nav {
        if *asked != name {
            let note = format!("{asked} is a part of the target name {name}, which cannot be renamed from here.");
            return Some(NavOutcome::Rename { rows: Vec::new(), note });
        }
    }
    let mut rows = Vec::new();
    for h in index.refs(&name, None, None, 20_000).map(|(hits, _)| hits).unwrap_or_default() {
        if !bazel::is_bazel(&h.path) {
            continue;
        }
        let text = text_of(&h.path);
        if bazel::names(root, &h.path, &text, (h.line, h.col), &dir, &name) {
            let written = text.lines().nth(h.line.saturating_sub(1) as usize).unwrap_or_default();
            // `//app/lib` is short for `//app/lib:lib`. There the name is the folder's, and
            // renaming it would point at another package.
            let whole = written.get(..h.col.saturating_sub(1) as usize).is_some_and(|before| before.ends_with(':'));
            let text = written.trim().to_string();
            rows.push((FindRow { tag: "label".to_string(), text, rel: h.path, line: h.line, col: h.col }, whole));
        }
    }
    if let Nav::Rename(_) = nav {
        let short = rows.iter().filter(|(_, whole)| !whole).count();
        let known = decl.is_some();
        for (_, ticked) in &mut rows {
            *ticked &= known;
        }
        if let Some(d) = decl {
            let found =
                FindRow { tag: "declaration".to_string(), text: d.signature, rel: d.path, line: d.line, col: d.col };
            rows.insert(0, (found, true));
        }
        let note = if !known {
            format!("No target called {name} is written out in its BUILD file, so nothing is ticked.")
        } else if short > 0 {
            "Unticked labels are short for a package of the same name: write them out with a colon first.".to_string()
        } else {
            String::new()
        };
        return Some(NavOutcome::Rename { rows, note });
    }
    let rows: Vec<FindRow> = rows.into_iter().map(|(row, _)| row).collect();
    Some(NavOutcome::List { title: format!("Usages of //{dir}:{name} — {} found", rows.len()), rows })
}

pub(super) fn with_note(mut note: String, more: String) -> String {
    if !note.is_empty() && !more.is_empty() {
        note.push(' ');
    }
    note + &more
}

/// What a rename of `decls` doesn't change and may need fixing by hand.
pub(super) fn elsewhere_note(
    index: &Index,
    name: &str,
    decls: &[&SymbolHit],
    family: &[String],
    beyond: u64,
) -> String {
    let mut note = String::new();
    if beyond > 0 {
        let uses = if beyond == 1 { "use of the name is" } else { "uses of the name are" };
        note = format!("{beyond} more {uses} in files that don't mention the class, and not listed.");
    }
    // Java calls a Kotlin property through its getter.
    let property = decls.iter().any(|d| d.kind == "property" && d.path.ends_with(".kt"));
    let mut letters = name.chars();
    if let (true, Some(first)) = (property, letters.next()) {
        let rest = first.to_uppercase().to_string() + letters.as_str();
        let of = |name: String| {
            let hits = index.refs_near(&name, family, 2000).unwrap_or_default();
            hits.iter().filter(|h| h.path.ends_with(".java")).count()
        };
        let calls = of(format!("get{rest}")) + of(format!("set{rest}"));
        if calls > 0 {
            note = with_note(note, format!("Java code near it calls get{rest} or set{rest} ({calls} times): change those by hand if they are its own."));
        }
    }
    note
}

pub(super) fn local_outcome(
    index: &Index,
    nav: &Nav,
    source: &uses::Source,
    same: &[std::ops::Range<usize>],
    local: highlight::Local,
    text_of: &mut dyn FnMut(&str) -> String,
) -> NavOutcome {
    let name = nav.name();
    let mut lines: HashMap<String, uses::Source> = HashMap::new();
    let mut rows: Vec<(FindRow, bool)> = Vec::new();
    for (i, (rel, line, col, sure)) in uses::of_local(index, source, (same, local), text_of).into_iter().enumerate() {
        let is_declaration = same.get(i).is_some_and(|at| at.start == local.at);
        if is_declaration && !matches!(nav, Nav::Rename(_)) {
            continue;
        }
        let tag = match (is_declaration, sure, i < same.len()) {
            (true, ..) => "declaration",
            (_, false, _) => "maybe",
            (_, _, true) => "read",
            _ => "argument",
        };
        let file = lines.entry(rel.clone()).or_insert_with(|| uses::Source::new(&rel, text_of(&rel)));
        let text = file.line(line).trim().to_string();
        rows.push((FindRow { tag: tag.to_string(), text, rel, line, col }, sure));
    }
    if let Nav::Rename(_) = nav {
        rows.sort_by(|(a, _), (b, _)| (&a.rel, a.line, a.col).cmp(&(&b.rel, b.line, b.col)));
        let note = match rows.iter().any(|(_, sure)| !sure) {
            true => "Unticked places name a parameter of another function by the same name, perhaps.".to_string(),
            false => String::new(),
        };
        return NavOutcome::Rename { rows, note };
    }
    let rows: Vec<FindRow> = rows.into_iter().map(|(row, _)| row).collect();
    NavOutcome::List { title: format!("Usages of {name} — {} found", rows.len()), rows }
}

/// Runs a navigation lookup on a background thread. For a member, the class it
/// belongs to is worked out from the text (see `scope`), so `floor.update()`
/// finds `NoiseFloor.update` and not every `update` in the project. `texts`
/// holds the open files with unsaved edits, and `here` is where the lookup was
/// asked, if it was asked on this name.
pub(super) fn resolve_nav(
    index: &Index,
    root: &Path,
    nav: &Nav,
    here: Option<(String, u32, u32)>,
    mut texts: HashMap<String, String>,
) -> NavOutcome {
    let name = nav.name().to_string();
    let mut text_of = |rel: &str| -> String {
        texts
            .entry(rel.to_string())
            .or_insert_with(|| {
                if in_project(rel) {
                    std::fs::read_to_string(root.join(rel)).unwrap_or_default()
                } else {
                    String::new()
                }
            })
            .clone()
    };
    let line_of = |text: &str, line: u32| -> String {
        text.lines().nth(line.saturating_sub(1) as usize).unwrap_or_default().to_string()
    };
    // A label or target in a Bazel file names its package, so follow it exactly instead of by name.
    if let Some((rel, line, col)) = here.as_ref().filter(|(rel, ..)| bazel::is_bazel(rel)) {
        let text = text_of(rel);
        let at = char_index(&text, *line, *col);
        let at = text.char_indices().nth(at).map_or(text.len(), |(i, _)| i);
        if let Some(place) = bazel::place_at(index, root, rel, &text, at) {
            if let Some(outcome) = resolve_label(index, root, nav, (rel, *line), place, &mut text_of) {
                return outcome;
            }
        }
    }

    if let Some(outcome) = here.as_ref().and_then(|here| resolve_resource(index, root, nav, here, &mut text_of)) {
        return outcome;
    }

    // The same name in another language group is a different thing.
    let group = here.as_ref().and_then(|(rel, ..)| language_group(rel));
    let same_language = |path: &str| group.is_none() || language_group(path) == group;

    let is_type = |d: &SymbolHit| {
        ["class", "interface", "object", "enum", "typealias", "record"].iter().any(|k| d.kind.contains(k))
    };
    let last = |container: &str| uses::owner_of(container).to_string();

    if let Nav::Implementations(_) = nav {
        let mut hits: Vec<SymbolHit> =
            index.impls_transitive(&name, None).unwrap_or_default().into_iter().map(|(_, h)| h).collect();
        if hits.is_empty() {
            let owners = member_owners(index, &name, here.as_ref().map(|(rel, line, _)| (rel.as_str(), *line)));
            hits = member_implementations(index, &name, &owners);
        }
        let rows: Vec<FindRow> = hits
            .into_iter()
            .filter(|h| same_language(&h.path))
            .map(|h| FindRow { tag: h.kind, text: h.signature, rel: h.path, line: h.line, col: h.col })
            .collect();
        return NavOutcome::List { title: format!("Implementations of {name} — {} found", rows.len()), rows };
    }

    const MANY: usize = 2000;
    let mut defs = index.defs(&name, None, None, MANY).unwrap_or_default();
    let fetched = defs.len();
    defs.retain(|d| same_language(&d.path));
    // A name declared in thousands of classes: the one asked about may not be in the fetched
    // results, but its own file has it.
    if let Some((rel, line, _)) =
        here.as_ref().filter(|(rel, line, _)| !defs.iter().any(|d| d.path == *rel && d.line == *line))
    {
        let own = index.outline(rel).unwrap_or_default().into_iter().find(|d| d.name == name && d.line == *line);
        defs.extend(own);
    }
    let source = here.as_ref().map(|(rel, ..)| uses::Source::new(rel, text_of(rel)));
    // The byte offset of the name, in the file and in its line.
    let asked =
        source.as_ref().zip(here.as_ref()).and_then(|(s, (_, line, col))| s.place_of_cursor(&name, *line, *col));
    // In `val state = other.state`, only the first `state` is declared there.
    let on_name = |d: &SymbolHit| {
        source.as_ref().is_some_and(|s| s.rel == d.path && s.place(&name, d.line, d.col) == asked && asked.is_some())
    };
    let on_decl_found = here
        .as_ref()
        .and_then(|(rel, line, _)| defs.iter().find(|d| d.path == *rel && d.line == *line && on_name(d)))
        .cloned();
    let on_decl = on_decl_found.as_ref();
    if let (Nav::Usages(_) | Nav::Rename(_), Some(source), Some((at, _))) = (nav, &source, asked) {
        if let Some((same, local)) = uses::local_at(source, at) {
            return local_outcome(index, nav, source, &same, local, &mut text_of);
        }
    }
    // Classes that have a member with this name.
    let declared_in: HashSet<String> =
        defs.iter().filter(|d| !is_type(d) && !d.container.is_empty()).map(|d| last(&d.container)).collect();
    // On a declaration there's nowhere to jump to, so ⌘B lists its usages, like Android Studio.
    let want_usages = matches!(nav, Nav::Usages(_) | Nav::Rename(_)) || on_decl.is_some();

    if let (Nav::Definition(_), Some((rel, line, col))) = (nav, &here) {
        let text = text_of(rel);
        let start: usize = text.split_inclusive('\n').take(line.saturating_sub(1) as usize).map(str::len).sum();
        let row = line_of(&text, *line);
        let in_row = row.char_indices().nth(col.saturating_sub(1) as usize).map_or(row.len(), |(i, _)| i);
        // A local name is declared in this file.
        if let (_, Some(local)) = highlight::same_name(&text, Syntax::from_path(Path::new(rel)), start + in_row) {
            if (local.at..=local.at + name.len()).contains(&(start + in_row)) {
                let what = match local.kind {
                    highlight::LocalKind::Variable => "a local variable",
                    highlight::LocalKind::Parameter => "a parameter",
                    highlight::LocalKind::LambdaParameter => "a lambda parameter",
                };
                return NavOutcome::Note(format!("{name} is {what}, declared here."));
            }
            return NavOutcome::Jump(rel.clone(), line_col(&text, text[..local.at].chars().count()));
        }
        let at = scope::name_offset(&row, &name, *col).unwrap_or(in_row);
        let kotlin = Syntax::from_path(Path::new(rel)) == Syntax::Kotlin;
        // On a library type, only extensions declared in the project match, not project class
        // members that happen to share the name.
        if let Some(ty) = scope::library_receiver(&text, &row, at, kotlin) {
            if !project_declares_type(index, &ty) {
                defs.retain(|d| d.container.is_empty() && d.signature.contains(ty.as_str()));
            }
        }
        // Not declared in the project: say so at the cursor.
        if defs.is_empty() {
            return NavOutcome::Note(scope::origin(&text, &row, at, &name, kotlin));
        }
    }

    // The class the member belongs to.
    let owner: Option<String> = match (on_decl, &here) {
        (Some(d), _) => (!d.container.is_empty() && !is_type(d)).then(|| last(&d.container)),
        (None, Some((rel, line, col))) => {
            let text = text_of(rel);
            let line_text = line_of(&text, *line);
            let around = || uses::enclosing_owner(index, source.as_ref()?, asked?.0, &declared_in);
            let receiver = match (&source, asked) {
                (Some(source), Some((at, _))) => Some(source.receiver(at)),
                _ => scope::name_offset(&line_text, &name, *col).map(|at| scope::receiver(&line_text, at)),
            };
            match receiver {
                Some(scope::Receiver::Name(x)) => scope::declared_type(&text, &x),
                Some(scope::Receiver::None | scope::Receiver::This) => around().or_else(|| {
                    // Members with that name in the class this file declares.
                    let mut own: Vec<String> = defs
                        .iter()
                        .filter(|d| d.path == *rel && !d.container.is_empty() && !is_type(d))
                        .map(|d| last(&d.container))
                        .collect();
                    own.dedup();
                    (own.len() == 1).then(|| own.remove(0))
                }),
                _ => None,
            }
        }
        _ => None,
    };
    let family = owner.as_ref().map(|o| index.family(o).unwrap_or_else(|_| vec![o.clone()])).unwrap_or_default();
    // Same for the class and its supertypes and subtypes: when the name is too common for them to
    // be in the fetched results, ask for them by owner.
    if fetched >= MANY {
        for ty in family.iter().take(40) {
            for d in index.defs(&format!("{ty}.{name}"), None, None, 50).unwrap_or_default() {
                if same_language(&d.path) && !defs.iter().any(|o| o.path == d.path && o.line == d.line) {
                    defs.push(d);
                }
            }
        }
    }
    let members: Vec<&SymbolHit> =
        defs.iter().filter(|d| !is_type(d) && family.contains(&last(&d.container))).collect();
    // Not a member of that class after all (a local, a library call), so match by name only.
    let owner = owner.filter(|_| !members.is_empty());
    let shown_name = match &owner {
        Some(o) => format!("{o}.{name}"),
        None => name.clone(),
    };

    if !want_usages {
        let exact: Vec<&SymbolHit> = members.iter().copied().filter(|d| Some(last(&d.container)) == owner).collect();
        // `Result.Success`, `Topic::asEntity`: the one in or on that class.
        let on_type = source.as_ref().zip(asked).and_then(|(s, (at, _))| match s.receiver(at) {
            scope::Receiver::Name(x) if x.starts_with(char::is_uppercase) => Some(x),
            _ => None,
        });
        let on_type: Vec<&SymbolHit> = on_type.map_or(Vec::new(), |x| {
            let extends = format!("{x}.{name}");
            defs.iter().filter(|d| last(&d.container) == x || scope::mentions(&d.signature, &extends)).collect()
        });
        let hits: Vec<&SymbolHit> = match &owner {
            Some(_) if !exact.is_empty() => exact,
            None if !on_type.is_empty() => on_type,
            Some(_) => members,
            None => defs.iter().collect(),
        };
        // A single declaration jumps instead of showing a list.
        if let [only] = hits.as_slice() {
            let (rel, pos) = (only.path.clone(), (only.line, only.col));
            return NavOutcome::Jump(rel, pos);
        }
        let rows: Vec<FindRow> = hits
            .into_iter()
            .map(|h| FindRow {
                tag: h.kind.clone(),
                text: h.signature.clone(),
                rel: h.path.clone(),
                line: h.line,
                col: h.col,
            })
            .collect();
        return NavOutcome::List { title: format!("Declarations of {shown_name} — {} found", rows.len()), rows };
    }

    let renaming = matches!(nav, Nav::Rename(_));
    let top_level: HashSet<String> =
        defs.iter().filter(|d| !is_type(d) && d.container.is_empty()).map(|d| d.package.clone()).collect();
    // The file being scanned. Uses come grouped by file.
    let mut file: Option<uses::Source> = None;
    let mut beyond = 0;
    let row = |h: &lightdroid_core::query::RefHit, col: u32, tag: &str, text: &str| FindRow {
        tag: tag.to_string(),
        text: text.trim().to_string(),
        rel: h.path.clone(),
        line: h.line,
        col,
    };
    let (mut sure, mut maybe, more) = if owner.is_some() {
        // Files where a call without a receiver is a call on this class.
        let mut inside: HashSet<String> = members.iter().map(|d| d.path.clone()).collect();
        for ty in &family {
            for d in index.defs(ty, None, None, 200).unwrap_or_default() {
                if is_type(&d) {
                    inside.insert(d.path);
                }
            }
        }
        // A constructor property's name is also an argument name.
        let constructed: HashSet<String> = members
            .iter()
            .filter_map(|d| {
                let source = uses::Source::new(&d.path, text_of(&d.path));
                let class = source.callee(source.place(&name, d.line, d.col)?.0)?.0.to_string();
                family.contains(&class).then_some(class)
            })
            .collect();
        let member = uses::Member { name: &name, family: &family, inside, constructed, declared_in, top_level };
        // A file can use the member without naming the class (`it.title`). If no other class has a
        // member with that name, scan those files too.
        let only = fetched < MANY && defs.iter().all(|d| members.iter().any(|m| std::ptr::eq(*m, d)));
        let hits = match only {
            true => index.refs(&name, None, None, 200_000).map(|r| r.0),
            false => index.refs_near(&name, &family, 200_000),
        };
        let hits = hits.unwrap_or_default();
        beyond = index.refs(&name, None, None, 0).map_or(0, |r| r.1).saturating_sub(hits.len() as u64);
        let (mut sure, mut maybe) = (Vec::new(), Vec::new());
        for h in hits.iter().filter(|h| same_language(&h.path)) {
            if file.as_ref().is_none_or(|f| f.rel != h.path) {
                file = Some(uses::Source::new(&h.path, text_of(&h.path)));
            }
            let Some(source) = file.as_mut() else { continue };
            let Some((at, in_line)) = source.place(&name, h.line, h.col) else { continue };
            let col = source.column(h.line, in_line);
            match member.judge(source, h, at) {
                uses::Verdict::Yes => sure.push(row(h, col, h.kind.label(), source.line(h.line))),
                uses::Verdict::Maybe => maybe.push(row(h, col, "maybe", source.line(h.line))),
                uses::Verdict::No => {}
            }
        }
        (sure, maybe, None)
    } else {
        // A rename needs every use. For a list, 2000 is plenty.
        let limit = if renaming { 200_000 } else { 2000 };
        let (hits, total) = index.refs(&name, None, None, limit).unwrap_or_default();
        // A top-level function or property: the one under the cursor, or the only one.
        let single = on_decl.or(defs.first().filter(|d| {
            defs.len() == 1
                || top_level.len() == 1 && declared_in.is_empty() && defs.iter().all(|o| o.package == d.package)
        }));
        let function = single.filter(|d| d.container.is_empty() && !is_type(d) && language_group(&d.path) == Some(0));
        let mut dropped = 0;
        // A nested type when other types share its name (`LoginState.Success` and
        // `Result.Success`). How a use is written or imported says which one it means.
        let rivals: Vec<&SymbolHit> = defs.iter().filter(|d| is_type(d)).collect();
        let target = on_decl.filter(|d| is_type(d) && !d.container.is_empty() && rivals.len() > 1);
        let (mut sure, mut maybe) = (Vec::new(), Vec::new());
        for h in hits.iter().filter(|h| same_language(&h.path)) {
            if file.as_ref().is_none_or(|f| f.rel != h.path) {
                file = Some(uses::Source::new(&h.path, text_of(&h.path)));
            }
            let Some(source) = file.as_mut() else { continue };
            let place = source.place(&name, h.line, h.col);
            let col = place.map_or(h.col, |(_, in_line)| source.column(h.line, in_line));
            let found = row(h, col, h.kind.label(), source.line(h.line));
            if let (Some(d), Some((at, _))) = (function, place) {
                match uses::judge_top_level(d, &top_level, &declared_in, source, h, at) {
                    uses::Verdict::Yes => sure.push(found),
                    uses::Verdict::Maybe => maybe.push(FindRow { tag: "maybe".to_string(), ..found }),
                    uses::Verdict::No => dropped += 1,
                }
                continue;
            }
            // An argument name always refers to a parameter.
            if h.kind == RefKind::Argument {
                dropped += 1;
                continue;
            }
            let (text, line_text) = (&source.text, source.line(h.line));
            let Some(d) = target else {
                sure.push(found);
                continue;
            };
            let outer = last(&d.container);
            let others: Vec<String> = rivals
                .iter()
                .filter(|o| o.container != d.container)
                .map(|o| last(&o.container))
                .filter(|c| !c.is_empty())
                .collect();
            let written = |text: &str, outer: &str| scope::mentions(text, &format!("{outer}.{name}"));
            let imported = |outer: &str| {
                text.lines()
                    .map(str::trim)
                    .filter(|l| l.starts_with("import "))
                    .any(|l| written(l, outer) || l.trim_end_matches(';').ends_with(&format!(".{outer}.*")))
            };
            if written(line_text, &outer) || h.path == d.path {
                sure.push(found);
            } else if others.iter().any(|o| written(line_text, o)) {
                // It belongs to another type.
            } else if imported(&outer) {
                sure.push(found);
            } else if !others.iter().any(|o| imported(o)) {
                maybe.push(FindRow { tag: "maybe".to_string(), ..found });
            }
        }
        (sure, maybe, (total as usize > hits.len()).then_some(total - dropped))
    };

    if let Nav::Rename(_) = nav {
        // The declarations to find uses of: the class's members and those of its supertypes and
        // subtypes, the one under the cursor, or everything with that name.
        let decls: Vec<&SymbolHit> = if owner.is_some() {
            members.clone()
        } else if let Some(d) = on_decl {
            defs.iter().filter(|o| o.container == d.container && o.package == d.package).collect()
        } else {
            defs.iter().collect()
        };
        let places: HashSet<(&str, &str)> = defs.iter().map(|d| (d.container.as_str(), d.package.as_str())).collect();
        // Only certain when it's clear which declaration is meant.
        let known = !decls.is_empty() && (owner.is_some() || on_decl.is_some() || places.len() == 1);
        let note = if decls.is_empty() {
            format!("No declaration of {name} is in the index: it may be a local name, so every use by that name is listed and none is ticked.")
        } else if !known {
            format!("{} declarations are called {name} and it is not clear which is meant: nothing is ticked. Start from the declaration to be exact.", places.len())
        } else if !maybe.is_empty() {
            "Unticked places could not be told apart from another declaration by that name.".to_string()
        } else {
            String::new()
        };
        let note = with_note(note, elsewhere_note(index, &name, &decls, &family, beyond));
        let mut rows: Vec<(FindRow, bool)> = decls
            .iter()
            .map(|d| {
                let text = text_of(&d.path);
                let found = FindRow {
                    tag: "declaration".to_string(),
                    text: line_of(&text, d.line).trim().to_string(),
                    rel: d.path.clone(),
                    line: d.line,
                    col: d.col,
                };
                (found, known)
            })
            .collect();
        rows.extend(sure.into_iter().map(|r| (r, known)));
        rows.extend(maybe.into_iter().map(|r| (r, false)));
        // Sort by file, then by position.
        rows.sort_by(|(a, _), (b, _)| (&a.rel, a.line, a.col).cmp(&(&b.rel, b.line, b.col)));
        rows.dedup_by(|(a, _), (b, _)| (&a.rel, a.line, a.col) == (&b.rel, b.line, b.col));
        return NavOutcome::Rename { rows, note };
    }

    let title = match (more, maybe.len()) {
        (Some(total), _) => format!("Usages of {shown_name} — first {} of {total}", sure.len() + maybe.len()),
        (None, 0) => format!("Usages of {shown_name} — {} found", sure.len()),
        (None, possible) => format!("Usages of {shown_name} — {} found, {possible} possible", sure.len()),
    };
    sure.append(&mut maybe);
    NavOutcome::List { title, rows: sure }
}

/// The types whose member `name` was asked about: the one declaring it at the
/// cursor, or else every type that declares a member with that name.
fn member_owners(index: &Index, name: &str, here: Option<(&str, u32)>) -> Vec<String> {
    let declared_here = here.and_then(|(rel, line)| {
        index.outline(rel).unwrap_or_default().into_iter().find(|d| d.name == name && d.line == line)
    });
    let declarations = match declared_here {
        Some(declaration) => vec![declaration],
        None => index.defs(name, None, None, 200).unwrap_or_default(),
    };
    let mut owners: Vec<String> = declarations
        .iter()
        .filter(|d| !d.container.is_empty())
        .map(|d| uses::owner_of(&d.container).to_string())
        .collect();
    owners.sort();
    owners.dedup();
    owners
}

/// Members called `name` in the subtypes of `owners`, as `addLayer` in every
/// class that implements the interface declaring it.
fn member_implementations(index: &Index, name: &str, owners: &[String]) -> Vec<SymbolHit> {
    let mut found: Vec<SymbolHit> = Vec::new();
    for owner in owners {
        for (_, subtype) in index.impls_transitive(owner, None).unwrap_or_default() {
            let members = index.outline(&subtype.path).unwrap_or_default();
            let overrides = members
                .into_iter()
                .filter(|m| m.name == name && uses::owner_of(&m.container) == subtype.name)
                .filter(|m| !found.iter().any(|f| f.path == m.path && f.line == m.line));
            found.extend(overrides.collect::<Vec<_>>());
        }
    }
    found
}

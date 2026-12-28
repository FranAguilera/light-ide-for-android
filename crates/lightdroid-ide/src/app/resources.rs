//! Navigation for Android resources: strings, layouts, drawables.

use super::*;

/// The image for a drawable name. Prefers the module the name was used in, then a vector over a
/// bitmap, then the highest density bitmap.
pub(super) fn drawable_picture(
    index: &Index,
    root: &Path,
    rel: &str,
    name: &str,
) -> Option<(preview::Picture, String)> {
    let is_one = |path: &str| {
        let mut parts = path.rsplit('/');
        let (file, dir) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        (dir.starts_with("drawable") || dir.starts_with("mipmap"))
            && file.rsplit_once('.').is_some_and(|(stem, ext)| stem == name && (ext == "xml" || ext == "png"))
    };
    let module = rel.split("/src/").next().unwrap_or("");
    let mut found: Vec<String> =
        index.files(name, 400).unwrap_or_default().into_iter().filter(|p| is_one(p) && in_project(p)).collect();
    // Bitmaps aren't in the index, so look in the module's resource folders.
    for set in std::fs::read_dir(root.join(module).join("src")).into_iter().flatten().flatten().take(50) {
        for dir in std::fs::read_dir(set.path().join("res")).into_iter().flatten().flatten().take(400) {
            for ext in ["xml", "png"] {
                let file = dir.path().join(format!("{name}.{ext}"));
                let here = file.strip_prefix(root).ok().map(|p| p.to_string_lossy().to_string());
                if let Some(here) = here.filter(|h| is_one(h) && !found.contains(h) && file.is_file()) {
                    found.push(here);
                }
            }
        }
    }
    let density = |path: &str| ["xxxhdpi", "xxhdpi", "xhdpi", "hdpi", "mdpi"].iter().position(|d| path.contains(d));
    found.sort_by_key(|p| (!p.starts_with(module), !p.ends_with(".xml"), density(p).unwrap_or(9), p.len()));
    found.into_iter().take(6).find_map(|file| {
        let path = root.join(&file);
        if !std::fs::metadata(&path).is_ok_and(|m| m.len() <= 30 * 1024 * 1024) {
            return None;
        }
        let picture = if file.ends_with(".png") {
            preview::png(&std::fs::read(&path).ok()?)?
        } else {
            let text = std::fs::read_to_string(&path).ok()?;
            preview::render(&preview::vector(&text, &preview::colors_beside(&path), stand_in())?, 192)
        };
        Some((picture, file))
    })
}

/// Navigation for an Android resource named in code or XML at `here`. `None` when there's no
/// resource there.
pub(super) fn resolve_resource(
    index: &Index,
    root: &Path,
    nav: &Nav,
    (rel, line, col): &(String, u32, u32),
    text_of: &mut dyn FnMut(&str) -> String,
) -> Option<NavOutcome> {
    if matches!(nav, Nav::Implementations(_)) {
        return None;
    }
    let text = text_of(rel);
    let row = text.lines().nth(line.saturating_sub(1) as usize)?;
    let in_xml = android::names_resources(rel);
    let is_values = |rel: &str| rel.contains("/values/") || rel.contains("/values-");
    let (kind, name, declares) = if in_xml {
        let named = android::xml_names(row, *line, is_values(rel));
        let found = named.into_iter().find(|n| (n.col..=n.col + n.name.chars().count() as u32).contains(col))?;
        (found.kind, found.name.to_string(), found.declares)
    } else {
        let at = scope::name_offset(row, nav.name(), *col)?;
        let (kind, name) = android::code_resource(&text, row, at)?;
        (kind.to_string(), name.to_string(), false)
    };
    // Code writes the dots of `Theme.App` as underscores.
    let plain = |name: &str| name.replace('.', "_");
    let wanted = plain(&name);
    let files = list_files(root);
    let mut declared: Vec<FindRow> = Vec::new();
    let mut used: Vec<FindRow> = Vec::new();
    for rel in files.iter().filter(|rel| android::is_file_of(rel, &kind, &wanted)) {
        let text = rel.rsplit('/').next().unwrap_or(rel).to_string();
        declared.push(FindRow { tag: "file".to_string(), text, rel: rel.clone(), line: 1, col: 1 });
    }
    let of_file = !declared.is_empty();
    let xml: Vec<&String> = files.iter().filter(|rel| android::names_resources(rel)).collect();
    // Read files on several threads, since a large project has tens of thousands.
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let search = |rels: &[&String]| {
        let mut found = Vec::new();
        for rel in rels {
            let Ok(text) = std::fs::read_to_string(root.join(rel.as_str())) else { continue };
            for (i, line) in text.lines().enumerate() {
                // Quick check: skip the line if the first part of the name isn't in it.
                if !line.contains(name.split(['.', '_']).next().unwrap_or(&name)) {
                    continue;
                }
                for n in android::xml_names(line, i as u32 + 1, is_values(rel)) {
                    if n.kind == kind && plain(n.name) == wanted {
                        let tag = if n.declares { "declaration" } else { "xml" }.to_string();
                        let text = line.trim().to_string();
                        found.push((n.declares, FindRow { tag, text, rel: rel.to_string(), line: n.line, col: n.col }));
                    }
                }
            }
        }
        found
    };
    let found = std::thread::scope(|threads| {
        let parts = xml.chunks(xml.len().div_ceil(workers).max(1));
        let running: Vec<_> = parts.map(|part| threads.spawn(|| search(part))).collect();
        running.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect::<Vec<_>>()
    });
    for (declares, row) in found {
        if declares { &mut declared } else { &mut used }.push(row);
    }
    // Several modules can declare a resource with the same name.
    let modules: HashSet<String> = declared.iter().map(|d| android::module_dir(&d.rel).to_string()).collect();
    let own = |rel: &str| Some(android::module_dir(rel).to_string()).filter(|m| modules.contains(m));
    let target = own(rel).or_else(|| modules.iter().next().filter(|_| modules.len() == 1).cloned());
    if let Some(target) = &target {
        declared.retain(|d| android::module_dir(&d.rel) == target);
    }
    if matches!(nav, Nav::Definition(_)) && !declares {
        if declared.is_empty() {
            return in_xml.then(|| NavOutcome::Note(format!("@{kind}/{name} isn't declared in this project.")));
        }
        // The default one first, not a translation.
        declared.sort_by_key(|d| (d.rel.contains("/values-"), !d.rel.contains("/main/"), d.rel.clone(), d.line));
        let defaults = declared.iter().filter(|d| !is_values(&d.rel) || d.rel.contains("/values/")).count();
        if target.is_some() && (defaults <= 1 || of_file) {
            let first = declared.remove(0);
            return Some(NavOutcome::Jump(first.rel, (first.line, first.col)));
        }
        let title = format!("Declarations of @{kind}/{name} — {} found", declared.len());
        return Some(NavOutcome::List { title, rows: declared });
    }
    for h in index.refs(&wanted, None, None, 200_000).map(|(hits, _)| hits).unwrap_or_default() {
        if !matches!(h.kind, RefKind::Read | RefKind::Name) || language_group(&h.path) != Some(0) {
            continue;
        }
        let text = text_of(&h.path);
        let line = text.lines().nth(h.line.saturating_sub(1) as usize).unwrap_or_default();
        let Some(at) = scope::name_offset(line, &wanted, h.col) else { continue };
        if android::code_resource(&text, line, at).is_some_and(|(k, _)| k == kind) {
            let (text, col) = (line.trim().to_string(), line[..at].chars().count() as u32 + 1);
            used.push(FindRow { tag: "code".to_string(), text, rel: h.path, line: h.line, col });
        }
    }
    // A use belongs to its own module's resource when that module has one.
    let mut rows: Vec<(FindRow, bool)> = Vec::new();
    for mut row in used {
        let sure = match own(&row.rel) {
            Some(module) => {
                if Some(&module) != target.as_ref() && target.is_some() {
                    continue;
                }
                true
            }
            None => modules.len() <= 1,
        };
        if !sure {
            row.tag = "maybe".to_string();
        }
        rows.push((row, sure));
    }
    rows.sort_by(|(a, _), (b, _)| (&a.rel, a.line, a.col).cmp(&(&b.rel, b.line, b.col)));
    if let Nav::Rename(old) = nav {
        let note = if of_file {
            "This resource is a file: rename the file first, then change its uses here. Nothing is ticked."
        } else if *old != name {
            "A name with dots in it can't be renamed here. Nothing is ticked."
        } else if declared.is_empty() || target.is_none() {
            "It is not clear which declaration is meant: nothing is ticked."
        } else if kind == "id" {
            "Names that view binding makes from this id are not changed."
        } else if rows.iter().any(|(_, sure)| !sure) {
            "Unticked places may mean another module's resource by the same name."
        } else {
            ""
        };
        let known = !of_file && *old == name && !declared.is_empty() && target.is_some();
        rows.iter_mut().for_each(|(_, on)| *on &= known);
        rows.extend(declared.into_iter().filter(|_| !of_file).map(|d| (d, known)));
        rows.sort_by(|(a, _), (b, _)| (&a.rel, a.line, a.col).cmp(&(&b.rel, b.line, b.col)));
        return Some(NavOutcome::Rename { rows, note: note.to_string() });
    }
    let possible = rows.iter().filter(|(_, sure)| !sure).count();
    let title = match possible {
        0 => format!("Usages of @{kind}/{name} — {} found", rows.len()),
        _ => format!("Usages of @{kind}/{name} — {} found, {possible} possible", rows.len() - possible),
    };
    rows.sort_by_key(|(_, sure)| !sure);
    Some(NavOutcome::List { title, rows: rows.into_iter().map(|(row, _)| row).collect() })
}

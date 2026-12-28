//! The card shown when the mouse rests on a name.

use super::*;

#[derive(Default)]
pub(super) struct Hover {
    /// The word (a char range) to look up.
    pub(super) ask: Option<(usize, usize)>,
    /// A word with nothing to show, so it isn't looked up again.
    pub(super) none: Option<(usize, usize)>,
    pub(super) card: Option<HoverCard>,
}

pub(super) struct HoverCard {
    pub(super) range: (usize, usize),
    pub(super) hash: u64,
    pub(super) pinned: bool,
    pub(super) code: Vec<(String, Syntax)>,
    pub(super) notes: Vec<String>,
    pub(super) image: Option<preview::Picture>,
    pub(super) texture: std::cell::OnceCell<egui::TextureHandle>,
}

/// Editor id, word, and the card.
pub(super) type HoverReply = (egui::Id, (usize, usize), Option<HoverCard>);

/// Lookups that need the index run on a background thread, because a common name can take seconds
/// in a large project.
pub(super) struct HoverJobs {
    pub(super) tx: Sender<HoverReply>,
    pub(super) rx: Receiver<HoverReply>,
    /// Only one lookup runs at a time.
    pub(super) busy: bool,
}

/// Whether the project declares a type named `ty`, so a library type with that name isn't shown
/// instead.
pub(super) fn project_declares_type(index: &Index, ty: &str) -> bool {
    let types = ["class", "interface", "object", "enum", "typealias", "annotation"];
    let hits = index.defs(ty, None, None, 50).unwrap_or_default();
    hits.iter().any(|d| d.name == ty && types.contains(&d.kind.as_str()))
}

/// Whether the word at chars `start..end` can be described from this file alone.
pub(super) fn hover_is_local(text: &str, syntax: Syntax, start: usize, end: usize) -> bool {
    let (from, to) = (edit::byte_of_char(text, start), edit::byte_of_char(text, end));
    let word = &text[from..to];
    highlight::is_keyword(word, syntax)
        || !word.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
        || (syntax == Syntax::Kotlin && word == "it")
        || highlight::same_name(text, syntax, from).1.is_some()
}

/// Fills the card the editor asked for: right away if the file is enough, otherwise after an index
/// lookup.
pub(super) fn fill_hover(
    jobs: &mut HoverJobs,
    db: Option<&PathBuf>,
    root: Option<&Path>,
    buf: &mut Buffer,
    ctx: &egui::Context,
) {
    let Some((a, b)) = buf.hover.ask.take() else { return };
    if hover_is_local(&buf.text, buf.syntax, a, b) {
        match hover_card(None, None, (&buf.rel, &buf.text, buf.syntax), a, b) {
            Some(card) => buf.hover.card = Some(card),
            None => buf.hover.none = Some((a, b)),
        }
        return;
    }
    let (Some(db), Some(root), false) = (db.cloned(), root.map(Path::to_path_buf), jobs.busy) else {
        // Try again next frame if the mouse is still there.
        return;
    };
    jobs.busy = true;
    let (id, rel, text, syntax) = (buf.id, buf.rel.clone(), buf.text.clone(), buf.syntax);
    let (tx, ctx) = (jobs.tx.clone(), ctx.clone());
    std::thread::spawn(move || {
        let card =
            Index::open(&db).ok().and_then(|index| hover_card(Some(&index), Some(&root), (&rel, &text, syntax), a, b));
        let _ = tx.send((id, (a, b), card));
        ctx.request_repaint();
    });
}

/// The hover card for the name at chars `a..b`. For a local name: where it's declared, and its type
/// if written or obvious. For anything else: its declaration from the index.
pub(super) fn hover_card(
    index: Option<&Index>,
    root: Option<&Path>,
    (rel, text, syntax): (&str, &str, Syntax),
    a: usize,
    b: usize,
) -> Option<HoverCard> {
    use highlight::LocalKind;
    let (from, to) = (edit::byte_of_char(text, a), edit::byte_of_char(text, b));
    let word = &text[from..to];
    if highlight::is_keyword(word, syntax) || !word.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') {
        return None;
    }
    // Show the image for a drawable named in code or XML.
    let names_drawable =
        ["R.drawable.", "R.mipmap.", "@drawable/", "@mipmap/"].iter().any(|p| text[..from].ends_with(p));
    if let (true, Some(index), Some(root)) = (names_drawable, index, root) {
        if let Some((picture, file)) = drawable_picture(index, root, rel, word) {
            let size = format!("{} × {} px", picture.width, picture.height);
            let size = if file.ends_with(".xml") { "Vector drawable".to_string() } else { size };
            return Some(HoverCard {
                range: (a, b),
                hash: hash_of(text),
                pinned: false,
                code: Vec::new(),
                notes: vec![format!("{file}  ·  {size}")],
                image: Some(picture),
                texture: Default::default(),
            });
        }
    }
    let card = |code: Vec<(String, Syntax)>, notes: Vec<String>| {
        Some(HoverCard {
            range: (a, b),
            hash: hash_of(text),
            pinned: false,
            code,
            notes,
            image: None,
            texture: Default::default(),
        })
    };
    let line_at = |byte: usize| {
        let start = text[..byte].rfind('\n').map_or(0, |p| p + 1);
        let end = text[byte..].find('\n').map_or(text.len(), |p| byte + p);
        (start, &text[start..end])
    };
    if let (_, Some(local)) = highlight::same_name(text, syntax, from) {
        let (start, line) = line_at(local.at);
        let after = &line[local.at - start + word.len()..];
        let what = match local.kind {
            LocalKind::Variable => "Local variable",
            LocalKind::Parameter => "Parameter",
            LocalKind::LambdaParameter => "Lambda parameter",
        };
        let on_line = line_col(text, text[..local.at].chars().count()).0;
        let mut notes = vec![format!("{what}, declared on line {on_line}")];
        let typed = after.trim_start().starts_with(':');
        let mut shown = line.trim().to_string();
        if !typed {
            let guess = (local.kind == LocalKind::Variable)
                .then(|| after.trim_start().strip_prefix('=').filter(|rest| !rest.starts_with('=')))
                .flatten()
                .and_then(scope::guess_type);
            match guess {
                Some(ty) => {
                    let decl = line[..local.at - start].trim_start();
                    shown = format!("{decl}{word}: {ty}");
                    notes.insert(0, line.trim().to_string());
                }
                None => notes.push("Its type is inferred: only a compiler can tell".to_string()),
            }
        }
        // Skip the first note when it repeats the code line.
        if notes.len() == 2 && notes[0] == line.trim() {
            return card(vec![(shown, syntax), (notes.remove(0), syntax)], notes);
        }
        return card(vec![(shown, syntax)], notes);
    }
    if syntax == Syntax::Kotlin && word == "it" {
        return card(
            vec![("it".to_string(), syntax)],
            vec![
                "The parameter of the lambda it is in".to_string(),
                "Its type is inferred: only a compiler can tell".to_string(),
            ],
        );
    }
    let (index, root) = (index?, root?);
    // On a declaration, this file's own entries are enough, with no need to search every
    // declaration with that name.
    let on_line = line_col(text, a).0;
    let (row_start, row) = line_at(from);
    let on_name = |d: &SymbolHit| scope::name_offset(row, word, d.col) == Some(from - row_start);
    let own =
        index.outline(rel).unwrap_or_default().into_iter().find(|d| d.name == word && d.line == on_line && on_name(d));
    let on_own = own.is_some();
    let mut defs: Vec<SymbolHit> = match own {
        Some(d) => vec![d],
        None => index.defs(word, None, None, 200).unwrap_or_default().into_iter().filter(|d| d.name == word).collect(),
    };
    // For `client.onJsAlert` where `client: WebViewClient`, only an extension on that type matches,
    // not a project class's `onJsAlert`.
    if !on_own {
        let (start, row) = line_at(from);
        if let Some(ty) = scope::library_receiver(text, row, from - start, syntax == Syntax::Kotlin) {
            if !project_declares_type(index, &ty) {
                defs.retain(|d| d.container.is_empty() && d.signature.contains(ty.as_str()));
            }
        }
    }
    if defs.is_empty() {
        let (start, row) = line_at(from);
        return card(Vec::new(), vec![scope::origin(text, row, from - start, word, syntax == Syntax::Kotlin)]);
    }
    let (line, col) = line_col(text, a);
    let describe = |d: &SymbolHit| {
        let mut parts = vec![d.kind.clone()];
        if !d.container.is_empty() {
            parts.push(format!("in {}", d.container));
        }
        if !d.package.is_empty() {
            parts.push(d.package.clone());
        }
        if !d.module.is_empty() {
            parts.push(d.module.clone());
        }
        let file = d.path.rsplit('/').next().unwrap_or(&d.path);
        (
            (d.signature.trim().to_string(), Syntax::from_path(Path::new(&d.path))),
            format!("{} — {file}:{}", parts.join(" · "), d.line),
        )
    };
    // Find the line in the fetched results, or read it from the file for names too common to fetch.
    let at = |rel: &str, l: u32| {
        defs.iter()
            .find(|d| d.path == rel && d.line == l)
            .cloned()
            .or_else(|| index.outline(rel).unwrap_or_default().into_iter().find(|d| d.name == word && d.line == l))
    };
    let found: Vec<SymbolHit> = match at(rel, line).filter(|_| on_own) {
        // The mouse is on the declaration itself.
        Some(d) => vec![d],
        None => {
            let texts = HashMap::from([(rel.to_string(), text.to_string())]);
            let here = Some((rel.to_string(), line, col));
            match resolve_nav(index, root, &Nav::Definition(word.to_string()), here, texts) {
                NavOutcome::Jump(rel, (l, _)) => at(&rel, l).into_iter().collect(),
                NavOutcome::List { rows, .. } => rows.iter().take(5).filter_map(|r| at(&r.rel, r.line)).collect(),
                NavOutcome::Rename { .. } | NavOutcome::Note(_) => Vec::new(),
            }
        }
    };
    let (mut code, mut notes) = (Vec::new(), Vec::new());
    match found.as_slice() {
        [] => return None,
        [only] => {
            let (line, note) = describe(only);
            code.push(line);
            notes.push(note);
        }
        many => {
            // Can't tell which one is meant from the text.
            notes.push(if many.len() < 5 {
                format!("{} declarations by this name", many.len())
            } else {
                "Several declarations by this name".to_string()
            });
            for d in many.iter().take(4) {
                let (line, note) = describe(d);
                code.push(line);
                notes.push(note);
            }
        }
    }
    card(code, notes)
}

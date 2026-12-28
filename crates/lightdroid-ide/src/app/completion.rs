//! Code completion, and the closing brackets and indentation the editor adds while typing.

use super::*;

#[derive(Default)]
pub(super) struct Completion {
    pub(super) list: Option<Suggestions>,
    pub(super) ask: Option<String>,
    /// The last index lookup: prefix, results, and whether that was every match.
    pub(super) hits: Option<(String, Vec<SymbolHit>, bool)>,
}

pub(super) struct Suggestions {
    /// The text hash and cursor position it was made for.
    pub(super) hash: u64,
    pub(super) at: usize,
    pub(super) range: std::ops::Range<usize>,
    pub(super) items: Vec<complete::Item>,
    pub(super) chosen: usize,
    /// The selection moved, so scroll the list to it.
    pub(super) moved: bool,
    pub(super) rect: Option<egui::Rect>,
}

pub(super) struct CompleteJobs {
    pub(super) tx: Sender<CompleteReply>,
    pub(super) rx: Receiver<CompleteReply>,
    /// Only one lookup runs at a time.
    pub(super) busy: bool,
}

/// Editor id, prefix, and the declarations starting with it.
pub(super) type CompleteReply = (egui::Id, String, Vec<SymbolHit>);

/// Builds the list for the word ending at char `at`, if it has at least `least` letters, and notes
/// what to look up in the index. `keep` keeps the same item selected.
pub(super) fn suggest(complete: &mut Completion, text: &str, syntax: Syntax, at: usize, least: usize, keep: bool) {
    let typed = complete::typed(text, syntax, edit::byte_of_char(text, at)).filter(|t| t.range.len() >= least);
    let Some(typed) = typed else {
        (complete.list, complete.ask) = (None, None);
        return;
    };
    let prefix = &text[typed.range.clone()];
    let known = complete.hits.as_ref().filter(|(asked, ..)| complete::answers(asked, prefix));
    if !typed.after_dot && !prefix.is_empty() && !known.is_some_and(|(asked, _, all)| *all || asked == prefix) {
        complete.ask = Some(prefix.to_string());
    }
    let items = complete::items(text, syntax, &typed, known.map_or(&[][..], |(_, hits, _)| hits));
    // After a dot, if nothing is known about the receiver, show nothing.
    if items.is_empty() && least == 0 {
        (complete.list, complete.ask) = (None, None);
        return;
    }
    let was = complete.list.as_ref().filter(|_| keep).and_then(|l| l.items.get(l.chosen));
    let chosen = was.and_then(|was| items.iter().position(|i| i == was)).unwrap_or(0);
    let rect = complete.list.as_ref().and_then(|l| l.rect);
    complete.list = Some(Suggestions { hash: hash_of(text), at, range: typed.range, items, chosen, moved: true, rect });
}

/// Inserts suggestion `i`. Returns where the cursor goes and, if an import was added above the
/// visible lines, the scroll offset that keeps the text still.
pub(super) fn accept_suggestion(
    list: &Suggestions,
    i: usize,
    text: &mut String,
    syntax: Syntax,
    view: TextView,
) -> Option<((u32, u32), Option<f32>)> {
    let item = list.items.get(i).filter(|_| hash_of(text) == list.hash)?;
    let lines = |text: &str| text.matches('\n').count();
    let before = lines(text);
    let (cursor, added) = complete::accept(text, syntax, list.range.clone(), item);
    let scroll = added
        .filter(|at| lines(&text[..*at]) as f32 * view.row_height < view.scrolled)
        .map(|_| view.scrolled + (lines(text) - before) as f32 * view.row_height);
    Some((line_col(text, edit::char_of_byte(text, cursor)), scroll))
}

/// Looks up declarations in the index that the list still needs.
pub(super) fn fill_completion(jobs: &mut CompleteJobs, db: Option<&PathBuf>, buf: &mut Buffer, ctx: &egui::Context) {
    if jobs.busy || buf.complete.ask.is_none() {
        // Try again on a later frame, after the running lookup returns.
        return;
    }
    let (Some(prefix), Some(db)) = (buf.complete.ask.take(), db.cloned()) else { return };
    let extensions = complete::extensions(buf.syntax);
    jobs.busy = true;
    let (id, tx, ctx) = (buf.id, jobs.tx.clone(), ctx.clone());
    std::thread::spawn(move || {
        let found = Index::open(&db).and_then(|index| index.names_starting(&prefix, extensions, complete::ASKED));
        let _ = tx.send((id, prefix, found.unwrap_or_default()));
        ctx.request_repaint();
    });
}

/// Typing a bracket or quote also inserts its closing pair, typing the closing one over itself
/// steps past it, and Backspace removes an empty pair. Only applies with nothing selected.
pub(super) fn type_pairs(
    ui: &egui::Ui,
    id: egui::Id,
    text: &mut String,
    jump: &mut Option<(u32, u32)>,
    recenter: &mut bool,
) {
    if !ui.memory(|m| m.has_focus(id)) {
        return;
    }
    let Some(range) = egui::TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range()) else { return };
    if range.primary.index != range.secondary.index {
        return;
    }
    let at_char = usize::from(range.primary.index);
    let at = edit::byte_of_char(text, at_char);
    // One key per frame. Longer input (paste, dictation) is inserted as is.
    let typed = ui.input(|i| {
        let mut keys =
            i.events.iter().filter(|e| matches!(e, egui::Event::Text(_) | egui::Event::Key { pressed: true, .. }));
        match (keys.next(), keys.next()) {
            (Some(egui::Event::Text(t)), None) if t.chars().count() == 1 => t.chars().next(),
            _ => None,
        }
    });
    if let Some((insert, step)) = typed.and_then(|ch| edit::auto_pair(text, at, ch)) {
        ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
        text.insert_str(at, insert);
        *jump = Some(line_col(text, at_char + step));
        *recenter = false;
    } else if edit::empty_pair(text, at) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace)) {
        let open = text[..at].chars().next_back().map_or(0, char::len_utf8);
        let close = text[at..].chars().next().map_or(0, char::len_utf8);
        text.replace_range(at - open..at + close, "");
        *jump = Some(line_col(text, at_char - 1));
        *recenter = false;
    }
}

/// What Enter inserts with bytes `start..end` selected: text before the cursor, text after it, and where
/// the replaced range ends.
pub(super) fn enter_edit(text: &str, syntax: Syntax, start: usize, end: usize) -> (String, String, usize) {
    let insert = edit::newline_indent(text, start, &format::indent_step(text, syntax));
    // Between a pair of brackets, move the closing one to its own line.
    let closing = edit::newline_closing(text, start, end).unwrap_or_default();
    // Before a closing bracket at the end of a line, move it to its own line, indented like the
    // line that opened it.
    let level = edit::closer_ahead(text, end)
        .filter(|_| closing.is_empty())
        .and_then(|c| highlight::bracket_at(text, syntax, c).filter(|pair| pair.1 == c))
        .map(|(open, c)| (format!("\n{}", edit::indent_at(text, open)), c));
    match level {
        Some((insert, closer)) => (insert, closing, closer),
        None => (insert, closing, end),
    }
}

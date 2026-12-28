//! Line commands and reformatting.

use super::*;

pub(super) enum LineOp {
    Comment,
    Duplicate,
    Delete,
}

impl App {
    pub(super) fn edit_line(&mut self, op: LineOp) {
        let Some(buf) = self.tabs.get_mut(self.active) else { return };
        let (line, col) = buf.cursor.position();
        let lines = match buf.selection {
            (from, to) if from < to => edit::lines_of_range(&buf.text, from, to),
            _ => (line, line),
        };
        // Keep several lines selected, so the operation can be repeated.
        let count = if lines.0 < lines.1 { lines.1 - lines.0 + 1 } else { 0 };
        let mut then = None;
        let target = match op {
            LineOp::Comment => {
                let mark = match buf.syntax {
                    Syntax::Kotlin
                    | Syntax::Java
                    | Syntax::Groovy
                    | Syntax::Rust
                    | Syntax::Swift
                    | Syntax::ObjC
                    | Syntax::Cpp
                    | Syntax::Script
                    | Syntax::Dart => "//",
                    Syntax::Shell | Syntax::Starlark | Syntax::Toml | Syntax::Yaml => "#",
                    Syntax::Xml | Syntax::Html | Syntax::Json | Syntax::Plain => return,
                };
                then = Some(lines);
                edit::toggle_comments(&mut buf.text, lines, mark).then_some((line + 1, col))
            }
            LineOp::Duplicate => {
                then = Some((lines.0 + count, lines.1 + count));
                edit::duplicate_lines(&mut buf.text, lines).then_some((line + 1, col))
            }
            LineOp::Delete => edit::delete_lines(&mut buf.text, lines).then_some((lines.0, 1)),
        };
        if let Some(target) = target {
            match then.filter(|_| count > 0).and_then(|lines| edit::range_of_lines(&buf.text, lines)) {
                Some(range) => {
                    buf.select = Some(range);
                    // A second press before the next frame applies to these too.
                    buf.selection = range;
                }
                None => {
                    buf.jump = Some(target);
                    buf.selection = (0, 0);
                }
            }
            buf.recenter = false;
            buf.find_match = None;
        }
    }

    /// Reformats the selected lines, or the whole file when nothing is selected (see `format`),
    /// keeping the cursor on its line.
    pub(super) fn reformat_code(&mut self) {
        let Some(buf) = self.tabs.get_mut(self.active) else { return };
        let (line, col) = buf.cursor.position();
        let note = if !format::supports(buf.syntax) {
            "Reformat Code lays out Kotlin, Java, Gradle, Swift, Objective-C, Dart and JSON files."
        } else {
            let lines = match buf.selection {
                (from, to) if from < to => Some(edit::lines_of_range(&buf.text, from, to)),
                _ => None,
            };
            let mut selected = None;
            let laid = match lines {
                Some(lines) => format::reformat_lines(&buf.text, buf.syntax, lines).map(|(text, last)| {
                    selected = (lines.0 < lines.1).then_some((lines.0, last));
                    text
                }),
                None => format::reformat(&buf.text, buf.syntax),
            };
            match laid {
                None => "Nothing to reformat.",
                Some(text) => {
                    let indent = |text: &str| {
                        let row = text.lines().nth(line as usize - 1).unwrap_or("");
                        (row.chars().take_while(|c| *c == ' ' || *c == '\t').count(), row.chars().count())
                    };
                    let (was, _) = indent(&buf.text);
                    buf.text = text;
                    if let Some(range) = selected.and_then(|lines| edit::range_of_lines(&buf.text, lines)) {
                        // Keep them selected, so it can be repeated.
                        buf.select = Some(range);
                        buf.selection = range;
                        buf.find_match = None;
                        return;
                    }
                    buf.selection = (0, 0);
                    let (now, len) = indent(&buf.text);
                    let col = (col as usize + now).saturating_sub(was).clamp(now + 1, len + 1);
                    buf.jump = Some((line, col as u32));
                    buf.recenter = false;
                    buf.find_match = None;
                    return;
                }
            }
        };
        buf.say(note);
    }
}

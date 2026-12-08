//! A basic Markdown reader: headings, paragraphs, lists, quotes, code blocks,
//! tables, rules, and inline bold, italic, code and links. Enough to read a
//! README; raw HTML and images are shown as text.

use crate::theme::theme;
use eframe::egui::{self, Color32, FontId, RichText};

#[derive(Debug, PartialEq, Clone)]
pub enum Block {
    Heading(u8, String),
    Paragraph(String),
    /// Indent level, marker (`•`, `1.`, `☐`, `☑`), text.
    Item(usize, String, String),
    Quote(String),
    Code(String),
    Table(Vec<Vec<String>>),
    Rule,
}

#[derive(Debug, PartialEq, Clone)]
pub enum Span {
    Text(String),
    Bold(String),
    Italic(String),
    Code(String),
    Strike(String),
    Link(String, String),
}

fn list_item(line: &str) -> Option<(usize, String, String)> {
    let indent = line.len() - line.trim_start().len();
    let rest = line.trim_start();
    let (marker, text) = if let Some(text) = ["- ", "* ", "+ "].iter().find_map(|m| rest.strip_prefix(m)) {
        ("•".to_string(), text)
    } else {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let text = rest[digits..].strip_prefix(". ").or_else(|| rest[digits..].strip_prefix(") "))?;
        if digits == 0 {
            return None;
        }
        (format!("{}.", &rest[..digits]), text)
    };
    let (marker, text) = match text.get(..4) {
        Some("[ ] ") => ("☐".to_string(), &text[4..]),
        Some("[x] " | "[X] ") => ("☑".to_string(), &text[4..]),
        _ => (marker, text),
    };
    Some((indent / 2, marker, text.to_string()))
}

fn table_row(line: &str) -> Vec<String> {
    line.trim().trim_matches('|').split('|').map(|c| c.trim().to_string()).collect()
}

fn is_table_rule(line: &str) -> bool {
    let t = line.trim();
    t.contains('-') && t.contains('|') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

pub fn parse(text: &str) -> Vec<Block> {
    let lines: Vec<&str> = text.lines().collect();
    let mut blocks = Vec::new();
    let mut para = String::new();
    let flush = |para: &mut String, blocks: &mut Vec<Block>| {
        if !para.is_empty() {
            blocks.push(Block::Paragraph(std::mem::take(para)));
        }
    };
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let t = line.trim();
        if t.starts_with("```") || t.starts_with("~~~") {
            flush(&mut para, &mut blocks);
            let fence = &t[..3];
            let mut code = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with(fence) {
                code.push(lines[i]);
                i += 1;
            }
            blocks.push(Block::Code(code.join("\n")));
        } else if t.is_empty() {
            flush(&mut para, &mut blocks);
        } else if t.starts_with('#') && t.trim_start_matches('#').starts_with(' ') {
            flush(&mut para, &mut blocks);
            let level = t.bytes().take_while(|b| *b == b'#').count().min(6) as u8;
            blocks
                .push(Block::Heading(level, t.trim_start_matches('#').trim().trim_end_matches('#').trim().to_string()));
        } else if t.len() >= 3
            && (t.chars().all(|c| c == '-') || t.chars().all(|c| c == '*') || t.chars().all(|c| c == '_'))
        {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Rule);
        } else if let Some(quote) = t.strip_prefix('>') {
            flush(&mut para, &mut blocks);
            match blocks.last_mut() {
                Some(Block::Quote(q)) if i > 0 && lines[i - 1].trim().starts_with('>') => {
                    q.push(' ');
                    q.push_str(quote.trim());
                }
                _ => blocks.push(Block::Quote(quote.trim().to_string())),
            }
        } else if t.contains('|') && lines.get(i + 1).is_some_and(|l| is_table_rule(l)) {
            flush(&mut para, &mut blocks);
            let mut rows = vec![table_row(t)];
            i += 2;
            while i < lines.len() && lines[i].contains('|') && !lines[i].trim().is_empty() {
                rows.push(table_row(lines[i]));
                i += 1;
            }
            blocks.push(Block::Table(rows));
            continue;
        } else if let Some((level, marker, text)) = list_item(line) {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Item(level, marker, text));
        } else if line.starts_with("  ") && para.is_empty() && matches!(blocks.last(), Some(Block::Item(..))) {
            // A wrapped line of the item above.
            if let Some(Block::Item(_, _, text)) = blocks.last_mut() {
                text.push(' ');
                text.push_str(t);
            }
        } else {
            if !para.is_empty() {
                para.push(' ');
            }
            para.push_str(t);
        }
        i += 1;
    }
    flush(&mut para, &mut blocks);
    blocks
}

/// Splits a line of text into styled runs.
pub fn spans(text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    let flush = |plain: &mut String, out: &mut Vec<Span>| {
        if !plain.is_empty() {
            out.push(Span::Text(std::mem::take(plain)));
        }
    };
    'outer: while !rest.is_empty() {
        #[allow(clippy::type_complexity)]
        let delimited: [(&str, fn(String) -> Span); 6] = [
            ("`", Span::Code),
            ("**", Span::Bold),
            ("__", Span::Bold),
            ("~~", Span::Strike),
            ("*", Span::Italic),
            ("_", Span::Italic),
        ];
        for (mark, make) in delimited {
            if let Some(after) = rest.strip_prefix(mark) {
                // `snake_case` and `2 * 3` are not emphasis.
                let word_before = plain.chars().last().is_some_and(|c| c.is_alphanumeric());
                if (mark == "_" || mark == "__") && word_before {
                    continue;
                }
                if let Some(end) = after.find(mark) {
                    let inner = &after[..end];
                    if !inner.is_empty() && !inner.starts_with(' ') && (mark == "`" || !inner.ends_with(' ')) {
                        flush(&mut plain, &mut out);
                        out.push(make(inner.to_string()));
                        rest = &after[end + mark.len()..];
                        continue 'outer;
                    }
                }
            }
        }
        // [text](url), and ![alt](url) shown as its alt text.
        let image = rest.starts_with("![");
        if rest.starts_with('[') || image {
            let body = &rest[if image { 2 } else { 1 }..];
            if let Some((label, tail)) = body.split_once("](") {
                if let (false, Some((url, after))) = (label.contains('['), tail.split_once(')')) {
                    flush(&mut plain, &mut out);
                    out.push(if image {
                        Span::Italic(format!("[image: {label}]"))
                    } else {
                        Span::Link(label.to_string(), url.split(' ').next().unwrap_or(url).to_string())
                    });
                    rest = after;
                    continue;
                }
            }
        }
        let c = rest.chars().next().unwrap();
        plain.push(c);
        rest = &rest[c.len_utf8()..];
    }
    flush(&mut plain, &mut out);
    out
}

fn inline(ui: &mut egui::Ui, text: &str, size: f32, color: Color32, strong: bool, clicked: &mut Option<String>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let base = |s: &str| {
            let t = RichText::new(s).size(size).color(color);
            if strong {
                t.strong()
            } else {
                t
            }
        };
        for span in spans(text) {
            match span {
                Span::Text(s) => {
                    ui.label(base(&s));
                }
                Span::Bold(s) => {
                    ui.label(base(&s).strong());
                }
                Span::Italic(s) => {
                    ui.label(base(&s).italics());
                }
                Span::Strike(s) => {
                    ui.label(base(&s).strikethrough());
                }
                Span::Code(s) => {
                    ui.label(
                        RichText::new(s)
                            .font(FontId::monospace(size * 0.92))
                            .color(theme().property)
                            .background_color(theme().bg_code_block),
                    );
                }
                Span::Link(label, url) => {
                    let link = ui.link(RichText::new(label).size(size)).on_hover_text(&url);
                    if link.clicked() {
                        *clicked = Some(url);
                    }
                }
            }
        }
    });
}

/// Draws the document. Returns a link the reader clicked.
pub fn show(ui: &mut egui::Ui, blocks: &[Block], size: f32) -> Option<String> {
    let mut clicked = None;
    let text = theme().prose;
    ui.spacing_mut().item_spacing.y = 0.0;
    let width = ui.available_width().min(size * 62.0);
    ui.set_max_width(width);
    for (n, block) in blocks.iter().enumerate() {
        match block {
            Block::Heading(level, title) => {
                let scale = [1.9, 1.5, 1.25, 1.1, 1.0, 1.0][(*level as usize - 1).min(5)];
                ui.add_space(if n == 0 { 0.0 } else { size * 1.1 });
                inline(ui, title, size * scale, theme().heading, true, &mut clicked);
                if *level <= 2 {
                    ui.add_space(size * 0.35);
                    ui.separator();
                }
                ui.add_space(size * 0.3);
            }
            Block::Paragraph(p) => {
                inline(ui, p, size, text, false, &mut clicked);
                ui.add_space(size * 0.75);
            }
            Block::Item(level, marker, item) => {
                ui.horizontal_top(|ui| {
                    ui.add_space(size * (0.4 + 1.4 * *level as f32));
                    ui.label(RichText::new(marker.as_str()).size(size).color(theme().dim));
                    ui.add_space(size * 0.5);
                    ui.vertical(|ui| inline(ui, item, size, text, false, &mut clicked));
                });
                let last = !matches!(blocks.get(n + 1), Some(Block::Item(..)));
                ui.add_space(if last { size * 0.75 } else { size * 0.3 });
            }
            Block::Quote(q) => {
                let frame = egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 8, top: 4, bottom: 4 });
                let resp = frame.show(ui, |ui| inline(ui, q, size, theme().dim, false, &mut clicked)).response;
                let bar =
                    egui::Rect::from_min_max(resp.rect.left_top(), resp.rect.left_bottom() + egui::vec2(3.0, 0.0));
                ui.painter().rect_filled(bar, 1.0, theme().quote_bar);
                ui.add_space(size * 0.75);
            }
            Block::Code(code) => {
                egui::Frame::new().fill(theme().bg_code_block).corner_radius(4).inner_margin(10).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    egui::ScrollArea::horizontal().id_salt(("md-code", n)).show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(code.as_str()).font(FontId::monospace(size * 0.92)).color(theme().text),
                            )
                            .extend(),
                        );
                    });
                });
                ui.add_space(size * 0.75);
            }
            Block::Table(rows) => {
                egui::ScrollArea::horizontal().id_salt(("md-table", n)).show(ui, |ui| {
                    egui::Grid::new(("md-grid", n)).striped(true).spacing([size * 1.4, size * 0.45]).show(ui, |ui| {
                        for (r, row) in rows.iter().enumerate() {
                            for cell in row {
                                ui.scope(|ui| {
                                    ui.set_max_width(size * 34.0);
                                    inline(ui, cell, size, text, r == 0, &mut clicked);
                                });
                            }
                            ui.end_row();
                        }
                    });
                });
                ui.add_space(size * 0.75);
            }
            Block::Rule => {
                ui.separator();
                ui.add_space(size * 0.75);
            }
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks() {
        let md = "# Title\n\nFirst line\nsecond line.\n\n- one\n  wrapped\n  - nested\n1. first\n- [x] done\n\n\
                  > quoted\n> more\n\n```bash\n./install.sh\n# not a heading\n```\n\n| Key | Action |\n|---|---|\n| ⌘O | Open |\n\n---\n#hashtag";
        assert_eq!(
            parse(md),
            vec![
                Block::Heading(1, "Title".into()),
                Block::Paragraph("First line second line.".into()),
                Block::Item(0, "•".into(), "one wrapped".into()),
                Block::Item(1, "•".into(), "nested".into()),
                Block::Item(0, "1.".into(), "first".into()),
                Block::Item(0, "☑".into(), "done".into()),
                Block::Quote("quoted more".into()),
                Block::Code("./install.sh\n# not a heading".into()),
                Block::Table(vec![vec!["Key".into(), "Action".into()], vec!["⌘O".into(), "Open".into()]]),
                Block::Rule,
                Block::Paragraph("#hashtag".into()),
            ]
        );
    }

    #[test]
    fn inline_spans() {
        assert_eq!(
            spans("Run `lightdroid index` in **bold** and *it* or _it_, see [docs](https://x.y/z \"t\") ~~old~~."),
            vec![
                Span::Text("Run ".into()),
                Span::Code("lightdroid index".into()),
                Span::Text(" in ".into()),
                Span::Bold("bold".into()),
                Span::Text(" and ".into()),
                Span::Italic("it".into()),
                Span::Text(" or ".into()),
                Span::Italic("it".into()),
                Span::Text(", see ".into()),
                Span::Link("docs".into(), "https://x.y/z".into()),
                Span::Text(" ".into()),
                Span::Strike("old".into()),
                Span::Text(".".into()),
            ]
        );
        // Not emphasis: identifiers, arithmetic, an unclosed mark.
        assert_eq!(spans("snake_case_name and 2 * 3 * 4"), vec![Span::Text("snake_case_name and 2 * 3 * 4".into())]);
        assert_eq!(spans("a `b"), vec![Span::Text("a `b".into())]);
        assert_eq!(spans("![logo](a.png)"), vec![Span::Italic("[image: logo]".into())]);
    }
}

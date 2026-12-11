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

fn item(level: usize, marker: &str, text: &str) -> Block {
    Block::Item(level, marker.into(), text.into())
}

fn para(text: &str) -> Block {
    Block::Paragraph(text.into())
}

fn table(rows: &[&[&str]]) -> Block {
    Block::Table(rows.iter().map(|row| row.iter().map(|cell| cell.to_string()).collect()).collect())
}

fn text(s: &str) -> Span {
    Span::Text(s.into())
}

fn link(label: &str, url: &str) -> Span {
    Span::Link(label.into(), url.into())
}

#[test]
fn nothing_to_read() {
    assert_eq!(parse(""), vec![]);
    assert_eq!(parse("\n\n   \n\t\n\r\n"), vec![]);
    assert_eq!(spans(""), vec![]);
    assert_eq!(spans(" "), vec![text(" ")]);
}

#[test]
fn headings() {
    assert_eq!(
        parse("# One\n## Two\n### Three\n#### Four\n##### Five\n###### Six"),
        (1..=6)
            .zip(["One", "Two", "Three", "Four", "Five", "Six"])
            .map(|(n, t)| Block::Heading(n, t.into()))
            .collect::<Vec<_>>()
    );
    // More marks than there are levels: the smallest heading.
    assert_eq!(parse("####### Seven"), vec![Block::Heading(6, "Seven".into())]);
    assert_eq!(
        parse("## Title ##\n  # Indented  \n# a # b"),
        vec![
            Block::Heading(2, "Title".into()),
            Block::Heading(1, "Indented".into()),
            Block::Heading(1, "a # b".into()),
        ]
    );
    assert_eq!(parse("# **Bold** and `code`"), vec![Block::Heading(1, "**Bold** and `code`".into())]);
    // No space after the marks, or no words: text.
    assert_eq!(parse("#NoSpace\n\n#\n\n# \n\n#5 of 6"), vec![para("#NoSpace"), para("#"), para("#"), para("#5 of 6")]);
    // A heading needs no empty line around it.
    assert_eq!(parse("before\n# Title\nafter"), vec![para("before"), Block::Heading(1, "Title".into()), para("after")]);
    // Headings by underlining are not read: the line under is text, or a rule.
    assert_eq!(parse("Title\n==="), vec![para("Title ===")]);
    assert_eq!(parse("Title\n---"), vec![para("Title"), Block::Rule]);
}

#[test]
fn paragraphs() {
    assert_eq!(parse("a\nb\n\nc  \n   d\n\n\n\ne"), vec![para("a b"), para("c d"), para("e")]);
    assert_eq!(parse("text\n  indented"), vec![para("text indented")]);
    assert_eq!(parse("one\r\ntwo\r\n\r\nthree\r\n"), vec![para("one two"), para("three")]);
    assert_eq!(parse("naïve 日本\n😀"), vec![para("naïve 日本 😀")]);
}

#[test]
fn lists_of_every_kind() {
    assert_eq!(
        parse("- a\n* b\n+ c\n1. d\n2) e\n10. f"),
        vec![
            item(0, "•", "a"),
            item(0, "•", "b"),
            item(0, "•", "c"),
            item(0, "1.", "d"),
            item(0, "2.", "e"),
            item(0, "10.", "f"),
        ]
    );
    // Two spaces a level; an odd one counts for nothing.
    assert_eq!(
        parse("- a\n  - b\n    - c\n      1. d\n   - odd\n- back"),
        vec![
            item(0, "•", "a"),
            item(1, "•", "b"),
            item(2, "•", "c"),
            item(3, "1.", "d"),
            item(1, "•", "odd"),
            item(0, "•", "back"),
        ]
    );
    assert_eq!(
        parse("- a\n\n- b\ntext\n- c"),
        vec![item(0, "•", "a"), item(0, "•", "b"), para("text"), item(0, "•", "c")]
    );
    assert_eq!(parse("- "), vec![item(0, "•", "")]);
    assert_eq!(parse("- **b** and [l](u)"), vec![item(0, "•", "**b** and [l](u)")]);
    // Not items: no space after the mark, or no number before the point.
    assert_eq!(parse("-a\n1.a\n. a\n1 a\n-\n+1"), vec![para("-a 1.a . a 1 a - +1")]);
    assert_eq!(
        parse("a. b\n\n1.\n\n99999999999999999999999. big"),
        vec![para("a. b"), para("1."), item(0, "99999999999999999999999.", "big")]
    );
}

#[test]
fn lists_of_things_to_do() {
    assert_eq!(
        parse("- [ ] todo\n- [x] done\n* [X] DONE\n1. [ ] numbered\n  - [x] nested"),
        vec![
            item(0, "☐", "todo"),
            item(0, "☑", "done"),
            item(0, "☑", "DONE"),
            item(0, "☐", "numbered"),
            item(1, "☑", "nested"),
        ]
    );
    // A box needs its space, inside and after.
    assert_eq!(
        parse("- [y] no\n- [ ]tight\n- []\n- [é] no\n- [ ]"),
        vec![
            item(0, "•", "[y] no"),
            item(0, "•", "[ ]tight"),
            item(0, "•", "[]"),
            item(0, "•", "[é] no"),
            item(0, "•", "[ ]"),
        ]
    );
}

#[test]
fn an_item_goes_on_over_indented_lines() {
    assert_eq!(parse("- a\n  more\n    and more\nnot this"), vec![item(0, "•", "a more and more"), para("not this")]);
    assert_eq!(parse("1. a\n   b\n2. c"), vec![item(0, "1.", "a b"), item(0, "2.", "c")]);
    // After a paragraph an indented line is the paragraph's.
    assert_eq!(parse("- a\ntext\n  more"), vec![item(0, "•", "a"), para("text more")]);
}

#[test]
fn code_between_fences() {
    assert_eq!(
        parse("```kotlin\nval x = 1\n\n  indented # not\n- not a list\n> nor a quote\n```\nafter"),
        vec![Block::Code("val x = 1\n\n  indented # not\n- not a list\n> nor a quote".into()), para("after")]
    );
    assert_eq!(parse("```\n```"), vec![Block::Code(String::new())]);
    assert_eq!(parse("~~~\na\n~~~"), vec![Block::Code("a".into())]);
    // Only the fence it began with ends it.
    assert_eq!(parse("```\na\n~~~\nb\n```"), vec![Block::Code("a\n~~~\nb".into())]);
    assert_eq!(parse("~~~ text\n```\n~~~"), vec![Block::Code("```".into())]);
    // Never ended: the rest of the document.
    assert_eq!(parse("text\n```\ncode\n\n# more"), vec![para("text"), Block::Code("code\n\n# more".into())]);
    assert_eq!(parse("```"), vec![Block::Code(String::new())]);
    assert_eq!(parse("```rust"), vec![Block::Code(String::new())]);
    // Indented with its fences, the code keeps its own indent.
    assert_eq!(parse("  ```\n  x\n    y\n  ```\nz"), vec![Block::Code("  x\n    y".into()), para("z")]);
    assert_eq!(parse("```\na\n``` and more\nb"), vec![Block::Code("a".into()), para("b")]);
    assert_eq!(parse("```\r\na\r\n\r\nb\r\n```\r\n"), vec![Block::Code("a\n\nb".into())]);
    assert_eq!(parse("```\n<b> é 😀 | --- |\n```"), vec![Block::Code("<b> é 😀 | --- |".into())]);
}

#[test]
fn quotes() {
    assert_eq!(
        parse("> a\n> b\n\n> c\n>d\ntext"),
        vec![Block::Quote("a b".into()), Block::Quote("c d".into()), para("text")]
    );
    assert_eq!(parse("p\n> q\nr\n> s"), vec![para("p"), Block::Quote("q".into()), para("r"), Block::Quote("s".into())]);
    // What is quoted is not read further.
    assert_eq!(parse("> # not a heading\n> - nor an item"), vec![Block::Quote("# not a heading - nor an item".into())]);
    assert_eq!(parse(">> twice"), vec![Block::Quote("> twice".into())]);
    assert_eq!(parse(">"), vec![Block::Quote(String::new())]);
    assert_eq!(parse("  > indented"), vec![Block::Quote("indented".into())]);
}

#[test]
fn rules() {
    assert_eq!(parse("---\n***\n___\n----------\n  ---  "), vec![Block::Rule; 5]);
    assert_eq!(parse("text\n---\nmore"), vec![para("text"), Block::Rule, para("more")]);
    // Too short, or mixed.
    assert_eq!(parse("--\n**\n-*-\n__ _"), vec![para("-- ** -*- __ _")]);
    assert_eq!(parse("- - -"), vec![item(0, "•", "- -")], "with spaces it is a list");
}

#[test]
fn tables() {
    // How each column is aligned is read past; rows keep the cells they have.
    assert_eq!(
        parse("| A | B | C |\n|:--|:-:|--:|\n| 1 | 2 | 3 |\n| only |\n| a | b | c | d |\nafter\n"),
        vec![table(&[&["A", "B", "C"], &["1", "2", "3"], &["only"], &["a", "b", "c", "d"]]), para("after")]
    );
    assert_eq!(parse("a | b\n--|--\n1 | 2"), vec![table(&[&["a", "b"], &["1", "2"]])]);
    assert_eq!(parse("| A |\n|---|"), vec![table(&[&["A"]])]);
    assert_eq!(
        parse("| a |  | **c** |\n| --- | --- | --- |\n|  | `x` |  |"),
        vec![table(&[&["a", "", "**c**"], &["", "`x`", ""]])]
    );
    assert_eq!(parse("|a|\n|-|\n|1|\n\n|2|"), vec![table(&[&["a"], &["1"]]), para("|2|")]);
    assert_eq!(
        parse("text\n| é | 日本 |\n|-|-|\n| 😀 | ü |\n# T"),
        vec![para("text"), table(&[&["é", "日本"], &["😀", "ü"]]), Block::Heading(1, "T".into())]
    );
    // No line of dashes under it: text.
    assert_eq!(parse("| A | B |\n| 1 | 2 |"), vec![para("| A | B | | 1 | 2 |")]);
    assert_eq!(parse("| A |"), vec![para("| A |")]);
    assert_eq!(parse("a | b\n---"), vec![para("a | b"), Block::Rule]);
    assert_eq!(parse("a | b\n| = | = |"), vec![para("a | b | = | = |")]);
    assert!(
        is_table_rule(" |:---:| ---: |") && is_table_rule("-|-") && !is_table_rule("---") && !is_table_rule("| a |")
    );
    assert_eq!(table_row("| a | b |"), vec!["a", "b"]);
    assert_eq!(table_row("a|b|"), vec!["a", "b"]);
    assert_eq!(table_row("|"), vec![""]);
}

#[test]
fn html_is_left_as_it_is_written() {
    assert_eq!(
        parse("<div align=\"center\">\n  <img src=\"a.png\">\n</div>\n\n<!-- note -->\n<br/>"),
        vec![para("<div align=\"center\"> <img src=\"a.png\"> </div>"), para("<!-- note --> <br/>")]
    );
    for html in [
        "<b>bold</b> &amp; <a href=\"x\">y</a>",
        "<img src=\"a_b_c.png\" width=\"10\">",
        "</p>",
        "<!-- a -->",
        "a < b > c",
    ] {
        assert_eq!(spans(html), vec![text(html)], "{html}");
    }
}

#[test]
fn every_inline_mark() {
    assert_eq!(
        spans("**bold** __also__ *it* _too_ ~~gone~~ `code`"),
        vec![
            Span::Bold("bold".into()),
            text(" "),
            Span::Bold("also".into()),
            text(" "),
            Span::Italic("it".into()),
            text(" "),
            Span::Italic("too".into()),
            text(" "),
            Span::Strike("gone".into()),
            text(" "),
            Span::Code("code".into()),
        ]
    );
    // Code is not read further.
    assert_eq!(spans("`**x** _y_ [a](b) <c>`"), vec![Span::Code("**x** _y_ [a](b) <c>".into())]);
    assert_eq!(spans("`a `"), vec![Span::Code("a ".into())]);
    assert_eq!(spans("a*b*c"), vec![text("a"), Span::Italic("b".into()), text("c")]);
    assert_eq!(
        spans("**two words** and *two more*"),
        vec![Span::Bold("two words".into()), text(" and "), Span::Italic("two more".into())]
    );
    assert_eq!(
        spans("naïve **böld** 日本 `ça` 😀"),
        vec![text("naïve "), Span::Bold("böld".into()), text(" 日本 "), Span::Code("ça".into()), text(" 😀")]
    );
}

#[test]
fn marks_with_no_partner_are_text() {
    for plain in [
        "**bold",
        "bold**",
        "*a",
        "a*",
        "~~x",
        "x~~",
        "__x",
        "` a `",
        "* a *",
        "** a **",
        "****",
        "**",
        "*",
        "_",
        "`",
        "``",
        "~~~~",
        "a ** b",
        "5 * 3 = 15 and 2 * 2 = 4",
        "file_name_here.txt",
        "a_b_ c_d_",
        "~ one ~",
    ] {
        assert_eq!(spans(plain), vec![text(plain)], "{plain}");
    }
    // The nearest pair wins; what is left over is text.
    assert_eq!(spans("**a*"), vec![text("*"), Span::Italic("a".into())]);
    assert_eq!(spans("*a* *b"), vec![Span::Italic("a".into()), text(" *b")]);
    assert_eq!(spans("`a` `b"), vec![Span::Code("a".into()), text(" `b")]);
}

#[test]
fn links_and_pictures() {
    assert_eq!(spans("[a](b)"), vec![link("a", "b")]);
    assert_eq!(spans("[a](https://x.y/z?q=1#f \"title\")"), vec![link("a", "https://x.y/z?q=1#f")]);
    assert_eq!(spans("[a]()"), vec![link("a", "")]);
    assert_eq!(spans("[](b)"), vec![link("", "b")]);
    assert_eq!(
        spans("see [one](1) and [two](2)."),
        vec![text("see "), link("one", "1"), text(" and "), link("two", "2"), text(".")]
    );
    assert_eq!(spans("[**b** `c`](u)"), vec![link("**b** `c`", "u")], "the words of a link are not read further");
    assert_eq!(spans("[日本](é.md)"), vec![link("日本", "é.md")]);
    for plain in ["[a] (b)", "[a](b", "[a]", "[", "]", "](", "[]", "()", "!", "![alt](a.png", "![", "[a]: http://x"] {
        assert_eq!(spans(plain), vec![text(plain)], "{plain}");
    }
    // A bracket in the words: the link begins at the last one opened.
    assert_eq!(spans("[a [b] c](u)"), vec![text("[a "), link("b] c", "u")]);
    assert_eq!(spans("[x] see [docs](u)"), vec![text("[x] see "), link("docs", "u")]);
    // An address ends at the first `)`.
    assert_eq!(spans("[a](b(c))"), vec![link("a", "b(c"), text(")")]);
    // A picture is not shown: its description is, set apart.
    assert_eq!(spans("text ![i](u \"t\") more"), vec![text("text "), Span::Italic("[image: i]".into()), text(" more")]);
    assert_eq!(spans("![](u)"), vec![Span::Italic("[image: ]".into())]);
}

/// What every document read has to be, whatever was written.
fn sound(doc: &str, what: &str) {
    for block in parse(doc) {
        let inline = match &block {
            Block::Heading(level, title) => {
                assert!((1..=6).contains(level) && !title.contains('\n'), "{what}: {block:?}");
                vec![title.clone()]
            }
            Block::Paragraph(p) => {
                assert!(!p.is_empty() && !p.contains('\n') && p.trim() == p, "{what}: {block:?}");
                vec![p.clone()]
            }
            Block::Item(level, marker, item) => {
                assert!(*level <= doc.len() / 2 && !marker.is_empty() && !item.contains('\n'), "{what}: {block:?}");
                vec![item.clone()]
            }
            Block::Quote(q) => vec![q.clone()],
            Block::Code(_) | Block::Rule => vec![],
            Block::Table(rows) => {
                assert!(!rows.is_empty() && rows.iter().all(|row| !row.is_empty()), "{what}: {block:?}");
                rows.concat()
            }
        };
        for line in inline {
            let found = spans(&line);
            let mut length = 0;
            for (i, span) in found.iter().enumerate() {
                let both_text = matches!((span, found.get(i + 1)), (Span::Text(_), Some(Span::Text(_))));
                assert!(!both_text && *span != Span::Text(String::new()), "{what}: {line:?} gave {found:?}");
                length += match span {
                    Span::Text(s) | Span::Bold(s) | Span::Code(s) | Span::Strike(s) => s.len(),
                    Span::Italic(s) => s.len().saturating_sub("[image: ]".len()).min(s.len()),
                    Span::Link(label, url) => label.len() + url.len(),
                };
            }
            // Marks are taken away, never words added.
            assert!(length <= line.len(), "{what}: {line:?} gave {found:?}");
        }
    }
}

const README: &str = "# Light IDE\n\nA *small* editor for **Android** projects, see [the docs](https://example.com/docs \"Docs\").\n\
        ![screenshot](docs/shot.png)\n\n## Install\n\n```bash\n./install.sh --prefix ~/.local\n# not a heading\n```\n\n\
        1. Open a project\n2) Press `⌘O`\n   and pick a file\n\n- [x] Kotlin\n- [ ] Java\n  - nested _item_ with snake_case\n\n\
        > Quoted text\n> over two lines\n\n| Key | Action |\n|:---|---:|\n| ⌘O | Open |\n| ⌘S | ~~Save~~ |\n\n---\n\n\
        <p align=\"center\">raw <b>html</b></p>\n\n~~~\nunterminated\n";

#[test]
fn a_whole_readme() {
    let blocks = parse(README);
    sound(README, "readme");
    assert_eq!(blocks.len(), 14, "{blocks:#?}");
    assert_eq!(blocks[0], Block::Heading(1, "Light IDE".into()));
    assert_eq!(blocks[3], Block::Code("./install.sh --prefix ~/.local\n# not a heading".into()));
    assert_eq!(blocks[5], item(0, "2.", "Press `⌘O` and pick a file"));
    assert_eq!(blocks[8], item(1, "•", "nested _item_ with snake_case"));
    assert_eq!(blocks[9], Block::Quote("Quoted text over two lines".into()));
    assert_eq!(blocks[10], table(&[&["Key", "Action"], &["⌘O", "Open"], &["⌘S", "~~Save~~"]]));
    assert_eq!(
        blocks[11..],
        [Block::Rule, para("<p align=\"center\">raw <b>html</b></p>"), Block::Code("unterminated".into())]
    );
    let Block::Paragraph(first) = &blocks[1] else { panic!("{:?}", blocks[1]) };
    let found = spans(first);
    assert!(found.contains(&link("the docs", "https://example.com/docs")), "{found:?}");
    assert!(found.contains(&Span::Italic("[image: screenshot]".into())), "{found:?}");
}

#[test]
fn every_block_is_drawn() {
    let blocks = parse(README);
    let ctx = egui::Context::default();
    let mut clicked = Some(String::new());
    let mut output = ctx.run_ui(Default::default(), |ui| clicked = show(ui, &blocks, 14.0));
    output.textures_delta.clear();
    assert_eq!(clicked, None, "nothing was clicked");
    let mut output = ctx.run_ui(Default::default(), |ui| clicked = show(ui, &[], 14.0));
    output.textures_delta.clear();
    assert_eq!(clicked, None);
}

#[test]
fn fuzz_damaged_documents() {
    use crate::fuzz::Rng;
    const PIECES: [&str; 44] = [
        "# ",
        "## ",
        "####### ",
        "- ",
        "  - ",
        "* ",
        "1. ",
        "12) ",
        "[ ] ",
        "[x] ",
        "> ",
        "```",
        "~~~",
        "|",
        " | ",
        "---",
        "|---|",
        "|:-:|",
        "**",
        "*",
        "_",
        "__",
        "~~",
        "`",
        "[",
        "]",
        "(",
        ")",
        "![",
        "](",
        "\n",
        "\n\n",
        "\r\n",
        " ",
        "  ",
        "\t",
        "word",
        "snake_case",
        "é",
        "😀",
        "<b>",
        "http://x.y",
        "#",
        "-",
    ];
    for seed in [81, 82] {
        let mut rng = Rng::new(seed);
        for round in 0..1000 {
            let doc = match rng.below(3) {
                0 => rng.damage(README),
                1 => String::from_utf8_lossy(&rng.bytes(120)).into_owned(),
                _ => rng.text(&PIECES, 50),
            };
            let what = format!("seed {seed} round {round}: {doc:?}");
            sound(&doc, &what);
            // The same whatever ends its lines.
            if !doc.contains('\r') {
                assert_eq!(parse(&doc.replace('\n', "\r\n")), parse(&doc), "{what}");
            }
            for line in doc.lines() {
                spans(line);
            }
            spans(&doc);
        }
    }
}

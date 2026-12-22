//! Reformat Code (⌘⌥L, as in Android Studio, and ⌘⇧L): lays out the
//! whitespace of a Kotlin, Java, Gradle, Swift, Objective-C, Dart or JSON
//! file. Rust is left to rustfmt, which every Rust project runs. There is no parser behind it, and it changes no code:
//!
//! - each line is indented from the brackets open before it, one step past
//!   the line that opened the innermost; a line that starts by closing one
//!   goes back to that line's indent;
//! - a line that goes on from the one before (`.map { }` in a chain, after a
//!   trailing `=`, `->`, `+`, `&&` and the like) is indented one step more;
//! - spaces at line ends go, as do blank lines before a closing brace and
//!   more than two in a row, and the file ends with one line break.
//!
//! Strings, multi-line ones included, are left as they are; so is the text
//! of a block comment, but for its `*` margin. Spaces inside a line are not
//! touched.
//!
//! The indent step, tabs and line endings are the ones the file already uses.
//! With lines selected only those change, laid out from the code around them
//! as it stands.

use crate::highlight::Syntax;

/// Whether a file of `syntax` can be reformatted.
pub fn supports(syntax: Syntax) -> bool {
    matches!(
        syntax,
        Syntax::Kotlin | Syntax::Java | Syntax::Groovy | Syntax::Swift | Syntax::ObjC | Syntax::Dart | Syntax::Json
    )
}

/// Where the scan is at the end of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Code,
    /// In a string: its quote, whether it is a `"""` one, and how many
    /// `${` templates it is inside of, counted on the stack instead.
    Str {
        quote: char,
        raw: bool,
    },
    /// In a Swift raw string, `#"…"#`: no escapes, and it ends at a `"`
    /// with as many `#` after it.
    Raw(usize),
    /// In a block comment, this many deep (Kotlin, Swift and Dart
    /// nest them).
    Comment(u32),
}

/// What the scan keeps from line to line.
struct Scan {
    syntax: Syntax,
    /// The lexical places it is in, innermost last: a string inside a
    /// template inside a string is three.
    states: Vec<State>,
    /// The open brackets, with the indent (in columns) of the line that
    /// opened each. A `${` template is a `$`.
    open: Vec<(char, usize)>,
}

impl Scan {
    fn state(&self) -> State {
        *self.states.last().unwrap_or(&State::Code)
    }

    fn nests(&self) -> bool {
        matches!(self.syntax, Syntax::Kotlin | Syntax::Swift | Syntax::Dart)
    }

    /// Whether `'` starts a string, not a character.
    fn single_quote_strings(&self) -> bool {
        matches!(self.syntax, Syntax::Dart | Syntax::Groovy)
    }

    /// Whether the `"` at `at` opens a Swift raw string, `#"`, and with
    /// how many `#`.
    fn raw_opening(&self, chars: &[char], at: usize) -> Option<usize> {
        let hashes = chars[..at].iter().rev().take_while(|c| **c == '#').count();
        let before = at - hashes;
        let after_word = before > 0 && (chars[before - 1].is_alphanumeric() || chars[before - 1] == '_');
        (self.syntax == Syntax::Swift && hashes > 0 && !after_word).then_some(hashes)
    }

    /// Reads `line`, which is indented `indent` columns. A bracket it opens
    /// after closing one opened on an earlier line counts from that line:
    /// the body of `fun f(\n    a: Int,\n) {` from `fun`.
    fn line(&mut self, line: &str, indent: usize) {
        let mut indent = indent;
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            let next = chars.get(i + 1).copied();
            match self.state() {
                State::Comment(depth) => {
                    if c == '*' && next == Some('/') {
                        self.states.pop();
                        if depth > 1 {
                            self.states.push(State::Comment(depth - 1));
                        }
                        i += 1;
                    } else if c == '/' && next == Some('*') && self.nests() {
                        self.states.pop();
                        self.states.push(State::Comment(depth + 1));
                        i += 1;
                    }
                }
                State::Raw(hashes) => {
                    if c == '"' && (1..=hashes).all(|k| chars.get(i + k) == Some(&'#')) {
                        self.states.pop();
                        i += hashes;
                    }
                }
                State::Str { quote, raw } => {
                    let template = match self.syntax {
                        Syntax::Kotlin | Syntax::Dart | Syntax::Groovy => c == '$' && next == Some('{'),
                        Syntax::Swift => c == '\\' && next == Some('('),
                        _ => false,
                    };
                    if template {
                        self.open.push(('$', indent));
                        self.states.push(State::Code);
                        i += 1;
                    } else if c == '\\' && !raw {
                        i += 1;
                    } else if raw && c == '"' && chars.get(i + 1..i + 3) == Some(&['"', '"']) {
                        // A run of more quotes ends on its last three.
                        let mut end = i + 3;
                        while chars.get(end) == Some(&'"') {
                            end += 1;
                        }
                        self.states.pop();
                        i = end - 1;
                    } else if !raw && c == quote {
                        self.states.pop();
                    }
                }
                State::Code => {
                    if c == '/' && next == Some('/') {
                        return;
                    }
                    if c == '/' && next == Some('*') {
                        self.states.push(State::Comment(1));
                        i += 1;
                    } else if let Some(hashes) = c.eq(&'"').then(|| self.raw_opening(&chars, i)).flatten() {
                        self.states.push(State::Raw(hashes));
                    } else if c == '"' {
                        let raw = self.syntax != Syntax::Json && chars.get(i + 1..i + 3) == Some(&['"', '"']);
                        self.states.push(State::Str { quote: '"', raw });
                        if raw {
                            i += 2;
                        }
                    } else if c == '\'' {
                        if self.single_quote_strings() {
                            let raw = chars.get(i + 1..i + 3) == Some(&['\'', '\'']);
                            if !raw {
                                self.states.push(State::Str { quote: '\'', raw: false });
                            }
                            // A ''' string is rare enough to leave unread.
                        } else if next == Some('\\') {
                            // '\n', '\u0041': up to the next quote.
                            let close = chars[i + 2..].iter().take(8).position(|&c| c == '\'');
                            i += close.map_or(0, |p| p + 2);
                        } else if chars.get(i + 2) == Some(&'\'') {
                            i += 2;
                        }
                    } else if matches!(c, '(' | '[' | '{') {
                        self.open.push((c, indent));
                    } else if matches!(c, ')' | ']' | '}') {
                        let opener = match c {
                            ')' => '(',
                            ']' => '[',
                            _ => '{',
                        };
                        if c == '}' && self.open.last().is_some_and(|(o, _)| *o == '$') && self.states.len() > 1 {
                            // The end of a `${}` template: back in the string.
                            self.open.pop();
                            self.states.pop();
                        } else if c == ')'
                            && self.syntax == Syntax::Swift
                            && self.open.last().is_some_and(|(o, _)| *o == '$')
                        {
                            self.open.pop();
                            self.states.pop();
                        } else if self.open.last().is_some_and(|(o, _)| *o == opener) {
                            if let Some((_, from)) = self.open.pop() {
                                indent = indent.min(from);
                            }
                        }
                    }
                }
            }
            i += 1;
        }
    }
}

/// How many steps in from its line the lines inside a bracket go: Java
/// wraps arguments and parameters a continuation (two steps) in.
fn steps_in(opener: char, syntax: Syntax) -> usize {
    match (opener, syntax) {
        ('(' | '[', Syntax::Java) => 2,
        _ => 1,
    }
}

/// How many steps a line that goes on from the one before is indented.
fn steps_on(syntax: Syntax) -> usize {
    if syntax == Syntax::Java {
        2
    } else {
        1
    }
}

/// Whether `code` is `if (…)`, `for (…)`, `while (…)` or `else` with
/// nothing after: the next line is its body.
fn heads_a_body(code: &str) -> bool {
    let code = code.trim();
    let code = code.strip_prefix('}').unwrap_or(code).trim_start();
    if code == "else" {
        return true;
    }
    let rest = ["else if", "if", "for", "while"]
        .iter()
        .find_map(|k| code.strip_prefix(k).filter(|r| r.trim_start().starts_with('(')));
    let Some(rest) = rest else { return false };
    let rest = rest.trim_start();
    let mut depth = 0;
    for (i, c) in rest.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return rest[i + 1..].trim().is_empty();
                }
            }
            _ => {}
        }
    }
    false
}

/// Whether `trimmed` is a `case …:` or `default:` label.
fn is_label(trimmed: &str, code: &str) -> bool {
    (trimmed.starts_with("case ") || trimmed.starts_with("default")) && code.trim_end().ends_with(':')
}

/// The closing brackets `trimmed` starts with, as far as they close what is
/// open: the indent of the line that opened the last of them.
fn closes_to(trimmed: &str, open: &[(char, usize)]) -> Option<usize> {
    let mut depth = open.len();
    let mut to = None;
    for c in trimmed.chars() {
        let opener = match c {
            ')' => '(',
            ']' => '[',
            '}' => '{',
            _ => break,
        };
        match depth.checked_sub(1).map(|d| (d, open[d])) {
            Some((d, (o, indent))) if o == opener => {
                depth = d;
                to = Some(indent);
            }
            _ => break,
        }
    }
    to
}

/// Whether a line that starts with `trimmed` carries on a chain of calls
/// or of `?:`, `&&` and `||` from the line before.
fn chains(trimmed: &str, syntax: Syntax) -> bool {
    // Java wraps before any operator: `+ "text"`, `? a`, `: b`.
    let java = syntax == Syntax::Java && ["+ ", "- ", "* ", "/ ", "? ", ": "].iter().any(|op| trimmed.starts_with(op));
    syntax != Syntax::Json
        && (java
            || trimmed.starts_with('.') && !trimmed.starts_with("...")
            || ["?.", "?:", "&&", "||"].iter().any(|op| trimmed.starts_with(op)))
}

/// Whether `trimmed` is a Kotlin property's `get()` or `set(…)`, which
/// goes a step in from the property.
fn is_accessor(trimmed: &str, syntax: Syntax) -> bool {
    if syntax != Syntax::Kotlin {
        return false;
    }
    let modifiers = ["inline", "private", "internal", "protected", "public", "override", "final", "open"];
    let mut rest = trimmed;
    loop {
        let word = rest.split(|c: char| c.is_whitespace()).next().unwrap_or("");
        if word.is_empty() || !(word.starts_with('@') && !word.contains('(') || modifiers.contains(&word)) {
            break;
        }
        rest = rest[word.len()..].trim_start();
    }
    ["get()", "get(", "set(", "set "].iter().any(|a| rest.starts_with(a)) || rest == "set"
}

/// Whether the code of a line ending in `code` goes on on the next one.
fn goes_on(code: &str, syntax: Syntax) -> bool {
    if syntax == Syntax::Json {
        return false;
    }
    let code = code.trim_end();
    let ends = ["=", "->", "+", "-", "&&", "||", "?:", "=>"];
    // A Kotlin declaration wrapped before its supertypes or return type.
    let colon = syntax == Syntax::Kotlin && code.ends_with(':') && !code.ends_with("::");
    (colon || ends.iter().any(|e| code.ends_with(e)))
        && !["==", "!=", "<=", ">=", "++", "--"].iter().any(|e| code.ends_with(e))
}

/// The text of `line` that is code, its comment cut off, roughly: enough to
/// see how it ends.
fn code_of(line: &str) -> &str {
    match line.find("//") {
        Some(at) if !line[..at].contains('"') => &line[..at],
        _ => line,
    }
}

/// The indent step of a file of `syntax`: two spaces for Dart and for JSON
/// that uses two, four otherwise.
fn step(text: &str, syntax: Syntax) -> usize {
    match syntax {
        Syntax::Dart => 2,
        Syntax::Json => {
            let first = text.lines().map(|l| l.len() - l.trim_start_matches(' ').len()).find(|&n| n > 0);
            if first == Some(2) {
                2
            } else {
                4
            }
        }
        _ => 4,
    }
}

/// How a file is indented.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Indent {
    /// The columns of a step.
    unit: usize,
    /// Written with tabs, each a step.
    tabs: bool,
}

impl Indent {
    /// The columns of the blanks `line` starts with.
    fn width(self, line: &str) -> usize {
        let blanks = line.chars().take_while(|c| matches!(c, ' ' | '\t'));
        blanks.map(|c| if c == '\t' { self.unit } else { 1 }).sum()
    }

    fn of(self, columns: usize) -> String {
        if self.tabs {
            "\t".repeat(columns / self.unit) + &" ".repeat(columns % self.unit)
        } else {
            " ".repeat(columns)
        }
    }
}

/// How the lines of `text` outside `selected` are indented: by what they most
/// often go in, or the usual step for `syntax` when that does not say.
fn indent_in_use(text: &str, syntax: Syntax, selected: Option<(usize, usize)>) -> Indent {
    let usual = step(text, syntax);
    let mut votes = [0usize; 5];
    let (mut tabbed, mut spaced, mut last) = (0, 0, 0);
    for (i, line) in text.lines().enumerate() {
        let trimmed = line.trim_start_matches([' ', '\t']);
        let inside = selected.is_some_and(|(first, last)| (first..=last).contains(&i));
        if inside || trimmed.trim().is_empty() || trimmed.starts_with('*') {
            continue;
        }
        if line.starts_with('\t') {
            tabbed += 1;
            continue;
        }
        let indent = line.len() - trimmed.len();
        spaced += usize::from(indent > 0);
        if let Some(votes) = indent.checked_sub(last).filter(|by| *by > 1).and_then(|by| votes.get_mut(by)) {
            *votes += 1;
        }
        last = indent;
    }
    if tabbed > spaced {
        return Indent { unit: usual, tabs: true };
    }
    // A line or two is no habit.
    let unit = [2, 4].into_iter().find(|&n| votes[n] >= 2 && votes[n] > votes[usual]).unwrap_or(usual);
    Indent { unit, tabs: false }
}

/// What one step of indentation is in `text`: a tab, or some spaces.
pub fn indent_step(text: &str, syntax: Syntax) -> String {
    let indent = indent_in_use(text, syntax, None);
    indent.of(indent.unit)
}

/// The line ending `text` uses, going by its first.
fn ending(text: &str) -> &'static str {
    if text.split_inclusive('\n').next().is_some_and(|line| line.ends_with("\r\n")) {
        "\r\n"
    } else {
        "\n"
    }
}

/// `text` reformatted; None when nothing changes or `syntax` is not one
/// this can lay out.
pub fn reformat(text: &str, syntax: Syntax) -> Option<String> {
    if !supports(syntax) {
        return None;
    }
    let mut tidy = tidy(lay_out(text, syntax, indent_in_use(text, syntax, None), None));
    while tidy.last().is_some_and(String::is_empty) {
        tidy.pop();
    }
    let mut result = tidy.join(ending(text));
    if !result.is_empty() {
        result.push_str(ending(text));
    }
    (result != text).then_some(result)
}

/// `text` with only the lines `from` to `to` (from 1) reformatted, and the
/// last line they take up now. The other lines are left byte for byte.
pub fn reformat_lines(text: &str, syntax: Syntax, (from, to): (u32, u32)) -> Option<(String, u32)> {
    if !supports(syntax) {
        return None;
    }
    let whole: Vec<&str> = text.split_inclusive('\n').collect();
    let first = (from as usize).checked_sub(1)?;
    let last = (to as usize).min(whole.len()).checked_sub(1).filter(|last| *last >= first)?;
    let selected = (first, last);
    let laid = lay_out(text, syntax, indent_in_use(text, syntax, Some(selected)), Some(selected));
    let lines = tidy(laid.into_iter().skip(first).take(last + 1 - first).collect());
    let ending = ending(text);
    let mut result = whole[..first].concat();
    result.push_str(&lines.join(ending));
    if whole[last].ends_with('\n') && !lines.is_empty() {
        result.push_str(ending);
    }
    result.push_str(&whole[last + 1..].concat());
    (result != text).then_some((result, (first + lines.len().max(1)) as u32))
}

/// Each line of `text` laid out as `indent` says, and whether it
/// is kept as it is (inside a string or a comment). With `only`, the lines
/// outside it (from 0, both ends in) stay, and the others go by where those are.
fn lay_out(text: &str, syntax: Syntax, indent: Indent, only: Option<(usize, usize)>) -> Vec<(String, bool)> {
    let unit = indent.unit;
    let mut scan = Scan { syntax, states: Vec::new(), open: Vec::new() };
    let mut out: Vec<(String, bool)> = Vec::new();
    // How the last line of code ended, and how many brackets were open
    // before it.
    let mut last_code = String::new();
    let mut open_before_last = 0;
    // How many brackets were open at each `case …:` still running.
    let mut cases: Vec<usize> = Vec::new();
    // For each count of open brackets: the indent of the last line that
    // started there, and of the chain running there, if one is.
    let mut started: Vec<usize> = Vec::new();
    let mut chain: Vec<Option<usize>> = Vec::new();
    let lines: Vec<&str> = text.lines().map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    // Whether line `i` only leads into the one after it: an annotation or
    // a comment, which then go where that line goes.
    let leads_in = |i: usize| {
        let t = lines[i].trim();
        t.starts_with("//")
            || t.starts_with("/*")
            || t.starts_with('*')
            || t.split_whitespace().all(|w| w.starts_with('@')) && !t.is_empty()
    };
    let before_accessor = |i: usize| {
        let mut j = i + 1;
        while j < lines.len() && (lines[j].trim().is_empty() || leads_in(j)) {
            j += 1;
        }
        leads_in(i) && lines.get(j).is_some_and(|l| is_accessor(l.trim_start(), syntax))
    };
    for (i, &line) in lines.iter().enumerate() {
        let state = scan.state();
        let stays = only.is_some_and(|(first, last)| i < first || i > last);
        if matches!(state, State::Str { .. } | State::Raw(_)) {
            out.push((line.to_string(), true));
            scan.line(line, 0);
            continue;
        }
        let trimmed = line.trim_start_matches([' ', '\t']);
        let base = scan.open.last().map_or(0, |(o, indent)| indent + steps_in(*o, syntax) * unit);
        if let State::Comment(_) = state {
            let shown = if trimmed.starts_with('*') {
                format!("{} {}", indent.of(base), trimmed.trim_end())
            } else {
                line.trim_end().to_string()
            };
            out.push((shown, true));
            scan.line(line, base);
            continue;
        }
        if trimmed.trim().is_empty() {
            out.push((String::new(), false));
            continue;
        }
        let mut level = closes_to(trimmed, &scan.open).unwrap_or(base);
        let closing = closes_to(trimmed, &scan.open).is_some();
        let opened_on_last = scan.open.len() > open_before_last;
        let before = scan.open.len();
        let label =
            is_label(trimmed, code_of(trimmed)) && matches!(syntax, Syntax::Java | Syntax::Dart | Syntax::Groovy);
        while cases.last().is_some_and(|&depth| depth > before || (label || closing) && depth == before) {
            cases.pop();
        }
        if !closing && !label && cases.last() == Some(&before) {
            level += unit;
        }
        let body = heads_a_body(&last_code) && !opened_on_last && !trimmed.starts_with('{');
        if started.len() <= before {
            started.resize(before + 1, 0);
            chain.resize(before + 1, None);
        }
        // A declaration wrapped at its `:`: its body counts from its line.
        let mut anchor = None;
        if !closing {
            if chains(trimmed, syntax) {
                level = chain[before].unwrap_or(started[before].max(level) + steps_on(syntax) * unit);
                chain[before] = Some(level);
            } else if goes_on(&last_code, syntax) && !opened_on_last {
                let from = started[before].max(level);
                level = from + steps_on(syntax) * unit;
                if last_code.trim_end().ends_with(':') {
                    anchor = Some(from);
                }
                chain[before] = None;
            } else {
                if is_accessor(trimmed, syntax) || before_accessor(i) || body {
                    level += unit;
                } else {
                    chain[before] = None;
                }
            }
        }
        if stays {
            level = indent.width(line);
            chain[before] = chain[before].map(|_| level);
        }
        if !closing && !chains(trimmed, syntax) {
            started[before] = level;
        }
        if label {
            cases.push(before);
        }
        scan.line(trimmed, anchor.unwrap_or(level));
        let in_string = matches!(scan.state(), State::Str { .. });
        let rest = if in_string { trimmed } else { trimmed.trim_end() };
        out.push((format!("{}{rest}", indent.of(level)), false));
        if scan.state() == State::Code {
            last_code = code_of(trimmed).to_string();
        }
        open_before_last = before;
    }
    out
}

/// The lines with their blank ones thinned out: none before a closing brace
/// and at most two in a row.
fn tidy(out: Vec<(String, bool)>) -> Vec<String> {
    let mut tidy: Vec<String> = Vec::with_capacity(out.len());
    let mut blank_run = 0;
    for (line, kept) in out {
        if kept {
            blank_run = 0;
            tidy.push(line);
            continue;
        }
        if line.is_empty() {
            blank_run += 1;
            if blank_run <= 2 {
                tidy.push(line);
            }
            continue;
        }
        if line.trim_start().starts_with('}') {
            while tidy.last().is_some_and(String::is_empty) {
                tidy.pop();
            }
        }
        blank_run = 0;
        tidy.push(line);
    }
    tidy
}

#[cfg(test)]
#[path = "./format_test.rs"]
mod format_test;

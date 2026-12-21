//! Works out which class a member belongs to from the text around it, so that
//! "find usages" of `NoiseFloor.update` does not list every `update` in the
//! project. There is no type inference here: a receiver's type is known only
//! when the same file spells it out (`floor: NoiseFloor`, `floor = NoiseFloor(`).

/// What a member is called on: the `floor` in `floor.update()`.
#[derive(Debug, PartialEq)]
pub enum Receiver {
    /// `update()`: a call on the enclosing class.
    None,
    This,
    Name(String),
    /// `make().update()`, `list[0].update()`: nothing to look up.
    Unknown,
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

/// Byte offset in `line` of the occurrence of `name` at, or nearest to, the
/// 1-based column `col`.
pub fn name_offset(line: &str, name: &str, col: u32) -> Option<usize> {
    let b = line.as_bytes();
    let col = col.saturating_sub(1) as usize;
    line.match_indices(name)
        .map(|(i, _)| i)
        .filter(|&i| (i == 0 || !is_word(b[i - 1])) && b.get(i + name.len()).is_none_or(|c| !is_word(*c)))
        .min_by_key(|&i| if (i..=i + name.len()).contains(&col) { 0 } else { 1 + i.abs_diff(col) })
}

/// The receiver of the name that starts at byte `at` of `line`.
pub fn receiver(line: &str, at: usize) -> Receiver {
    let b = line.as_bytes();
    let mut i = at.min(b.len());
    let reference = i > 1 && b[i - 1] == b':' && b[i - 2] == b':';
    if !reference && (i == 0 || b[i - 1] != b'.') {
        return Receiver::None;
    }
    i -= if reference { 2 } else { 1 };
    // `a?.b`, `a!!.b`
    while i > 0 && (b[i - 1] == b'?' || b[i - 1] == b'!') {
        i -= 1;
    }
    let end = i;
    while i > 0 && is_word(b[i - 1]) {
        i -= 1;
    }
    match &line[i..end] {
        // `::update` is a reference to a member of this class or a function.
        "" if reference && (i == 0 || matches!(b[i - 1], b' ' | b'(' | b',' | b'=' | b'{')) => Receiver::None,
        "" => Receiver::Unknown,
        "this" | "super" => Receiver::This,
        name if name.as_bytes()[0].is_ascii_digit() => Receiver::Unknown,
        name => Receiver::Name(name.to_string()),
    }
}

/// Last segment of a dotted type that starts at `text`, if it looks like a
/// class name, with what follows it.
fn type_at(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start_matches([' ', '\t']);
    let end = text.bytes().position(|c| !(is_word(c) || c == b'.')).unwrap_or(text.len());
    let last = text[..end].rsplit('.').next()?;
    last.as_bytes().first()?.is_ascii_uppercase().then_some((last, &text[end..]))
}

/// The type `ident` is declared with somewhere in `text`: `ident: Type`,
/// `ident = Type(…)`, or Java's `Type ident`. A capitalised `ident` is taken
/// to be a type itself (an object, a companion or a static call).
pub fn declared_type(text: &str, ident: &str) -> Option<String> {
    if ident.as_bytes().first()?.is_ascii_uppercase() {
        return Some(ident.to_string());
    }
    let b = text.as_bytes();
    let mut java = None;
    for (i, _) in text.match_indices(ident) {
        let end = i + ident.len();
        if (i > 0 && (is_word(b[i - 1]) || b[i - 1] == b'.')) || b.get(end).is_some_and(|c| is_word(*c)) {
            continue;
        }
        let rest = text[end..].trim_start_matches([' ', '\t']);
        if let Some(after) = rest.strip_prefix(':') {
            if !after.starts_with(':') {
                if let Some((ty, _)) = type_at(after) {
                    return Some(ty.to_string());
                }
            }
        } else if let Some(after) = rest.strip_prefix('=') {
            if !after.starts_with('=') {
                if let Some((ty, tail)) = type_at(after) {
                    if tail.starts_with('(') || tail.starts_with('<') {
                        return Some(ty.to_string());
                    }
                }
            }
        }
        // `NoiseFloor floor;` or `NoiseFloor floor =`
        if java.is_none() && matches!(rest.as_bytes().first(), Some(b';' | b'=' | b',' | b')')) {
            let before = text[..i].trim_end_matches(' ');
            if before.len() < i {
                let start = before.bytes().rposition(|c| !is_word(c)).map_or(0, |p| p + 1);
                let word = &before[start..];
                if word.as_bytes().first().is_some_and(|c| c.is_ascii_uppercase()) {
                    java = Some(word.to_string());
                }
            }
        }
    }
    java
}

/// Why `name`, at byte `at` of `line` in the file `text`, has no declaration
/// in the project: where the file says it comes from, in a sentence or two.
/// In Kotlin (`kotlin`), a name of the libraries completion knows says which
/// one, and its version.
/// The library type the name at `at` in `line` is looked up on, when the
/// file shows it: `client.onJsAlert` with `client: WebViewClient`.
pub fn library_receiver(text: &str, line: &str, at: usize, kotlin: bool) -> Option<String> {
    let Receiver::Name(x) = receiver(line, at) else { return None };
    let ty = declared_type(text, &x).filter(|_| kotlin)?;
    crate::library::pack().knows(&ty).then_some(ty)
}

pub fn origin(text: &str, line: &str, at: usize, name: &str, kotlin: bool) -> String {
    let lead = format!("{name} isn't declared in this project.");
    const LIBRARY: &str = "library sources aren't indexed";
    let imports: Vec<(&str, &str)> = text
        .lines()
        .map(str::trim)
        .filter_map(|l| l.strip_prefix("import "))
        .map(|l| l.trim_start_matches("static ").trim_end_matches(';').trim())
        .map(|l| match l.split_once(" as ") {
            Some((path, alias)) => (path.trim(), alias.trim()),
            None => (l, l.rsplit('.').next().unwrap_or(l)),
        })
        .collect();
    let start = line.trim_start();
    if start.starts_with("package ") || (start.starts_with("import ") && !imports.iter().any(|(_, n)| *n == name)) {
        return format!("{name} is part of a package name.");
    }
    if !start.starts_with("import ") && !matches!(receiver(line, at), Receiver::None) {
        // `context.display` with `context: Context` in the file: which one.
        let ty = match receiver(line, at) {
            Receiver::Name(x) if kotlin => declared_type(text, &x),
            _ => None,
        };
        let pack = crate::library::pack();
        let member = ty.and_then(|ty| pack.on_type(&ty).into_iter().map(|(n, _)| *n).find(|n| n.name == name));
        if let Some(n) = member {
            return format!(
                "{lead} It's {}. Library sources aren't indexed, so there's no file to open.",
                pack.describe(&n)
            );
        }
        if let Some(ty) = library_receiver(text, line, at, kotlin) {
            return format!(
                "{name} isn't a member of {ty}, nor of its supertypes, at the library versions offered, and the \
                 project has no extension by that name on it."
            );
        }
        return format!("{lead} It's a member of a library type, and {LIBRARY}.");
    }
    // One of the libraries completion knows: say which, and its version.
    let known = |package: &str| {
        let pack = crate::library::pack();
        // `MutableStateFlow` is a type before it is the function that makes one.
        let mut same = pack.named(name).filter(|n| kotlin && n.package == package).collect::<Vec<_>>();
        same.sort_by_key(|n| n.is_value());
        same.first().map(|n| {
            format!("{lead} It's {}. Library sources aren't indexed, so there's no file to open.", pack.describe(n))
        })
    };
    if let Some((path, _)) = imports.iter().find(|(_, n)| *n == name) {
        if let Some(known) = path.rsplit_once('.').and_then(|(package, _)| known(package)) {
            return known;
        }
        return match path.rsplit_once('.') {
            Some((package, _)) => format!("{lead} It's imported from {package}: a library, and {LIBRARY}."),
            None => format!("{lead} It's imported from a library, and {LIBRARY}."),
        };
    }
    let by_default = crate::library::pack().named(name).find(|n| {
        crate::library::imported_by_default(n.package)
            || imports.iter().any(|(p, _)| p.strip_suffix(".*") == Some(n.package))
    });
    if let Some(known) = by_default.and_then(|n| known(n.package)) {
        return known;
    }
    let wild: Vec<&str> = imports.iter().map(|(p, _)| *p).filter(|p| p.ends_with(".*")).take(3).collect();
    let mut from = "the Kotlin or Java standard library".to_string();
    if !wild.is_empty() {
        from.push_str(&format!(", or from {}", wild.join(", ")));
    }
    if name.as_bytes().first().is_some_and(u8::is_ascii_uppercase) {
        format!("{lead} No import names it, so it comes from {from}, and {LIBRARY}.")
    } else {
        format!("{lead} No import names it: it comes from {from}, or it's a local name this editor doesn't follow, such as a loop variable.")
    }
}

/// The type of a one-line initialiser, when it can be read off the text with
/// no doubt worth mentioning: a literal, a constructor call, a comparison.
pub fn guess_type(init: &str) -> Option<String> {
    let e = init.trim().trim_end_matches(';').trim();
    let b = e.as_bytes();
    if e.is_empty()
        || matches!(b[b.len() - 1], b'(' | b'{' | b',' | b'=' | b'+' | b'-' | b'*' | b'/' | b'&' | b'|' | b'.')
    {
        return None;
    }
    if e == "true" || e == "false" {
        return Some("Boolean".to_string());
    }
    // Brackets and quotes balance, and what is outside them all.
    let (mut depth, mut quote, mut top, mut skip) = (0i32, false, String::new(), false);
    for c in e.chars() {
        if std::mem::take(&mut skip) {
            continue;
        }
        match c {
            '\\' if quote => skip = true,
            '"' => {
                quote = !quote;
                top.push('"');
            }
            _ if quote => {}
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ if depth == 0 => top.push(c),
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    }
    if depth != 0 || quote {
        return None;
    }
    let first = e.split(|c: char| !is_word(c as u8) || !c.is_ascii()).next().unwrap_or("");
    if ["if", "when", "try", "return", "throw", "object", "fun"].contains(&first) || top.contains("->") {
        return None;
    }
    // A comparison or a logical operator binds loosest: the whole is a Boolean.
    if ["==", "!=", "&&", "||", " < ", " > ", "<=", ">=", " in ", " is ", " !is ", " !in "]
        .iter()
        .any(|op| top.contains(op))
        || (e.starts_with('!') && !e.starts_with("!!"))
    {
        return Some("Boolean".to_string());
    }
    if top == "\"\"" {
        return Some("String".to_string());
    }
    let digits = e.replace('_', "");
    if !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit()) {
        return Some("Int".to_string());
    }
    if let Some(n) = digits.strip_suffix('L').filter(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())) {
        let _ = n;
        return Some("Long".to_string());
    }
    let decimal = |n: &str| {
        n.contains('.')
            && n.bytes().all(|c| c.is_ascii_digit() || c == b'.')
            && !n.starts_with('.')
            && !n.ends_with('.')
    };
    if let Some(n) = digits.strip_suffix(['f', 'F']) {
        if decimal(n) || (!n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())) {
            return Some("Float".to_string());
        }
    }
    if decimal(&digits) {
        return Some("Double".to_string());
    }
    // `Foo(…)` and nothing after it.
    if first.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
        && top == first
        && e[first.len()..].starts_with('(')
        && e.ends_with(')')
    {
        return Some(first.to_string());
    }
    None
}

/// Whether `text` uses `name` as a whole word.
pub fn mentions(text: &str, name: &str) -> bool {
    let b = text.as_bytes();
    text.match_indices(name)
        .any(|(i, _)| (i == 0 || !is_word(b[i - 1])) && b.get(i + name.len()).is_none_or(|c| !is_word(*c)))
}

#[cfg(test)]
#[path = "./scope_test.rs"]
mod scope_test;

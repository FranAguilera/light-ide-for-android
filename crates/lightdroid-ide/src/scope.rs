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
    if i == 0 || b[i - 1] != b'.' {
        // `::update` is a reference to a member of this class or a function.
        return Receiver::None;
    }
    i -= 1;
    // `a?.b`, `a!!.b`
    while i > 0 && (b[i - 1] == b'?' || b[i - 1] == b'!') {
        i -= 1;
    }
    let end = i;
    while i > 0 && is_word(b[i - 1]) {
        i -= 1;
    }
    match &line[i..end] {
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

/// Whether `text` uses `name` as a whole word.
pub fn mentions(text: &str, name: &str) -> bool {
    let b = text.as_bytes();
    text.match_indices(name)
        .any(|(i, _)| (i == 0 || !is_word(b[i - 1])) && b.get(i + name.len()).is_none_or(|c| !is_word(*c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receivers() {
        let at = |line: &str, name: &str| receiver(line, name_offset(line, name, 1).unwrap());
        assert_eq!(at("floor.update(x)", "update"), Receiver::Name("floor".into()));
        assert_eq!(at("  a.floor?.update(x)", "update"), Receiver::Name("floor".into()));
        assert_eq!(at("floor!!.update(x)", "update"), Receiver::Name("floor".into()));
        assert_eq!(at("update(x)", "update"), Receiver::None);
        assert_eq!(at("this.update(x)", "update"), Receiver::This);
        assert_eq!(at("make().update(x)", "update"), Receiver::Unknown);
        assert_eq!(at("list.map(::update)", "update"), Receiver::None);
        // The occurrence under the cursor wins, and `updated` is another word.
        let line = "updated = a.update(1) + b.update(2)";
        assert_eq!(receiver(line, name_offset(line, "update", 28).unwrap()), Receiver::Name("b".into()));
        assert_eq!(receiver(line, name_offset(line, "update", 13).unwrap()), Receiver::Name("a".into()));
    }

    #[test]
    fn declared_types() {
        let kt = "class A(private val floor: NoiseFloor, val repo: data.Repo?) {\n  \
                  private val gate = NoiseGate(1.0)\n  val list = mutableListOf<Int>()\n  \
                  val flow = MutableStateFlow<State>(State())\n  fun f() { if (gate == other) floor.update() }\n}";
        assert_eq!(declared_type(kt, "floor").as_deref(), Some("NoiseFloor"));
        assert_eq!(declared_type(kt, "repo").as_deref(), Some("Repo"));
        assert_eq!(declared_type(kt, "gate").as_deref(), Some("NoiseGate"));
        assert_eq!(declared_type(kt, "flow").as_deref(), Some("MutableStateFlow"));
        assert_eq!(declared_type(kt, "list"), None);
        assert_eq!(declared_type(kt, "other"), None);
        assert_eq!(declared_type(kt, "Logger").as_deref(), Some("Logger"));
        let java = "class A {\n  private final NoiseFloor floor;\n  void f() { floor.update(); }\n}";
        assert_eq!(declared_type(java, "floor").as_deref(), Some("NoiseFloor"));
        assert!(mentions(kt, "NoiseFloor") && !mentions(kt, "Noise"));
    }
}

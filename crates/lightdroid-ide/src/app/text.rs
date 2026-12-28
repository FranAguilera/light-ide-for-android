//! Converting between char indexes, lines and columns, and finding words.

use super::*;

pub(super) fn char_ranges(text: &str, bytes: &[std::ops::Range<usize>]) -> Vec<(usize, usize)> {
    let (mut chars, mut at) = (0, 0);
    let mut count_to = |to: usize| {
        chars += text[at..to].chars().count();
        at = to;
        chars
    };
    bytes.iter().map(|r| (count_to(r.start), count_to(r.end))).collect()
}

pub(super) fn word_range(text: &str, char_idx: usize) -> Option<(usize, usize)> {
    let byte = edit::byte_of_char(text, char_idx);
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let before = text[..byte].chars().rev().take_while(|c| is_word(*c)).count();
    let after = text[byte..].chars().take_while(|c| is_word(*c)).count();
    (after > 0).then_some((char_idx - before, char_idx + after))
}

/// Line and column (from 1) of a char index.
pub(super) fn line_col(text: &str, char_idx: usize) -> (u32, u32) {
    let (mut line, mut col) = (1u32, 1u32);
    for c in text.chars().take(char_idx) {
        if c == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// Char index of a line and column (from 1), clamped to the line.
pub(super) fn char_index(text: &str, line: u32, col: u32) -> usize {
    let mut index = 0usize;
    for (i, l) in text.split('\n').enumerate() {
        let len = l.chars().count();
        if i as u32 + 1 == line {
            return index + (col.saturating_sub(1) as usize).min(len);
        }
        index += len + 1;
    }
    text.chars().count()
}

pub(super) fn word_at(text: &str, char_idx: usize) -> Option<String> {
    let chars: Vec<char> = {
        // Only the cursor's line is needed.
        let byte = text.char_indices().nth(char_idx).map_or(text.len(), |(b, _)| b);
        let start = text[..byte].rfind('\n').map_or(0, |p| p + 1);
        let end = text[byte..].find('\n').map_or(text.len(), |p| byte + p);
        let col = text[start..byte].chars().count();
        let line: Vec<char> = text[start..end].chars().collect();
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let mut a = col.min(line.len());
        let mut b = a;
        while a > 0 && is_word(line[a - 1]) {
            a -= 1;
        }
        while b < line.len() && is_word(line[b]) {
            b += 1;
        }
        line[a..b].to_vec()
    };
    let word: String = chars.into_iter().collect();
    (!word.is_empty() && !word.chars().next().unwrap().is_numeric()).then_some(word)
}

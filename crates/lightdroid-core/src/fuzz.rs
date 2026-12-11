//! Random input for tests, without a dependency.
//!
//! The generator is seeded, so a failing test fails the same way every time:
//! the seed and the round are enough to see the input again.

// Not every test file uses every helper.
#![allow(dead_code)]

/// xorshift64*: small, fast and good enough to shake out edge cases.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        // Zero would stay zero for ever.
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A number below `n`; zero when `n` is zero.
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }

    /// True about once in `n` calls.
    pub fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    pub fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len())]
    }

    /// Up to `max` pieces from `pieces`, joined. With pieces that are tokens
    /// of a language, this makes text that is nearly, but not quite, valid.
    pub fn text(&mut self, pieces: &[&str], max: usize) -> String {
        let mut out = String::new();
        for _ in 0..self.below(max + 1) {
            out.push_str(self.pick(pieces));
        }
        out
    }

    /// Up to `max` arbitrary bytes.
    pub fn bytes(&mut self, max: usize) -> Vec<u8> {
        (0..self.below(max + 1)).map(|_| self.next() as u8).collect()
    }

    /// `text` with a few characters removed, repeated or replaced, as a
    /// half-typed or damaged file would be. Always valid UTF-8.
    pub fn damage(&mut self, text: &str) -> String {
        let mut chars: Vec<char> = text.chars().collect();
        for _ in 0..1 + self.below(4) {
            if chars.is_empty() {
                break;
            }
            let at = self.below(chars.len());
            match self.below(4) {
                0 => {
                    chars.remove(at);
                }
                1 => chars.insert(at, chars[at]),
                2 => chars[at] = *self.pick(&['{', '}', '(', ')', '"', '<', '>', '\n', '\0', 'é', '\u{1F600}']),
                _ => chars.truncate(at),
            }
        }
        chars.into_iter().collect()
    }
}

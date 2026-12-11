//! Reads an editor colour scheme as JetBrains-style IDEs export it (an
//! `.icls` file): the few colours and settings a theme here has a place for.
//! The file is XML, read loosely: only `scheme`, `colors`, `attributes` and
//! `option` are looked at.

use eframe::egui::Color32;
use std::collections::HashMap;

#[derive(Default, Debug, PartialEq)]
struct Attr {
    fg: Option<Color32>,
    bg: Option<Color32>,
    base: Option<String>,
}

#[derive(Default, Debug)]
pub struct Scheme {
    pub name: String,
    /// The scheme this one takes what it leaves out from, as `Darcula`.
    pub parent: String,
    /// The font the scheme asks for, by name, and its line spacing.
    pub font: String,
    pub line_spacing: Option<f32>,
    colors: HashMap<String, Color32>,
    attrs: HashMap<String, Attr>,
}

/// `RRGGBB`, with or without its leading zeros, or `RRGGBBAA`.
fn colour(value: &str) -> Option<Color32> {
    let value = value.trim().trim_start_matches('#');
    if value.is_empty() || value.len() > 8 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digits = if value.len() > 6 { &value[..6] } else { value };
    let v = u32::from_str_radix(digits, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn unescape(value: &str) -> String {
    value.replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// The name of a tag and its attributes, from what is between `<` and `>`.
fn tag(inside: &str) -> (&str, HashMap<&str, String>) {
    let inside = inside.trim_end_matches('/').trim();
    let end = inside.find(|c: char| c.is_whitespace()).unwrap_or(inside.len());
    let (name, mut rest) = (&inside[..end], &inside[end..]);
    let mut found = HashMap::new();
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq].trim();
        let after = rest[eq + 1..].trim_start();
        let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else { break };
        let Some(close) = after[1..].find(quote) else { break };
        found.insert(key, unescape(&after[1..1 + close]));
        rest = &after[close + 2..];
    }
    (name, found)
}

/// The scheme in `text`, or nothing when it is not one.
pub fn parse(text: &str) -> Option<Scheme> {
    #[derive(PartialEq)]
    enum In {
        Top,
        Colors,
        Attributes,
    }
    let (mut scheme, mut seen, mut within) = (Scheme::default(), false, In::Top);
    let mut current: Option<String> = None;
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        if let Some(comment) = rest.strip_prefix("!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            continue;
        }
        let Some(close) = rest.find('>') else { break };
        let inside = &rest[..close];
        rest = &rest[close + 1..];
        let alone = inside.ends_with('/');
        let (name, mut attrs) = tag(inside);
        match name {
            "scheme" => {
                seen = true;
                scheme.name = attrs.remove("name").unwrap_or_default().trim().to_string();
                scheme.parent = attrs.remove("parent_scheme").unwrap_or_default();
            }
            "/scheme" => break,
            "colors" if !alone => within = In::Colors,
            "attributes" if !alone => within = In::Attributes,
            "/colors" | "/attributes" => (within, current) = (In::Top, None),
            "/option" if within == In::Attributes => current = None,
            "option" if seen => {
                let Some(key) = attrs.remove("name") else { continue };
                let value = attrs.remove("value");
                match within {
                    In::Top => match (key.as_str(), value) {
                        ("EDITOR_FONT_NAME", Some(font)) => scheme.font = font.trim().to_string(),
                        ("LINE_SPACING", Some(spacing)) => {
                            scheme.line_spacing = spacing.trim().parse().ok().filter(|s: &f32| s.is_finite());
                        }
                        _ => {}
                    },
                    In::Colors => {
                        if let Some(c) = value.as_deref().and_then(colour) {
                            scheme.colors.insert(key, c);
                        }
                    }
                    In::Attributes => match (&current, key.as_str()) {
                        (Some(of), "FOREGROUND") => {
                            scheme.attrs.entry(of.clone()).or_default().fg = value.as_deref().and_then(colour);
                        }
                        (Some(of), "BACKGROUND") => {
                            scheme.attrs.entry(of.clone()).or_default().bg = value.as_deref().and_then(colour);
                        }
                        (Some(_), _) => {}
                        (None, _) => {
                            scheme.attrs.entry(key.clone()).or_default().base = attrs.remove("baseAttributes");
                            current = (!alone).then_some(key);
                        }
                    },
                }
            }
            _ => {}
        }
    }
    seen.then_some(scheme)
}

impl Scheme {
    /// One of the scheme's plain colours, as `CARET_ROW_COLOR`.
    pub fn plain(&self, name: &str) -> Option<Color32> {
        self.colors.get(name).copied()
    }

    /// The attribute `name`, or the one it says it is based on.
    fn attr(&self, name: &str, pick: impl Fn(&Attr) -> Option<Color32>) -> Option<Color32> {
        let mut name = name;
        for _ in 0..8 {
            let attr = self.attrs.get(name)?;
            if let Some(c) = pick(attr) {
                return Some(c);
            }
            name = attr.base.as_deref()?;
        }
        None
    }

    /// The text colour of the first of `names` the scheme gives one for.
    pub fn fg(&self, names: &[&str]) -> Option<Color32> {
        names.iter().find_map(|name| self.attr(name, |a| a.fg))
    }

    pub fn bg(&self, names: &[&str]) -> Option<Color32> {
        names.iter().find_map(|name| self.attr(name, |a| a.bg))
    }
}

#[cfg(test)]
#[path = "./scheme_test.rs"]
mod scheme_test;

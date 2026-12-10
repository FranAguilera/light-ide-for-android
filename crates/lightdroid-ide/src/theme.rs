//! Colour themes. One is active at a time; everything that paints asks
//! `theme()` for its colours, so switching takes effect on the next frame.

use eframe::egui::{self, Color32};
use std::sync::atomic::{AtomicUsize, Ordering};

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub struct Theme {
    pub name: &'static str,
    /// The value kept in settings.
    pub key: &'static str,
    pub dark: bool,

    // Editor.
    pub bg_editor: Color32,
    pub bg_current_line: Color32,
    pub bg_match: Color32,
    pub selection: Color32,
    pub line_number: Color32,
    pub indent_guide: Color32,

    // Panels and controls.
    /// Behind the panels: the toolbar, the status bar and the gaps between.
    pub bg_window: Color32,
    pub bg_panel: Color32,
    pub bg_faint: Color32,
    pub bg_code_block: Color32,
    pub line: Color32,
    pub widget: Color32,
    pub widget_hover: Color32,
    pub row_hover: Color32,
    /// Interface text.
    pub strong: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub green: Color32,
    pub red: Color32,
    /// Gutter marks for lines changed since the last commit.
    pub added: Color32,
    pub modified: Color32,

    // Syntax.
    pub text: Color32,
    pub keyword: Color32,
    pub string: Color32,
    pub comment: Color32,
    pub number: Color32,
    pub annotation: Color32,
    /// Functions, declared or called.
    pub function: Color32,
    /// Classes and other type names. Also XML tags.
    pub type_name: Color32,
    /// Properties, where declared and where used.
    pub property: Color32,
    pub parameter: Color32,
    /// The name in `name = value` at a call.
    pub named_argument: Color32,

    // Rendered Markdown.
    pub prose: Color32,
    pub heading: Color32,
    pub quote_bar: Color32,

    // Project tree icons.
    pub icon_grey: Color32,
    pub icon_blue: Color32,
    pub icon_green: Color32,
    pub icon_orange: Color32,
    pub icon_purple: Color32,
    pub icon_yellow: Color32,
}

/// The author's scheme: One Dark flavoured.
const DEFAULT: Theme = Theme {
    name: "Default",
    key: "default",
    dark: true,
    bg_window: rgb(0x1e2025),
    bg_editor: rgb(0x282c34),
    bg_current_line: rgb(0x2c313c),
    bg_match: rgb(0x5c4a1a),
    selection: rgb(0x404859),
    line_number: rgb(0x495162),
    indent_guide: rgb(0x3b4048),
    bg_panel: rgb(0x2b2d30),
    bg_faint: rgb(0x313338),
    bg_code_block: rgb(0x21252b),
    line: rgb(0x393b40),
    widget: rgb(0x393b40),
    widget_hover: rgb(0x43454a),
    row_hover: Color32::from_rgba_premultiplied(10, 10, 10, 10),
    strong: rgb(0xdfe1e5),
    dim: rgb(0x7a7e85),
    accent: rgb(0x3574f0),
    green: rgb(0x5fb865),
    red: rgb(0xdb5c5c),
    added: rgb(0x7fc06e),
    modified: rgb(0xd19a66),
    text: rgb(0xabb2bf),
    keyword: rgb(0xac66d1),
    string: rgb(0x98c379),
    comment: rgb(0x5c6370),
    number: rgb(0xd19a66),
    annotation: rgb(0xe5c07b),
    function: rgb(0x61afef),
    type_name: rgb(0x86b8ea),
    property: rgb(0x74e06c),
    parameter: rgb(0xd19a66),
    named_argument: rgb(0xd19a66),
    prose: rgb(0xc8ccd4),
    heading: rgb(0xe6e8ec),
    quote_bar: rgb(0x4b5263),
    icon_grey: rgb(0x9da0a8),
    icon_blue: rgb(0x56a8f5),
    icon_green: rgb(0x6aab73),
    icon_orange: rgb(0xe09a57),
    icon_purple: rgb(0xb38df0),
    icon_yellow: rgb(0xd5b778),
};

/// The classic dark look of JetBrains-style IDEs (Darcula-like editor colours).
const IDE_DARK: Theme = Theme {
    name: "IDE Dark",
    key: "ide-dark",
    dark: true,
    bg_window: rgb(0x1e1f22),
    bg_editor: rgb(0x2b2b2b),
    bg_current_line: rgb(0x323232),
    bg_match: rgb(0x32593d),
    selection: rgb(0x214283),
    line_number: rgb(0x606366),
    indent_guide: rgb(0x393939),
    bg_panel: rgb(0x2b2d30),
    bg_faint: rgb(0x313338),
    bg_code_block: rgb(0x232323),
    line: rgb(0x393b40),
    widget: rgb(0x393b40),
    widget_hover: rgb(0x43454a),
    row_hover: Color32::from_rgba_premultiplied(10, 10, 10, 10),
    strong: rgb(0xdfe1e5),
    dim: rgb(0x868a91),
    accent: rgb(0x3574f0),
    green: rgb(0x5fb865),
    red: rgb(0xdb5c5c),
    added: rgb(0x549159),
    modified: rgb(0x4a78c2),
    text: rgb(0xa9b7c6),
    keyword: rgb(0xcc7832),
    string: rgb(0x6a8759),
    comment: rgb(0x808080),
    number: rgb(0x6897bb),
    annotation: rgb(0xbbb529),
    function: rgb(0xffc66d),
    type_name: rgb(0xa9b7c6),
    property: rgb(0x9876aa),
    parameter: rgb(0xa9b7c6),
    named_argument: rgb(0x467cda),
    prose: rgb(0xbcbec4),
    heading: rgb(0xdfe1e5),
    quote_bar: rgb(0x4e5157),
    icon_grey: rgb(0x9da0a8),
    icon_blue: rgb(0x56a8f5),
    icon_green: rgb(0x6aab73),
    icon_orange: rgb(0xe09a57),
    icon_purple: rgb(0xb38df0),
    icon_yellow: rgb(0xd5b778),
};

/// The classic light look of JetBrains-style IDEs.
const IDE_LIGHT: Theme = Theme {
    name: "IDE Light",
    key: "ide-light",
    dark: false,
    bg_window: rgb(0xe9ebf0),
    bg_editor: rgb(0xffffff),
    bg_current_line: rgb(0xf5f8fe),
    bg_match: rgb(0xfcd47e),
    selection: rgb(0xa6d2ff),
    line_number: rgb(0xaeb3c2),
    indent_guide: rgb(0xebecf0),
    bg_panel: rgb(0xf7f8fa),
    bg_faint: rgb(0xf0f1f4),
    bg_code_block: rgb(0xf2f3f5),
    line: rgb(0xdfe1e5),
    widget: rgb(0xe7e8ec),
    widget_hover: rgb(0xd9dbe1),
    row_hover: Color32::from_rgba_premultiplied(0, 0, 0, 12),
    strong: rgb(0x1e1f22),
    dim: rgb(0x6c707e),
    accent: rgb(0x3574f0),
    green: rgb(0x208a3c),
    red: rgb(0xdb3b4b),
    added: rgb(0x55a76a),
    modified: rgb(0x4c8ae0),
    text: rgb(0x080808),
    keyword: rgb(0x0033b3),
    string: rgb(0x067d17),
    comment: rgb(0x8c8c8c),
    number: rgb(0x1750eb),
    annotation: rgb(0x9e880d),
    function: rgb(0x00627a),
    type_name: rgb(0x080808),
    property: rgb(0x871094),
    parameter: rgb(0x080808),
    named_argument: rgb(0x4a86e8),
    prose: rgb(0x1e1f22),
    heading: rgb(0x000000),
    quote_bar: rgb(0xc9ccd6),
    icon_grey: rgb(0x6c707e),
    icon_blue: rgb(0x3574f0),
    icon_green: rgb(0x208a3c),
    icon_orange: rgb(0xc27d04),
    icon_purple: rgb(0x834df0),
    icon_yellow: rgb(0xa46704),
};

pub const ALL: [&Theme; 3] = [&DEFAULT, &IDE_DARK, &IDE_LIGHT];

static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static CHANGES: AtomicUsize = AtomicUsize::new(0);

pub fn theme() -> &'static Theme {
    ALL[ACTIVE.load(Ordering::Relaxed)]
}

/// Makes the theme saved as `key` the active one; an unknown key keeps the default.
/// Goes up on every theme change. Text laid out under an earlier value has
/// the old colours, and glyphs from a font atlas that has since been rebuilt.
pub fn generation() -> u64 {
    CHANGES.load(Ordering::Relaxed) as u64
}

pub fn key() -> &'static str {
    theme().key
}

pub fn select(key: &str, ctx: &egui::Context) {
    let index = ALL.iter().position(|t| t.key == key).unwrap_or(0);
    ACTIVE.store(index, Ordering::Relaxed);
    CHANGES.fetch_add(1, Ordering::Relaxed);
    apply(ctx);
}

fn apply(ctx: &egui::Context) {
    let t = theme();
    let (mode, mut v) =
        if t.dark { (egui::Theme::Dark, egui::Visuals::dark()) } else { (egui::Theme::Light, egui::Visuals::light()) };
    let text = egui::Stroke::new(1.0, t.strong);
    v.panel_fill = t.bg_panel;
    v.window_fill = t.bg_panel;
    v.extreme_bg_color = t.bg_editor;
    v.faint_bg_color = t.bg_faint;
    v.selection.bg_fill = t.selection;
    v.selection.stroke = text;
    v.hyperlink_color = t.accent;
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, t.line);
    v.widgets.noninteractive.fg_stroke = text;
    v.widgets.inactive.fg_stroke = text;
    v.widgets.inactive.weak_bg_fill = t.widget;
    v.widgets.inactive.bg_fill = t.widget;
    v.widgets.hovered.weak_bg_fill = t.widget_hover;
    v.widgets.hovered.bg_fill = t.widget_hover;
    // One shape for every control, and no outlines on idle ones.
    let round = egui::CornerRadius::same(6);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
        w.corner_radius = round;
    }
    v.widgets.open.corner_radius = round;
    // Fields are set into the surface they are on, with a fine edge; on a
    // button that edge is the button's own colour and does not show.
    v.text_edit_bg_color = Some(t.bg_window);
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, t.line);
    v.widgets.hovered.bg_stroke = egui::Stroke::NONE;
    v.widgets.active.bg_stroke = egui::Stroke::new(1.0, t.accent);
    v.window_corner_radius = egui::CornerRadius::same(10);
    v.menu_corner_radius = egui::CornerRadius::same(8);
    v.window_stroke = egui::Stroke::new(1.0, t.line);
    ctx.set_theme(mode);
    ctx.set_visuals_of(mode, v);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_distinct_and_the_first_is_the_default() {
        assert_eq!(ALL[0].key, "default");
        for (i, a) in ALL.iter().enumerate() {
            assert!(ALL.iter().skip(i + 1).all(|b| b.key != a.key && b.name != a.name));
        }
    }

    /// Code has to stay readable on its background in every theme.
    #[test]
    fn text_contrasts_with_the_editor() {
        let luma = |c: Color32| 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
        for t in ALL {
            let bg = luma(t.bg_editor);
            for c in [t.text, t.keyword, t.string, t.number, t.function, t.type_name, t.property, t.parameter] {
                assert!((luma(c) - bg).abs() > 60.0, "{}: {c:?}", t.name);
            }
            assert_eq!(luma(t.text) > bg, t.dark, "{}", t.name);
        }
    }
}

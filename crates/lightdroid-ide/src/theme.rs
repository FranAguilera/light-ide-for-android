//! Colour themes. One is active at a time; everything that paints asks
//! `theme()` for its colours, so switching takes effect on the next frame.

use crate::scheme::Scheme;
use eframe::egui::{self, Color32};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use std::sync::Mutex;

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Behind the letters of a search result that match, and those letters: dark
/// on amber, which reads on every theme.
pub const MARK: (Color32, Color32) = (Color32::from_rgb(0xe0, 0xae, 0x55), Color32::from_rgb(0x1e, 0x1f, 0x22));

#[derive(Clone, Copy)]
pub struct Theme {
    pub name: &'static str,
    /// The value kept in settings.
    pub key: &'static str,
    pub dark: bool,
    /// The font file for code, when the theme has one of its own; empty
    /// for the editor's usual font.
    pub code_font: &'static str,
    /// The height of a line of code, in font sizes.
    pub line_spacing: f32,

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
    /// Behind added and removed lines, when not a tint of `added` and `red`.
    pub diff: Option<(Color32, Color32)>,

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
/// One Dark's colours with green properties, set in Monaco with roomy lines.
const EVERGREEN: Theme = Theme {
    name: "Evergreen",
    key: "evergreen",
    dark: true,
    code_font: "/System/Library/Fonts/Monaco.ttf",
    line_spacing: 1.8,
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
    diff: None,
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
    code_font: "",
    line_spacing: 1.5,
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
    diff: None,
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
    code_font: "",
    line_spacing: 1.5,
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
    diff: None,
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

/// A light theme for reviewing changes: red keywords, and pale green and
/// red behind the lines.
const REVIEW_LIGHT: Theme = Theme {
    name: "Review Light",
    key: "review-light",
    dark: false,
    code_font: "/System/Library/Fonts/SFNSMono.ttf",
    line_spacing: 1.7,
    bg_window: rgb(0xeff2f5),
    bg_editor: rgb(0xffffff),
    bg_current_line: rgb(0xf6f8fa),
    bg_match: rgb(0xfae17d),
    selection: rgb(0xb6ddff),
    line_number: rgb(0x818b98),
    indent_guide: rgb(0xe6eaef),
    bg_panel: rgb(0xf6f8fa),
    bg_faint: rgb(0xf0f3f6),
    bg_code_block: rgb(0xf6f8fa),
    line: rgb(0xd1d9e0),
    widget: rgb(0xe6eaef),
    widget_hover: rgb(0xdce1e7),
    row_hover: Color32::from_rgba_premultiplied(0, 0, 0, 12),
    strong: rgb(0x1f2328),
    dim: rgb(0x59636e),
    accent: rgb(0x0969da),
    green: rgb(0x1a7f37),
    red: rgb(0xd1242f),
    added: rgb(0x1a7f37),
    modified: rgb(0x9a6700),
    diff: Some((rgb(0xdafbe1), rgb(0xffebe9))),
    text: rgb(0x1f2328),
    keyword: rgb(0xcf222e),
    string: rgb(0x0a3069),
    comment: rgb(0x59636e),
    number: rgb(0x0550ae),
    annotation: rgb(0x8250df),
    function: rgb(0x8250df),
    type_name: rgb(0x6639ba),
    property: rgb(0x0550ae),
    parameter: rgb(0x1f2328),
    named_argument: rgb(0x0550ae),
    prose: rgb(0x1f2328),
    heading: rgb(0x1f2328),
    quote_bar: rgb(0xd1d9e0),
    icon_grey: rgb(0x59636e),
    icon_blue: rgb(0x0969da),
    icon_green: rgb(0x1a7f37),
    icon_orange: rgb(0xbc4c00),
    icon_purple: rgb(0x8250df),
    icon_yellow: rgb(0x9a6700),
};

/// The first is the one a new installation starts with.
pub const ALL: [&Theme; 4] = [&IDE_DARK, &IDE_LIGHT, &REVIEW_LIGHT, &EVERGREEN];

/// The active theme: none yet for the first of [`ALL`].
static ACTIVE: AtomicPtr<Theme> = AtomicPtr::new(std::ptr::null_mut());
static CHANGES: AtomicUsize = AtomicUsize::new(0);
/// The themes made from imported colour schemes. Each is kept for as long
/// as the program runs, since what is painting may still hold it.
static CUSTOM: Mutex<Vec<&'static Theme>> = Mutex::new(Vec::new());
/// What the key of an imported theme starts with.
const CUSTOM_KEY: &str = "custom:";

thread_local! {
    /// The theme of the window being drawn, when it has one of its own.
    static WINDOW: Cell<Option<&'static Theme>> = const { Cell::new(None) };
}

/// Draws a window in the theme saved as `key`, and leaves the rest of the
/// program in the active one. A key that names no theme, as an empty one,
/// draws it in the active theme too.
pub fn within<R>(key: &str, ctx: &egui::Context, draw: impl FnOnce() -> R) -> R {
    let Some(own) = known(key) else { return draw() };
    WINDOW.set(Some(own));
    apply(ctx);
    let drawn = draw();
    WINDOW.set(None);
    apply(ctx);
    drawn
}

pub fn theme() -> &'static Theme {
    if let Some(own) = WINDOW.get() {
        return own;
    }
    active()
}

/// The theme of the editor, whatever is being drawn.
fn active() -> &'static Theme {
    let active = ACTIVE.load(Ordering::Relaxed);
    // Only ever null or one of the themes, which are never freed.
    if active.is_null() {
        ALL[0]
    } else {
        unsafe { &*active }
    }
}

/// The imported themes, in the order of their names.
pub fn custom() -> Vec<&'static Theme> {
    CUSTOM.lock().map(|list| list.clone()).unwrap_or_default()
}

/// Whether what is being drawn has a theme of its own, not the editor's.
pub fn is_own() -> bool {
    WINDOW.get().is_some()
}

/// The fonts were loaded again: what was laid out before is out of date.
pub fn fonts_changed() {
    CHANGES.fetch_add(1, Ordering::Relaxed);
}

/// Goes up on every theme change. Text laid out under an earlier value has
/// the old colours, and glyphs from a font atlas that has since been rebuilt.
pub fn generation() -> u64 {
    CHANGES.load(Ordering::Relaxed) as u64
}

pub fn key() -> &'static str {
    theme().key
}

/// The theme a saved key stands for: the first for one that is unknown.
fn find(key: &str) -> &'static Theme {
    // What Evergreen was saved as while it was the theme to start with.
    let key = if key == "default" { "evergreen" } else { key };
    known(key).unwrap_or(ALL[0])
}

/// The theme with this key, if there is one.
pub fn known(key: &str) -> Option<&'static Theme> {
    ALL.iter().copied().chain(custom()).find(|t| t.key == key)
}

/// Makes the theme saved as `key` the active one; an unknown key keeps the default.
pub fn select(key: &str, ctx: &egui::Context) {
    ACTIVE.store(std::ptr::from_ref(find(key)).cast_mut(), Ordering::Relaxed);
    CHANGES.fetch_add(1, Ordering::Relaxed);
    apply(ctx);
}

/// Picks the theme for reviews, by its key: any of them, or none for the
/// editor's. `unset` is what the control says then.
pub fn picker(ui: &mut egui::Ui, unset: &str, key: &mut String) {
    let own = known(key);
    egui::ComboBox::from_id_salt("review theme")
        .selected_text(own.map_or(unset, |t| t.name))
        .show_ui(ui, |ui| {
            if ui.selectable_label(own.is_none(), "Same as Editor").clicked() {
                key.clear();
            }
            ui.separator();
            for t in ALL.into_iter().chain(custom()) {
                if ui.selectable_label(own.is_some_and(|own| own.key == t.key), t.name).clicked() {
                    *key = t.key.to_string();
                }
            }
        })
        .response
        .on_hover_text("The colours for reviews: Changes and History, and comparing files");
}

fn luma(c: Color32) -> f32 {
    0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b())
}

/// The file of the font called `name`, when this Mac has it under that name.
fn font_file(name: &str) -> Option<String> {
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
        return None;
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let dirs = ["/System/Library/Fonts", "/System/Library/Fonts/Supplemental", "/Library/Fonts", "~/Library/Fonts"];
    let joined = name.replace(' ', "");
    for dir in dirs {
        for stem in [name, joined.as_str()] {
            for end in [".ttf", "-Regular.ttf", ".otf", "-Regular.otf"] {
                let path = format!("{}/{stem}{end}", dir.replace('~', &home));
                if Path::new(&path).is_file() {
                    return Some(path);
                }
            }
        }
    }
    None
}

/// A theme with the editor colours of `scheme`. What the scheme leaves out,
/// and everything around the editor, is IDE Dark's or IDE Light's, whichever
/// suits the scheme's background.
pub fn from_scheme(scheme: &Scheme, key: &str) -> Theme {
    let ground = scheme.bg(&["TEXT"]);
    let parent = scheme.parent.to_lowercase();
    let dark = ground.map_or(!(parent.contains("light") || parent == "default"), |bg| luma(bg) < 128.0);
    let base = if dark { IDE_DARK } else { IDE_LIGHT };
    let fg = |names: &[&str], or: Color32| scheme.fg(names).unwrap_or(or);
    let text = fg(&["TEXT", "DEFAULT_IDENTIFIER"], base.text);
    let bg_editor = ground.unwrap_or(base.bg_editor);
    // A colour too close to the background to read is left out.
    let fg = |names: &[&str], or: Color32| {
        Some(fg(names, or)).filter(|c| (luma(*c) - luma(bg_editor)).abs() > 40.0).unwrap_or(or)
    };
    // The IDE's line spacing counts from a font's own height; here it is in font sizes.
    let line_spacing = scheme.line_spacing.map_or(base.line_spacing, |s| (s * 1.27).clamp(1.3, 2.0));
    Theme {
        name: Box::leak(scheme.name.clone().into_boxed_str()),
        key: Box::leak(key.to_string().into_boxed_str()),
        dark,
        code_font: font_file(&scheme.font).map_or("", |path| Box::leak(path.into_boxed_str())),
        line_spacing,
        bg_editor,
        bg_current_line: scheme.plain("CARET_ROW_COLOR").unwrap_or(if ground.is_some() {
            bg_editor
        } else {
            base.bg_current_line
        }),
        bg_match: scheme.bg(&["TEXT_SEARCH_RESULT_ATTRIBUTES", "SEARCH_RESULT_ATTRIBUTES"]).unwrap_or(base.bg_match),
        selection: scheme.plain("SELECTION_BACKGROUND").unwrap_or(base.selection),
        line_number: scheme.plain("LINE_NUMBERS_COLOR").unwrap_or(base.line_number),
        indent_guide: scheme.plain("INDENT_GUIDE").unwrap_or(base.indent_guide),
        text: if (luma(text) - luma(bg_editor)).abs() > 40.0 { text } else { base.text },
        keyword: fg(&["KOTLIN_KEYWORD", "DEFAULT_KEYWORD", "JAVA_KEYWORD"], base.keyword),
        string: fg(&["KOTLIN_STRING", "DEFAULT_STRING", "JAVA_STRING"], base.string),
        comment: scheme
            .fg(&["KOTLIN_LINE_COMMENT", "DEFAULT_LINE_COMMENT", "JAVA_LINE_COMMENT"])
            .unwrap_or(base.comment),
        number: fg(&["KOTLIN_NUMBER", "DEFAULT_NUMBER", "JAVA_NUMBER"], base.number),
        annotation: fg(&["KOTLIN_ANNOTATION", "ANNOTATION_NAME_ATTRIBUTES", "DEFAULT_METADATA"], base.annotation),
        function: fg(
            &["KOTLIN_FUNCTION_DECLARATION", "DEFAULT_FUNCTION_DECLARATION", "METHOD_DECLARATION_ATTRIBUTES"],
            base.function,
        ),
        type_name: fg(&["KOTLIN_CLASS", "DEFAULT_CLASS_NAME", "CLASS_NAME_ATTRIBUTES"], base.type_name),
        property: fg(
            &["KOTLIN_INSTANCE_PROPERTY", "INSTANCE_FIELD_ATTRIBUTES", "DEFAULT_INSTANCE_FIELD"],
            base.property,
        ),
        parameter: fg(&["KOTLIN_PARAMETER", "DEFAULT_PARAMETER", "PARAMETER_ATTRIBUTES"], base.parameter),
        named_argument: fg(&["KOTLIN_NAMED_ARGUMENT"], base.named_argument),
        ..base
    }
}

/// The name of the file an imported scheme is kept in.
fn file_name(scheme: &str) -> String {
    let kept: String = scheme.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
    let kept = kept.trim();
    format!("{}.icls", if kept.is_empty() { "scheme" } else { kept })
}

/// Reads the scheme in `file` and lists its theme, in place of one with the same key.
fn add(file: &Path) -> Result<&'static str, String> {
    let named = file.file_name().unwrap_or_default().to_string_lossy();
    let size = std::fs::metadata(file).map_err(|e| format!("{named}: {e}"))?.len();
    if size > 4 << 20 {
        return Err(format!("{named} is too large to be a colour scheme"));
    }
    let text = std::fs::read_to_string(file).map_err(|e| format!("{named}: {e}"))?;
    let mut scheme = crate::scheme::parse(&text).ok_or_else(|| format!("{named} is not a colour scheme"))?;
    let stem = file.file_stem().unwrap_or_default().to_string_lossy().to_string();
    if scheme.name.is_empty() {
        scheme.name = stem.clone();
    }
    // Not one of the names of the themes that come with the editor.
    if ALL.iter().any(|t| t.name == scheme.name) {
        scheme.name.push_str(" (imported)");
    }
    let theme: &'static Theme = Box::leak(Box::new(from_scheme(&scheme, &format!("{CUSTOM_KEY}{stem}"))));
    let mut list = CUSTOM.lock().map_err(|_| "the themes could not be changed".to_string())?;
    list.retain(|t| t.key != theme.key);
    list.push(theme);
    list.sort_by_key(|t| t.name.to_lowercase());
    Ok(theme.key)
}

/// Lists the schemes kept in `dir`: the ones imported before.
pub fn load_custom(dir: &Path) {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|found| found.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "icls")).collect())
        .unwrap_or_default();
    files.sort();
    for file in files {
        let _ = add(&file);
    }
}

/// Copies the scheme in `file` into `dir` and lists its theme. Gives its key.
pub fn import(dir: &Path, file: &Path) -> Result<&'static str, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let named = file.file_name().unwrap_or_default().to_string_lossy().to_string();
    let scheme = crate::scheme::parse(&text).ok_or_else(|| format!("{named} is not a colour scheme"))?;
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let kept = dir.join(file_name(if scheme.name.is_empty() { &stem } else { &scheme.name }));
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(&kept, text))
        .map_err(|e| format!("{}: {e}", kept.display()))?;
    add(&kept)
}

/// Forgets an imported theme and deletes the copy of its scheme in `dir`.
pub fn remove(dir: &Path, key: &str, ctx: &egui::Context) {
    let Some(stem) = key.strip_prefix(CUSTOM_KEY).filter(|s| !s.is_empty() && !s.contains(['/', '\\'])) else { return };
    let _ = std::fs::remove_file(dir.join(format!("{stem}.icls")));
    if let Ok(mut list) = CUSTOM.lock() {
        list.retain(|t| t.key != key);
    }
    if self::key() == key {
        select("", ctx);
    }
}

/// The colour schemes of the JetBrains-style IDEs on this Mac, by name: for
/// each name the one of the newest version.
pub fn schemes_in_ides() -> Vec<(String, PathBuf)> {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for vendor in ["Google", "JetBrains"] {
        let mut ides: Vec<PathBuf> = std::fs::read_dir(format!("{home}/Library/Application Support/{vendor}"))
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        ides.sort();
        for ide in ides.iter().rev() {
            let Ok(files) = std::fs::read_dir(ide.join("colors")) else { continue };
            for file in files.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "icls")) {
                let name =
                    file.file_stem().unwrap_or_default().to_string_lossy().trim_start_matches("_@user_").to_string();
                if !found.iter().any(|(n, _)| *n == name) {
                    found.push((name, file));
                }
            }
        }
    }
    found.sort_by_key(|(name, _)| name.to_lowercase());
    found
}

fn apply(ctx: &egui::Context) {
    let t = theme();
    let (mode, mut v) =
        if t.dark { (egui::Theme::Dark, egui::Visuals::dark()) } else { (egui::Theme::Light, egui::Visuals::light()) };
    // How glyphs are drawn is the active theme's, also in a window with its
    // own: the windows share one font atlas, which a change here empties,
    // under text already laid out for the others.
    let drawn = if active().dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.text_options = drawn.text_options;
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
#[path = "./theme_test.rs"]
mod theme_test;

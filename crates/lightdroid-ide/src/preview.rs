//! Pictures of a project's drawables, made here: PNG files through the PNG
//! reader the app already has, and Android vector drawables read and drawn
//! by the code below. Only the file asked for is read, and the colours
//! beside it; nothing is fetched from anywhere.

use std::collections::HashMap;
use std::path::Path;

/// Pixels, four bytes each: red, green, blue and opacity.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// The widest and tallest picture that is decoded: a small file can claim
/// to hold an enormous one.
const MAX_SIDE: u32 = 8192;

pub fn png(bytes: &[u8]) -> Option<Picture> {
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(300 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?.into_rgba8();
    Some(Picture { width: image.width() as usize, height: image.height() as usize, rgba: image.into_raw() })
}

/// Red, green, blue and opacity, each from 0 to 1.
type Rgba = [f32; 4];
type Point = (f32, f32);

/// Colours by name, as a `values` file gives them: a value may name another.
pub type Colors = HashMap<String, String>;

/// `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Matrix([f32; 6]);

impl Matrix {
    const SAME: Matrix = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    /// `inner` first, then this one.
    fn after(self, inner: Matrix) -> Matrix {
        let ([a, b, c, d, e, f], [g, h, i, j, k, l]) = (self.0, inner.0);
        Matrix([a * g + c * h, b * g + d * h, a * i + c * j, b * i + d * j, a * k + c * l + e, b * k + d * l + f])
    }

    fn apply(self, (x, y): Point) -> Point {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }

    /// How much it enlarges lengths, on average.
    fn scale(self) -> f32 {
        let [a, b, c, d, ..] = self.0;
        (a * d - b * c).abs().sqrt()
    }
}

struct Sub {
    points: Vec<Point>,
    closed: bool,
}

struct Shape {
    subs: Vec<Sub>,
    fill: Option<Rgba>,
    even_odd: bool,
    stroke: Option<Rgba>,
    stroke_width: f32,
    round_caps: bool,
}

/// A vector drawable, read: its shapes as outlines in the viewport's units.
pub struct Vector {
    /// The size it asks for, in dp.
    pub width: f32,
    pub height: f32,
    viewport: (f32, f32),
    alpha: f32,
    tint: Option<Rgba>,
    shapes: Vec<Shape>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Open,
    Close,
    Empty,
}

struct Tag<'a> {
    name: &'a str,
    kind: Kind,
    attrs: Vec<(&'a str, &'a str)>,
}

impl Tag<'_> {
    /// An attribute by its name, whatever its namespace prefix.
    fn get(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(key, _)| key.rsplit(':').next() == Some(name)).map(|(_, value)| *value)
    }
}

/// The tags of a document in order, without its text, comments or prolog.
fn tags(xml: &str) -> Vec<Tag<'_>> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            continue;
        }
        if rest.starts_with("<?") || rest.starts_with("<!") {
            rest = rest.find('>').map_or("", |end| &rest[end + 1..]);
            continue;
        }
        // The `>` that ends it is not one inside a quoted value.
        let mut quote = None;
        let mut end = None;
        for (i, ch) in rest.char_indices().skip(1) {
            match (quote, ch) {
                (Some(q), _) if ch == q => quote = None,
                (Some(_), _) => {}
                (None, '"' | '\'') => quote = Some(ch),
                (None, '>') => {
                    end = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let Some(end) = end else { break };
        let body = &rest[1..end];
        rest = &rest[end + 1..];
        let kind = match (body.starts_with('/'), body.ends_with('/')) {
            (true, _) => Kind::Close,
            (_, true) => Kind::Empty,
            _ => Kind::Open,
        };
        let body = body.trim_start_matches('/').trim_end_matches('/');
        let name_end = body.find(char::is_whitespace).unwrap_or(body.len());
        let mut attrs = Vec::new();
        let mut left = &body[name_end..];
        while let Some(eq) = left.find('=') {
            let key = left[..eq].trim();
            let after = left[eq + 1..].trim_start();
            let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else { break };
            let Some(len) = after[1..].find(q) else { break };
            attrs.push((key, &after[1..1 + len]));
            left = &after[len + 2..];
        }
        out.push(Tag { name: &body[..name_end], kind, attrs });
    }
    out
}

/// A number with or without a unit: `24dp`, `1.5`.
fn number(value: &str) -> Option<f32> {
    value.trim().trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse().ok().filter(|n: &f32| n.is_finite())
}

fn hex_color(hex: &str) -> Option<Rgba> {
    // The number reader would take a sign.
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    let (a, r, g, b) = match hex.len() {
        3 => (255, (n >> 8 & 15) * 17, (n >> 4 & 15) * 17, (n & 15) * 17),
        4 => ((n >> 12 & 15) * 17, (n >> 8 & 15) * 17, (n >> 4 & 15) * 17, (n & 15) * 17),
        6 => (255, n >> 16 & 255, n >> 8 & 255, n & 255),
        8 => (n >> 24, n >> 16 & 255, n >> 8 & 255, n & 255),
        _ => return None,
    };
    Some([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0])
}

/// A colour as a drawable writes it. One that depends on the theme, or on a
/// resource that is not at hand, becomes `fallback`: the shape still shows.
fn color(value: &str, colors: &Colors, fallback: Rgba, depth: u8) -> Option<Rgba> {
    let value = value.trim();
    if let Some(hex) = value.strip_prefix('#') {
        return hex_color(hex);
    }
    match value {
        "@android:color/white" => return Some([1.0, 1.0, 1.0, 1.0]),
        "@android:color/black" => return Some([0.0, 0.0, 0.0, 1.0]),
        "@android:color/transparent" => return Some([0.0; 4]),
        _ => {}
    }
    if let Some(name) = value.strip_prefix("@color/") {
        return match colors.get(name) {
            Some(next) if depth < 4 => color(next, colors, fallback, depth + 1),
            _ => Some(fallback),
        };
    }
    (value.starts_with('?') || value.starts_with('@')).then_some(fallback)
}

/// The colours named in the `values` folder of the `res` folder a drawable
/// is in.
pub fn colors_beside(drawable: &Path) -> Colors {
    let mut colors = Colors::new();
    let Some(values) = drawable.parent().and_then(Path::parent).map(|res| res.join("values")) else { return colors };
    let Ok(files) = std::fs::read_dir(values) else { return colors };
    for file in files.flatten().take(200) {
        let path = file.path();
        let small = file.metadata().is_ok_and(|m| m.len() < 1024 * 1024);
        if !small || path.extension().is_none_or(|e| e != "xml") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        read_colors(&text, &mut colors);
    }
    colors
}

fn read_colors(text: &str, colors: &mut Colors) {
    let mut rest = text;
    while let Some(at) = rest.find("<color ") {
        rest = &rest[at + 7..];
        let Some(end) = rest.find('>') else { break };
        let name = rest[..end].split("name=").nth(1).and_then(|n| n.get(1..)).and_then(|n| n.split(['"', '\'']).next());
        let value = rest[end + 1..].split('<').next().unwrap_or("").trim();
        if let (Some(name), false) = (name, value.is_empty()) {
            colors.insert(name.to_string(), value.to_string());
        }
    }
}

/// Reads the numbers and letters of path data.
struct Scan<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Scan<'_> {
    fn skip(&mut self) {
        while self.bytes.get(self.at).is_some_and(|b| b.is_ascii_whitespace() || *b == b',') {
            self.at += 1;
        }
    }

    fn command(&mut self) -> Option<u8> {
        self.skip();
        let c = *self.bytes.get(self.at).filter(|b| b.is_ascii_alphabetic())?;
        self.at += 1;
        Some(c)
    }

    /// Whether another number follows, for a command that repeats.
    fn more(&mut self) -> bool {
        self.skip();
        self.bytes.get(self.at).is_some_and(|b| !b.is_ascii_alphabetic())
    }

    fn digits(&mut self) -> usize {
        let from = self.at;
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
        self.at - from
    }

    /// Numbers may run together: `1.5.5` is two, and so is `1-2`.
    fn number(&mut self) -> Option<f32> {
        self.skip();
        let from = self.at;
        if matches!(self.bytes.get(self.at), Some(b'+' | b'-')) {
            self.at += 1;
        }
        let mut any = self.digits();
        if self.bytes.get(self.at) == Some(&b'.') {
            self.at += 1;
            any += self.digits();
        }
        if any == 0 {
            return None;
        }
        if matches!(self.bytes.get(self.at), Some(b'e' | b'E')) {
            let back = self.at;
            self.at += 1;
            if matches!(self.bytes.get(self.at), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if self.digits() == 0 {
                self.at = back;
            }
        }
        std::str::from_utf8(&self.bytes[from..self.at]).ok()?.parse().ok().filter(|n: &f32| n.is_finite())
    }

    /// An arc's flag: one digit, which may touch the number after it.
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let flag = match self.bytes.get(self.at)? {
            b'0' => false,
            b'1' => true,
            _ => return None,
        };
        self.at += 1;
        Some(flag)
    }

    fn point(&mut self) -> Option<Point> {
        Some((self.number()?, self.number()?))
    }
}

/// How many straight pieces a curve becomes.
const CURVE_STEPS: usize = 24;

#[derive(Default)]
struct Pen {
    at: Point,
    start: Point,
    points: Vec<Point>,
    subs: Vec<Sub>,
    /// The last control point, for the curves that carry on from it: of a
    /// cubic curve (true) or a quadratic one.
    control: Option<(Point, bool)>,
}

impl Pen {
    fn end(&mut self, closed: bool) {
        if self.points.len() > 1 {
            self.subs.push(Sub { points: std::mem::take(&mut self.points), closed });
        }
        self.points.clear();
    }

    fn line(&mut self, to: Point) {
        if self.points.is_empty() {
            self.points.push(self.at);
        }
        self.points.push(to);
        self.at = to;
    }

    fn cubic(&mut self, c1: Point, c2: Point, to: Point) {
        let from = self.at;
        for i in 1..=CURVE_STEPS {
            let t = i as f32 / CURVE_STEPS as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.line((a * from.0 + b * c1.0 + c * c2.0 + d * to.0, a * from.1 + b * c1.1 + c * c2.1 + d * to.1));
        }
        self.at = to;
    }

    fn quad(&mut self, c: Point, to: Point) {
        let from = self.at;
        let third = |p: Point, q: Point| (p.0 + (q.0 - p.0) * 2.0 / 3.0, p.1 + (q.1 - p.1) * 2.0 / 3.0);
        self.cubic(third(from, c), third(to, c), to);
    }

    /// An elliptical arc, given as SVG gives it: by its two ends.
    fn arc(&mut self, (rx, ry): Point, turn: f32, large: bool, sweep: bool, to: Point) {
        let from = self.at;
        let (mut rx, mut ry) = (rx.abs(), ry.abs());
        if rx < 1e-6 || ry < 1e-6 || from == to {
            self.line(to);
            return;
        }
        let (sin, cos) = turn.to_radians().sin_cos();
        let (dx, dy) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
        let (x1, y1) = (cos * dx + sin * dy, -sin * dx + cos * dy);
        let stretch = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
        if stretch > 1.0 {
            rx *= stretch.sqrt();
            ry *= stretch.sqrt();
        }
        let above = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
        let below = rx * rx * y1 * y1 + ry * ry * x1 * x1;
        let mut k = if below > 0.0 { (above / below).sqrt() } else { 0.0 };
        if large == sweep {
            k = -k;
        }
        let (cx1, cy1) = (k * rx * y1 / ry, -k * ry * x1 / rx);
        let (cx, cy) = (cos * cx1 - sin * cy1 + (from.0 + to.0) / 2.0, sin * cx1 + cos * cy1 + (from.1 + to.1) / 2.0);
        let first = ((y1 - cy1) / ry).atan2((x1 - cx1) / rx);
        let last = ((-y1 - cy1) / ry).atan2((-x1 - cx1) / rx);
        let mut around = last - first;
        if sweep && around < 0.0 {
            around += std::f32::consts::TAU;
        } else if !sweep && around > 0.0 {
            around -= std::f32::consts::TAU;
        }
        let steps = ((around.abs() / (std::f32::consts::PI / 16.0)).ceil() as usize).max(1);
        for i in 1..steps {
            let (s, c) = (first + around * i as f32 / steps as f32).sin_cos();
            let (x, y) = (rx * c, ry * s);
            self.line((cos * x - sin * y + cx, sin * x + cos * y + cy));
        }
        self.line(to);
    }

    /// One round of a command's numbers. `None` when they run out or make
    /// no sense: what was drawn so far is kept.
    fn step(&mut self, scan: &mut Scan, command: u8, first: bool) -> Option<()> {
        let relative = command.is_ascii_lowercase();
        let base = if relative { self.at } else { (0.0, 0.0) };
        let point = |scan: &mut Scan| scan.point().map(|(x, y)| (base.0 + x, base.1 + y));
        let mut control = None;
        match command.to_ascii_uppercase() {
            b'M' if first => {
                let to = point(scan)?;
                self.end(false);
                (self.at, self.start) = (to, to);
            }
            b'M' | b'L' => {
                let to = point(scan)?;
                self.line(to);
            }
            b'H' => {
                let x = scan.number()?;
                self.line((if relative { self.at.0 + x } else { x }, self.at.1));
            }
            b'V' => {
                let y = scan.number()?;
                self.line((self.at.0, if relative { self.at.1 + y } else { y }));
            }
            b'C' => {
                let (c1, c2, to) = (point(scan)?, point(scan)?, point(scan)?);
                self.cubic(c1, c2, to);
                control = Some((c2, true));
            }
            b'S' => {
                let (c2, to) = (point(scan)?, point(scan)?);
                let c1 = self.mirrored(true);
                self.cubic(c1, c2, to);
                control = Some((c2, true));
            }
            b'Q' => {
                let (c, to) = (point(scan)?, point(scan)?);
                self.quad(c, to);
                control = Some((c, false));
            }
            b'T' => {
                let to = point(scan)?;
                let c = self.mirrored(false);
                self.quad(c, to);
                control = Some((c, false));
            }
            b'A' => {
                let (radii, turn) = (scan.point()?, scan.number()?);
                let (large, sweep) = (scan.flag()?, scan.flag()?);
                let to = point(scan)?;
                self.arc(radii, turn, large, sweep, to);
            }
            _ => return None,
        }
        self.control = control;
        Some(())
    }

    /// The last control point of the same kind of curve, seen from where the
    /// pen is; the pen's own place when there is none.
    fn mirrored(&self, cubic: bool) -> Point {
        match self.control {
            Some((c, kind)) if kind == cubic => (2.0 * self.at.0 - c.0, 2.0 * self.at.1 - c.1),
            _ => self.at,
        }
    }
}

/// Path data (`M2,3 L4,5 z`), as outlines made of straight pieces.
fn outlines(data: &str) -> Vec<Sub> {
    let mut scan = Scan { bytes: data.as_bytes(), at: 0 };
    let mut pen = Pen::default();
    'commands: while let Some(command) = scan.command() {
        if command.eq_ignore_ascii_case(&b'z') {
            pen.end(true);
            pen.at = pen.start;
            pen.control = None;
            continue;
        }
        let mut first = true;
        loop {
            if pen.step(&mut scan, command, first).is_none() {
                break 'commands;
            }
            first = false;
            if !scan.more() {
                break;
            }
        }
    }
    pen.end(false);
    pen.subs
}

/// A group's own transformation, as Android applies it: scaled and turned
/// about its pivot, then moved.
fn group_matrix(tag: &Tag) -> Matrix {
    let value = |name: &str, default: f32| tag.get(name).and_then(number).unwrap_or(default);
    let (px, py) = (value("pivotX", 0.0), value("pivotY", 0.0));
    let (sin, cos) = value("rotation", 0.0).to_radians().sin_cos();
    let moved = Matrix([1.0, 0.0, 0.0, 1.0, value("translateX", 0.0) + px, value("translateY", 0.0) + py]);
    let turned = Matrix([cos, sin, -sin, cos, 0.0, 0.0]);
    let scaled = Matrix([value("scaleX", 1.0), 0.0, 0.0, value("scaleY", 1.0), 0.0, 0.0]);
    let back = Matrix([1.0, 0.0, 0.0, 1.0, -px, -py]);
    moved.after(turned).after(scaled).after(back)
}

/// Reads a vector drawable. `None` when the document is not one.
pub fn vector(xml: &str, colors: &Colors, fallback: [u8; 4]) -> Option<Vector> {
    let fallback = fallback.map(|c| c as f32 / 255.0);
    let tags = tags(xml);
    let root = tags.first().filter(|t| t.name == "vector")?;
    let size = |name: &str| root.get(name).and_then(number).filter(|n| *n > 0.0);
    let (width, height) = (size("width").unwrap_or(24.0), size("height").unwrap_or(24.0));
    let viewport = (size("viewportWidth").unwrap_or(width), size("viewportHeight").unwrap_or(height));
    let paint = |value: Option<&str>| value.and_then(|v| color(v, colors, fallback, 0));
    let mut out = Vector {
        width,
        height,
        viewport,
        alpha: root.get("alpha").and_then(number).unwrap_or(1.0).clamp(0.0, 1.0),
        tint: paint(root.get("tint")),
        shapes: Vec::new(),
    };
    let mut groups = vec![Matrix::SAME];
    // Inside `<aapt:attr>`: the colour it gives, a gradient, is for the fill
    // (true) or the stroke of the path it is in.
    let mut gradient_for: Option<bool> = None;
    for tag in &tags[1..] {
        let top = *groups.last().unwrap_or(&Matrix::SAME);
        match (tag.name, tag.kind) {
            ("group", Kind::Open) => groups.push(top.after(group_matrix(tag))),
            ("group", Kind::Close) if groups.len() > 1 => {
                groups.pop();
            }
            ("path", Kind::Open | Kind::Empty) => {
                let mut subs = outlines(tag.get("pathData").unwrap_or(""));
                for sub in &mut subs {
                    for p in &mut sub.points {
                        *p = top.apply(*p);
                    }
                }
                let alpha = |name: &str| tag.get(name).and_then(number).unwrap_or(1.0).clamp(0.0, 1.0);
                let faded = |c: Rgba, a: f32| [c[0], c[1], c[2], c[3] * a];
                out.shapes.push(Shape {
                    subs,
                    fill: paint(tag.get("fillColor")).map(|c| faded(c, alpha("fillAlpha"))),
                    even_odd: tag.get("fillType").is_some_and(|t| t.eq_ignore_ascii_case("evenOdd")),
                    stroke: paint(tag.get("strokeColor")).map(|c| faded(c, alpha("strokeAlpha"))),
                    stroke_width: tag.get("strokeWidth").and_then(number).unwrap_or(0.0).max(0.0) * top.scale(),
                    round_caps: tag.get("strokeLineCap").is_some_and(|c| c != "butt"),
                });
            }
            ("aapt:attr", Kind::Open) => {
                gradient_for = match tag.get("name") {
                    Some(name) if name.ends_with("fillColor") => Some(true),
                    Some(name) if name.ends_with("strokeColor") => Some(false),
                    _ => None,
                };
            }
            ("aapt:attr", Kind::Close) => gradient_for = None,
            // A gradient is shown as its first colour.
            ("gradient" | "item", _) => {
                let first = paint(tag.get("color").or_else(|| tag.get("startColor")));
                if let (Some(fill), Some(c), Some(shape)) = (gradient_for, first, out.shapes.last_mut()) {
                    let slot = if fill { &mut shape.fill } else { &mut shape.stroke };
                    slot.get_or_insert(c);
                }
            }
            _ => {}
        }
    }
    Some(out)
}

/// Rows each pixel row is sampled at: the edges come out smooth.
const ROW_SAMPLES: usize = 4;

/// Adds to `cover` how much of each pixel the outlines enclose, from 0 to 1.
fn cover(cover: &mut [f32], width: usize, height: usize, outlines: &[Vec<Point>], even_odd: bool) {
    let weight = 1.0 / ROW_SAMPLES as f32;
    let mut edges = Vec::new();
    for outline in outlines {
        for (i, p) in outline.iter().enumerate() {
            let q = outline[(i + 1) % outline.len()];
            if p.1 != q.1 {
                edges.push((*p, q));
            }
        }
    }
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    for row in 0..height * ROW_SAMPLES {
        let y = (row as f32 + 0.5) * weight;
        crossings.clear();
        for (p, q) in &edges {
            if (p.1 <= y) != (q.1 <= y) {
                let x = p.0 + (y - p.1) / (q.1 - p.1) * (q.0 - p.0);
                crossings.push((x, if q.1 > p.1 { 1 } else { -1 }));
            }
        }
        if crossings.is_empty() {
            continue;
        }
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        let line = &mut cover[row / ROW_SAMPLES * width..][..width];
        let (mut winding, mut count) = (0, 0);
        for pair in crossings.windows(2) {
            winding += pair[0].1;
            count += 1;
            let inside = if even_odd { count % 2 == 1 } else { winding != 0 };
            let (from, to) = (pair[0].0.max(0.0), pair[1].0.min(width as f32));
            if !inside || to <= from {
                continue;
            }
            for (px, cell) in line.iter_mut().enumerate().take(to.ceil() as usize).skip(from.floor() as usize) {
                let part = to.min(px as f32 + 1.0) - from.max(px as f32);
                *cell += part.max(0.0) * weight;
            }
        }
    }
}

/// The area a line of this half-width covers, as outlines that all run the
/// same way round: a box for each piece and a disc at each corner.
fn stroke_outlines(subs: &[(Vec<Point>, bool)], half: f32, round_caps: bool) -> Vec<Vec<Point>> {
    let mut out = Vec::new();
    let disc = |c: Point| -> Vec<Point> {
        (0..16)
            .map(|i| {
                let (s, k) = (i as f32 * std::f32::consts::TAU / 16.0).sin_cos();
                (c.0 + half * k, c.1 + half * s)
            })
            .collect()
    };
    for (points, closed) in subs {
        let n = points.len();
        let pieces = if *closed { n } else { n.saturating_sub(1) };
        for i in 0..pieces {
            let (p, q) = (points[i], points[(i + 1) % n]);
            let (dx, dy) = (q.0 - p.0, q.1 - p.1);
            let len = (dx * dx + dy * dy).sqrt();
            if len < 1e-6 {
                continue;
            }
            let (nx, ny) = (-dy / len * half, dx / len * half);
            out.push(vec![(p.0 + nx, p.1 + ny), (q.0 + nx, q.1 + ny), (q.0 - nx, q.1 - ny), (p.0 - nx, p.1 - ny)]);
        }
        for (i, p) in points.iter().enumerate() {
            let end = !*closed && (i == 0 || i + 1 == n);
            if !end || round_caps {
                out.push(disc(*p));
            }
        }
    }
    // Overlapping pieces add up only when they turn the same way.
    for outline in &mut out {
        let n = outline.len();
        let area: f32 =
            (0..n).map(|i| outline[i].0 * outline[(i + 1) % n].1 - outline[(i + 1) % n].0 * outline[i].1).sum();
        if area < 0.0 {
            outline.reverse();
        }
    }
    out
}

/// Draws it with its longer side `longest` pixels.
pub fn render(vector: &Vector, longest: usize) -> Picture {
    let k = longest.clamp(1, 2048) as f32 / vector.width.max(vector.height);
    let width = ((vector.width * k).round() as usize).max(1);
    let height = ((vector.height * k).round() as usize).max(1);
    let (sx, sy) = (width as f32 / vector.viewport.0, height as f32 / vector.viewport.1);
    // Colours multiplied by their opacity while shapes are laid over each other.
    let mut canvas = vec![0.0_f32; width * height * 4];
    let mut covered = vec![0.0_f32; width * height];
    let mut lay = |covered: &[f32], c: Rgba| {
        for (px, part) in canvas.as_chunks_mut::<4>().0.iter_mut().zip(covered) {
            let a = c[3] * part.min(1.0);
            if a > 0.0 {
                for i in 0..3 {
                    px[i] = c[i] * a + px[i] * (1.0 - a);
                }
                px[3] = a + px[3] * (1.0 - a);
            }
        }
    };
    for shape in &vector.shapes {
        let subs: Vec<(Vec<Point>, bool)> =
            shape.subs.iter().map(|s| (s.points.iter().map(|p| (p.0 * sx, p.1 * sy)).collect(), s.closed)).collect();
        if let Some(c) = shape.fill {
            covered.fill(0.0);
            let outlines: Vec<Vec<Point>> = subs.iter().map(|(points, _)| points.clone()).collect();
            cover(&mut covered, width, height, &outlines, shape.even_odd);
            lay(&covered, c);
        }
        if let (Some(c), true) = (shape.stroke, shape.stroke_width > 0.0) {
            covered.fill(0.0);
            let half = shape.stroke_width * (sx * sy).sqrt() / 2.0;
            cover(&mut covered, width, height, &stroke_outlines(&subs, half, shape.round_caps), false);
            lay(&covered, c);
        }
    }
    let mut rgba = Vec::with_capacity(canvas.len());
    for px in canvas.as_chunks::<4>().0 {
        let a = px[3];
        let mut c = if a > 0.0 { [px[0] / a, px[1] / a, px[2] / a, a * vector.alpha] } else { [0.0; 4] };
        // A tint replaces the colour and keeps the shape.
        if let Some(t) = vector.tint {
            c = [t[0], t[1], t[2], c[3] * t[3]];
        }
        rgba.extend(c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
    }
    Picture { width, height, rgba }
}

/// Whether a document is an SVG picture, without reading all of it.
pub fn is_svg(xml: &str) -> bool {
    xml.find("<svg").is_some_and(|at| at < 4096)
}

/// A length as SVG writes it, without its unit: `12`, `1.5px`, `-3e2`.
fn length(value: &str) -> Option<f32> {
    let value = value.trim();
    let end = value
        .char_indices()
        .find(|(i, c)| {
            let exponent = matches!(c, 'e' | 'E')
                && value[i + 1..].starts_with(|n: char| n.is_ascii_digit() || n == '-' || n == '+');
            !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+') || exponent)
        })
        .map_or(value.len(), |(i, _)| i);
    value[..end].parse().ok().filter(|n: &f32| n.is_finite())
}

/// The numbers of a list: `0 0 24 24`, `1,2`.
fn numbers(list: &str) -> Vec<f32> {
    list.split(|c: char| c == ',' || c.is_whitespace()).filter(|part| !part.is_empty()).filter_map(length).collect()
}

const NAMED: &[(&str, [u8; 3])] = &[
    ("black", [0, 0, 0]),
    ("white", [255, 255, 255]),
    ("red", [255, 0, 0]),
    ("green", [0, 128, 0]),
    ("lime", [0, 255, 0]),
    ("blue", [0, 0, 255]),
    ("yellow", [255, 255, 0]),
    ("orange", [255, 165, 0]),
    ("purple", [128, 0, 128]),
    ("gray", [128, 128, 128]),
    ("grey", [128, 128, 128]),
    ("silver", [192, 192, 192]),
    ("navy", [0, 0, 128]),
    ("teal", [0, 128, 128]),
    ("cyan", [0, 255, 255]),
    ("magenta", [255, 0, 255]),
    ("pink", [255, 192, 203]),
    ("brown", [165, 42, 42]),
];

/// A colour as the web writes it: `#rgb`, `#rrggbb`, `#rrggbbaa`,
/// `rgb(1, 2, 3)`, `rgba(1, 2, 3, 0.5)` or one of the common names.
fn web_color(value: &str) -> Option<Rgba> {
    let value = value.trim();
    if let Some(hex) = value.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let digit = |i: usize| hex.get(i..i + 1).and_then(|d| u8::from_str_radix(d, 16).ok());
        let pair = |i: usize| hex.get(i..i + 2).and_then(|d| u8::from_str_radix(d, 16).ok()).map(|v| v as f32 / 255.0);
        return match hex.len() {
            3 | 4 => {
                let part = |i: usize| digit(i).map(|v| (v * 17) as f32 / 255.0);
                Some([part(0)?, part(1)?, part(2)?, if hex.len() == 4 { part(3)? } else { 1.0 }])
            }
            6 => Some([pair(0)?, pair(2)?, pair(4)?, 1.0]),
            8 => Some([pair(0)?, pair(2)?, pair(4)?, pair(6)?]),
            _ => None,
        };
    }
    if let Some(inner) = value.strip_prefix("rgb").and_then(|v| v.trim_start_matches('a').strip_prefix('(')) {
        let parts: Vec<&str> = inner.trim_end_matches(')').split([',', ' ', '/']).filter(|p| !p.is_empty()).collect();
        let part = |i: usize| {
            let text: &str = parts.get(i)?;
            let n = length(text)?;
            Some(if text.ends_with('%') { n / 100.0 } else { n / 255.0 }.clamp(0.0, 1.0))
        };
        let alpha = parts.get(3).and_then(|a| length(a).map(|n| if a.ends_with('%') { n / 100.0 } else { n }));
        return Some([part(0)?, part(1)?, part(2)?, alpha.unwrap_or(1.0).clamp(0.0, 1.0)]);
    }
    let lower = value.to_ascii_lowercase();
    NAMED
        .iter()
        .find(|(name, _)| *name == lower)
        .map(|(_, c)| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0])
}

/// A property of an element: from its `style` before its own attribute.
fn property<'a>(tag: &'a Tag, name: &str) -> Option<&'a str> {
    let styled = tag.get("style").and_then(|style| {
        style
            .split(';')
            .filter_map(|pair| pair.split_once(':'))
            .find(|(key, _)| key.trim() == name)
            .map(|(_, v)| v.trim())
    });
    styled.or_else(|| tag.attrs.iter().find(|(key, _)| *key == name).map(|(_, value)| value.trim()))
}

/// `translate(1 2) rotate(45)`: the first written is the outermost.
fn transform(list: &str) -> Matrix {
    let mut out = Matrix::SAME;
    let mut rest = list;
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim_matches(|c: char| c == ',' || c.is_whitespace());
        let Some(close) = rest[open..].find(')') else { break };
        let n = numbers(&rest[open + 1..open + close]);
        rest = &rest[open + close + 1..];
        let at = |i: usize, default: f32| n.get(i).copied().unwrap_or(default);
        let one = match name {
            "matrix" if n.len() == 6 => Matrix([n[0], n[1], n[2], n[3], n[4], n[5]]),
            "translate" => Matrix([1.0, 0.0, 0.0, 1.0, at(0, 0.0), at(1, 0.0)]),
            "scale" => Matrix([at(0, 1.0), 0.0, 0.0, at(1, at(0, 1.0)), 0.0, 0.0]),
            "rotate" => {
                let (sin, cos) = at(0, 0.0).to_radians().sin_cos();
                let (cx, cy) = (at(1, 0.0), at(2, 0.0));
                Matrix([1.0, 0.0, 0.0, 1.0, cx, cy])
                    .after(Matrix([cos, sin, -sin, cos, 0.0, 0.0]))
                    .after(Matrix([1.0, 0.0, 0.0, 1.0, -cx, -cy]))
            }
            "skewX" => Matrix([1.0, 0.0, at(0, 0.0).to_radians().tan(), 1.0, 0.0, 0.0]),
            "skewY" => Matrix([1.0, at(0, 0.0).to_radians().tan(), 0.0, 1.0, 0.0, 0.0]),
            _ => Matrix::SAME,
        };
        out = out.after(one);
    }
    out
}

/// What an SVG element is painted with: its own, or what it is inside of.
#[derive(Clone)]
struct Paint {
    matrix: Matrix,
    fill: Option<Rgba>,
    stroke: Option<Rgba>,
    stroke_width: f32,
    fill_opacity: f32,
    stroke_opacity: f32,
    opacity: f32,
    even_odd: bool,
    round_caps: bool,
}

/// What is inside these is not drawn where it stands. Text needs a font
/// and is left out.
const NOT_DRAWN: &[&str] = &[
    "defs",
    "clipPath",
    "mask",
    "marker",
    "symbol",
    "pattern",
    "linearGradient",
    "radialGradient",
    "text",
    "style",
    "metadata",
    "title",
    "desc",
    "filter",
    "script",
    "foreignObject",
];

/// The outline of a basic shape, as path data.
fn shape_path(tag: &Tag) -> Option<String> {
    let n = |name: &str| property(tag, name).and_then(length);
    let or0 = |name: &str| n(name).unwrap_or(0.0);
    let oval = |cx: f32, cy: f32, rx: f32, ry: f32| {
        format!("M{},{} A{rx},{ry} 0 1 0 {},{} A{rx},{ry} 0 1 0 {},{} Z", cx - rx, cy, cx + rx, cy, cx - rx, cy)
    };
    match tag.name {
        "path" => tag.get("d").map(str::to_string),
        "rect" => {
            // A negative size is an error: nothing is drawn.
            let side = |name: &str| n(name).filter(|v| *v >= 0.0);
            let (x, y, w, h) = (or0("x"), or0("y"), side("width")?, side("height")?);
            let rx = n("rx").or(n("ry")).unwrap_or(0.0).clamp(0.0, w / 2.0);
            let ry = n("ry").or(n("rx")).unwrap_or(0.0).clamp(0.0, h / 2.0);
            Some(if rx > 0.0 && ry > 0.0 {
                format!(
                    "M{},{y} H{} A{rx},{ry} 0 0 1 {},{} V{} A{rx},{ry} 0 0 1 {},{} H{} A{rx},{ry} 0 0 1 {x},{} V{} A{rx},{ry} 0 0 1 {},{y} Z",
                    x + rx, x + w - rx, x + w, y + ry, y + h - ry, x + w - rx, y + h, x + rx, y + h - ry, y + ry, x + rx
                )
            } else {
                format!("M{x},{y} H{} V{} H{x} Z", x + w, y + h)
            })
        }
        "circle" => n("r").filter(|r| *r > 0.0).map(|r| oval(or0("cx"), or0("cy"), r, r)),
        "ellipse" => Some(oval(or0("cx"), or0("cy"), n("rx").filter(|r| *r > 0.0)?, n("ry").filter(|r| *r > 0.0)?)),
        "line" => Some(format!("M{},{} L{},{}", or0("x1"), or0("y1"), or0("x2"), or0("y2"))),
        "polyline" | "polygon" => {
            let points = numbers(tag.get("points")?);
            let mut d = String::new();
            for (i, pair) in points.as_chunks::<2>().0.iter().enumerate() {
                d.push_str(&format!("{}{},{} ", if i == 0 { 'M' } else { 'L' }, pair[0], pair[1]));
            }
            if tag.name == "polygon" {
                d.push('Z');
            }
            Some(d)
        }
        _ => None,
    }
}

/// Reads an SVG picture: its shapes, their colours and where groups put
/// them. Text is left out and a gradient is shown as its first colour.
/// `None` when the document is not one.
pub fn svg(xml: &str, fallback: [u8; 4]) -> Option<Vector> {
    let fallback = fallback.map(|c| c as f32 / 255.0);
    let tags = tags(xml);
    let start = tags.iter().position(|t| t.name == "svg" && t.kind == Kind::Open)?;
    let root = &tags[start];
    let side = |name: &str| root.get(name).filter(|v| !v.trim().ends_with('%')).and_then(length).filter(|n| *n > 0.0);
    let view = root.get("viewBox").map(numbers).filter(|v| v.len() == 4 && v[2] > 0.0 && v[3] > 0.0);
    let (width, height) = match (side("width"), side("height"), &view) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some(v)) => (w, w * v[3] / v[2]),
        (None, Some(h), Some(v)) => (h * v[2] / v[3], h),
        (_, _, Some(v)) => (v[2], v[3]),
        (w, h, None) => (w.unwrap_or(300.0), h.unwrap_or(150.0)),
    };
    let view = view.unwrap_or_else(|| vec![0.0, 0.0, width, height]);

    // The first colour of each gradient, by its id.
    let mut gradients: HashMap<&str, Rgba> = HashMap::new();
    let mut inside: Option<&str> = None;
    for tag in &tags {
        match (tag.name, tag.kind) {
            ("linearGradient" | "radialGradient", Kind::Open) => inside = tag.get("id"),
            ("linearGradient" | "radialGradient", Kind::Close) => inside = None,
            ("stop", _) => {
                let color = property(tag, "stop-color").and_then(web_color);
                if let (Some(id), Some(c)) = (inside, color) {
                    let opacity = property(tag, "stop-opacity").and_then(length).unwrap_or(1.0).clamp(0.0, 1.0);
                    gradients.entry(id).or_insert([c[0], c[1], c[2], c[3] * opacity]);
                }
            }
            _ => {}
        }
    }
    // `Some(None)` is "none": nothing is painted.
    let paint = |value: Option<&str>| -> Option<Option<Rgba>> {
        let value = value?.trim();
        match value {
            "inherit" => None,
            "none" | "transparent" => Some(None),
            "currentColor" | "currentcolor" => Some(Some(fallback)),
            _ => match value.strip_prefix("url(") {
                Some(link) => {
                    let id = link.trim_end_matches(')').trim_matches(|c| c == '"' || c == '\'' || c == '#' || c == ' ');
                    Some(gradients.get(id).copied())
                }
                None => web_color(value).map(Some),
            },
        }
    };

    let mut out = Vector { width, height, viewport: (view[2], view[3]), alpha: 1.0, tint: None, shapes: Vec::new() };
    let mut stack = vec![Paint {
        matrix: Matrix([1.0, 0.0, 0.0, 1.0, -view[0], -view[1]]),
        fill: Some([0.0, 0.0, 0.0, 1.0]),
        stroke: None,
        stroke_width: 1.0,
        fill_opacity: 1.0,
        stroke_opacity: 1.0,
        opacity: 1.0,
        even_odd: false,
        round_caps: false,
    }];
    let mut skipping = 0_usize;
    for tag in &tags[start..] {
        let hidden = NOT_DRAWN.contains(&tag.name);
        match tag.kind {
            Kind::Close => {
                if hidden {
                    skipping = skipping.saturating_sub(1);
                } else if skipping == 0 && stack.len() > 1 {
                    stack.pop();
                }
                continue;
            }
            Kind::Open if hidden => {
                skipping += 1;
                continue;
            }
            _ if hidden || skipping > 0 => continue,
            _ => {}
        }
        let mut own = stack.last()?.clone();
        let unit = |name: &str| property(tag, name).and_then(length).map(|v| v.clamp(0.0, 1.0));
        if let Some(list) = tag.get("transform") {
            own.matrix = own.matrix.after(transform(list));
        }
        if let Some(fill) = paint(property(tag, "fill")) {
            own.fill = fill;
        }
        if let Some(stroke) = paint(property(tag, "stroke")) {
            own.stroke = stroke;
        }
        own.stroke_width = property(tag, "stroke-width").and_then(length).unwrap_or(own.stroke_width).max(0.0);
        own.fill_opacity = unit("fill-opacity").unwrap_or(own.fill_opacity);
        own.stroke_opacity = unit("stroke-opacity").unwrap_or(own.stroke_opacity);
        own.opacity *= unit("opacity").unwrap_or(1.0);
        own.even_odd = property(tag, "fill-rule").map_or(own.even_odd, |rule| rule == "evenodd");
        own.round_caps = property(tag, "stroke-linecap").map_or(own.round_caps, |cap| cap != "butt");
        let shown = property(tag, "display") != Some("none") && property(tag, "visibility") != Some("hidden");
        if let Some(data) = shape_path(tag).filter(|_| shown && out.shapes.len() < 20_000) {
            let mut subs = outlines(&data);
            for sub in &mut subs {
                for p in &mut sub.points {
                    *p = own.matrix.apply(*p);
                }
            }
            let faded = |c: Rgba, a: f32| [c[0], c[1], c[2], c[3] * a * own.opacity];
            out.shapes.push(Shape {
                subs,
                fill: own.fill.map(|c| faded(c, own.fill_opacity)),
                even_odd: own.even_odd,
                stroke: own.stroke.map(|c| faded(c, own.stroke_opacity)),
                stroke_width: own.stroke_width * own.matrix.scale(),
                round_caps: own.round_caps,
            });
        }
        if tag.kind == Kind::Open {
            if !shown {
                own.opacity = 0.0;
            }
            stack.push(own);
        }
    }
    Some(out)
}

/// Whether a document is a vector drawable, without reading all of it.
pub fn is_vector(xml: &str) -> bool {
    xml.find("<vector").is_some_and(|at| at < 4096)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_svg_shapes() {
        let xml = r##"<?xml version="1.0"?>
            <svg xmlns="http://www.w3.org/2000/svg" viewBox="10 10 100 100" width="100">
              <defs><linearGradient id="g"><stop offset="0" stop-color="#0000ff"/><stop offset="1" stop-color="#fff"/></linearGradient>
                <rect width="100" height="100" fill="red"/></defs>
              <rect x="10" y="10" width="50" height="100" fill="url(#g)"/>
              <g transform="translate(50 0)" fill="#0f0" style="opacity: 0.5">
                <circle cx="35" cy="35" r="20"/>
                <rect x="20" y="70" width="30" height="30" style="fill: rgb(255, 0, 0); opacity: 1"/>
              </g>
              <text x="0" y="0" fill="red">words <tspan>more</tspan></text>
              <line x1="10" y1="109" x2="110" y2="109" stroke="white" stroke-width="2"/>
            </svg>"##;
        assert!(is_svg(xml) && !is_vector(xml));
        let drawing = svg(xml, [9, 9, 9, 255]).unwrap();
        assert_eq!((drawing.width, drawing.height, drawing.shapes.len()), (100.0, 100.0, 4));
        let picture = render(&drawing, 100);
        // The gradient as its first colour, moved by the view box.
        assert_eq!(at(&picture, 20, 50), [0, 0, 255, 255]);
        // The group moves the circle and thins it; nothing from defs or text.
        let circle = at(&picture, 75, 25);
        assert_eq!((circle[1], circle[0]), (255, 0));
        assert!((120..=135).contains(&circle[3]), "{circle:?}");
        assert_eq!(at(&picture, 75, 75)[0], 255);
        assert_eq!(at(&picture, 75, 55)[3], 0);
        assert_eq!(at(&picture, 50, 99), [255, 255, 255, 255]);
    }

    #[test]
    fn reads_web_colours_and_transforms() {
        assert_eq!(web_color("#fff"), Some([1.0; 4]));
        assert_eq!(web_color("#ff000080").map(|c| (c[0], (c[3] * 255.0).round())), Some((1.0, 128.0)));
        assert_eq!(web_color("rgba(0, 255, 0, 0.5)"), Some([0.0, 1.0, 0.0, 0.5]));
        assert_eq!(web_color("Navy").map(|c| c[3]), Some(1.0));
        assert_eq!(web_color("url(#x)"), None);
        assert_eq!(numbers("0,0 24.5 -3e1"), vec![0.0, 0.0, 24.5, -30.0]);
        let (x, y) = transform("translate(10, 5) scale(2)").apply((1.0, 1.0));
        assert_eq!((x, y), (12.0, 7.0));
        let (x, y) = transform("rotate(90 1 1)").apply((2.0, 1.0));
        assert!((x - 1.0).abs() < 1e-5 && (y - 2.0).abs() < 1e-5);
    }

    fn at(picture: &Picture, x: usize, y: usize) -> [u8; 4] {
        let i = (y * picture.width + x) * 4;
        [picture.rgba[i], picture.rgba[i + 1], picture.rgba[i + 2], picture.rgba[i + 3]]
    }

    #[test]
    fn reads_tags_and_colours() {
        let found = tags("<?xml version='1.0'?><!-- a > b --><a x:k=\"1>2\" n='v'><b/></a>");
        let names: Vec<_> = found.iter().map(|t| (t.name, t.kind)).collect();
        assert_eq!(names, vec![("a", Kind::Open), ("b", Kind::Empty), ("a", Kind::Close)]);
        assert_eq!((found[0].get("k"), found[0].get("n"), found[0].get("z")), (Some("1>2"), Some("v"), None));
        assert_eq!(hex_color("f00"), Some([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(hex_color("80FF0000"), Some([1.0, 0.0, 0.0, 128.0 / 255.0]));
        assert_eq!(hex_color("12345"), None);
        let mut colors = Colors::new();
        read_colors(
            "<resources><color name=\"brand\">@color/red</color><color name='red'>#FF0000</color></resources>",
            &mut colors,
        );
        let grey = [0.5, 0.5, 0.5, 1.0];
        assert_eq!(color("@color/brand", &colors, grey, 0), Some([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(color("?attr/colorControlNormal", &colors, grey, 0), Some(grey));
        assert_eq!(color("@color/missing", &colors, grey, 0), Some(grey));
        assert_eq!(color("nonsense", &colors, grey, 0), None);
        assert_eq!(number("24dp"), Some(24.0));
        assert_eq!(number("@dimen/x"), None);
    }

    #[test]
    fn reads_path_data() {
        let subs = outlines("M1,2 L3,4 5 6 h2 v-1 z m1 1 l1,0");
        assert_eq!(subs.len(), 2);
        assert_eq!(subs[0].points, vec![(1.0, 2.0), (3.0, 4.0), (5.0, 6.0), (7.0, 6.0), (7.0, 5.0)]);
        assert!(subs[0].closed && !subs[1].closed);
        // After closing, the pen is back at the start: (1,2), then moved by (1,1).
        assert_eq!(subs[1].points, vec![(2.0, 3.0), (3.0, 3.0)]);
        // Numbers that run together, and an arc whose flags touch.
        assert_eq!(outlines("M.5.5L1-1")[0].points, vec![(0.5, 0.5), (1.0, -1.0)]);
        let arc = &outlines("M0,0 a5 5 0 014 4")[0].points;
        let end = *arc.last().unwrap();
        assert!((end.0 - 4.0).abs() < 1e-4 && (end.1 - 4.0).abs() < 1e-4 && arc.len() > 3);
        // Every point of a half circle is its radius from the centre.
        let half = &outlines("M0,5 A5,5 0 0 1 10,5")[0].points;
        assert!(half.iter().all(|p| (((p.0 - 5.0).powi(2) + (p.1 - 5.0).powi(2)).sqrt() - 5.0).abs() < 1e-3));
        let curve = &outlines("M0,0 C0,10 10,10 10,0 S20,-10 20,0")[0].points;
        assert_eq!((curve.len(), *curve.last().unwrap()), (1 + 2 * CURVE_STEPS, (20.0, 0.0)));
        // Nonsense stops the reading and keeps what came before.
        assert_eq!(outlines("M0,0 L1,1 L x")[0].points, vec![(0.0, 0.0), (1.0, 1.0)]);
    }

    const SQUARE: &str = r##"<vector xmlns:android="http://schemas.android.com/apk/res/android"
        android:width="8dp" android:height="8dp" android:viewportWidth="8" android:viewportHeight="8">
        <path android:fillColor="#FF0000" android:pathData="M2,2h4v4h-4z"/>
        <group android:translateX="4">
            <path android:fillColor="?attr/colorPrimary" android:fillAlpha="0.5" android:pathData="M0,0h2v2h-2z"/>
        </group>
    </vector>"##;

    #[test]
    fn draws_filled_shapes() {
        let vector = vector(SQUARE, &Colors::new(), [0, 0, 255, 255]).unwrap();
        assert_eq!((vector.width, vector.height), (8.0, 8.0));
        let picture = render(&vector, 8);
        assert_eq!((picture.width, picture.height), (8, 8));
        assert_eq!(at(&picture, 3, 3), [255, 0, 0, 255]);
        assert_eq!(at(&picture, 0, 7), [0, 0, 0, 0]);
        // The group moved its square right, in the colour stood in for the theme's.
        assert_eq!(at(&picture, 5, 0), [0, 0, 255, 128]);
        assert_eq!(at(&picture, 1, 0), [0, 0, 0, 0]);
        // Twice the size: an edge on a pixel boundary stays sharp.
        let big = render(&vector, 16);
        assert_eq!((at(&big, 4, 4), at(&big, 3, 4)), ([255, 0, 0, 255], [0, 0, 0, 0]));
        assert!(super::vector("<shape/>", &Colors::new(), [0; 4]).is_none());
    }

    #[test]
    fn draws_holes_strokes_and_tints() {
        let ring = |fill_type: &str| {
            format!(
                "<vector android:width=\"10dp\" android:height=\"10dp\" android:viewportWidth=\"10\" \
                 android:viewportHeight=\"10\" android:tint=\"#00FF00\"><path android:fillColor=\"#000\" {fill_type} \
                 android:pathData=\"M0,0h10v10h-10z M3,3h4v4h-4z\"/></vector>"
            )
        };
        // Both squares run the same way round: only even-odd leaves the hole.
        let solid = render(&vector(&ring(""), &Colors::new(), [0; 4]).unwrap(), 10);
        let holed = render(&vector(&ring("android:fillType=\"evenOdd\""), &Colors::new(), [0; 4]).unwrap(), 10);
        assert_eq!((at(&solid, 5, 5), at(&holed, 5, 5)), ([0, 255, 0, 255], [0, 255, 0, 0]));
        assert_eq!(at(&holed, 1, 1), [0, 255, 0, 255]);
        let line = "<vector android:width=\"10dp\" android:height=\"10dp\" android:viewportWidth=\"10\" \
                    android:viewportHeight=\"10\"><path android:strokeColor=\"#FFFFFF\" android:strokeWidth=\"2\" \
                    android:pathData=\"M0,5 L10,5\"/></vector>";
        let stroked = render(&vector(line, &Colors::new(), [0; 4]).unwrap(), 10);
        assert_eq!((at(&stroked, 5, 4), at(&stroked, 5, 5)), ([255; 4], [255; 4]));
        assert_eq!((at(&stroked, 5, 2), at(&stroked, 5, 7)), ([0; 4], [0; 4]));
    }

    #[test]
    fn groups_turn_about_their_pivot() {
        let tags = tags("<group android:rotation=\"90\" android:pivotX=\"1\" android:pivotY=\"1\"/>");
        let (x, y) = group_matrix(&tags[0]).apply((2.0, 1.0));
        assert!((x - 1.0).abs() < 1e-5 && (y - 2.0).abs() < 1e-5);
        assert!((Matrix([2.0, 0.0, 0.0, 2.0, 5.0, 5.0]).scale() - 2.0).abs() < 1e-6);
    }

    fn points(data: &str) -> Vec<Point> {
        outlines(data).into_iter().flat_map(|s| s.points).collect()
    }

    fn near(a: Point, b: Point) -> bool {
        (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
    }

    fn far(p: Point, from: Point) -> f32 {
        ((p.0 - from.0).powi(2) + (p.1 - from.1).powi(2)).sqrt()
    }

    /// A vector drawable with these attributes on its root and this inside.
    fn android(attrs: &str, body: &str) -> Vector {
        let xml =
            format!("<vector xmlns:android=\"http://schemas.android.com/apk/res/android\" {attrs}>{body}</vector>");
        vector(&xml, &Colors::new(), [0, 0, 255, 255]).unwrap()
    }

    /// An SVG picture with these attributes on its root and this inside.
    fn drawn(attrs: &str, body: &str) -> Vector {
        svg(&format!("<svg xmlns=\"http://www.w3.org/2000/svg\" {attrs}>{body}</svg>"), [9, 9, 9, 255]).unwrap()
    }

    /// The points of each shape, one list per shape.
    fn shapes(v: &Vector) -> Vec<Vec<Point>> {
        v.shapes.iter().map(|s| s.subs.iter().flat_map(|sub| sub.points.clone()).collect()).collect()
    }

    const BLUE: Rgba = [0.0, 0.0, 1.0, 1.0];
    const RED: Rgba = [1.0, 0.0, 0.0, 1.0];

    #[test]
    fn path_commands_in_both_forms() {
        let square = vec![(1.0, 1.0), (3.0, 1.0), (5.0, 1.0), (5.0, 4.0), (1.0, 4.0)];
        for data in ["M1,1 L3,1 H5 V4 L1,4 Z", "m1,1 l2,0 h2 v3 l-4,0 z", "M1 1L3 1H5V4L1 4Z", "m1,1l2,0h2v3h-4z"] {
            let subs = outlines(data);
            assert_eq!((subs.len(), subs[0].closed), (1, true), "{data}");
            assert_eq!(subs[0].points, square, "{data}");
        }
        // Every relative point is counted from where the command began.
        for (absolute, relative) in [
            ("M1,1 C1,3 3,3 3,1", "m1,1 c0,2 2,2 2,0"),
            ("M1,1 C1,3 3,3 3,1 S5,-1 5,1", "m1,1 c0,2 2,2 2,0 s2,-2 2,0"),
            ("M1,1 Q2,3 3,1 T5,1", "m1,1 q1,2 2,0 t2,0"),
            ("M1,1 A2,1 30 1 0 4,3", "m1,1 a2,1 30 1 0 3,2"),
            ("M1,1 L2,2 M5,5 L6,6", "m1,1 l1,1 m3,3 l1,1"),
        ] {
            let (a, r) = (points(absolute), points(relative));
            assert!(a.len() > 3 && a.len() == r.len(), "{absolute}");
            assert!(a.iter().zip(&r).all(|(p, q)| near(*p, *q)), "{absolute}: {a:?} / {r:?}");
        }
    }

    #[test]
    fn commands_repeat_without_their_letter() {
        assert_eq!(points("M0,0 1,1 2,0"), vec![(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)], "more pairs after M are lines");
        assert_eq!(points("m1,1 1,1 1,1"), vec![(1.0, 1.0), (2.0, 2.0), (3.0, 3.0)]);
        assert_eq!(points("M0,0 H1 2 3"), vec![(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (3.0, 0.0)]);
        assert_eq!(points("M0,0 v1 1"), vec![(0.0, 0.0), (0.0, 1.0), (0.0, 2.0)]);
        assert_eq!(points("M0,0 l1,0 0,1 -1,0"), vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]);
        let cubic = points("M0 0 C0 1 1 1 1 0 1 -1 2 -1 2 0");
        assert_eq!((cubic.len(), cubic[CURVE_STEPS], cubic[2 * CURVE_STEPS]), (49, (1.0, 0.0), (2.0, 0.0)));
        assert_eq!(points("M0 0 q1 1 2 0 1 1 2 0").last(), Some(&(4.0, 0.0)));
        assert_eq!(points("M0 0 t1 0 1 0").last(), Some(&(2.0, 0.0)));
        assert_eq!(points("M0 0 a1 1 0 0 1 2 0 1 1 0 0 1 2 0").last(), Some(&(4.0, 0.0)));
    }

    #[test]
    fn numbers_in_every_spelling() {
        assert_eq!(points("M1.5.5-.5-2"), vec![(1.5, 0.5), (-0.5, -2.0)]);
        assert_eq!(points("M1e-3 2E2L+3,4"), vec![(0.001, 200.0), (3.0, 4.0)]);
        assert_eq!(points("M1.,2.L.0,0"), vec![(1.0, 2.0), (0.0, 0.0)]);
        assert_eq!(points("M0 0L1e1 1e+1"), vec![(0.0, 0.0), (10.0, 10.0)]);
        assert_eq!(points("M0,0,1,1"), vec![(0.0, 0.0), (1.0, 1.0)]);
        assert_eq!(points(" M 0\t0\nL 1\r\n1 "), vec![(0.0, 0.0), (1.0, 1.0)]);
        assert_eq!(points("M0 0L-1-1"), vec![(0.0, 0.0), (-1.0, -1.0)]);
        assert_eq!(points("M0 0L1 1.5.5.5"), vec![(0.0, 0.0), (1.0, 1.5), (0.5, 0.5)]);
        assert_eq!(points("M007 08 L1 1"), vec![(7.0, 8.0), (1.0, 1.0)]);
        // An `e` with no digits after it is not part of the number.
        assert_eq!(points("M0 0 L1 1e L5 5"), vec![(0.0, 0.0), (1.0, 1.0)]);
        // What is not a number, or too large to be one, ends the reading.
        for bad in ["L. 5", "L- 5", "L+ 5", "L1e99 1", "L1 -1e39", "L99999999999999999999999999999999999999999 1", "L1"]
        {
            assert_eq!(points(&format!("M0 0 L1 1 {bad} L7 7")), vec![(0.0, 0.0), (1.0, 1.0)], "{bad}");
        }
    }

    #[test]
    fn cubic_curves_and_the_ones_that_carry_on() {
        let curve = points("M0,0 C0,10 10,10 10,0");
        assert_eq!((curve.len(), curve[0], curve[CURVE_STEPS]), (CURVE_STEPS + 1, (0.0, 0.0), (10.0, 0.0)));
        assert!(near(curve[CURVE_STEPS / 2], (5.0, 7.5)));
        // `S` mirrors the control point before it.
        let two = points("M0,0 C0,10 10,10 10,0 S20,-10 20,0");
        assert!(near(two[CURVE_STEPS + CURVE_STEPS / 2], (15.0, -7.5)), "{:?}", two[36]);
        // With no cubic curve before it, the first control point is where the pen is.
        assert!(near(points("M0 0 S10 10 10 0")[CURVE_STEPS / 2], (5.0, 3.75)));
        let after_quad = points("M0 0 Q5 10 10 0 S20 10 20 0");
        assert!(near(after_quad[CURVE_STEPS + CURVE_STEPS / 2], (15.0, 3.75)));
        let after_line = points("M0,0 C0,10 10,10 10,0 L10,0 S20,10 20,0");
        assert!(near(after_line[after_line.len() - 1 - CURVE_STEPS / 2], (15.0, 3.75)));
    }

    #[test]
    fn quadratic_curves_and_the_ones_that_carry_on() {
        let curve = points("M0 0 Q5 10 10 0");
        assert_eq!((curve.len(), curve[CURVE_STEPS]), (CURVE_STEPS + 1, (10.0, 0.0)));
        assert!(near(curve[CURVE_STEPS / 2], (5.0, 5.0)));
        let two = points("M0 0 Q5 10 10 0 T20 0");
        assert!(near(two[CURVE_STEPS + CURVE_STEPS / 2], (15.0, -5.0)));
        // Each `T` mirrors the control point the one before it made up.
        let three = points("M0 0 Q5 10 10 0 T20 0 T30 0");
        assert!(near(three[2 * CURVE_STEPS + CURVE_STEPS / 2], (25.0, 5.0)));
        // With no quadratic curve before it, it is a straight line.
        for data in ["M0 0 T10 0", "M0 0 C0 10 10 10 10 0 T20 0", "M0 0 Q5 10 10 0 L10 0 T20 0"] {
            let line = points(data);
            assert!(line[line.len() - CURVE_STEPS..].iter().all(|p| p.1.abs() < 1e-4), "{data}");
        }
    }

    #[test]
    fn arcs_go_the_way_their_flags_say() {
        // A half circle from left to right: over the top, or under.
        let over = points("M0 0 A5 5 0 0 1 10 0");
        let under = points("M0 0 A5 5 0 0 0 10 0");
        let (top, bottom) = (
            |p: &[Point]| p.iter().map(|p| p.1).fold(f32::MAX, f32::min),
            |p: &[Point]| p.iter().map(|p| p.1).fold(f32::MIN, f32::max),
        );
        assert!((top(&over) + 5.0).abs() < 0.05 && bottom(&over) < 1e-3, "{over:?}");
        assert!((bottom(&under) - 5.0).abs() < 0.05 && top(&under) > -1e-3, "{under:?}");
        // A quarter and three quarters of a circle, about different centres.
        let small = points("M0 0 A5 5 0 0 1 5 5");
        let large = points("M0 0 A5 5 0 1 1 5 5");
        assert!(small.iter().all(|p| (far(*p, (0.0, 5.0)) - 5.0).abs() < 1e-3), "{small:?}");
        assert!(large.iter().all(|p| (far(*p, (5.0, 0.0)) - 5.0).abs() < 1e-3), "{large:?}");
        assert!(large.len() >= 3 * small.len() - 3 && small.len() >= 8, "{} / {}", large.len(), small.len());
        assert_eq!((small[0], *small.last().unwrap(), *large.last().unwrap()), ((0.0, 0.0), (5.0, 5.0), (5.0, 5.0)));
        // Radii too short to reach are enlarged until they do.
        let reached = points("M0 0 A1 1 0 0 1 10 0");
        assert!(reached.iter().all(|p| (far(*p, (5.0, 0.0)) - 5.0).abs() < 1e-3), "{reached:?}");
        // An ellipse turned a quarter: its long side lies along y.
        let turned = points("M0 0 A10 5 90 0 1 0 20");
        assert!(turned.len() > 8);
        for p in &turned {
            let on = (p.1 - 10.0).powi(2) / 100.0 + p.0.powi(2) / 25.0;
            assert!((on - 1.0).abs() < 1e-3, "{p:?}");
        }
        assert_eq!(points("M0 0 A-5 -5 0 0 1 10 0"), over, "the sign of a radius does not count");
    }

    #[test]
    fn arcs_that_are_not_arcs() {
        assert_eq!(points("M0 0 A0 5 0 0 1 10 0"), vec![(0.0, 0.0), (10.0, 0.0)], "no radius: a line");
        assert_eq!(points("M0 0 A5 0 0 0 1 10 0"), vec![(0.0, 0.0), (10.0, 0.0)]);
        assert_eq!(points("M1 1 A5 5 0 1 1 1 1 L2 2"), vec![(1.0, 1.0), (1.0, 1.0), (2.0, 2.0)], "to where it is");
        // A flag is 0 or 1; anything else ends the reading.
        assert_eq!(points("M0 0 L1 1 A5 5 0 2 1 9 9"), vec![(0.0, 0.0), (1.0, 1.0)]);
        assert_eq!(points("M0 0 L1 1 A5 5 0 1 -1 9 9"), vec![(0.0, 0.0), (1.0, 1.0)]);
        assert_eq!(points("M0 0 L1 1 A5 5 0 1"), vec![(0.0, 0.0), (1.0, 1.0)]);
    }

    #[test]
    fn outlines_start_and_end() {
        let subs = outlines("M0 0 L1 0 L1 1 Z L5 5");
        assert_eq!((subs.len(), subs[0].closed, subs[1].closed), (2, true, false));
        assert_eq!(subs[1].points, vec![(0.0, 0.0), (5.0, 5.0)], "after closing, the pen is back at the start");
        let subs = outlines("M0 0 L1 1 M5 5 L6 6 z");
        assert_eq!((subs.len(), subs[0].closed, subs[1].closed), (2, false, true));
        assert_eq!(outlines("M0 0 L1 1 zz Z").len(), 1);
        // A point alone is not an outline.
        for nothing in ["", "   ", "Z", "M5 5", "M0 0 Z", "M0 0 M1 1 M2 2", "1 2 3", "M", "é", "M0"] {
            assert!(outlines(nothing).is_empty(), "{nothing:?}");
        }
        assert_eq!(points("L1 1"), vec![(0.0, 0.0), (1.0, 1.0)], "with no M the pen starts at the origin");
        assert_eq!(points("M0 0 M1 1 L2 2"), vec![(1.0, 1.0), (2.0, 2.0)]);
        // What is not a command ends the reading and keeps what was read.
        for junk in ["X5 5", "é", "#", "B 1 2", "(", "\0"] {
            assert_eq!(points(&format!("M0 0 L1 1 {junk} L9 9")), vec![(0.0, 0.0), (1.0, 1.0)], "{junk:?}");
        }
    }

    #[test]
    fn android_colours() {
        let none = Colors::new();
        let read = |value: &str| color(value, &none, BLUE, 0);
        assert_eq!(read("#f00"), Some(RED));
        assert_eq!(read("#8f00"), Some([1.0, 0.0, 0.0, 136.0 / 255.0]));
        assert_eq!(read("#00ff00"), Some([0.0, 1.0, 0.0, 1.0]));
        assert_eq!(read("#8000FF00"), Some([0.0, 1.0, 0.0, 128.0 / 255.0]));
        assert_eq!(read(" #FfF\n"), Some([1.0; 4]));
        assert_eq!(read("#00000000"), Some([0.0; 4]));
        // Opacity comes first here, and last on the web.
        assert_eq!(web_color("#ff000080"), read("#80ff0000"));
        for bad in ["#", "#1", "#12", "#12345", "#1234567", "#123456789", "#ggg", "#+ff", "#-ff", "#ff ff", "#éé"] {
            assert_eq!(read(bad), None, "{bad}");
        }
        for not_android in ["", "red", "fff", "rgb(1,2,3)", "0xff0000"] {
            assert_eq!(read(not_android), None, "{not_android}");
        }
        assert_eq!(read("@android:color/white"), Some([1.0; 4]));
        assert_eq!(read("@android:color/black"), Some([0.0, 0.0, 0.0, 1.0]));
        assert_eq!(read("@android:color/transparent"), Some([0.0; 4]));
        // What only the theme or another file knows is shown in the colour given for that.
        for unknown in
            ["@android:color/holo_blue_dark", "?android:attr/textColorPrimary", "?colorPrimary", "@drawable/x"]
        {
            assert_eq!(read(unknown), Some(BLUE), "{unknown}");
        }
    }

    #[test]
    fn colours_that_name_other_colours() {
        let mut colors = Colors::new();
        for (name, value) in [
            ("c0", "@color/c1"),
            ("c1", "@color/c2"),
            ("c2", "@color/c3"),
            ("c3", " #f00 "),
            ("deep", "@color/c0"),
            ("me", "@color/me"),
            ("a", "@color/b"),
            ("b", "@color/a"),
            ("theme", "?attr/colorPrimary"),
            ("bad", "nonsense"),
        ] {
            colors.insert(name.to_string(), value.to_string());
        }
        assert_eq!(color("@color/c3", &colors, BLUE, 0), Some(RED));
        assert_eq!(color("@color/c0", &colors, BLUE, 0), Some(RED));
        // Only so far: one that names itself would never end.
        assert_eq!(color("@color/deep", &colors, BLUE, 0), Some(BLUE));
        assert_eq!(color("@color/me", &colors, BLUE, 0), Some(BLUE));
        assert_eq!(color("@color/a", &colors, BLUE, 0), Some(BLUE));
        assert_eq!(color("@color/theme", &colors, BLUE, 0), Some(BLUE));
        assert_eq!(color("@color/bad", &colors, BLUE, 0), None);
    }

    #[test]
    fn colours_of_a_values_file() {
        let mut colors = Colors::new();
        read_colors(
            "<?xml version=\"1.0\"?>\n<resources>\n  <!-- brand -->\n  <color name=\"a\">#111</color>\n  \
             <color name='b' tools:ignore=\"x\">\n    @color/a\n  </color>\n  <color name=\"empty\"></color>\n  \
             <color name=\"closed\"/>\n  <color translatable=\"false\" name=\"late\">#222</color>\n  \
             <string name=\"s\">#333</string>\n  <color>#444</color>\n  <color name=\"a\">#555</color>\n  <color name=\"cut\"",
            &mut colors,
        );
        let mut found: Vec<(&str, &str)> = colors.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        found.sort();
        // The last of a name wins; what has no name or no value is left out.
        assert_eq!(found, vec![("a", "#555"), ("b", "@color/a"), ("late", "#222")]);
        read_colors("", &mut colors);
        read_colors("<color ", &mut colors);
        read_colors("<color name=>x</color><color name=\"é\">é</color>", &mut colors);
        assert_eq!(colors.get("é").map(String::as_str), Some("é"));
    }

    #[test]
    fn colours_come_from_the_values_folder_beside_the_drawable() {
        let root = std::env::temp_dir().join(format!("lightdroid-preview-test-{}", std::process::id()));
        let (drawable, values) = (root.join("res/drawable"), root.join("res/values"));
        std::fs::create_dir_all(&drawable).unwrap();
        std::fs::create_dir_all(&values).unwrap();
        std::fs::write(values.join("colors.xml"), "<resources><color name=\"brand\">#f00</color></resources>").unwrap();
        std::fs::write(values.join("more.xml"), "<resources><color name=\"other\">@color/brand</color></resources>")
            .unwrap();
        std::fs::write(values.join("notes.txt"), "<color name=\"not\">#000</color>").unwrap();
        let colors = colors_beside(&drawable.join("icon.xml"));
        let missing = colors_beside(&root.join("nowhere/drawable/icon.xml"));
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(colors.len(), 2, "{colors:?}");
        assert_eq!(color("@color/other", &colors, BLUE, 0), Some(RED));
        assert!(missing.is_empty() && colors_beside(Path::new("icon.xml")).is_empty());
    }

    #[test]
    fn numbers_with_units() {
        for (text, value) in [
            ("24dp", 24.0),
            ("1.5", 1.5),
            (" 12sp ", 12.0),
            ("-3", -3.0),
            ("24.0dip", 24.0),
            (".5px", 0.5),
            ("1e3", 1000.0),
        ] {
            assert_eq!(number(text), Some(value), "{text}");
        }
        for bad in ["", "dp", "@dimen/x", "NaN", "inf", "-inf", "infinity", "1e99", "1 2", "12 dp", "--1", "1,5"] {
            assert_eq!(number(bad), None, "{bad}");
        }
    }

    #[test]
    fn tags_of_a_document() {
        let found = tags("text <a  one = \"1\"\n\ttwo='2'  x:three=\"a 'b' c\"> more </a ><b/><c d=\"\"/></ e>");
        let names: Vec<_> = found.iter().map(|t| (t.name, t.kind)).collect();
        assert_eq!(
            names,
            vec![("a", Kind::Open), ("a", Kind::Close), ("b", Kind::Empty), ("c", Kind::Empty), ("", Kind::Close)]
        );
        assert_eq!(found[0].attrs, vec![("one", "1"), ("two", "2"), ("x:three", "a 'b' c")]);
        assert_eq!((found[0].get("three"), found[0].get("x"), found[3].get("d")), (Some("a 'b' c"), None, Some("")));
        // Comments, the prolog and a doctype are not tags.
        let found = tags("<?xml version=\"1.0\"?><!DOCTYPE svg><!-- <no/> --><yes/><!-- open <never/>");
        assert_eq!(found.iter().map(|t| t.name).collect::<Vec<_>>(), vec!["yes"]);
        // A tag that never ends is not one; neither is what follows it.
        assert_eq!(tags("<a/><b c=\"1\"").len(), 1);
        assert_eq!(tags("<a/><b c=\"1><d/>").len(), 1);
        // A value with no quotes ends the reading of that tag's attributes.
        let found = tags("<a b=1 c=\"2\"><d e=\"3\" f g=\"4\"/>");
        assert!(found[0].attrs.is_empty());
        assert_eq!((found[1].get("e"), found[1].attrs.len()), (Some("3"), 2));
        for odd in
            ["", "<", ">", "<>", "</>", "< >", "<<a>>", "<a b=>", "<a =\"\">", "<a b='>", "<é ü=\"ß\"/>", "<a\0b/>"]
        {
            let _ = tags(odd);
        }
        assert_eq!(tags("<é ü=\"ß\"/>")[0].get("ü"), Some("ß"));
    }

    #[test]
    fn a_vector_drawable_says_how_large_it_is() {
        let size = |attrs: &str| {
            let v = android(attrs, "");
            (v.width, v.height, v.viewport)
        };
        assert_eq!(size(""), (24.0, 24.0, (24.0, 24.0)));
        assert_eq!(size("android:width=\"48dp\" android:height=\"12dp\""), (48.0, 12.0, (48.0, 12.0)));
        assert_eq!(
            size("android:width=\"48dp\" android:height=\"12dp\" android:viewportWidth=\"100\" android:viewportHeight=\"50.5\""),
            (48.0, 12.0, (100.0, 50.5))
        );
        // A size that is none, or kept in another file, is the usual 24.
        assert_eq!(size("android:width=\"0dp\" android:height=\"-4dp\""), (24.0, 24.0, (24.0, 24.0)));
        assert_eq!(size("android:width=\"@dimen/icon\" android:height=\"wrap_content\""), (24.0, 24.0, (24.0, 24.0)));
        assert_eq!(size("android:width=\"NaN\" android:height=\"1e99dp\""), (24.0, 24.0, (24.0, 24.0)));
        assert_eq!(
            size("android:width=\"10dp\" android:viewportWidth=\"0\" android:viewportHeight=\"-1\""),
            (10.0, 24.0, (10.0, 24.0))
        );
        for (alpha, expected) in [("0.5", 0.5), ("7", 1.0), ("-1", 0.0), ("x", 1.0)] {
            assert_eq!(android(&format!("android:alpha=\"{alpha}\""), "").alpha, expected, "{alpha}");
        }
        assert_eq!(android("", "").alpha, 1.0);
        assert_eq!(android("android:tint=\"#f00\"", "").tint, Some(RED));
        assert_eq!(android("android:tint=\"?attr/colorControlNormal\"", "").tint, Some(BLUE));
        assert_eq!(android("", "").tint, None);
    }

    #[test]
    fn what_is_not_a_vector_drawable() {
        let read = |xml: &str| vector(xml, &Colors::new(), [0; 4]);
        for not in ["", "words", "<shape/>", "<vector", "<!-- <vector/> -->", "<svg><vector/></svg>", "<vectors/>", "<"]
        {
            assert!(read(not).is_none(), "{not:?}");
        }
        assert!(read("<vector/>").is_some_and(|v| v.shapes.is_empty() && v.width == 24.0));
        assert!(read("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!-- icon -->\n<vector>").is_some());
        // Cut short in the middle of a path: what came whole is kept.
        let cut = read("<vector><path android:pathData=\"M0,0h4v4z\"/><path android:pathData=\"M0,0h4").unwrap();
        assert_eq!(cut.shapes.len(), 1);
        assert!(is_vector("<?xml version=\"1.0\"?>\n<vector>") && !is_vector("<svg>") && !is_vector(""));
        assert!(is_vector(&format!("{}<vector>", " ".repeat(4000))));
        assert!(!is_vector(&format!("{}<vector>", " ".repeat(5000))), "only near the start");
    }

    #[test]
    fn a_path_is_painted_as_it_says() {
        let v = android(
            "",
            "<path android:pathData=\"M0,0h4v4z\" android:fillColor=\"#80ff0000\" android:fillAlpha=\"0.5\" \
             android:strokeColor=\"#fff\" android:strokeAlpha=\"2\" android:strokeWidth=\"1.5\" \
             android:fillType=\"EVENODD\" android:strokeLineCap=\"round\"/>\
             <path android:pathData=\"M0,0h4\"></path>\
             <path android:fillColor=\"nonsense\" android:strokeColor=\"?attr/x\" android:strokeAlpha=\"-1\" \
             android:strokeWidth=\"-3\" android:fillType=\"nonZero\" android:strokeLineCap=\"butt\"/>\
             <path android:pathData=\"M0,0h4\" android:strokeLineCap=\"square\" android:strokeWidth=\"2dp\"/>",
        );
        assert_eq!(v.shapes.len(), 4);
        let s = &v.shapes[0];
        assert_eq!(s.fill, Some([1.0, 0.0, 0.0, 128.0 / 255.0 * 0.5]));
        assert_eq!((s.stroke, s.stroke_width, s.even_odd, s.round_caps), (Some([1.0; 4]), 1.5, true, true));
        assert_eq!((s.subs.len(), s.subs[0].closed, s.subs[0].points.len()), (1, true, 3));
        // Nothing said: nothing painted.
        let s = &v.shapes[1];
        assert_eq!((s.fill, s.stroke, s.stroke_width, s.even_odd, s.round_caps), (None, None, 0.0, false, false));
        assert_eq!(s.subs[0].points, vec![(0.0, 0.0), (4.0, 0.0)]);
        let s = &v.shapes[2];
        assert_eq!((s.fill, s.stroke, s.stroke_width), (None, Some([0.0, 0.0, 1.0, 0.0]), 0.0));
        assert!(s.subs.is_empty() && !s.even_odd && !s.round_caps);
        // Square ends are drawn as round ones.
        assert_eq!((v.shapes[3].round_caps, v.shapes[3].stroke_width), (true, 2.0));
    }

    #[test]
    fn groups_inside_groups() {
        let line = |data: &str| format!("<path android:pathData=\"{data}\" android:strokeWidth=\"1\"/>");
        let v = android(
            "",
            &format!(
                "<group android:translateX=\"10\" android:scaleX=\"2\" android:scaleY=\"2\">\
                 <group android:translateY=\"1\">{}</group>{}</group>{}</group></group>{}\
                 <group android:scaleX=\"3\" android:pivotX=\"10\"><group android:name=\"empty\"/>{}",
                line("M1,1h1"),
                line("M0,0h1"),
                line("M0,0h1"),
                line("M0,0h1"),
                line("M10,0h1"),
            ),
        );
        let found = shapes(&v);
        // The inner group moves first, then the outer one doubles and moves.
        assert_eq!(found[0], vec![(12.0, 4.0), (14.0, 4.0)]);
        assert_eq!(found[1], vec![(10.0, 0.0), (12.0, 0.0)]);
        // Outside every group, and after more groups were closed than opened.
        assert_eq!(found[2], vec![(0.0, 0.0), (1.0, 0.0)]);
        assert_eq!(found[3], vec![(0.0, 0.0), (1.0, 0.0)]);
        // Enlarged about its pivot; the group before it had no inside.
        assert_eq!(found[4], vec![(10.0, 0.0), (13.0, 0.0)]);
        let widths: Vec<f32> = v.shapes.iter().map(|s| s.stroke_width).collect();
        assert_eq!(widths[..4], [2.0, 2.0, 1.0, 1.0]);
        assert!((widths[4] - 3.0_f32.sqrt()).abs() < 1e-5, "a line is as much thicker as the area is larger");
    }

    #[test]
    fn what_a_vector_drawable_cannot_show_is_left_out() {
        let v = android(
            "",
            "<clip-path android:pathData=\"M0,0h24v24h-24z\"/><foo><bar android:pathData=\"M0,0h9\"/></foo>\
             <item android:color=\"#0f0\"/><gradient android:startColor=\"#0f0\"/>\
             <path android:pathData=\"M0,0h4v4z\"/>text<animated-vector/><gradient android:startColor=\"#0f0\"/>",
        );
        // A gradient that is not given to a path as its colour colours nothing.
        assert_eq!((v.shapes.len(), v.shapes[0].fill, v.shapes[0].stroke), (1, None, None));
    }

    #[test]
    fn a_gradient_is_its_first_colour() {
        let with = |attr: &str, own: &str, inside: &str| {
            let v = android(
                "xmlns:aapt=\"http://schemas.android.com/aapt\"",
                &format!(
                    "<path android:pathData=\"M0,0h4v4z\" {own}><aapt:attr name=\"android:{attr}\">{inside}</aapt:attr>\
                     <item android:color=\"#fff\"/></path>"
                ),
            );
            (v.shapes[0].fill, v.shapes[0].stroke)
        };
        let green = Some([0.0, 1.0, 0.0, 1.0]);
        let ends = "<gradient android:type=\"linear\" android:startColor=\"#00ff00\" android:endColor=\"#00f\"/>";
        let stops = "<gradient android:type=\"radial\"><item android:offset=\"0\" android:color=\"#0f0\"/>\
                     <item android:offset=\"1\" android:color=\"#f00\"/></gradient>";
        assert_eq!(with("fillColor", "", ends), (green, None));
        assert_eq!(with("fillColor", "", stops), (green, None));
        assert_eq!(with("strokeColor", "", stops), (None, green));
        // A colour the path gives itself stays.
        assert_eq!(with("fillColor", "android:fillColor=\"#f00\"", stops), (Some(RED), None));
        assert_eq!(with("pathData", "", stops), (None, None));
        assert_eq!(with("fillColor", "", "<gradient/>"), (None, None));
    }

    #[test]
    fn pictures_are_as_large_as_asked() {
        let wide = android("android:width=\"24dp\" android:height=\"12dp\"", "");
        let size = |longest: usize| {
            let p = render(&wide, longest);
            assert_eq!(p.rgba.len(), p.width * p.height * 4);
            (p.width, p.height)
        };
        assert_eq!((size(48), size(24), size(5)), ((48, 24), (24, 12), (5, 3)));
        assert_eq!(size(0), (1, 1), "never no pixels at all");
        let tall = android("android:width=\"1dp\" android:height=\"1000dp\"", "");
        assert_eq!((render(&tall, 10).width, render(&tall, 10).height), (1, 10));
        assert!(render(&wide, 24).rgba.iter().all(|b| *b == 0), "nothing drawn is clear");
    }

    #[test]
    fn shapes_lie_over_each_other() {
        let square = |colour: &str, extra: &str| {
            format!("<path android:fillColor=\"{colour}\" android:pathData=\"M0,0h4v4h-4z\" {extra}/>")
        };
        let sized = "android:width=\"4dp\" android:height=\"4dp\"";
        let over = render(&android(sized, &(square("#f00", "") + &square("#00f", ""))), 4);
        assert_eq!(at(&over, 1, 1), [0, 0, 255, 255]);
        let glass = render(&android(sized, &(square("#f00", "") + &square("#00f", "android:fillAlpha=\"0.5\""))), 4);
        let [r, g, b, a] = at(&glass, 1, 1);
        assert!((126..=129).contains(&r) && g == 0 && (126..=129).contains(&b) && a == 255, "{:?}", at(&glass, 1, 1));
        // The whole drawing thinned, after its shapes were laid over each other.
        let faint = render(&android(&format!("{sized} android:alpha=\"0.5\""), &square("#f00", "")), 4);
        assert_eq!(at(&faint, 1, 1), [255, 0, 0, 128]);
        // A tint with its own opacity.
        let tinted = render(&android(&format!("{sized} android:tint=\"#8000ff00\""), &square("#f00", "")), 4);
        assert_eq!(at(&tinted, 1, 1), [0, 255, 0, 128]);
    }

    #[test]
    fn line_ends_are_square_or_round() {
        let line = |cap: &str| {
            let v = android(
                "android:width=\"10dp\" android:height=\"10dp\"",
                &format!(
                    "<path android:strokeColor=\"#fff\" android:strokeWidth=\"2\" android:strokeLineCap=\"{cap}\" \
                     android:pathData=\"M3,5 L7,5\"/>"
                ),
            );
            render(&v, 10)
        };
        let (butt, round) = (line("butt"), line("round"));
        assert_eq!((at(&butt, 2, 4)[3], at(&butt, 7, 5)[3], at(&butt, 5, 4)[3]), (0, 0, 255));
        assert!(at(&round, 2, 4)[3] > 100 && at(&round, 7, 5)[3] > 100 && at(&round, 5, 4)[3] == 255);
        assert_eq!((at(&round, 1, 4)[3], at(&round, 8, 5)[3]), (0, 0));
        // A closed outline is stroked all the way round, corners included.
        let frame = android(
            "android:width=\"10dp\" android:height=\"10dp\"",
            "<path android:strokeColor=\"#fff\" android:strokeWidth=\"2\" android:pathData=\"M2,2h6v6h-6z\"/>",
        );
        let frame = render(&frame, 10);
        assert_eq!(
            (at(&frame, 1, 5)[3], at(&frame, 2, 5)[3], at(&frame, 5, 5)[3], at(&frame, 0, 5)[3]),
            (255, 255, 0, 0)
        );
        assert!(at(&frame, 1, 1)[3] > 150 && at(&frame, 8, 8)[3] > 150);
    }

    #[test]
    fn huge_and_tiny_drawings_are_still_drawn() {
        // Sums of numbers that are each fine can be past what a number
        // holds. Such a shape may be drawn wrong; it is drawn all the same.
        for data in [
            "M3e38,0 l3e38,0 3e38,3e38 z",
            "M-3e38,-3e38 Q3e38,3e38 -3e38,3e38 T3e38,0 t3e38,3e38",
            "M0,0 A1e30,1e30 0 0 1 1e30,1e30 A1e-30,1e-30 45 1 0 -1e30,5",
            "M1e-38,1e-38 L2e-38,1e-38 2e-38,2e-38z",
            "M0,0 C3e38,3e38 -3e38,3e38 3e38,-3e38 S-3e38,3e38 0,0",
        ] {
            let body = format!(
                "<group android:scaleX=\"1e30\" android:scaleY=\"1e30\" android:rotation=\"1e30\" android:pivotX=\"-1e30\">\
                 <path android:fillColor=\"#f00\" android:strokeColor=\"#00f\" android:strokeWidth=\"1e30\" \
                 android:pathData=\"{data}\"/></group><path android:fillColor=\"#f00\" android:strokeColor=\"#00f\" \
                 android:strokeWidth=\"3\" android:strokeLineCap=\"round\" android:pathData=\"{data}\"/>"
            );
            for size in
                ["android:width=\"8dp\" android:height=\"8dp\"", "android:width=\"1e30dp\" android:height=\"1e-30dp\""]
            {
                let picture = render(&android(size, &body), 16);
                assert_eq!(picture.rgba.len(), picture.width * picture.height * 4, "{data}");
            }
            let shape = format!(
                "<g transform=\"scale(1e30) translate(-1e30 1e30) skewX(90)\"><path d=\"{data}\" stroke=\"red\" \
                 stroke-width=\"1e30\"/><circle r=\"1e30\"/><rect width=\"3e38\" height=\"3e38\" rx=\"1e30\"/></g>"
            );
            for root in
                ["viewBox=\"-1e30 -1e30 3e38 3e38\"", "width=\"1e30\" viewBox=\"0 0 1e-30 1e30\"", "width=\"1e-30\""]
            {
                let picture = render(&drawn(root, &shape), 16);
                assert_eq!(picture.rgba.len(), picture.width * picture.height * 4, "{data}");
            }
        }
    }

    #[test]
    fn an_svg_picture_says_how_large_it_is() {
        let size = |attrs: &str| {
            let v = drawn(attrs, "");
            (v.width, v.height, v.viewport)
        };
        assert_eq!(size("width=\"40\" height=\"20\""), (40.0, 20.0, (40.0, 20.0)));
        assert_eq!(size("viewBox=\"0 0 200 100\""), (200.0, 100.0, (200.0, 100.0)));
        assert_eq!(size("width=\"50\" viewBox=\"0 0 200 100\""), (50.0, 25.0, (200.0, 100.0)));
        assert_eq!(size("height=\"50\" viewBox=\"0 0 200 100\""), (100.0, 50.0, (200.0, 100.0)));
        assert_eq!(size("width=\"40\" height=\"40\" viewBox=\"5,5,10,20\""), (40.0, 40.0, (10.0, 20.0)));
        assert_eq!(size("width=\"10px\" height=\"2.5em\""), (10.0, 2.5, (10.0, 2.5)));
        // A share of a page there is none of: the view box says.
        assert_eq!(size("width=\"100%\" height=\"100%\" viewBox=\"0 0 30 60\""), (30.0, 60.0, (30.0, 60.0)));
        // Nothing said: the size the web gives a picture.
        assert_eq!(size(""), (300.0, 150.0, (300.0, 150.0)));
        assert_eq!(size("width=\"40\""), (40.0, 150.0, (40.0, 150.0)));
        assert_eq!(size("width=\"0\" height=\"-5\""), (300.0, 150.0, (300.0, 150.0)));
        assert_eq!(size("width=\"auto\" height=\"NaN\""), (300.0, 150.0, (300.0, 150.0)));
        // A view box that is none.
        for bad in ["0 0 0 100", "0 0 100 0", "0 0 -10 20", "0 0 10", "0 0 10 20 30", "", "a b c d", "0 0 1e99 1"] {
            assert_eq!(size(&format!("viewBox=\"{bad}\" width=\"7\" height=\"8\"")), (7.0, 8.0, (7.0, 8.0)), "{bad}");
            assert_eq!(size(&format!("viewBox=\"{bad}\"")), (300.0, 150.0, (300.0, 150.0)), "{bad}");
        }
    }

    #[test]
    fn what_is_not_an_svg_picture() {
        for not in ["", "words", "<vector/>", "<svg", "<!-- <svg> -->", "<svgs>", "</svg>"] {
            assert!(svg(not, [0; 4]).is_none(), "{not:?}");
        }
        // An element with nothing in it has nothing to draw.
        assert!(svg("<svg/>", [0; 4]).is_none());
        let after = "<?xml version=\"1.0\"?>\n<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"x.dtd\">\n<!-- made by hand -->\n\
                     <svg width=\"4\" height=\"4\"><rect width=\"1\" height=\"1\"/>";
        assert_eq!(svg(after, [0; 4]).map(|v| (v.width, v.shapes.len())), Some((4.0, 1)));
        // Cut short, or with values that have no quotes: what can be read is.
        assert_eq!(
            svg("<svg><rect width=\"5\" height=\"5\"/><rect width=\"5\" height=\"5\"", [0; 4]).unwrap().shapes.len(),
            1
        );
        assert_eq!(svg("<svg><rect width=5 height=5/><circle r=\"1\"/>", [0; 4]).unwrap().shapes.len(), 1);
        assert!(svg("<svg><<<>>></g></svg></svg><rect width=\"1\" height=\"1\"/>", [0; 4]).is_some());
        assert!(is_svg("<?xml version=\"1.0\"?>\n<svg xmlns=\"x\">") && !is_svg("<vector>") && !is_svg(""));
        assert!(!is_svg(&format!("{}<svg>", " ".repeat(5000))), "only near the start");
    }

    #[test]
    fn svg_shapes_as_outlines() {
        let one = |body: &str| {
            let v = drawn("viewBox=\"0 0 100 100\"", body);
            assert_eq!(v.shapes.len(), 1, "{body}");
            (v.shapes[0].subs[0].points.clone(), v.shapes[0].subs[0].closed)
        };
        let none = |body: &str| drawn("", body).shapes.is_empty();
        assert_eq!(
            one("<rect x=\"1\" y=\"2\" width=\"3\" height=\"4\"/>"),
            (vec![(1.0, 2.0), (4.0, 2.0), (4.0, 6.0), (1.0, 6.0)], true)
        );
        assert_eq!(one("<rect width=\"3\" height=\"4\"></rect>").0[2], (3.0, 4.0), "no place: the corner");
        assert_eq!(one("<line x1=\"1\" y1=\"2\" x2=\"3\" y2=\"4\"/>"), (vec![(1.0, 2.0), (3.0, 4.0)], false));
        assert_eq!(one("<line x2=\"3\"/>"), (vec![(0.0, 0.0), (3.0, 0.0)], false));
        assert_eq!(one("<polyline points=\"0,0 4,0 4,4\"/>"), (vec![(0.0, 0.0), (4.0, 0.0), (4.0, 4.0)], false));
        assert_eq!(one("<polygon points=\"0 0, 4 0, 4 4\"/>"), (vec![(0.0, 0.0), (4.0, 0.0), (4.0, 4.0)], true));
        assert_eq!(one("<polygon points=\" 0,0\n4,0 4,4 9\"/>").0.len(), 3, "a number with no partner is dropped");
        assert_eq!(one("<path d=\"M1,1h2v2z\"/>"), (vec![(1.0, 1.0), (3.0, 1.0), (3.0, 3.0)], true));

        let (circle, closed) = one("<circle cx=\"5\" cy=\"6\" r=\"3\"/>");
        assert!(closed && circle.len() > 16 && circle.iter().all(|p| (far(*p, (5.0, 6.0)) - 3.0).abs() < 1e-3));
        let (ellipse, closed) = one("<ellipse cx=\"1\" cy=\"2\" rx=\"4\" ry=\"2\"/>");
        assert!(closed && ellipse.len() > 16);
        assert!(ellipse.iter().all(|p| (((p.0 - 1.0) / 4.0).powi(2) + ((p.1 - 2.0) / 2.0).powi(2) - 1.0).abs() < 1e-3));
        let left = ellipse.iter().map(|p| p.0).fold(f32::MAX, f32::min);
        let bottom = ellipse.iter().map(|p| p.1).fold(f32::MIN, f32::max);
        assert!((left + 3.0).abs() < 1e-3 && (bottom - 4.0).abs() < 0.05, "all the way round");

        // What has no size is not there.
        for missing in [
            "<rect width=\"3\"/>",
            "<rect height=\"3\"/>",
            "<rect width=\"-3\" height=\"3\"/>",
            "<rect width=\"3\" height=\"-3\" rx=\"1\"/>",
            "<rect width=\"x\" height=\"3\"/>",
            "<circle cx=\"5\" cy=\"5\"/>",
            "<circle r=\"0\"/>",
            "<circle r=\"-2\"/>",
            "<ellipse rx=\"4\"/>",
            "<ellipse rx=\"4\" ry=\"0\"/>",
            "<polyline/>",
            "<path/>",
        ] {
            assert!(none(missing), "{missing}");
        }
        // Too few points to be an outline: a shape with nothing in it.
        for empty in
            ["<polygon points=\"\"/>", "<polyline points=\"1,1\"/>", "<path d=\"\"/>", "<path d=\"nonsense\"/>"]
        {
            let v = drawn("", empty);
            assert!(v.shapes.len() == 1 && v.shapes[0].subs.is_empty(), "{empty}");
        }
        let _ = drawn("", "<rect width=\"0\" height=\"0\" rx=\"5\"/><rect width=\"0\" height=\"5\"/>");
    }

    #[test]
    fn rectangles_with_round_corners() {
        let rounded = |attrs: &str| {
            let v = drawn("", &format!("<rect x=\"10\" y=\"20\" width=\"10\" height=\"8\" {attrs}/>"));
            assert!(v.shapes[0].subs.len() == 1 && v.shapes[0].subs[0].closed, "{attrs}");
            v.shapes[0].subs[0].points.clone()
        };
        let has = |points: &[Point], p: Point| points.iter().any(|q| near(*q, p));
        let inside = |points: &[Point]| {
            points
                .iter()
                .all(|p| (10.0 - 1e-3..=20.0 + 1e-3).contains(&p.0) && (20.0 - 1e-3..=28.0 + 1e-3).contains(&p.1))
        };
        let both = rounded("rx=\"2\" ry=\"3\"");
        assert!(inside(&both) && both.len() > 12);
        // Where each straight side ends and its corner begins.
        for p in [
            (12.0, 20.0),
            (18.0, 20.0),
            (20.0, 23.0),
            (20.0, 25.0),
            (18.0, 28.0),
            (12.0, 28.0),
            (10.0, 25.0),
            (10.0, 23.0),
        ] {
            assert!(has(&both, p), "{p:?} in {both:?}");
        }
        // The corners themselves are cut off.
        for corner in [(10.0, 20.0), (20.0, 20.0), (20.0, 28.0), (10.0, 28.0)] {
            assert!(both.iter().all(|p| far(*p, corner) > 0.7), "{corner:?}");
        }
        // One radius given: the other is the same.
        assert_eq!(rounded("rx=\"2\""), rounded("rx=\"2\" ry=\"2\""));
        assert_eq!(rounded("ry=\"2\""), rounded("rx=\"2\" ry=\"2\""));
        // No more than half a side.
        assert_eq!(rounded("rx=\"50\" ry=\"50\""), rounded("rx=\"5\" ry=\"4\""));
        assert!(inside(&rounded("rx=\"1e9\"")));
        assert_eq!(rounded("rx=\"0\" ry=\"3\"").len(), 4, "a radius of nothing is a sharp corner");
        assert_eq!(rounded("rx=\"-2\"").len(), 4);
    }

    #[test]
    fn svg_paint_and_what_it_is_inside_of() {
        let v = drawn(
            "",
            "<rect width=\"1\" height=\"1\"/>\
             <rect width=\"1\" height=\"1\" fill=\"none\" stroke=\"blue\" stroke-width=\"3\" stroke-opacity=\".5\"/>\
             <rect width=\"1\" height=\"1\" fill=\"#f00\" fill-opacity=\"0.5\" opacity=\"0.5\"/>\
             <g fill=\"red\" stroke=\"#00f\" stroke-width=\"2\" opacity=\"0.5\" fill-rule=\"evenodd\" stroke-linecap=\"round\">\
               <g opacity=\"0.5\" fill-opacity=\"0.5\"><rect width=\"1\" height=\"1\"/></g>\
               <rect width=\"1\" height=\"1\" fill=\"inherit\" stroke=\"none\" fill-rule=\"nonzero\" stroke-linecap=\"butt\"/>\
               <rect width=\"1\" height=\"1\" fill=\"no-such-colour\" stroke-width=\"-4\"/>\
             </g>\
             <rect width=\"1\" height=\"1\" fill=\"currentColor\" stroke=\"transparent\" opacity=\"7\"/>\
             <rect width=\"1\" height=\"1\" fill=\"red\" style=\"fill:#00f; stroke : lime ;stroke-width:4;;bad\"/>\
             <rect width=\"1\" height=\"1\" stroke-linecap=\"square\"/>",
        );
        let paint: Vec<_> = v.shapes.iter().map(|s| (s.fill, s.stroke, s.stroke_width)).collect();
        let black = [0.0, 0.0, 0.0, 1.0];
        // Black inside and no line, unless something else is said.
        assert_eq!(paint[0], (Some(black), None, 1.0));
        assert_eq!(paint[1], (None, Some([0.0, 0.0, 1.0, 0.5]), 3.0));
        assert_eq!(paint[2], (Some([1.0, 0.0, 0.0, 0.25]), None, 1.0));
        // Opacity multiplies through groups; the rest is handed down as it is.
        assert_eq!(paint[3], (Some([1.0, 0.0, 0.0, 0.125]), Some([0.0, 0.0, 1.0, 0.25]), 2.0));
        assert_eq!(paint[4], (Some([1.0, 0.0, 0.0, 0.5]), None, 2.0));
        // A colour that cannot be read leaves the one handed down.
        assert_eq!(paint[5], (Some([1.0, 0.0, 0.0, 0.5]), Some([0.0, 0.0, 1.0, 0.5]), 0.0));
        let grey = 9.0 / 255.0;
        assert_eq!(paint[6], (Some([grey, grey, grey, 1.0]), None, 1.0));
        // `style` wins over the attribute.
        assert_eq!(paint[7], (Some(BLUE), Some([0.0, 1.0, 0.0, 1.0]), 4.0));
        let rules: Vec<_> = v.shapes.iter().map(|s| (s.even_odd, s.round_caps)).collect();
        assert_eq!(
            rules[..6],
            [(false, false), (false, false), (false, false), (true, true), (false, false), (true, true)]
        );
        assert_eq!(rules[8], (false, true), "square ends are drawn as round ones");
    }

    #[test]
    fn svg_gradients_are_their_first_colour() {
        let v = drawn(
            "",
            "<rect width=\"1\" height=\"1\" fill=\"url(#late)\" stroke=\"url('#round')\"/>\
             <rect width=\"1\" height=\"1\" fill=\"url(#missing)\" stroke=\"url( #styled )\"/>\
             <rect width=\"1\" height=\"1\" fill=\"url(#empty)\"/>\
             <defs><linearGradient id=\"late\"><stop offset=\"0\" stop-color=\"#0000ff\" stop-opacity=\"0.5\"/>\
             <stop offset=\"1\" stop-color=\"red\"/></linearGradient>\
             <radialGradient id=\"round\"><stop stop-color=\"bad\"/><stop stop-color=\"lime\"/></radialGradient>\
             <linearGradient id=\"styled\"><stop style=\"stop-color: #f00; stop-opacity: 9\"/></linearGradient>\
             <linearGradient id=\"empty\"/></defs><stop stop-color=\"red\"/>",
        );
        assert_eq!(v.shapes.len(), 3, "the shapes of a gradient are not drawn themselves");
        // Found wherever it is written, before or after its use.
        assert_eq!((v.shapes[0].fill, v.shapes[0].stroke), (Some([0.0, 0.0, 1.0, 0.5]), Some([0.0, 1.0, 0.0, 1.0])));
        // One that is not there, or has no colours, paints nothing.
        assert_eq!((v.shapes[1].fill, v.shapes[1].stroke), (None, Some(RED)));
        assert_eq!(v.shapes[2].fill, None);
    }

    #[test]
    fn svg_groups_move_what_is_in_them() {
        let v = drawn(
            "viewBox=\"10 20 100 100\"",
            "<rect x=\"10\" y=\"20\" width=\"5\" height=\"5\"/>\
             <g transform=\"translate(10 20)\"><g transform=\"translate(10 0)\"><g transform=\"scale(2)\">\
               <rect width=\"1\" height=\"1\" stroke=\"red\" stroke-width=\"3\"/></g>\
               <line x2=\"1\" transform=\"rotate(90)\"/></g>\
             <line x2=\"1\"/></g></g></g>\
             <line x2=\"1\" transform=\"matrix(0 1 -1 0 10 20) translate(1, 1)\"/>",
        );
        let found = shapes(&v);
        let same = |a: &[Point], b: &[Point]| a.len() == b.len() && a.iter().zip(b).all(|(p, q)| near(*p, *q));
        // The corner of the view box is the corner of the picture.
        assert!(same(&found[0], &[(0.0, 0.0), (5.0, 0.0), (5.0, 5.0), (0.0, 5.0)]), "{:?}", found[0]);
        // The innermost first: doubled, then moved, then moved again.
        assert!(same(&found[1], &[(10.0, 0.0), (12.0, 0.0), (12.0, 2.0), (10.0, 2.0)]), "{:?}", found[1]);
        assert_eq!(v.shapes[1].stroke_width, 6.0);
        assert!(same(&found[2], &[(10.0, 0.0), (10.0, 1.0)]), "{:?}", found[2]);
        assert!(same(&found[3], &[(0.0, 0.0), (1.0, 0.0)]), "{:?}", found[3]);
        // After more groups were closed than opened, the view box still holds.
        assert!(same(&found[4], &[(-1.0, 1.0), (-1.0, 2.0)]), "{:?}", found[4]);
    }

    #[test]
    fn what_an_svg_picture_cannot_show_is_left_out() {
        let v = drawn(
            "",
            "<title>a <b>title</b></title><desc/><style><![CDATA[ g > rect { fill: red } ]]></style><script>if (a &lt; b) {}</script>\
             <defs><g><rect width=\"1\" height=\"1\"/></g><symbol id=\"s\"><circle r=\"2\"/></symbol><defs/></defs>\
             <clipPath id=\"c\"><rect width=\"1\" height=\"1\"/></clipPath><mask><circle r=\"1\"/></mask>\
             <filter id=\"f\"><feGaussianBlur stdDeviation=\"2\"/></filter><pattern><path d=\"M0,0h1\"/></pattern>\
             <text x=\"1\" y=\"1\">words <tspan>more</tspan></text><foreignObject><div><rect/></div></foreignObject>\
             <image href=\"a.png\" width=\"5\" height=\"5\"/><use href=\"#s\"/><a href=\"x\"><switch><unknown/>\
             <rect id=\"shown\" width=\"2\" height=\"2\" clip-path=\"url(#c)\" filter=\"url(#f)\"/></switch></a>\
             <metadata><rdf:RDF><cc:Work rdf:about=\"\"/></rdf:RDF></metadata><marker><path d=\"M0,0h1\"/></marker>",
        );
        // Text is not drawn, nor pictures, nor what is only there to be used elsewhere.
        assert_eq!(shapes(&v), vec![vec![(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)]]);
    }

    #[test]
    fn hidden_svg_shapes() {
        let v = drawn(
            "",
            "<rect width=\"1\" height=\"1\" display=\"none\"/><rect width=\"1\" height=\"1\" visibility=\"hidden\"/>\
             <rect width=\"1\" height=\"1\" style=\"display:none\"/>\
             <g display=\"none\"><rect width=\"2\" height=\"2\" stroke=\"red\"/></g>\
             <g visibility=\"hidden\"><rect width=\"3\" height=\"3\"/></g><rect width=\"4\" height=\"4\" display=\"inline\"/>",
        );
        // A hidden shape is left out; one in a hidden group is kept, and clear.
        let seen: Vec<_> = v.shapes.iter().map(|s| (s.subs[0].points[2].0, s.fill.map(|c| c[3]))).collect();
        assert_eq!(seen, vec![(2.0, Some(0.0)), (3.0, Some(0.0)), (4.0, Some(1.0))]);
        assert_eq!(v.shapes[0].stroke.map(|c| c[3]), Some(0.0));
        assert!(render(&v, 300).rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 0 || px == &[0, 0, 0, 255]));
    }

    #[test]
    fn web_colours() {
        let bytes = |value: &str| web_color(value).map(|c| c.map(|v| (v * 255.0).round() as u8));
        for (value, expected) in [
            ("#f00", [255, 0, 0, 255]),
            ("#F008", [255, 0, 0, 136]),
            ("#00ff00", [0, 255, 0, 255]),
            ("#0000FF80", [0, 0, 255, 128]),
            ("  #abc  ", [170, 187, 204, 255]),
            ("rgb(255, 0, 10)", [255, 0, 10, 255]),
            ("rgb(255,0,10)", [255, 0, 10, 255]),
            ("rgb(255 0 10)", [255, 0, 10, 255]),
            ("rgb(100%, 0%, 50%)", [255, 0, 128, 255]),
            ("rgba(255, 0, 0, 0.5)", [255, 0, 0, 128]),
            ("rgba(255, 0, 0, 50%)", [255, 0, 0, 128]),
            ("rgb(255 0 0 / 0.5)", [255, 0, 0, 128]),
            ("rgb(300, -5, 1e9)", [255, 0, 255, 255]),
            ("rgba(0,0,0,7)", [0, 0, 0, 255]),
            ("rgba(0,0,0,-1)", [0, 0, 0, 0]),
            ("rgb(1,2,3", [1, 2, 3, 255]),
            ("red", [255, 0, 0, 255]),
            ("GREEN", [0, 128, 0, 255]),
            ("Lime", [0, 255, 0, 255]),
            (" grey ", [128, 128, 128, 255]),
            ("gray", [128, 128, 128, 255]),
        ] {
            assert_eq!(bytes(value), Some(expected), "{value}");
        }
        for bad in [
            "",
            "#",
            "#1",
            "#12",
            "#12345",
            "#1234567",
            "#123456789",
            "#ggg",
            "#+f+f+f",
            "#-1-1-1",
            "#+ff",
            "#ééé",
            "#é",
            "rgb()",
            "rgb(1,2)",
            "rgb(a,b,c)",
            "rgb",
            "rgb 1 2 3",
            "no-such-colour",
            "re d",
            "url(#a)",
            "none",
            "ff0000",
            "hsl(0, 100%, 50%)",
            "rgb(NaN, 0, 0)",
            "rgb(inf, 0, 0)",
        ] {
            assert_eq!(web_color(bad), None, "{bad:?}");
        }
        // Every name is a colour, and written once.
        for (i, (name, rgb)) in NAMED.iter().enumerate() {
            assert_eq!(bytes(name), Some([rgb[0], rgb[1], rgb[2], 255]), "{name}");
            assert!(NAMED[i + 1..].iter().all(|(other, _)| other != name), "{name}");
        }
    }

    #[test]
    fn lengths_and_lists_of_numbers() {
        for (text, value) in [
            ("12", 12.0),
            ("1.5px", 1.5),
            ("-3e2", -300.0),
            ("1e-3", 0.001),
            ("1e+3", 1000.0),
            ("2E2mm", 200.0),
            ("50%", 50.0),
            (".5", 0.5),
            ("+4", 4.0),
            (" 7 ", 7.0),
            ("1em", 1.0),
            ("3ex", 3.0),
            ("0", 0.0),
            ("-0.0", 0.0),
            ("10 20", 10.0),
        ] {
            assert_eq!(length(text), Some(value), "{text}");
        }
        for bad in
            ["", " ", "abc", "px", "e5", "-", "+", ".", "1-2", "1.2.3", "--1", "1e999", "-1e999", "NaN", "inf", "é"]
        {
            assert_eq!(length(bad), None, "{bad:?}");
        }
        assert_eq!(numbers("0 0 24 24"), vec![0.0, 0.0, 24.0, 24.0]);
        assert_eq!(numbers(" 1,2 , 3\n4\t5px "), vec![1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(numbers("1 x 2 NaN 3 1e999"), vec![1.0, 2.0, 3.0], "what is not a number is left out");
        assert!(numbers("").is_empty() && numbers(" , ,").is_empty());
    }

    #[test]
    fn transformations() {
        let moved = |list: &str, p: Point| transform(list).apply(p);
        let goes = |list: &str, p: Point, to: Point| assert!(near(moved(list, p), to), "{list}: {:?}", moved(list, p));
        goes("translate(3 4)", (1.0, 1.0), (4.0, 5.0));
        goes("translate(3)", (1.0, 1.0), (4.0, 1.0));
        goes("scale(2)", (1.0, 3.0), (2.0, 6.0));
        goes("scale(2, -1)", (1.0, 3.0), (2.0, -3.0));
        goes("rotate(90)", (1.0, 0.0), (0.0, 1.0));
        goes("rotate(-90)", (1.0, 0.0), (0.0, -1.0));
        goes("rotate(180, 5, 5)", (0.0, 0.0), (10.0, 10.0));
        goes("matrix(1 2 3 4 5 6)", (1.0, 1.0), (9.0, 12.0));
        goes("skewX(45)", (0.0, 2.0), (2.0, 2.0));
        goes("skewY(45)", (2.0, 0.0), (2.0, 2.0));
        // The last written is done first.
        goes("translate(10 0) rotate(90)", (1.0, 0.0), (10.0, 1.0));
        goes("rotate(90) translate(10 0)", (1.0, 0.0), (0.0, 11.0));
        goes("translate(1,1),scale(2)\n\trotate(90)", (1.0, 0.0), (1.0, 3.0));
        goes("scale(2)scale(3)", (1.0, 1.0), (6.0, 6.0));
        // What cannot be read changes nothing, and what follows it still counts.
        for same in
            ["", "none", "translate", "translate(", "translate(5", "matrix(1 2 3)", "matrix(1 2 3 4 5 6 7)", "spin(9)"]
        {
            assert_eq!(transform(same), Matrix::SAME, "{same}");
        }
        assert_eq!(transform("translate()"), Matrix::SAME);
        assert_eq!(transform("scale()"), Matrix::SAME);
        assert_eq!(transform("rotate()"), Matrix::SAME);
        goes("spin(9) translate(3 4) matrix(1) scale(x)", (1.0, 1.0), (4.0, 5.0));
        goes("é(1) translate(3 4)", (1.0, 1.0), (4.0, 5.0));
    }

    #[test]
    fn one_transformation_after_another() {
        let (double, shift) = (Matrix([2.0, 0.0, 0.0, 2.0, 0.0, 0.0]), Matrix([1.0, 0.0, 0.0, 1.0, 3.0, 4.0]));
        assert_eq!(double.after(shift).apply((1.0, 1.0)), (8.0, 10.0));
        assert_eq!(shift.after(double).apply((1.0, 1.0)), (5.0, 6.0));
        assert_eq!(Matrix::SAME.after(shift), shift);
        assert_eq!(shift.after(Matrix::SAME), shift);
        assert_eq!(Matrix::SAME.scale(), 1.0);
        assert_eq!(Matrix([2.0, 0.0, 0.0, 8.0, 9.0, 9.0]).scale(), 4.0);
        assert!((transform("rotate(33) translate(5 5)").scale() - 1.0).abs() < 1e-5);
        assert_eq!(Matrix([2.0, 0.0, 0.0, -2.0, 0.0, 0.0]).scale(), 2.0, "mirrored is not smaller");
        assert_eq!(Matrix([1.0, 1.0, 1.0, 1.0, 0.0, 0.0]).scale(), 0.0, "flattened to a line");
    }

    #[test]
    fn png_pictures() {
        let pixels = vec![255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 0, 9, 9, 9, 9, 1, 2, 3, 4, 5, 6, 7, 8];
        let image = image::RgbaImage::from_raw(3, 2, pixels.clone()).unwrap();
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        let picture = png(&bytes).unwrap();
        assert_eq!((picture.width, picture.height, picture.rgba), (3, 2, pixels));
        // Cut short, or not one at all.
        assert!(png(&bytes[..bytes.len() / 2]).is_none());
        assert!(png(&bytes[..8]).is_none());
        assert!(png(b"").is_none() && png(b"<vector/>").is_none());
        // One byte of the picture changed: its check no longer holds.
        let mut spoiled = bytes.clone();
        let middle = spoiled.len() - 20;
        spoiled[middle] ^= 0xff;
        assert!(png(&spoiled).is_none());
    }

    /// What every drawing read from a file has to be, whatever the file was.
    fn sound(v: &Vector, what: &str) {
        let real = |n: f32| n.is_finite() && n > 0.0;
        assert!(real(v.width) && real(v.height) && real(v.viewport.0) && real(v.viewport.1), "{what}");
        assert!((0.0..=1.0).contains(&v.alpha), "{what}");
        for shape in &v.shapes {
            assert!(shape.stroke_width.is_finite() && shape.stroke_width >= 0.0, "{what}");
            for colour in [shape.fill, shape.stroke, v.tint].into_iter().flatten() {
                assert!(colour.iter().all(|c| (0.0..=1.0).contains(c)), "{what}: {colour:?}");
            }
            for sub in &shape.subs {
                assert!(sub.points.len() > 1, "{what}");
                assert!(sub.points.iter().all(|p| p.0.is_finite() && p.1.is_finite()), "{what}: {:?}", sub.points);
            }
        }
    }

    #[test]
    fn fuzz_path_data() {
        use crate::fuzz::Rng;
        // No number here can grow long: each one ends in a space or begins with a sign or a point.
        const PIECES: [&str; 40] = [
            "M", "m", "L", "l", "H", "h", "V", "v", "C", "c", "S", "s", "Q", "q", "T", "t", "A", "a", "Z", "z", "0 ",
            "1 ", "2 ", "10 ", "100 ", "-1", "+2", ".5", "-.5", "1.5.5", "1e-3 ", "1e3 ", "-7e2 ", "0.0 ", " ", ",",
            "45 ", "360 ", "-0 ", "5,5 ",
        ];
        const JUNK: [&str; 10] = ["e", "E", ".", "-", "+", "#", "é", "X", "1e", "\0"];
        for seed in [11, 12] {
            let mut rng = Rng::new(seed);
            for round in 0..1500 {
                let mut data = rng.text(&PIECES, 40);
                if rng.one_in(3) {
                    let at = rng.below(data.len() + 1);
                    data.insert_str(at, rng.pick(&JUNK));
                }
                let what = format!("seed {seed} round {round}: {data:?}");
                for sub in outlines(&data) {
                    assert!(sub.points.len() > 1, "{what}");
                    assert!(sub.points.iter().all(|p| p.0.is_finite() && p.1.is_finite()), "{what}: {:?}", sub.points);
                }
                // The same as the outline of a path in a drawing.
                let v = drawn("width=\"8\" height=\"8\"", &format!("<path stroke=\"red\" d=\"{data}\"/>"));
                sound(&v, &what);
                if rng.one_in(8) {
                    render(&v, 8);
                }
            }
        }
    }

    #[test]
    fn fuzz_path_data_of_any_size() {
        use crate::fuzz::Rng;
        // Numbers that run together and grow huge: only that nothing fails.
        const PIECES: [&str; 30] = [
            "M", "m", "L", "l", "H", "v", "C", "c", "S", "s", "Q", "q", "T", "t", "A", "a", "Z", "z", "0", "1", "9",
            "e", ".", "-", "+", " ", ",", "3e38", "1e-38", "é",
        ];
        for seed in [21, 22] {
            let mut rng = Rng::new(seed);
            for round in 0..1000 {
                let data = rng.text(&PIECES, 60);
                let subs = outlines(&data);
                assert!(subs.iter().all(|s| s.points.len() > 1), "seed {seed} round {round}: {data:?}");
                if rng.one_in(8) {
                    let body = format!("<path android:fillColor=\"#f00\" android:strokeColor=\"#00f\" android:strokeWidth=\"1\" android:pathData=\"{data}\"/>");
                    render(&android("", &body), 8);
                }
            }
        }
    }

    const ICON: &str = r##"<?xml version="1.0" encoding="utf-8"?>
<!-- An icon with a bit of everything. -->
<vector xmlns:android="http://schemas.android.com/apk/res/android" xmlns:aapt="http://schemas.android.com/aapt"
    android:width="24dp" android:height="24dp" android:viewportWidth="24" android:viewportHeight="24"
    android:tint="?attr/colorControlNormal" android:alpha="0.9">
    <group android:name="g" android:pivotX="12" android:pivotY="12" android:rotation="45" android:scaleX="0.5">
        <path android:fillColor="@color/brand" android:fillAlpha="0.5" android:fillType="evenOdd"
            android:pathData="M12,2C6.48,2 2,6.48 2,12s4.48,10 10,10 10,-4.48 10,-10S17.52,2 12,2zM11,17h2v-6h-2z"/>
        <group android:translateX="2" android:translateY="-2">
            <path android:strokeColor="#80FF0000" android:strokeWidth="2" android:strokeLineCap="round"
                android:pathData="M4,4 Q8,0 12,4 T20,4 a4,4 0 1 0 2,2 l-3 3 h2 v2"/>
        </group>
    </group>
    <path android:pathData="M0,0h24v24h-24z">
        <aapt:attr name="android:fillColor">
            <gradient android:type="linear" android:startX="0" android:endX="24">
                <item android:offset="0" android:color="#FF00FF00"/>
                <item android:offset="1" android:color="#FF0000FF"/>
            </gradient>
        </aapt:attr>
    </path>
</vector>"##;

    const DRAWING: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE svg>
<svg xmlns="http://www.w3.org/2000/svg" width="48" height="24" viewBox="0 0 96 48">
  <title>A drawing with a bit of everything</title>
  <defs>
    <linearGradient id="sky"><stop offset="0" stop-color="#3af" stop-opacity="0.8"/><stop offset="1" stop-color="navy"/></linearGradient>
    <clipPath id="clip"><rect width="10" height="10"/></clipPath>
  </defs>
  <rect x="0" y="0" width="96" height="48" rx="6" ry="4" fill="url(#sky)"/>
  <g transform="translate(10, 5) rotate(15 20 20) scale(1.5)" fill="rgb(255, 200, 0)" stroke="black" stroke-width="2" opacity="0.7">
    <circle cx="20" cy="20" r="12"/>
    <ellipse cx="40" cy="20" rx="8" ry="4" style="fill: #f0f; stroke-opacity: 0.5"/>
    <g transform="matrix(1 0 0 -1 0 40) skewX(10)">
      <line x1="0" y1="0" x2="30" y2="30" stroke-linecap="round"/>
      <polyline points="0,0 5,10 10,0 15,10" fill="none"/>
      <polygon points="20,0 25,10 30,0" fill-rule="evenodd" fill-opacity=".25"/>
    </g>
  </g>
  <path d="M10 40 C 20 20, 40 20, 50 40 S 80 60 90 40 q 2 -8 4 0 t 1 1 A 5 5 30 1 1 70 44 Z" fill="currentColor"/>
  <text x="5" y="45" font-size="6">not drawn</text>
  <use href="#clip"/>
</svg>"##;

    #[test]
    fn the_samples_are_read_whole() {
        let mut colors = Colors::new();
        colors.insert("brand".to_string(), "#f00".to_string());
        let icon = vector(ICON, &colors, [0, 0, 255, 255]).unwrap();
        sound(&icon, "icon");
        assert_eq!((icon.shapes.len(), icon.alpha, icon.tint), (3, 0.9, Some(BLUE)));
        assert_eq!(icon.shapes[0].fill, Some([1.0, 0.0, 0.0, 0.5]));
        assert_eq!((icon.shapes[0].subs.len(), icon.shapes[1].subs.len()), (2, 1));
        assert_eq!(icon.shapes[2].fill, Some([0.0, 1.0, 0.0, 1.0]));
        let drawing = svg(DRAWING, [9, 9, 9, 255]).unwrap();
        sound(&drawing, "drawing");
        assert_eq!(
            (drawing.width, drawing.height, drawing.viewport, drawing.shapes.len()),
            (48.0, 24.0, (96.0, 48.0), 7)
        );
        assert!(drawing.shapes.iter().all(|s| s.subs.len() == 1));
        assert_eq!(render(&icon, 24).rgba.len(), 24 * 24 * 4);
        assert_eq!((render(&drawing, 48).width, render(&drawing, 48).height), (48, 24));
    }

    #[test]
    fn fuzz_vector_drawables() {
        use crate::fuzz::Rng;
        const PIECES: [&str; 42] = [
            "<vector ",
            "android:width=\"24dp\" ",
            "android:height=\"12dp\" ",
            "android:viewportWidth=\"48\" ",
            "android:viewportHeight=\"0\" ",
            "android:alpha=\"0.5\" ",
            "android:tint=\"#f00\" ",
            ">",
            "/>",
            "<group ",
            "android:scaleX=\"2\" ",
            "android:scaleY=\"-3\" ",
            "android:rotation=\"45\" ",
            "android:pivotX=\"12\" ",
            "android:translateY=\"-5\" ",
            "</group>",
            "<path ",
            "android:pathData=\"M2,2h4v4h-4z\" ",
            "android:pathData=\"M0,0 C0,10 10,10 10,0 a5,5 0 1 0 4,4\" ",
            "android:pathData=\"M1 1 Q\" ",
            "android:fillColor=\"#80FF0000\" ",
            "android:fillColor=\"@color/a\" ",
            "android:fillAlpha=\"9\" ",
            "android:strokeColor=\"?attr/x\" ",
            "android:strokeWidth=\"2\" ",
            "android:fillType=\"evenOdd\" ",
            "android:strokeLineCap=\"round\" ",
            "<aapt:attr name=\"android:fillColor\">",
            "<gradient android:startColor=\"#0f0\">",
            "<item android:color=\"#00f\"/>",
            "</aapt:attr>",
            "</path>",
            "</vector>",
            "<!--",
            "-->",
            "<?xml version=\"1.0\"?>",
            "\"",
            "'",
            "=",
            "<",
            " ",
            "é",
        ];
        let mut colors = Colors::new();
        colors.insert("a".to_string(), "@color/a".to_string());
        colors.insert("brand".to_string(), "#8f00".to_string());
        for seed in [31, 32] {
            let mut rng = Rng::new(seed);
            for round in 0..1200 {
                let xml = match rng.below(3) {
                    0 => rng.text(&PIECES, 40),
                    1 => format!("<vector {}", rng.text(&PIECES, 40)),
                    _ => rng.damage(ICON),
                };
                let what = format!("seed {seed} round {round}: {xml:?}");
                assert!(is_vector(&xml) || !xml.contains("<vector"), "{what}");
                if let Some(v) = vector(&xml, &colors, [1, 2, 3, 255]) {
                    sound(&v, &what);
                    if rng.one_in(6) {
                        let picture = render(&v, 1 + rng.below(12));
                        assert_eq!(picture.rgba.len(), picture.width * picture.height * 4, "{what}");
                    }
                }
                read_colors(&xml, &mut Colors::new());
            }
        }
    }

    #[test]
    fn fuzz_svg_pictures() {
        use crate::fuzz::Rng;
        const PIECES: [&str; 52] = [
            "<svg ",
            "width=\"48\" ",
            "height=\"50%\" ",
            "viewBox=\"0 0 96 48\" ",
            "viewBox=\"-5 -5 0 10\" ",
            ">",
            "/>",
            "<g ",
            "</g>",
            "transform=\"translate(5 5) rotate(30 1 1) scale(2)\" ",
            "transform=\"matrix(1 0 0 -1 5 5) skewX(30)\" ",
            "transform=\"scale(0) rotate(\" ",
            "<rect ",
            "x=\"1\" ",
            "y=\"-2\" ",
            "width=\"10\" ",
            "width=\"-10\" ",
            "height=\"6\" ",
            "rx=\"2\" ",
            "ry=\"99\" ",
            "<circle ",
            "<ellipse ",
            "cx=\"5\" ",
            "r=\"3\" ",
            "<line ",
            "x2=\"9\" ",
            "y2=\"9\" ",
            "<polygon ",
            "<polyline ",
            "points=\"0,0 4,0 4,4 1\" ",
            "<path ",
            "d=\"M2,2h4v4h-4z\" ",
            "d=\"M0,0 C0,10 10,10 10,0 a5,5 0 1 0 4,4 T9 9\" ",
            "fill=\"#0f08\" ",
            "fill=\"url(#g)\" ",
            "fill=\"none\" ",
            "stroke=\"rgb(10, 20, 300)\" ",
            "stroke-width=\"2\" ",
            "opacity=\"0.5\" ",
            "style=\"fill: red; stroke-opacity: 2; display: none\" ",
            "fill-rule=\"evenodd\" ",
            "<defs>",
            "</defs>",
            "<linearGradient id=\"g\">",
            "<stop stop-color=\"#0f0\" stop-opacity=\".5\"/>",
            "</linearGradient>",
            "<text>",
            "</text>",
            "</svg>",
            "<!--",
            "\"",
            "é",
        ];
        for seed in [41, 42] {
            let mut rng = Rng::new(seed);
            for round in 0..1200 {
                let xml = match rng.below(3) {
                    0 => rng.text(&PIECES, 40),
                    1 => format!("<svg>{}", rng.text(&PIECES, 40)),
                    _ => rng.damage(DRAWING),
                };
                let what = format!("seed {seed} round {round}: {xml:?}");
                assert!(is_svg(&xml) || !xml.contains("<svg"), "{what}");
                if let Some(v) = svg(&xml, [1, 2, 3, 255]) {
                    sound(&v, &what);
                    if rng.one_in(6) {
                        let picture = render(&v, 1 + rng.below(12));
                        assert_eq!(picture.rgba.len(), picture.width * picture.height * 4, "{what}");
                    }
                }
            }
        }
    }

    #[test]
    fn fuzz_any_bytes() {
        use crate::fuzz::Rng;
        let mut rng = Rng::new(51);
        for round in 0..600 {
            let bytes = rng.bytes(120);
            let text = String::from_utf8_lossy(&bytes);
            let what = format!("round {round}: {text:?}");
            let _ = png(&bytes);
            let mut signed = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
            signed.extend_from_slice(&bytes);
            let _ = png(&signed);
            tags(&text);
            assert!(outlines(&text).iter().all(|s| s.points.len() > 1), "{what}");
            assert!(number(&text).is_none_or(f32::is_finite), "{what}");
            assert!(length(&text).is_none_or(f32::is_finite), "{what}");
            assert!(numbers(&text).iter().all(|n| n.is_finite()), "{what}");
            for colour in [web_color(&text), color(&text, &Colors::new(), BLUE, 0), web_color(&format!("#{text}"))] {
                assert!(colour.is_none_or(|c| c.iter().all(|v| (0.0..=1.0).contains(v))), "{what}");
            }
            transform(&text);
            transform(&format!("rotate({text}) matrix({text}"));
            read_colors(&format!("<color name=\"{text}\">{text}</color>"), &mut Colors::new());
            for xml in [format!("<vector {text}><path android:pathData=\"{text}\"/>"), format!("<vector>{text}")] {
                if let Some(v) = vector(&xml, &Colors::new(), [0; 4]) {
                    render(&v, 4);
                }
            }
            if let Some(v) = svg(&format!("<svg>{text}<rect width=\"{text}\" height=\"1\" fill=\"{text}\"/>"), [0; 4]) {
                render(&v, 4);
            }
        }
    }
}

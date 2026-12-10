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
            let exponent =
                matches!(c, 'e' | 'E') && value[i + 1..].starts_with(|n: char| n.is_ascii_digit() || n == '-');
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
            let (x, y, w, h) = (or0("x"), or0("y"), n("width")?, n("height")?);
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
}

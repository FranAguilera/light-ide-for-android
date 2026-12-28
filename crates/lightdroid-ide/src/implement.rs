//! What a class has still to implement of its interfaces and parents, what
//! it may override, and the code for either. Parents are looked up in the
//! index and read from their files; types are compared as they are written.
//!
//! The list offered says what it could not see. The red mark is given only
//! when everything a class inherits was found and read: see [`Family::sure`].

use crate::complete;
use crate::format;
use crate::highlight::Syntax;
use crate::problems::Mark;
use lightdroid_core::extract::{Lang, Parsers};
use lightdroid_core::members::{types_of, FileTypes, Import, Member, MemberKind, Param, TypeDecl, TypeKind};
use lightdroid_core::query::Index;
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

/// Files past this size are not read for this.
const LARGEST: usize = 1_500_000;
/// No more parents than this are followed.
const MOST_PARENTS: usize = 200;

struct File {
    rel: String,
    types: FileTypes,
}

type Id = (String, usize);

/// A type and the file it is in.
#[derive(Clone)]
struct Place {
    file: Rc<File>,
    at: usize,
}

impl Place {
    fn decl(&self) -> &TypeDecl {
        &self.file.types.types[self.at]
    }

    fn id(&self) -> Id {
        (self.file.rel.clone(), self.at)
    }

    /// `a.b.Outer`: what is around it.
    fn around(&self) -> String {
        joined(&self.file.types.package, &self.decl().container)
    }
}

fn joined(a: &str, b: &str) -> String {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b.to_string(),
        (_, true) => a.to_string(),
        _ => format!("{a}.{b}"),
    }
}

/// Where types are looked for: the index of the project, its files, and the
/// text of those open in the editor, which may not be saved.
pub struct World<'a> {
    pub root: &'a Path,
    pub index: &'a Index,
    pub open: &'a HashMap<String, String>,
    parsers: Parsers,
    files: HashMap<String, Option<Rc<File>>>,
}

/// What a name stands for.
enum Found {
    One(Place),
    None,
    /// Several types answer to it, as those of two source sets.
    Several,
}

impl<'a> World<'a> {
    pub fn new(root: &'a Path, index: &'a Index, open: &'a HashMap<String, String>) -> World<'a> {
        World { root, index, open, parsers: Parsers::new(), files: HashMap::new() }
    }

    fn read(&mut self, rel: &str) -> Option<Rc<File>> {
        if let Some(known) = self.files.get(rel) {
            return known.clone();
        }
        let disk = |rel: &str| {
            let path = self.root.join(rel);
            let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= LARGEST as u64);
            small.then(|| std::fs::read_to_string(path).ok()).flatten()
        };
        let text = self.open.get(rel).cloned().or_else(|| disk(rel));
        let file = text.and_then(|text| self.parse(rel, &text));
        self.files.insert(rel.to_string(), file.clone());
        file
    }

    fn parse(&mut self, rel: &str, text: &str) -> Option<Rc<File>> {
        let lang = Lang::from_path(Path::new(rel)).filter(|l| matches!(l, Lang::Kotlin | Lang::Java))?;
        let types = types_of(&mut self.parsers, lang, text).filter(|_| text.len() <= LARGEST)?;
        Some(Rc::new(File { rel: rel.to_string(), types }))
    }

    /// The type `name` in `around`, as `a.b` or `a.b.Outer`. Those of `own`
    /// are taken from its text, whatever the index says.
    fn lookup(&mut self, around: &str, name: &str, own: &Rc<File>) -> Found {
        let within = |file: &Rc<File>| -> Vec<Place> {
            let all = 0..file.types.types.len();
            let places = all.map(|at| Place { file: file.clone(), at });
            places.filter(|p| p.decl().name == name && !p.decl().is_local && p.around() == around).collect()
        };
        let mut found = within(own);
        let mut paths: Vec<String> =
            self.index.types_in(around, name).unwrap_or_default().into_iter().map(|h| h.path).collect();
        paths.sort();
        paths.dedup();
        for path in paths.into_iter().filter(|p| *p != own.rel) {
            found.extend(self.read(&path).map(|f| within(&f)).unwrap_or_default());
        }
        match (found.len(), found.pop()) {
            (1, Some(place)) => Found::One(place),
            (0, _) => Found::None,
            _ => Found::Several,
        }
    }

    /// Where `path`, as written at `from`, leads: the package or type it is
    /// in, and its name.
    fn resolve(&mut self, path: &str, from: &Place) -> Found {
        let file = from.file.clone();
        let (first, rest) = path.split_once('.').map_or((path, ""), |(a, b)| (a, b));
        if file.types.types.iter().any(|t| t.is_local && t.name == first) {
            return Found::Several;
        }
        let split =
            |full: &str| full.rsplit_once('.').map_or((String::new(), full.to_string()), |(a, b)| (a.into(), b.into()));
        let look = |world: &mut World, full: String| {
            let (around, name): (String, String) = split(&full);
            world.lookup(&around, &name, &file)
        };
        // Inside the types around it, the nearest first.
        let mut around = from.decl().container.clone();
        while !around.is_empty() {
            match look(self, joined(&joined(&file.types.package, &around), path)) {
                Found::None => {}
                found => return found,
            }
            around = around.rsplit_once('.').map_or(String::new(), |(outer, _)| outer.to_string());
        }
        if let Some(import) = file.types.imports.iter().find(|i| i.name == first) {
            return look(self, joined(&import.path, rest));
        }
        match look(self, joined(&file.types.package, path)) {
            Found::None => {}
            found => return found,
        }
        let mut several = Found::None;
        for star in file.types.imports.iter().filter(|i| i.name.is_empty()) {
            several = match (several, look(self, joined(&star.path, path))) {
                (Found::None, found) => found,
                (found, Found::None) => found,
                _ => return Found::Several,
            };
        }
        match several {
            Found::None if !rest.is_empty() => look(self, path.to_string()),
            found => found,
        }
    }
}

/// A member of a parent, with the parent's type parameters filled in.
#[derive(Clone)]
struct Inherited {
    member: Member,
    from: Place,
    /// The types between the class and that parent: names in what fills the
    /// type parameters are written in one of these.
    through: Vec<Place>,
}

impl Inherited {
    fn key(&self) -> Key {
        key(&self.member)
    }
}

/// What two members have in common when one overrides the other: the name,
/// whether it is a function, how many parameters, whether it has a receiver.
type Key = (String, bool, usize, bool);

fn key(m: &Member) -> Key {
    (m.name.clone(), m.kind == MemberKind::Fun, m.params.len(), m.receiver.is_some())
}

/// The types of the parameters as far as they can be compared: without
/// packages, nullability and spaces.
fn shape(m: &Member) -> Vec<String> {
    let bare =
        |ty: &str| without_annotations(ty).chars().filter(|c| !c.is_whitespace() && *c != '?').collect::<String>();
    m.params.iter().map(|p| bare(p.ty.rsplit('.').next().unwrap_or(&p.ty))).collect()
}

/// Everything a class inherits.
#[derive(Default)]
struct Family {
    members: Vec<Inherited>,
    /// Each parent with all of its own.
    above: HashMap<Id, Vec<Id>>,
    /// Parents that are not in the project, or not to be told apart.
    unseen: Vec<String>,
    /// Something of it may not be as it is written: code that is generated,
    /// a file the parser faults, a Java class with a Kotlin parent.
    unsure: bool,
}

impl Family {
    /// Whether nothing about it is a guess.
    fn sure(&self) -> bool {
        self.unseen.is_empty() && !self.unsure
    }
}

/// Whether tools write members of the Java types of this file as it is built.
fn generated(file: &File) -> bool {
    let tools = ["lombok", "com.google.auto", "org.immutables"];
    file.types.imports.iter().any(|i| tools.iter().any(|t| i.path.starts_with(t)))
}

impl World<'_> {
    fn family(&mut self, of: &Place, target: Lang) -> Family {
        let mut family = Family::default();
        self.climb(of, &HashMap::new(), &[], false, target, &mut family);
        family
    }

    /// Adds the parents of `of`, whose own type parameters stand for `fill`.
    fn climb(
        &mut self,
        of: &Place,
        fill: &HashMap<String, String>,
        through: &[Place],
        delegated: bool,
        target: Lang,
        out: &mut Family,
    ) -> Vec<Id> {
        let mut all = Vec::new();
        let decl = of.decl().clone();
        let here = of.file.types.lang;
        out.unsure |= decl.faulty || (here == Lang::Java && generated(&of.file));
        for parent in &decl.supers {
            out.unsure |= parent.delegated;
            if matches!(parent.path.as_str(), "Any" | "Object" | "kotlin.Any" | "java.lang.Object") {
                continue;
            }
            let short = parent.path.rsplit('.').next().unwrap_or(&parent.path).to_string();
            let found = match self.resolve(&parent.path, of) {
                Found::One(place) if through.len() < 40 && out.above.len() < MOST_PARENTS => place,
                _ => {
                    if !out.unseen.contains(&short) {
                        out.unseen.push(short);
                    }
                    continue;
                }
            };
            let theirs = found.file.types.lang;
            if here == Lang::Java && theirs == Lang::Kotlin {
                // `getName()` there is `val name` here: not compared.
                out.unsure = true;
                if target == Lang::Java {
                    out.unseen.push(short);
                    continue;
                }
            }
            let id = found.id();
            all.push(id.clone());
            if let Some(known) = out.above.get(&id) {
                all.extend(known.clone());
                continue;
            }
            // Guards against a type that ends up its own parent.
            out.above.insert(id.clone(), Vec::new());
            let args = parent.args.iter().map(|arg| {
                let arg = if here == Lang::Java && target == Lang::Kotlin { kotlin_type(arg) } else { arg.clone() };
                filled(&arg, fill)
            });
            let raw = if target == Lang::Kotlin { "Any?" } else { "Object" };
            let args = args.chain(std::iter::repeat(raw.to_string()));
            let fill: HashMap<String, String> = found.decl().generics.iter().cloned().zip(args).collect();
            let mut path = through.to_vec();
            path.push(of.clone());
            let by = delegated || parent.delegated;
            for member in found.decl().members.iter().filter(|m| !m.is_private && !m.is_static) {
                let member =
                    if theirs == Lang::Java && target == Lang::Kotlin { in_kotlin(member) } else { member.clone() };
                let mut member = fill_member(member, &fill);
                member.is_abstract &= !by;
                out.members.push(Inherited { member, from: found.clone(), through: path.clone() });
            }
            let above = self.climb(&found, &fill, &path, by, target, out);
            out.above.insert(id, above.clone());
            all.extend(above);
        }
        all
    }
}

/// Whether `mine` stands in for `theirs`. With `closely`, one of several of
/// that name and number of parameters has to have the same types too.
fn stands_in(mine: &Member, theirs: &Inherited, closely: bool) -> bool {
    if key(mine) != theirs.key() {
        return false;
    }
    let alike = theirs.from.decl().members.iter().filter(|m| key(m) == theirs.key()).count();
    !closely || alike < 2 || shape(mine) == shape(&theirs.member)
}

/// The members a class ends up with from its parents, without those another
/// parent overrides and those the class has itself.
fn standing<'f>(own: &TypeDecl, family: &'f Family, closely: bool) -> Vec<&'f Inherited> {
    let mut by_key: HashMap<Key, Vec<&Inherited>> = HashMap::new();
    for one in &family.members {
        by_key.entry(one.key()).or_default().push(one);
    }
    let below = |one: &Inherited, other: &Inherited| {
        family.above.get(&one.from.id()).is_some_and(|above| above.contains(&other.from.id()))
    };
    let gone = |one: &Inherited| {
        own.members.iter().any(|m| stands_in(m, one, closely))
            || by_key[&one.key()].iter().any(|other| below(other, one) && stands_in(&other.member, one, closely))
    };
    family.members.iter().filter(|one| !gone(one)).collect()
}

/// Has every object, so nobody has to write it.
fn of_every_object(m: &Member) -> bool {
    matches!((m.name.as_str(), m.params.len()), ("equals", 1) | ("hashCode" | "toString", 0))
        && m.kind == MemberKind::Fun
}

/// Comes with the kind of class it is.
fn of_its_kind(own: &TypeDecl, m: &Member) -> bool {
    let name = m.name.as_str();
    (own.kind == TypeKind::Enum && matches!(name, "name" | "ordinal" | "compareTo" | "getDeclaringClass"))
        || (own.is_data && (name == "copy" || name.starts_with("component")))
}

fn missing<'f>(own: &TypeDecl, family: &'f Family, closely: bool) -> Vec<&'f Inherited> {
    let standing = standing(own, family, closely);
    let written = |one: &Inherited| {
        standing.iter().any(|other| !other.member.is_abstract && stands_in(&other.member, one, closely))
    };
    let mut out: Vec<&Inherited> = Vec::new();
    for one in standing.iter().copied() {
        let wanted = one.member.is_abstract && !of_every_object(&one.member) && !of_its_kind(own, &one.member);
        // Two parents may ask for the same.
        if wanted && !written(one) && !out.iter().any(|o| stands_in(&o.member, one, closely)) {
            out.push(one);
        }
    }
    out
}

/// Whether a class of this kind has to have everything.
fn must_be_whole(own: &TypeDecl) -> bool {
    !own.is_abstract
        && !own.is_elsewhere
        && !own.faulty
        && !own.entries_have_bodies
        && !own.supers.is_empty()
        && !matches!(own.kind, TypeKind::Interface | TypeKind::Annotation)
}

/// The classes of `text` that do not implement all they have to. Says nothing
/// of a class with a parent it cannot see, and is wrong about none it can.
pub fn marks(world: &mut World, rel: &str, text: &str) -> Vec<Mark> {
    let Some(file) = world.parse(rel, text) else { return Vec::new() };
    world.files.insert(rel.to_string(), Some(file.clone()));
    let mut out = Vec::new();
    for at in 0..file.types.types.len() {
        let place = Place { file: file.clone(), at };
        if !must_be_whole(place.decl()) {
            continue;
        }
        let family = world.family(&place, file.types.lang);
        if !family.sure() {
            continue;
        }
        let missing = missing(place.decl(), &family, false);
        if missing.is_empty() {
            continue;
        }
        let shown: Vec<String> = missing.iter().take(3).map(|one| brief(&one.member)).collect();
        let more = match missing.len().saturating_sub(3) {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        let message = format!("Not implemented: {}{more}.  ⌃I to implement", shown.join(", "));
        out.push(Mark { range: place.decl().name_range.clone(), message });
    }
    out.sort_by_key(|m| m.range.start);
    out
}

fn brief(m: &Member) -> String {
    let params: Vec<&str> = m.params.iter().map(|p| p.name.as_str()).collect();
    match m.kind {
        MemberKind::Fun => format!("{}({})", m.name, params.join(", ")),
        _ => m.name.clone(),
    }
}

/// A member that can be written into the class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// `charge(amount: Int): Boolean`
    pub label: String,
    /// The type it is from.
    pub owner: String,
    /// Lines, with a tab for each step in.
    code: String,
    /// Package, or package and outer type, and name.
    imports: Vec<(String, String)>,
}

/// What can be written into one class.
#[derive(Debug, Clone)]
pub struct Offer {
    /// The class, or `object`.
    pub class: String,
    pub choices: Vec<Choice>,
    /// Parents whose members are not among the choices.
    pub unseen: Vec<String>,
    range: Range<usize>,
    body: Option<Range<usize>>,
    /// An enum with nothing after its entries yet.
    only_entries: bool,
}

/// What the class at byte `at` of `text` has to implement or, with
/// `overriding`, may override. The message is for whoever asked.
pub fn offer(world: &mut World, rel: &str, text: &str, at: usize, overriding: bool) -> Result<Offer, String> {
    let file = world.parse(rel, text).ok_or("Implementing and overriding are for Kotlin and Java files.")?;
    world.files.insert(rel.to_string(), Some(file.clone()));
    let types = &file.types.types;
    let around = (0..types.len()).filter(|i| types[*i].range.start <= at && at <= types[*i].range.end);
    // Outside any class, the first one of the file is meant.
    let at = around.min_by_key(|i| types[*i].range.len()).or(if types.is_empty() { None } else { Some(0) });
    let place = Place { file: file.clone(), at: at.ok_or("There is no class here.")? };
    let own = place.decl().clone();
    let class = if own.name.is_empty() { "object".to_string() } else { own.name.clone() };
    // `: Foo by bar {` is read as if the braces were bar's.
    let braces_lost = own.body.is_none() && text[own.range.clone()].ends_with('}');
    if own.faulty || braces_lost {
        return Err(format!("{class} cannot be read as it is: is something in it half typed?"));
    }
    let family = world.family(&place, file.types.lang);
    let picked: Vec<Inherited> = if overriding {
        let mut seen: Vec<&Inherited> = Vec::new();
        for one in standing(&own, &family, true) {
            if one.member.is_open && !seen.iter().any(|o| stands_in(&o.member, one, true)) {
                seen.push(one);
            }
        }
        seen.into_iter().cloned().collect()
    } else {
        missing(&own, &family, true).into_iter().cloned().collect()
    };
    let mut choices: Vec<Choice> = picked.iter().map(|one| world.choice(one, &place)).collect();
    if overriding {
        choices.extend(
            every_object(file.types.lang)
                .into_iter()
                .filter(|(key, _)| {
                    let has = own.members.iter().any(|m| (m.name.as_str(), m.params.len()) == *key);
                    !has && !picked.iter().any(|one| (one.member.name.as_str(), one.member.params.len()) == *key)
                })
                .map(|(_, choice)| choice),
        );
    }
    if choices.is_empty() {
        let unseen = match family.unseen.as_slice() {
            [] => String::new(),
            unseen => format!(" that can be seen: {} is not in this project's code", unseen.join(", ")),
        };
        let what = if overriding { "override" } else { "implement" };
        return Err(format!("{class} has nothing left to {what}{unseen}."));
    }
    let only_entries = own.kind == TypeKind::Enum && own.members.is_empty();
    Ok(Offer { class, choices, unseen: family.unseen, range: own.range, body: own.body, only_entries })
}

/// What any class may override without a parent.
fn every_object(lang: Lang) -> Vec<((&'static str, usize), Choice)> {
    let choice = |label: &str, code: &str| Choice {
        label: label.to_string(),
        owner: if lang == Lang::Java { "Object" } else { "Any" }.to_string(),
        code: code.to_string(),
        imports: Vec::new(),
    };
    if lang == Lang::Java {
        return vec![
            (
                ("equals", 1),
                choice(
                    "equals(Object o): boolean",
                    "@Override\npublic boolean equals(Object o) {\n\treturn super.equals(o);\n}",
                ),
            ),
            (
                ("hashCode", 0),
                choice("hashCode(): int", "@Override\npublic int hashCode() {\n\treturn super.hashCode();\n}"),
            ),
            (
                ("toString", 0),
                choice("toString(): String", "@Override\npublic String toString() {\n\treturn super.toString();\n}"),
            ),
        ];
    }
    vec![
        (
            ("equals", 1),
            choice(
                "equals(other: Any?): Boolean",
                "override fun equals(other: Any?): Boolean {\n\treturn super.equals(other)\n}",
            ),
        ),
        (("hashCode", 0), choice("hashCode(): Int", "override fun hashCode(): Int {\n\treturn super.hashCode()\n}")),
        (
            ("toString", 0),
            choice("toString(): String", "override fun toString(): String {\n\treturn super.toString()\n}"),
        ),
    ]
}

/// Names every Kotlin file knows, that Java ones become or parents use.
const KNOWN: &[&str] = &[
    "Any",
    "Array",
    "Boolean",
    "BooleanArray",
    "Byte",
    "ByteArray",
    "Char",
    "CharArray",
    "CharSequence",
    "Class",
    "Collection",
    "Comparable",
    "Comparator",
    "Double",
    "DoubleArray",
    "Enum",
    "Exception",
    "Float",
    "FloatArray",
    "Int",
    "IntArray",
    "Integer",
    "Iterable",
    "Iterator",
    "List",
    "Long",
    "LongArray",
    "Map",
    "MutableCollection",
    "MutableIterator",
    "MutableList",
    "MutableMap",
    "MutableSet",
    "Nothing",
    "Number",
    "Object",
    "Pair",
    "Result",
    "Runnable",
    "RuntimeException",
    "Sequence",
    "Set",
    "Short",
    "ShortArray",
    "String",
    "Thread",
    "Throwable",
    "Triple",
    "UInt",
    "ULong",
    "Unit",
    "Void",
];

/// The names in a piece of code, as byte ranges, without those after a dot
/// and those before a colon, which are names of parameters.
fn names(code: &str) -> Vec<Range<usize>> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in code.char_indices().chain([(code.len(), ' ')]) {
        match (start, word(c)) {
            (None, true) => start = Some(i),
            (Some(from), false) => {
                start = None;
                let before = code[..from].trim_end();
                let after = code[i..].trim_start();
                if !before.ends_with('.')
                    && !after.starts_with(':')
                    && !code[from..i].starts_with(|c: char| c.is_numeric())
                {
                    out.push(from..i);
                }
            }
            _ => {}
        }
    }
    out
}

/// `ty` with what `fill` has in place of the type parameters.
fn filled(ty: &str, fill: &HashMap<String, String>) -> String {
    let mut out = ty.to_string();
    for range in names(ty).into_iter().rev() {
        let Some(with) = fill.get(&ty[range.clone()]) else { continue };
        let whole = range == (0..ty.len());
        let with = if with.contains("->") && !whole { format!("({with})") } else { with.clone() };
        out.replace_range(range, &with);
    }
    out.replace("??", "?")
}

fn fill_member(mut m: Member, fill: &HashMap<String, String>) -> Member {
    if fill.is_empty() {
        return m;
    }
    for param in &mut m.params {
        param.ty = filled(&param.ty, fill);
    }
    m.ty = m.ty.map(|t| filled(&t, fill));
    m.receiver = m.receiver.map(|t| filled(&t, fill));
    m.generics = filled(&m.generics, fill);
    m.constraints = filled(&m.constraints, fill);
    m
}

/// The parts of `a, b<c, d>, e`.
fn split_args(text: &str) -> Vec<&str> {
    let (mut depth, mut from, mut out) = (0, 0, Vec::new());
    for (i, c) in text.char_indices() {
        match c {
            '<' | '(' => depth += 1,
            '>' | ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(text[from..i].trim());
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(text[from..].trim());
    out.retain(|s| !s.is_empty());
    out
}

const PRIMITIVES: [(&str, &str); 8] = [
    ("boolean", "Boolean"),
    ("byte", "Byte"),
    ("char", "Char"),
    ("double", "Double"),
    ("float", "Float"),
    ("int", "Int"),
    ("long", "Long"),
    ("short", "Short"),
];

/// `Outer.@NonNull Inner @Nullable []` as `Outer.Inner []`.
fn without_annotations(ty: &str) -> String {
    let (mut out, mut rest) = (String::new(), ty);
    while let Some(at) = rest.find('@') {
        out.push_str(&rest[..at]);
        let after = rest[at + 1..].trim_start_matches(|c: char| c.is_alphanumeric() || c == '_' || c == '.');
        let after = match after.strip_prefix('(') {
            Some(inside) => inside.split_once(')').map_or("", |(_, after)| after),
            None => after,
        };
        rest = after.trim_start();
    }
    out + rest
}

/// Whether `ty` itself, not what is between its angle brackets, is said to
/// be this.
fn is_said(ty: &str, annotations: &[&str]) -> bool {
    let mut depth = 0;
    let own: String = ty
        .chars()
        .filter(|c| {
            depth += (*c == '<') as i32 - (*c == '>') as i32;
            depth == 0
        })
        .collect();
    own.split('@').skip(1).any(|a| annotations.iter().any(|name| a.split(['.', ' ']).next() == Some(name)))
}

/// A Java type as Kotlin writes it, without a word on whether it is nullable.
fn kotlin_type(ty: &str) -> String {
    let ty = without_annotations(ty);
    let ty = ty.trim();
    if let Some(of) = ty.strip_suffix("[]") {
        let of = of.trim();
        return match PRIMITIVES.iter().find(|(java, _)| *java == of) {
            Some((_, kotlin)) => format!("{kotlin}Array"),
            None => format!("Array<{}>", kotlin_type(of)),
        };
    }
    if let Some((_, kotlin)) = PRIMITIVES.iter().find(|(java, _)| *java == ty) {
        return kotlin.to_string();
    }
    if let Some(of) = ty.strip_prefix('?') {
        let of = of.trim();
        return match (of.strip_prefix("extends "), of.strip_prefix("super ")) {
            (Some(of), _) => format!("out {}", kotlin_type(of)),
            (_, Some(of)) => format!("in {}", kotlin_type(of)),
            _ => "*".to_string(),
        };
    }
    let (name, args) = match ty.split_once('<') {
        Some((name, args)) => (name.trim(), args.strip_suffix('>').unwrap_or(args)),
        None => (ty, ""),
    };
    let name = match name.strip_prefix("java.lang.").unwrap_or(name) {
        "void" => "Unit",
        "Integer" => "Int",
        "Character" => "Char",
        "Object" => "Any",
        other => other,
    };
    if args.is_empty() {
        return name.to_string();
    }
    format!("{name}<{}>", split_args(args).into_iter().map(kotlin_type).collect::<Vec<_>>().join(", "))
}

/// A Java method as Kotlin overrides it.
fn in_kotlin(m: &Member) -> Member {
    let primitive = |ty: &str| PRIMITIVES.iter().any(|(java, _)| *java == ty);
    let params = m.params.iter().map(|p| {
        // What Java does not say may be null.
        let null = !p.vararg && !is_said(&p.ty, &["NonNull", "NotNull"]) && !primitive(&without_annotations(&p.ty));
        Param { name: p.name.clone(), ty: kotlin_type(&p.ty) + if null { "?" } else { "" }, vararg: p.vararg }
    });
    let nullable =
        m.annotations.iter().any(|a| a == "Nullable") || is_said(m.ty.as_deref().unwrap_or(""), &["Nullable"]);
    let null = if nullable { "?" } else { "" };
    // `<T extends Foo & Bar>`: the first of the bounds.
    let inside = m.generics.strip_prefix('<').and_then(|g| g.strip_suffix('>')).unwrap_or("");
    let generics = split_args(inside).into_iter().map(|g| match g.split_once(" extends ") {
        Some((name, bound)) => format!("{name} : {}", kotlin_type(bound.split('&').next().unwrap_or(bound))),
        None => g.to_string(),
    });
    let generics = generics.collect::<Vec<_>>().join(", ");
    Member {
        params: params.collect(),
        ty: m.ty.as_deref().map(|t| kotlin_type(t) + null),
        generics: if generics.is_empty() { String::new() } else { format!("<{generics}>") },
        throws: String::new(),
        ..m.clone()
    }
}

/// Words Kotlin does not take as names without backticks.
const KEYWORDS: &[&str] = &[
    "as",
    "break",
    "class",
    "continue",
    "do",
    "else",
    "false",
    "for",
    "fun",
    "if",
    "in",
    "interface",
    "is",
    "null",
    "object",
    "package",
    "return",
    "super",
    "this",
    "throw",
    "true",
    "try",
    "typealias",
    "typeof",
    "val",
    "var",
    "when",
    "while",
];

fn kotlin_name(name: &str) -> String {
    let bare = name.trim_matches('`');
    let plain = bare.chars().all(|c| c.is_alphanumeric() || c == '_');
    if KEYWORDS.contains(&bare) || !plain {
        format!("`{bare}`")
    } else {
        bare.to_string()
    }
}

fn kotlin_code(m: &Member) -> String {
    let ty = m.ty.as_deref().filter(|t| *t != "Unit").map(|t| format!(": {t}")).unwrap_or_default();
    let name = kotlin_name(&m.name);
    let generics = if m.generics.is_empty() { String::new() } else { format!("{} ", m.generics) };
    let receiver = m.receiver.as_ref().map(|r| format!("{r}.")).unwrap_or_default();
    // An extension of the parent cannot be called on it.
    let unwritten = m.is_abstract || m.receiver.is_some();
    const TODO: &str = "TODO(\"Not yet implemented\")";
    if m.kind != MemberKind::Fun {
        let word = if m.kind == MemberKind::Var { "var" } else { "val" };
        let get = if unwritten { TODO.to_string() } else { format!("super.{name}") };
        let mut out = format!("override {word} {generics}{receiver}{name}{ty}\n\tget() = {get}");
        if m.kind == MemberKind::Var {
            let set = if unwritten { TODO.to_string() } else { format!("super.{name} = value") };
            out += &format!("\n\tset(value) {{\n\t\t{set}\n\t}}");
        }
        return out;
    }
    let params =
        m.params.iter().map(|p| format!("{}{}: {}", if p.vararg { "vararg " } else { "" }, kotlin_name(&p.name), p.ty));
    let constraints = if m.constraints.is_empty() { String::new() } else { format!(" {}", m.constraints) };
    let head = format!(
        "{}override {}fun {generics}{receiver}{name}({}){ty}{constraints}",
        if m.annotations.iter().any(|a| a == "Composable") { "@Composable\n" } else { "" },
        if m.is_suspend { "suspend " } else { "" },
        params.collect::<Vec<_>>().join(", "),
    );
    if unwritten {
        return format!("{head} {{\n\t{TODO}\n}}");
    }
    let args = m.params.iter().map(|p| format!("{}{}", if p.vararg { "*" } else { "" }, kotlin_name(&p.name)));
    let call = format!("super.{name}({})", args.collect::<Vec<_>>().join(", "));
    match (m.is_expression && m.ty.is_none(), ty.is_empty()) {
        // What it returns is not written there either.
        (true, _) => format!("{head} = {call}"),
        (_, true) => format!("{head} {{\n\t{call}\n}}"),
        _ => format!("{head} {{\n\treturn {call}\n}}"),
    }
}

fn java_code(m: &Member, owner: &TypeDecl) -> String {
    let params = m.params.iter().map(|p| format!("{}{} {}", p.ty, if p.vararg { "..." } else { "" }, p.name));
    let ty = m.ty.as_deref().unwrap_or("void");
    let head = format!(
        "@Override\n{} {}{ty} {}({}){}",
        if m.is_protected { "protected" } else { "public" },
        if m.generics.is_empty() { String::new() } else { format!("{} ", m.generics) },
        m.name,
        params.collect::<Vec<_>>().join(", "),
        if m.throws.is_empty() { String::new() } else { format!(" {}", m.throws) },
    );
    if m.is_abstract {
        return format!("{head} {{\n\tthrow new UnsupportedOperationException(\"Not yet implemented\");\n}}");
    }
    let args = m.params.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
    let of = if owner.kind == TypeKind::Interface { format!("{}.super", owner.name) } else { "super".to_string() };
    let back = if ty == "void" { "" } else { "return " };
    format!("{head} {{\n\t{back}{of}.{}({args});\n}}", m.name)
}

fn label(m: &Member, lang: Lang) -> String {
    let ty = m.ty.as_deref().filter(|t| !matches!(*t, "Unit" | "void")).map(|t| format!(": {t}")).unwrap_or_default();
    if m.kind != MemberKind::Fun {
        return format!("{}{ty}", m.name);
    }
    let params = m.params.iter().map(|p| match (lang, p.vararg) {
        (Lang::Java, true) => format!("{}... {}", p.ty, p.name),
        (Lang::Java, false) => format!("{} {}", p.ty, p.name),
        (_, true) => format!("vararg {}: {}", p.name, p.ty),
        _ => format!("{}: {}", p.name, p.ty),
    });
    let receiver = m.receiver.as_ref().map(|r| format!("{r}.")).unwrap_or_default();
    format!("{receiver}{}({}){ty}", m.name, params.collect::<Vec<_>>().join(", "))
}

impl World<'_> {
    fn choice(&mut self, one: &Inherited, target: &Place) -> Choice {
        let lang = target.file.types.lang;
        let mut member = one.member.clone();
        if lang == Lang::Java {
            for param in &mut member.params {
                param.ty = without_annotations(&param.ty);
            }
            member.ty = member.ty.map(|ty| without_annotations(&ty));
        }
        let mut imports: Vec<(String, String)> = Vec::new();
        // What each name of its types is called in the class's file.
        let mut called: HashMap<String, String> = HashMap::new();
        let mut texts: Vec<String> = member.params.iter().map(|p| p.ty.clone()).collect();
        texts.extend([member.ty.clone(), member.receiver.clone()].into_iter().flatten());
        texts.extend([member.generics.clone(), member.constraints.clone(), member.throws.clone()]);
        if member.annotations.iter().any(|a| a == "Composable") {
            texts.push("Composable".to_string());
        }
        for text in &texts {
            for range in names(text) {
                let name = &text[range];
                if called.contains_key(name) {
                    continue;
                }
                called.insert(name.to_string(), name.to_string());
                let mut places = vec![&one.from];
                places.extend(one.through.iter().rev());
                let Some((place, import)) =
                    places.into_iter().find_map(|p| Some((p.clone(), self.imported(name, p, lang)?)))
                else {
                    continue;
                };
                if place.id() == target.id() || self.imported(name, target, lang).as_ref() == Some(&import) {
                    continue;
                }
                if self.taken(name, &import, target) {
                    let real = import.1.split(" as ").next().unwrap_or(&import.1).to_string();
                    called.insert(name.to_string(), joined(&import.0, &real));
                } else {
                    imports.push(import);
                }
            }
        }
        called.retain(|name, full| name != full);
        let label = label(&member, lang);
        member = fill_member(member, &called);
        let owner = one.from.decl();
        let code = if lang == Lang::Java { java_code(&member, owner) } else { kotlin_code(&member) };
        Choice { label, owner: owner.name.clone(), code, imports }
    }

    /// The import that brings what `name` means at `place`, whether or not
    /// it takes one there.
    fn imported(&mut self, name: &str, place: &Place, target: Lang) -> Option<(String, String)> {
        let file = place.file.clone();
        let package = file.types.package.clone();
        let split = |i: &Import| {
            let (around, real) = i.path.rsplit_once('.')?;
            Some((around.to_string(), if real == name { real.to_string() } else { format!("{real} as {name}") }))
        };
        // Inside the type and those around it.
        let mut around = joined(&place.decl().container, &place.decl().name);
        while !around.is_empty() {
            let has = |t: &TypeDecl| t.name == name && t.container == around && !t.is_local;
            if file.types.types.iter().any(has) {
                return Some((joined(&package, &around), name.to_string()));
            }
            around = around.rsplit_once('.').map_or(String::new(), |(outer, _)| outer.to_string());
        }
        if let Some(import) = file.types.imports.iter().find(|i| i.name == name) {
            // Kotlin has its own of these.
            let own = target == Lang::Kotlin
                && KNOWN.contains(&name)
                && (import.path.starts_with("java.util.") || import.path.starts_with("java.lang."));
            return split(import).filter(|_| !own);
        }
        if !matches!(self.lookup(&package, name, &file), Found::None) {
            return Some((package, name.to_string()));
        }
        let stars: Vec<String> =
            file.types.imports.iter().filter(|i| i.name.is_empty() && !i.is_static).map(|i| i.path.clone()).collect();
        for star in &stars {
            if !matches!(self.lookup(star, name, &file), Found::None) {
                return Some((star.clone(), name.to_string()));
            }
        }
        // Of a library, then: of which is clear when only one is starred.
        let type_like = name.starts_with(|c: char| c.is_uppercase()) && name.len() > 1 && !KNOWN.contains(&name);
        match stars.as_slice() {
            [only] if type_like && !place.decl().generics.iter().any(|g| g == name) => {
                Some((only.clone(), name.to_string()))
            }
            _ => None,
        }
    }

    /// Whether `name` already means something else in the file of `target`.
    fn taken(&mut self, name: &str, import: &(String, String), target: &Place) -> bool {
        let file = target.file.clone();
        let other = |i: &Import| i.name == name && !joined(&import.0, name).eq(&i.path);
        file.types.imports.iter().any(other)
            || file.types.types.iter().any(|t| t.name == name)
            || (import.0 != file.types.package && !matches!(self.lookup(&file.types.package, name, &file), Found::None))
    }
}

/// `text` with the chosen members in the class, at its end, and their
/// imports; and the bytes of the first line there is to fill in.
pub fn write(text: &str, syntax: Syntax, offer: &Offer, chosen: &[&Choice]) -> (String, Range<usize>) {
    let step = format::indent_step(text, syntax);
    let line_start = text[..offer.range.start].rfind('\n').map_or(0, |i| i + 1);
    let indent: String = text[line_start..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let written = chosen.iter().map(|choice| {
        let lines = choice.code.lines().map(|line| {
            let deep = line.len() - line.trim_start_matches('\t').len();
            format!("{indent}{step}{}{}\n", step.repeat(deep), line.trim_start_matches('\t'))
        });
        lines.collect::<String>()
    });
    let written = written.collect::<Vec<_>>().join("\n");
    let (at, end, before, after) = match &offer.body {
        Some(body) => {
            let inside = &text[body.start + 1..body.end - 1];
            let kept = inside.trim_end();
            let at = body.start + 1 + kept.len();
            let last = kept.lines().last().unwrap_or("");
            let mut before = String::new();
            if offer.only_entries && !kept.is_empty() && !kept.ends_with(';') {
                before = if last.contains("//") { format!("\n{indent}{step};") } else { ";".to_string() };
            }
            before += if kept.trim().is_empty() { "\n" } else { "\n\n" };
            (at, body.end - 1, before, indent.clone())
        }
        None => (offer.range.end, offer.range.end, " {\n".to_string(), format!("{indent}}}")),
    };
    let breaks = |s: String| if text.contains("\r\n") { s.replace('\n', "\r\n") } else { s };
    let (before, written, after) = (breaks(before), breaks(written), breaks(after));
    let mut out = format!("{}{before}{written}{after}{}", &text[..at], &text[end..]);
    let first = at + before.len();
    // The first body: what follows the first line that opens one.
    let fill = ["TODO(", "throw new ", "super."].iter().filter_map(|w| written.find(w)).min().unwrap_or(0);
    let line_end = written[fill..].find(['\r', '\n']).map_or(written.len(), |i| fill + i);
    let mut spot = first + fill..first + line_end;
    let mut imports: Vec<&(String, String)> = chosen.iter().flat_map(|c| &c.imports).collect();
    imports.sort();
    imports.dedup();
    for (package, name) in imports {
        if let Some((at, line)) = complete::import_edit(&out, syntax, package, name) {
            if at <= offer.range.start || at <= spot.start {
                let line = breaks(line);
                out.insert_str(at, &line);
                spot = spot.start + line.len()..spot.end + line.len();
            }
        }
    }
    (out, spot)
}

#[cfg(test)]
#[path = "./implement_test.rs"]
mod implement_test;

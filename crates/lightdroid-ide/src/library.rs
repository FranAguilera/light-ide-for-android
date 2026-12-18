//! Names from the libraries nearly all Kotlin code uses, for completion: the
//! public declarations of the Kotlin standard library, kotlinx.coroutines
//! and the androidx libraries most Compose apps use (runtime, UI,
//! foundation, Material 3, animation, lifecycle, activity and core), and
//! the Android SDK's, with the parts of Java Android has (`System`,
//! `java.util`, `java.time`…).
//!
//! The lists are built into the editor from `data/*.tsv`, one file for each
//! family of libraries released together, generated from their public
//! sources at the versions most projects are on. Each name is
//! there once, with the versions it is in. Nothing is downloaded or read
//! from the user's machine for it. The version offered for each family is
//! the one the project's Gradle files name (see `versions`), or one chosen
//! in the settings; a version between two of those in the list counts as the
//! older one, and each name shows the version it comes from.
//!
//! Members are kept with the class they are declared in, and classes with
//! what they extend, so that after `flow.` the members of `StateFlow`, its
//! supertypes and the extensions of all of them can be listed when the type
//! of `flow` is known. Types are matched by their simple name only.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

/// A declaration of a library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Name {
    pub name: &'static str,
    pub kind: &'static str,
    pub package: &'static str,
    /// The type an extension is declared on, as written; empty for the rest.
    pub receiver: &'static str,
    /// The library, as shown: "Compose UI".
    pub library: &'static str,
    /// The class a member is declared in (a companion's members are its
    /// class's); empty at the top level.
    pub member_of: &'static str,
    /// For a function or property, the simple name of the type it returns or
    /// holds, when its declaration says; for a class, the simple names of
    /// what it extends, separated by spaces.
    pub type_: &'static str,
    /// Its family in the pack, `NO_FAMILY` for none.
    family: usize,
    /// Bit `i` is set when it is in the family's `i`-th version.
    versions: u64,
}

const NO_FAMILY: usize = usize::MAX;
const ALL: u64 = u64::MAX;

impl Name {
    /// Whether it is a function or property, not a type.
    pub fn is_value(&self) -> bool {
        matches!(self.kind, "fun" | "property")
    }
}

/// Libraries released together, at the same version.
#[derive(Debug)]
pub struct Family {
    pub id: &'static str,
    pub shown: &'static str,
    /// Oldest first.
    pub versions: Vec<&'static str>,
    /// The one offered.
    chosen: AtomicUsize,
    /// The oldest version the project runs on (the Android SDK's minSdk), as
    /// a number; 0 when not known.
    floor: AtomicUsize,
}

impl Family {
    /// The version offered.
    pub fn chosen(&self) -> &'static str {
        self.versions.get(self.chosen.load(Ordering::Relaxed)).copied().unwrap_or("")
    }
}

/// The version `choose` takes to offer none of a family's names.
pub const NONE: &str = "none";

/// What a family's chosen version is when none of its names are offered.
const OFF: usize = usize::MAX;

/// The simple name of a type as written: "StateFlow" for
/// "kotlinx.coroutines.flow.StateFlow<T>?".
pub fn simple(ty: &str) -> &str {
    let ty = ty.trim();
    let ty = ty.split(['<', '?', ' ']).next().unwrap_or("");
    ty.rsplit('.').next().unwrap_or("")
}

/// Whether an extension of `receiver` applies to any type: `T.let` or
/// `Any?.toString`.
fn is_any(receiver: &str) -> bool {
    let base = simple(receiver);
    base == "Any" || (base.len() == 1 && base.starts_with(|c: char| c.is_ascii_uppercase()))
}

/// Orders versions by their numbers: "1.10.2" after "1.9.0".
pub fn version_key(version: &str) -> Vec<u64> {
    version
        .split(['.', '-'])
        .map(|part| part.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0))
        .collect()
}

/// The built-in lists.
#[derive(Debug, Default)]
pub struct Pack {
    families: Vec<Family>,
    /// Compose BOM, and the Compose and Material 3 versions it sets.
    boms: Vec<(&'static str, &'static str, &'static str)>,
    /// The top-level declarations, in byte order of the name, so a prefix
    /// is a range.
    names: Vec<Name>,
    /// Members, by the class they are in.
    members: HashMap<&'static str, Vec<Name>>,
    /// Extensions, by the simple name of what they extend; those of any
    /// type under "".
    extensions: HashMap<&'static str, Vec<Name>>,
    /// What each class extends, by simple names.
    supers: HashMap<&'static str, Vec<&'static str>>,
}

const BUILT_IN: [&str; 8] = [
    include_str!("../data/kotlin.tsv"),
    include_str!("../data/coroutines.tsv"),
    include_str!("../data/compose.tsv"),
    include_str!("../data/material3.tsv"),
    include_str!("../data/lifecycle.tsv"),
    include_str!("../data/activity.tsv"),
    include_str!("../data/core.tsv"),
    include_str!("../data/android.tsv"),
];

#[cfg(test)]
pub const BUILT_IN_FOR_TESTS: [&str; 8] = BUILT_IN;

/// The built-in lists, read the first time they are needed.
pub fn pack() -> &'static Pack {
    static PACK: OnceLock<Pack> = OnceLock::new();
    PACK.get_or_init(|| Pack::parse_all(&BUILT_IN))
}

/// The versions in `range` of a family's `versions`, as bits: "" for all,
/// "1.9.0+", "-1.9.0", "1.7.8-1.9.0", or a list such as "1.5.4,1.9.5".
fn versions_in(range: &str, versions: &[&str]) -> u64 {
    let at = |v: &str| versions.iter().position(|x| *x == v);
    let span = |from: usize, to: usize| (from..=to.min(63)).fold(0, |bits, i| bits | 1 << i);
    let last = versions.len().saturating_sub(1);
    if range.is_empty() {
        return ALL;
    }
    if let Some(from) = range.strip_suffix('+') {
        return at(from).map_or(0, |from| span(from, last));
    }
    if let Some(to) = range.strip_prefix('-') {
        return at(to).map_or(0, |to| span(0, to));
    }
    if let Some((from, to)) = range.split_once('-') {
        return at(from).zip(at(to)).map_or(0, |(from, to)| span(from, to));
    }
    range.split(',').filter_map(at).fold(0, |bits, i| bits | 1 << i.min(63))
}

impl Pack {
    /// Reads one of the built-in files.
    #[cfg(test)]
    pub fn parse(text: &'static str) -> Pack {
        Pack::parse_all(&[text])
    }

    /// Reads the built-in files. A line it cannot read is
    /// left out.
    pub fn parse_all(texts: &[&'static str]) -> Pack {
        let mut pack = Pack::default();
        let mut names = Vec::new();
        for text in texts {
            let mut family = NO_FAMILY;
            let mut shown: Vec<(&str, &str)> = Vec::new();
            for line in text.lines() {
                let fields: Vec<&'static str> = line.split('\t').collect();
                match fields[..] {
                    ["#family", id, label, versions, ..] => {
                        let versions: Vec<&str> = versions.split(' ').filter(|v| !v.is_empty()).collect();
                        let newest = versions.len().saturating_sub(1);
                        family = pack.families.len();
                        let (chosen, floor) = (AtomicUsize::new(newest), AtomicUsize::new(0));
                        pack.families.push(Family { id, shown: label, versions, chosen, floor });
                    }
                    ["#library", id, label, ..] => shown.push((id, label)),
                    ["#bom", bom, compose, material3] => pack.boms.push((bom, compose, material3)),
                    _ if line.starts_with('#') => {}
                    [name, kind, package, receiver, library, ..] if fields.len() <= 8 && !name.is_empty() => {
                        let Some(&(_, library)) = shown.iter().find(|(id, _)| *id == library) else { continue };
                        let versions = match (fields.get(7), pack.families.get(family)) {
                            (Some(range), Some(f)) => versions_in(range, &f.versions),
                            _ => ALL,
                        };
                        let member_of = fields.get(5).copied().unwrap_or("");
                        let type_ = fields.get(6).copied().unwrap_or("");
                        names.push(Name { name, kind, package, receiver, library, member_of, type_, family, versions });
                    }
                    _ => {}
                }
            }
        }
        let key = |n: &Name| (n.name, n.package, n.kind, n.receiver, n.member_of);
        names.sort_by(|a, b| key(a).cmp(&key(b)));
        pack.boms.sort_by_key(|(bom, ..)| version_key(bom));
        for n in names {
            if !n.is_value() && !n.type_.is_empty() {
                let supers = pack.supers.entry(n.name).or_default();
                for sup in n.type_.split(' ').filter(|s| !s.is_empty()) {
                    if !supers.contains(&sup) {
                        supers.push(sup);
                    }
                }
            }
            if !n.member_of.is_empty() {
                pack.members.entry(n.member_of).or_default().push(n);
            } else if !n.receiver.is_empty() {
                let on = if is_any(n.receiver) { "" } else { simple(n.receiver) };
                pack.extensions.entry(on).or_default().push(n);
                pack.names.push(n);
            } else {
                pack.names.push(n);
            }
        }
        pack
    }

    /// The families of libraries, in the order of the files.
    pub fn families(&self) -> &[Family] {
        &self.families
    }

    /// Offers the names of `family` at `version`: the newest in the list
    /// that is not newer, or the oldest. None offers the newest.
    pub fn choose(&self, family: &str, version: Option<&str>) {
        let Some(f) = self.families.iter().find(|f| f.id == family) else { return };
        let newest = f.versions.len().saturating_sub(1);
        let at = match version {
            None => newest,
            Some(NONE) => OFF,
            Some(v) => {
                let v = version_key(v);
                f.versions.iter().rposition(|x| version_key(x) <= v).unwrap_or(0)
            }
        };
        f.chosen.store(at, Ordering::Relaxed);
    }

    /// Notes the oldest version of `family` the project runs on, such as
    /// the Android SDK's minSdk; None when not known.
    pub fn set_floor(&self, family: &str, version: Option<&str>) {
        let Some(f) = self.families.iter().find(|f| f.id == family) else { return };
        let number = version.and_then(|v| v.split('.').next()?.parse().ok()).unwrap_or(0);
        f.floor.store(number, Ordering::Relaxed);
    }

    /// The version `n` arrived in, when it is newer than the oldest the
    /// project runs on: "26" for a name of API 26 with a minSdk of 24. A
    /// name in the oldest version of the list is taken to be older.
    pub fn newer_than_floor(&self, n: &Name) -> Option<&'static str> {
        let f = self.families.get(n.family)?;
        let floor = f.floor.load(Ordering::Relaxed);
        let first = (0..f.versions.len().min(64)).find(|i| n.versions >> i & 1 == 1)?;
        let since = f.versions[first];
        let number: usize = since.split('.').next()?.parse().ok()?;
        (floor > 0 && first > 0 && number > floor).then_some(since)
    }

    /// The Compose and Material 3 versions the Compose BOM `bom` sets: those
    /// of the newest BOM in the list that is not newer.
    pub fn bom(&self, bom: &str) -> Option<(&'static str, &'static str)> {
        let key = version_key(bom);
        self.boms.iter().rev().find(|(b, ..)| version_key(b) <= key).map(|(_, compose, m3)| (*compose, *m3))
    }

    /// Whether `n` is in the version of its family offered.
    fn offered(&self, n: &Name) -> bool {
        match self.families.get(n.family) {
            None => true,
            Some(f) => match f.chosen.load(Ordering::Relaxed) {
                OFF => false,
                at => n.versions >> at.min(63) & 1 == 1,
            },
        }
    }

    /// Its library and the version offered: "coroutines 1.11.0".
    pub fn label(&self, n: &Name) -> String {
        match self.families.get(n.family) {
            Some(f) => format!("{} {}", n.library, f.chosen()),
            None => n.library.to_string(),
        }
    }

    /// What `n` reads as, for a person: "an interface in
    /// kotlinx.coroutines.flow, from coroutines 1.11.0".
    pub fn describe(&self, n: &Name) -> String {
        let kind = match n.kind {
            "fun" => "function",
            kind => kind,
        };
        let article = if kind.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
        let on = match (n.member_of, n.receiver) {
            ("", "") => String::new(),
            ("", receiver) => format!(" on {receiver}"),
            (class, _) => format!(" of {class}"),
        };
        let newer = match self.newer_than_floor(n) {
            Some(level) => format!(". It needs API {level}, newer than the project's minSdk: check Build.VERSION.SDK_INT before calling it"),
            None => String::new(),
        };
        format!("{article} {kind}{on} in {}, from {}{newer}", n.package, self.label(n))
    }

    /// Its library and version, and the API level it needs when that is
    /// newer than the project's minSdk: "Android API 35 · API 26+".
    pub fn note(&self, n: &Name) -> String {
        match self.newer_than_floor(n) {
            Some(level) => format!("{} · API {level}+", self.label(n)),
            None => self.label(n),
        }
    }

    /// Whether anything is known of the type with the simple name `ty`: its
    /// members, its supertypes or extensions of it.
    pub fn knows(&self, ty: &str) -> bool {
        ty != "Any"
            && (self.members.contains_key(ty) || self.supers.contains_key(ty) || self.extensions.contains_key(ty))
    }

    /// `ty` and the types it extends, nearest first, each with how far it
    /// is: 0 for `ty`. `Any` comes last.
    pub fn family<'a>(&'a self, ty: &'a str) -> Vec<(&'a str, usize)> {
        let mut out: Vec<(&'a str, usize)> = Vec::new();
        let mut seen: HashSet<&'a str> = HashSet::new();
        let mut next = vec![ty];
        let mut far = 0;
        while !next.is_empty() && far < 12 {
            let mut after = Vec::new();
            for t in next {
                if t == "Any" || !seen.insert(t) {
                    continue;
                }
                out.push((t, far));
                after.extend(self.supers.get(t).into_iter().flatten().copied());
            }
            (next, far) = (after, far + 1);
        }
        out.push(("Any", far));
        out
    }

    /// The members and extensions that can follow a dot after a `ty`, each
    /// with how far from `ty` the type they are declared on is.
    pub fn on_type(&self, ty: &str) -> Vec<(&Name, usize)> {
        let mut out = Vec::new();
        for (t, far) in self.family(ty) {
            let key = if t == "Any" { "" } else { t };
            let found = self.members.get(t).into_iter().flatten().chain(self.extensions.get(key).into_iter().flatten());
            out.extend(found.filter(|n| self.offered(n)).map(|n| (n, far)));
        }
        out
    }

    /// The simple name of the type the top-level function `name` returns,
    /// when every function by that name returns the same one.
    pub fn returns(&self, name: &str) -> Option<&'static str> {
        let mut found = self.named(name).filter(|n| n.kind == "fun" && n.receiver.is_empty());
        let first = found.next()?.type_;
        (!first.is_empty() && found.all(|n| n.type_ == first)).then_some(first)
    }

    /// The top-level declarations called `name`.
    pub fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Name> {
        let start = self.names.partition_point(|n| n.name < name);
        self.names[start..].iter().take_while(move |n| n.name == name).filter(|n| self.offered(n))
    }

    /// The top-level names that start with `prefix`, its first letter in
    /// either case and the rest as written, as completion matches them.
    pub fn starting(&self, prefix: &str) -> Vec<&Name> {
        let Some(first) = prefix.chars().next() else { return Vec::new() };
        let rest = &prefix[first.len_utf8()..];
        let mut spellings: Vec<String> =
            [first.to_uppercase().to_string(), first.to_lowercase().to_string()].map(|f| f + rest).into();
        spellings.dedup();
        let mut found = Vec::new();
        for from in spellings {
            let start = self.names.partition_point(|n| n.name < from.as_str());
            let range = self.names[start..].iter().take_while(|n| n.name.starts_with(from.as_str()));
            found.extend(range.filter(|n| self.offered(n)));
        }
        found
    }
}

/// Whether an extension of `receiver` is often called with no dot: in a
/// scope's lambda, as `items` in `LazyColumn { }`, or in the class it
/// extends, as `viewModelScope` in a view model.
pub fn called_without_dot(receiver: &str) -> bool {
    let base = receiver.split('<').next().unwrap_or("").trim();
    base.ends_with("Scope") || matches!(base, "ViewModel" | "ComponentActivity" | "Context")
}

/// Whether every Kotlin file can use the names of `package` with no import.
pub fn imported_by_default(package: &str) -> bool {
    matches!(
        package,
        "java.lang"
            | "kotlin"
            | "kotlin.annotation"
            | "kotlin.collections"
            | "kotlin.comparisons"
            | "kotlin.io"
            | "kotlin.jvm"
            | "kotlin.ranges"
            | "kotlin.sequences"
            | "kotlin.text"
    )
}

#[cfg(test)]
#[path = "./library_test.rs"]
mod library_test;

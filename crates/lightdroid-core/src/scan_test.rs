use super::*;
use crate::fuzz::Rng;

/// Each declaration as `kind container.name`, in order.
fn declared(lang: Language, src: &str) -> Vec<String> {
    extract(lang, src.as_bytes())
        .symbols
        .iter()
        .map(|s| {
            let sep = if s.container.is_empty() { "" } else { "." };
            format!("{} {}{sep}{}", s.kind, s.container, s.name)
        })
        .collect()
}

/// Each usage as `kind name`, in order.
fn used(lang: Language, src: &str) -> Vec<String> {
    extract(lang, src.as_bytes()).refs.iter().map(|r| format!("{} {}", r.kind.label(), r.name)).collect()
}

#[test]
fn the_extension_says_the_language() {
    let of = |name: &str| Language::from_path(std::path::Path::new(name));
    assert_eq!(of("src/main.rs"), Some(Language::Rust));
    assert_eq!(of("App.swift"), Some(Language::Swift));
    assert_eq!(of("View.m"), Some(Language::ObjC));
    assert_eq!(of("View.mm"), Some(Language::ObjC));
    // Headers are mostly C and C++ in an Android repository.
    assert_eq!(of("View.h"), None);
    assert_eq!(of("Main.kt"), None);
    assert_eq!(of("run.sh"), None);
}

#[test]
fn rust_declarations() {
    let src = r#"
use std::collections::{HashMap, HashSet as Set};
use crate::theme::theme;

pub const LIMIT: usize = 3;
static mut COUNT: u32 = 0;

/// A thing.
#[derive(Debug, Clone)]
pub struct Buffer<T> {
    pub text: String,
    items: Vec<T>,
}

pub enum Kind { A, B }

pub trait Draw: Clone + Send {
    fn draw(&self);
}

impl<T> Draw for Buffer<T> where T: Clone {
    fn draw(&self) {
        fn helper() {}
        let local = 1;
        const INNER: u8 = 1;
    }
}

impl Buffer<u8> {
    pub fn new() -> Self { Buffer { text: String::new(), items: Vec::new() } }
}

mod tests {
    fn checks() {}
}

type Pair = (u8, u8);
macro_rules! shout { () => {}; }
pub(crate) fn top_level<'a>(x: &'a str) -> &'a str { x }
"#;
    assert_eq!(
        declared(Language::Rust, src),
        [
            "property LIMIT",
            "property COUNT",
            "class Buffer",
            "enum Kind",
            "interface Draw",
            "fun Draw.draw",
            "fun Buffer.draw",
            "fun Buffer.new",
            "fun tests.checks",
            "typealias Pair",
            "fun shout",
            "fun top_level",
        ]
    );
    let idx = extract(Language::Rust, src.as_bytes());
    let draw = idx.symbols.iter().find(|s| s.name == "Draw").unwrap();
    assert_eq!(draw.supers, ["Clone", "Send"]);
    assert_eq!((draw.line, draw.col), (17, 11));
    assert_eq!(draw.signature, "pub trait Draw: Clone + Send {");
}

#[test]
fn rust_usages() {
    let src = r##"
use std::fmt::{self, Display};
use crate::index::Index as Idx;

fn run(idx: &Idx, out: Vec<String>) -> Result<Summary, Error> {
    let s = "Quoted(1) // not a comment";
    let c = '"'; let lt: &'static str = r#"Raw("x")"#;
    /* Block(1) /* nested */ still */
    let total = count(&out) + Summary::new(idx).len();
    println!("{}", total);
    if total != 0 { return Err(Error::Empty); }
    Ok(Summary { total })
}
"##;
    assert_eq!(
        used(Language::Rust, src),
        [
            "import Display",
            "import Index",
            "type Idx",
            "type Vec",
            "name String",
            "type Result",
            "name Summary",
            "name Error",
            "call count",
            "name Summary",
            "call new",
            "call len",
            "name Error",
            "name Empty",
            "name Summary",
        ]
    );
}

#[test]
fn swift_declarations_and_usages() {
    let src = r#"
import Foundation
import struct CoreGraphics.CGPoint

/// A logger.
@available(iOS 13, *)
public final class Logger: NSObject, Sink {
    static let shared = Logger()
    private var buffer: [Entry] = []

    init(level: Level) { let x = Local() }

    class func make() -> Logger { Logger() }

    func log(_ message: String, at level: Level = .info) {
        let line = "\(level.name): \("quoted")"
        var count = 0
        func inner() {}
        buffer.append(Entry(text: line))
    }
}

protocol Sink: AnyObject { func log(_ message: String, at level: Level) }
enum Level: Int { case debug, info }
struct Entry { let text: String }
extension Logger.Nested: Sink { func flush() {} }
typealias Handler = (Entry) -> Void
"#;
    assert_eq!(
        declared(Language::Swift, src),
        [
            "class Logger",
            "property Logger.shared",
            "property Logger.buffer",
            "fun Logger.make",
            "fun Logger.log",
            "interface Sink",
            "fun Sink.log",
            "enum Level",
            "class Entry",
            "property Entry.text",
            "fun Nested.flush",
            "typealias Handler",
        ]
    );
    let idx = extract(Language::Swift, src.as_bytes());
    assert_eq!(idx.symbols[0].supers, ["NSObject", "Sink"]);
    let refs = used(Language::Swift, src);
    assert!(refs.starts_with(&["import Foundation".to_string(), "import CGPoint".to_string()]), "{refs:?}");
    for expected in
        ["type NSObject", "call Logger", "type Entry", "type String", "type Level", "call Entry", "call append"]
    {
        assert!(refs.contains(&expected.to_string()), "{expected} in {refs:?}");
    }
    // In a string, in an attribute, or a keyword: not usages.
    for absent in ["name iOS", "call available", "name quoted", "call init"] {
        assert!(!refs.contains(&absent.to_string()), "{absent} in {refs:?}");
    }
}

#[test]
fn objective_c_declarations_and_usages() {
    let src = r#"
#import <UIKit/UIKit.h>
#import "Tracker.h"
#define LIMIT(x) \
    Other(x)

@class Later;
@protocol Forward;

@protocol Sink <NSObject>
- (void)flush;
@end

@interface Tracker : NSObject <Sink, NSCoding>
@property (nonatomic, copy) NSString *name;
@property (nonatomic, assign, getter=isOn) BOOL on;
- (instancetype)initWithName:(NSString *)name;
+ (Tracker *)shared;
@end

@interface Tracker ()
@property (nonatomic) NSInteger hidden;
@end

static NSString *describe(Tracker *t) {
    return [NSString stringWithFormat:@"Fake(%@) [x y]", t.name];
}

@implementation Tracker

- (instancetype)initWithName:(NSString *)name {
    self = [super init];
    if (self) { _name = [name copy]; helper(1); }
    return self;
}

- (void)flush { [self.queue addOperationWithBlock:^{ NSLog(@"x"); }]; }

@end
"#;
    assert_eq!(
        declared(Language::ObjC, src),
        [
            "interface Sink",
            "fun Sink.flush",
            "class Tracker",
            "property Tracker.name",
            "property Tracker.on",
            "fun Tracker.initWithName",
            "fun Tracker.shared",
            "property Tracker.hidden",
            "fun describe",
            "fun Tracker.initWithName",
            "fun Tracker.flush",
        ]
    );
    let idx = extract(Language::ObjC, src.as_bytes());
    let tracker = idx.symbols.iter().find(|s| s.name == "Tracker").unwrap();
    assert_eq!(tracker.supers, ["NSObject", "Sink", "NSCoding"]);
    let refs = used(Language::ObjC, src);
    for expected in ["type NSString", "name NSString", "call stringWithFormat", "call copy", "call helper", "call init"]
    {
        assert!(refs.contains(&expected.to_string()), "{expected} in {refs:?}");
    }
    // Preprocessor lines, strings and forward declarations name nothing.
    for absent in ["call Other", "name UIKit", "call Fake", "name Later", "name Forward", "call LIMIT"] {
        assert!(!refs.contains(&absent.to_string()), "{absent} in {refs:?}");
    }
}

#[test]
fn an_implementation_alone_declares_its_class() {
    let src = "@implementation Solo\n- (void)run {}\n@end\n";
    assert_eq!(declared(Language::ObjC, src), ["class Solo", "fun Solo.run"]);
}

#[test]
fn half_written_source_is_read_as_far_as_it_goes() {
    for (lang, src) in [
        (Language::Rust, "pub struct Open<T {\n fn f(\n impl"),
        (Language::Rust, "fn\nstruct\nimpl<"),
        (Language::Rust, "let s = \"never closed\nfn after() {}"),
        (Language::Swift, "class A: {\n func\n let"),
        (Language::Swift, "let s = \"\"\"\nnever closed"),
        (Language::ObjC, "@interface\n@property (x\n- (void"),
        (Language::ObjC, "#define X \\"),
        (Language::ObjC, "@interface A : \n@end }}}} ]]]"),
    ] {
        let idx = extract(lang, src.as_bytes());
        for s in &idx.symbols {
            assert!(!s.name.is_empty(), "{src:?}");
        }
    }
}

const PIECES: &[&str] = &[
    "class ",
    "mixin ",
    "extension ",
    "typedef ",
    "get ",
    "=>",
    "${",
    "'''",
    "r'",
    "async",
    "factory ",
    "fn ",
    "func ",
    "struct ",
    "class ",
    "enum ",
    "trait ",
    "protocol ",
    "impl ",
    "extension ",
    "for ",
    "where ",
    "let ",
    "var ",
    "const ",
    "static ",
    "mod ",
    "use ",
    "import ",
    "type ",
    "typealias ",
    "macro_rules! ",
    "@interface ",
    "@implementation ",
    "@protocol ",
    "@property ",
    "@end\n",
    "@class ",
    "#import ",
    "#define ",
    "- (void)",
    "+ (id)",
    "Name",
    "name",
    "_",
    "A",
    "é",
    "日本",
    "{",
    "}",
    "(",
    ")",
    "[",
    "]",
    "<",
    ">",
    ":",
    "::",
    ";",
    ",",
    ".",
    "->",
    "=",
    "*",
    "&",
    "!",
    "?",
    "+",
    "-",
    "\"",
    "'",
    "\\",
    "\\(",
    "\"\"\"",
    "r#\"",
    "\"#",
    "b'",
    "'a",
    "//",
    "/*",
    "*/",
    "#[",
    "#![",
    "@",
    "#",
    "\n",
    "\r\n",
    " ",
    "\t",
    "0",
    "1.5",
    "\u{0}",
];

#[test]
fn fuzz_token_soup_never_panics_and_positions_stay_inside() {
    for lang in [Language::Rust, Language::Swift, Language::ObjC, Language::Dart] {
        for seed in 0..400u64 {
            let mut rng = Rng::new(seed);
            let src = rng.text(PIECES, 120);
            let idx = extract(lang, src.as_bytes());
            let lines = src.split('\n').count() as u32;
            for (line, col) in
                idx.symbols.iter().map(|s| (s.line, s.col)).chain(idx.refs.iter().map(|r| (r.line, r.col)))
            {
                assert!(line >= 1 && line <= lines && col >= 1, "{lang:?} seed {seed}: {line}:{col} in {src:?}");
            }
            for s in &idx.symbols {
                assert!(src.contains(&s.name), "{lang:?} seed {seed}: {:?} in {src:?}", s.name);
            }
        }
    }
}

#[test]
fn fuzz_arbitrary_bytes_never_panic() {
    for lang in [Language::Rust, Language::Swift, Language::ObjC, Language::Dart] {
        for seed in 0..300u64 {
            let mut rng = Rng::new(seed ^ 0xABCD);
            let len = rng.below(200);
            let bytes: Vec<u8> = (0..len).map(|_| *rng.pick(b"ab{}()<>\"'\\/*#@\n: -+;[].!=r\xff\xc3\xa9")).collect();
            extract(lang, &bytes);
        }
    }
}

const DART: &str = r#"import 'package:flutter/material.dart';
import 'src/span.dart' show Span, SpanResult hide Other;
import 'dart:math' as math;

const defaultTimeout = Duration(seconds: 5);
final _cache = <String, int>{};
typedef Callback = void Function(String message);
typedef void OldCallback(int x);

/// Docs: class NotThis {}
abstract class Repository<T> extends Base with Logging implements Closeable, Comparable<T> {
  final String name;
  int _count = 0;
  static const int max = 10, min = 1;
  late final Map<String, List<T>> byKey;

  Repository(this.name);
  Repository.named({required this.name}) : _count = 1;
  factory Repository.empty() => throw UnimplementedError();

  int get count => _count;
  set count(int value) {
    _count = value;
  }

  Future<List<T>> load(String key, {int limit = 10}) async {
    final local = byKey[key] ?? [];
    var message = 'loaded ${local.length} for "$key" ${'nested'}';
    log(message);
    return local.take(limit).toList();
  }

  Stream<int> ticks() async* {
    yield 1;
  }

  T? first<T>(List<T> items) => items.isEmpty ? null : items.first;

  void close();
}

mixin Logging on Base {
  void log(String message) => print(message);
}

enum Level { debug, info }

extension NameCheck on String {
  bool get isName => isNotEmpty;
}

extension type UserId(int value) {}

class _HomePageState extends State<HomePage> {
  @override
  Widget build(BuildContext context) {
    return Text(r'raw $notInterpolated', style: TextStyle(color: Colors.blue));
  }
}

void main() {
  runApp(const MyApp());
  final repo = Repository<int>.named(name: 'x');
}
"#;

#[test]
fn dart_declarations() {
    assert_eq!(Language::from_path(std::path::Path::new("lib/main.dart")), Some(Language::Dart));
    let idx = extract(Language::Dart, DART.as_bytes());
    let found: Vec<String> = idx
        .symbols
        .iter()
        .map(|s| {
            let owner = if s.container.is_empty() { String::new() } else { format!("{}.", s.container) };
            format!("{} {owner}{}", s.kind, s.name)
        })
        .collect();
    assert_eq!(
        found,
        [
            "property defaultTimeout",
            "property _cache",
            "typealias Callback",
            "typealias OldCallback",
            "class Repository",
            "property Repository.name",
            "property Repository._count",
            "property Repository.max",
            "property Repository.byKey",
            "property Repository.count",
            "fun Repository.count",
            "fun Repository.load",
            "fun Repository.ticks",
            "fun Repository.first",
            "fun Repository.close",
            "class Logging",
            "fun Logging.log",
            "enum Level",
            "class NameCheck",
            "property String.isName",
            "class UserId",
            "class _HomePageState",
            "fun _HomePageState.build",
            "fun main",
        ]
    );
    let repo = idx.symbols.iter().find(|s| s.name == "Repository").unwrap();
    assert_eq!(repo.supers, ["Base", "Logging", "Closeable", "Comparable"]);
    assert_eq!((repo.line, repo.col), (11, 16));
    let state = idx.symbols.iter().find(|s| s.name == "_HomePageState").unwrap();
    assert_eq!(state.supers, ["State"]);
    let logging = idx.symbols.iter().find(|s| s.name == "Logging").unwrap();
    assert_eq!(logging.supers, ["Base"]);
}

#[test]
fn dart_usages() {
    let idx = extract(Language::Dart, DART.as_bytes());
    let refs: Vec<String> = idx.refs.iter().map(|r| format!("{} {}", r.kind.label(), r.name)).collect();
    for expected in [
        "import Span",
        "import SpanResult",
        "call Duration",
        "name Base",
        "name Closeable",
        "call UnimplementedError",
        "call log",
        "call runApp",
        "call MyApp",
        "name HomePage",
        "call Text",
        "call TextStyle",
        "name Colors",
        "name BuildContext",
        "call named",
    ] {
        assert!(refs.contains(&expected.to_string()), "{expected} in {refs:?}");
    }
    for absent in ["import Other", "name math", "call NotThis", "name NotThis", "name notInterpolated", "name nested"] {
        assert!(!refs.contains(&absent.to_string()), "{absent} in {refs:?}");
    }
    // A constructor is not a usage of its class where it is declared.
    let at_line = |line: u32| idx.refs.iter().filter(|r| r.line == line && r.name == "Repository").count();
    assert_eq!((at_line(17), at_line(18), at_line(19)), (0, 0, 0));
}

#[test]
fn dart_strings_never_leak() {
    for src in ["'${'", "\"${\"}\"", "'''\n", "r'", "x = '${a + '${b}'}' ; class A {}", "'\\", "\"$"] {
        let idx = extract(Language::Dart, src.as_bytes());
        assert!(idx.symbols.len() <= 1, "{src:?}");
    }
}

//! Rust, Swift, Objective-C, Dart, shell scripts, Bazel files, JSON, TOML,
//! YAML and HTML.

use super::*;

#[test]
fn the_extension_says_which_colours() {
    let of = |name: &str| Syntax::from_path(std::path::Path::new(name));
    assert_eq!(of("src/main.rs"), Syntax::Rust);
    assert_eq!(of("App.swift"), Syntax::Swift);
    for name in ["View.m", "View.mm"] {
        assert_eq!(of(name), Syntax::ObjC, "{name}");
    }
    for name in ["jni/audio.c", "jni/audio.cpp", "audio.cc", "audio.h", "audio.hpp"] {
        assert_eq!(of(name), Syntax::Cpp, "{name}");
    }
    for name in ["index.js", "App.jsx", "metro.config.cjs", "App.tsx", "index.ts", "index.d.ts"] {
        assert_eq!(of(name), Syntax::Script, "{name}");
    }
    for name in ["run.sh", "run.bash", "env.zsh", "gradlew", "tools/bazelw"] {
        assert_eq!(of(name), Syntax::Shell, "{name}");
    }
    assert_eq!(of("index.html"), Syntax::Html);
    assert_eq!(of("index.htm"), Syntax::Html);
    for name in ["BUILD", "app/BUILD.bazel", "MODULE.bazel", "WORKSPACE", "tools/rules.bzl"] {
        assert_eq!(of(name), Syntax::Starlark, "{name}");
    }
    assert_eq!(of(".bazelrc"), Syntax::Shell);
    assert_eq!(of("Makefile"), Syntax::Plain);
    assert_eq!(of("notes"), Syntax::Plain);
}

#[test]
fn rust_colours() {
    let src = r##"
#[derive(Debug)]
pub struct Buffer<'a> { text: &'a str }
impl Buffer<'_> {
    /// Docs with "quotes" and a fn.
    pub fn len(&self) -> usize { self.text.len() + LIMIT + 0x1f }
}
fn main() {
    let s = r#"raw "quoted" fn"#; let c = '"'; let nl = '\n';
    println!("{}", count(s) != 1);
    /* a /* nested */ comment fn */
    let b = Buffer::new();
}
"##;
    let c = |needle: &str| colour_of(src, Syntax::Rust, needle);
    assert_eq!(c("#[derive(Debug)]"), theme().annotation);
    assert_eq!(c("pub"), theme().keyword);
    assert_eq!(c("struct"), theme().keyword);
    assert_eq!(c("Buffer"), theme().type_name);
    assert_eq!(c("'a"), theme().annotation);
    assert_eq!(c("str"), theme().keyword);
    assert_eq!(c("/// Docs with \"quotes\" and a fn."), theme().comment);
    assert_eq!(c("len"), theme().function);
    assert_eq!(c("usize"), theme().keyword);
    assert_eq!(c("LIMIT"), theme().property);
    assert_eq!(c("0x1f"), theme().number);
    assert_eq!(c("r#\"raw \"quoted\" fn\"#"), theme().string);
    assert_eq!(c("'\"'"), theme().string);
    assert_eq!(c("'\\n'"), theme().string);
    assert_eq!(c("println"), theme().function);
    assert_eq!(c("count"), theme().function);
    assert_eq!(c("/* a /* nested */ comment fn */"), theme().comment);
    assert_eq!(c("new"), theme().function);
    // `!=` after a name does not make it a macro.
    assert_eq!(colour_of("fn f() { a != b }", Syntax::Rust, "a"), theme().text);
}

#[test]
fn swift_colours() {
    let src = r#"
import Foundation
@objc final class Logger: NSObject {
    static let shared = Logger()
    func log(_ message: String) {
        let line = "\(level.name): \("in") done" // trailing
        print(line, MAX_LINES, 42)
        #if DEBUG
        #endif
    }
}
let text = """
  many "lines" func
  """
"#;
    let c = |needle: &str| colour_of(src, Syntax::Swift, needle);
    assert_eq!(c("import"), theme().keyword);
    assert_eq!(c("@objc"), theme().annotation);
    assert_eq!(c("class"), theme().keyword);
    assert_eq!(c("Logger"), theme().type_name);
    assert_eq!(c("NSObject"), theme().type_name);
    assert_eq!(c("log"), theme().function);
    assert_eq!(c("String"), theme().type_name);
    assert_eq!(c("\"\\(level.name): \\(\"in\") done\""), theme().string);
    assert_eq!(c("// trailing"), theme().comment);
    assert_eq!(c("print"), theme().function);
    assert_eq!(c("MAX_LINES"), theme().property);
    assert_eq!(c("42"), theme().number);
    assert_eq!(c("#if"), theme().annotation);
    assert_eq!(c("\"\"\"\n  many \"lines\" func\n  \"\"\""), theme().string);
}

#[test]
fn objective_c_colours() {
    let src = r#"
#import <UIKit/UIKit.h>
#import "Tracker.h"
@interface Tracker : NSObject
@property (nonatomic, copy) NSString *name;
- (void)flush;
@end
@implementation Tracker
- (void)flush {
    NSLog(@"at %d", 3); // done
    char c = 'x';
    if (self.name == nil) { return; }
}
@end
"#;
    let c = |needle: &str| colour_of(src, Syntax::ObjC, needle);
    assert_eq!(c("#import"), theme().annotation);
    assert_eq!(c("<UIKit/UIKit.h>"), theme().string);
    assert_eq!(c("\"Tracker.h\""), theme().string);
    assert_eq!(c("@interface"), theme().keyword);
    assert_eq!(c("NSObject"), theme().type_name);
    assert_eq!(c("@property"), theme().keyword);
    assert_eq!(c("nonatomic"), theme().keyword);
    assert_eq!(c("NSString"), theme().type_name);
    assert_eq!(c("void"), theme().keyword);
    assert_eq!(c("NSLog"), theme().type_name);
    assert_eq!(c("@\"at %d\""), theme().string);
    assert_eq!(c("// done"), theme().comment);
    assert_eq!(c("'x'"), theme().string);
    assert_eq!(c("nil"), theme().keyword);
    assert_eq!(c("@end"), theme().keyword);
    // A comparison is not an include.
    assert_eq!(colour_of("int f() { return a < b; }", Syntax::ObjC, "b"), theme().text);
}

#[test]
fn shell_colours() {
    let src = concat!(
        "#!/usr/bin/env bash\n",
        "# A comment with 'quotes' and \"more\".\n",
        "set -euo pipefail\n",
        "name=\"World $USER\" ; count=$# ; other=${HOME}/bin\n",
        "export PATH_EXTRA=/opt/bin\n",
        "greet() {\n",
        "    local who=$1\n",
        "    echo 'single $no \"x\"' \"it's fine\" # trailing\n",
        "    if [ \"$who\" != \"\" ]; then echo hi; fi\n",
        "}\n",
        "function later { echo \\# not a comment; echo a\\'b; }\n",
        "cat <<END\n",
        "don't stop \"here\" # nor here\n",
        "END\n",
        "echo finished\n",
    );
    let c = |needle: &str| colour_of(src, Syntax::Shell, needle);
    assert_eq!(c("#!/usr/bin/env bash"), theme().comment);
    assert_eq!(c("# A comment with 'quotes' and \"more\"."), theme().comment);
    assert_eq!(c("set"), theme().keyword);
    assert_eq!(c("name"), theme().property);
    assert_eq!(c("\"World $USER\""), theme().string);
    assert_eq!(c("$#"), theme().property);
    assert_eq!(c("${HOME}"), theme().property);
    assert_eq!(c("export"), theme().keyword);
    assert_eq!(c("PATH_EXTRA"), theme().property);
    assert_eq!(c("greet"), theme().function);
    assert_eq!(c("local"), theme().keyword);
    assert_eq!(c("who"), theme().property);
    assert_eq!(c("$1"), theme().property);
    assert_eq!(c("'single $no \"x\"'"), theme().string);
    assert_eq!(c("\"it's fine\""), theme().string);
    assert_eq!(c("# trailing"), theme().comment);
    assert_eq!(c("then"), theme().keyword);
    assert_eq!(c("later"), theme().function);
    assert_eq!(c("not a comment"), theme().text);
    assert_eq!(c("don't stop \"here\" # nor here\nEND"), theme().string);
    assert_eq!(c("finished"), theme().text);
}

#[test]
fn html_colours() {
    let src = concat!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<!-- note -->\n",
        "<head><style>a > b { color: red; }</style>\n",
        "<script src=\"x.js\"></script><script>if (a < b && c > d) { go(\"<p>\"); }</script></head>\n",
        "<body class=\"main\"><p>Hi &amp; bye</p><br/></body>\n</html>\n",
    );
    let c = |needle: &str| colour_of(src, Syntax::Html, needle);
    assert_eq!(c("<!DOCTYPE html>"), theme().annotation);
    assert_eq!(c("<html"), theme().type_name);
    assert_eq!(c("lang"), theme().property);
    assert_eq!(c("\"en\""), theme().string);
    assert_eq!(c("<!-- note -->"), theme().comment);
    // What a style sheet or a script holds is not markup.
    assert_eq!(c("a > b { color: red; }"), theme().text);
    assert_eq!(c("if (a < b && c > d) { go(\"<p>\"); }"), theme().text);
    assert_eq!(c("\"x.js\""), theme().string);
    assert_eq!(c("</script"), theme().type_name);
    assert_eq!(c("\"main\""), theme().string);
    assert_eq!(c("Hi &amp; bye"), theme().text);
    // In XML a tag named script is a tag like any other.
    assert_eq!(colour_of("<script><b/></script>", Syntax::Xml, "<b"), theme().type_name);
    // One left open runs to the end, and breaks nothing.
    tiled("<script>if (a < b", Syntax::Html, "open script");
    tiled("<STYLE>x</style", Syntax::Html, "half-closed style");
}

#[test]
fn names_and_brackets_in_the_lighter_languages() {
    let src = "fn run(buf: &Buffer) { let n = buf.len(); /* buf ( */ print(\"buf )\", n) }";
    let at = src.find("buf").unwrap();
    let (same, local) = same_name(src, Syntax::Rust, at);
    assert_eq!(same.len(), 2, "the ones in the comment and the string do not count");
    assert_eq!(local, None);
    assert_eq!(same_name(src, Syntax::Rust, src.find("fn").unwrap()).0, Vec::<std::ops::Range<usize>>::new());
    let open = src.find('{').unwrap();
    assert_eq!(bracket_at(src, Syntax::Rust, open), Some((open, src.len() - 1)));
    let sh = "f() { echo \"}\" # }\n}";
    assert_eq!(bracket_at(sh, Syntax::Shell, 4), Some((4, sh.len() - 1)));
    assert!(is_keyword("fn", Syntax::Rust) && is_keyword("func", Syntax::Swift) && is_keyword("fi", Syntax::Shell));
    assert!(!is_keyword("fn", Syntax::Swift) && !is_keyword("div", Syntax::Html));
    assert!(!in_code("x # note", Syntax::Shell, 6) && in_code("x # note", Syntax::Shell, 1));
}

#[test]
fn bazel_colours() {
    let src = concat!(
        "\"\"\"A module's \"rules\", def.\"\"\"\n",
        "load(\"//tools:app.bzl\", \"app_rule\")\n",
        "DEPS = [\"//core:lib\"]\n",
        "def my_rule(visibility, **kwargs): # it's a macro\n",
        "    if visibility == None and not kwargs.get('tags'):\n",
        "        return r\"raw\\d\"\n",
        "android_binary(\n",
        "    name = \"app\",\n",
        "    multidex = True, min_sdk = 24,\n",
        "    srcs = glob([\"src/**/*.kt\"]) + select({\"//:x\": []}),\n",
        ")\n",
        "half = 7 // 2\n",
        "plain = half\n",
    );
    let c = |needle: &str| colour_of(src, Syntax::Starlark, needle);
    assert_eq!(c("\"\"\"A module's \"rules\", def.\"\"\""), theme().string);
    assert_eq!(c("load"), theme().keyword);
    assert_eq!(c("\"//tools:app.bzl\""), theme().string);
    assert_eq!(c("DEPS"), theme().property);
    assert_eq!(c("my_rule"), theme().function);
    assert_eq!(c("# it's a macro"), theme().comment);
    assert_eq!(c("None"), theme().keyword);
    assert_eq!(c("'tags'"), theme().string);
    assert_eq!(c("r\"raw\\d\""), theme().string);
    assert_eq!(c("android_binary"), theme().function);
    assert_eq!(c("name"), theme().named_argument);
    assert_eq!(c("True"), theme().keyword);
    assert_eq!(c("24"), theme().number);
    assert_eq!(c("glob"), theme().function);
    assert_eq!(c("select"), theme().function);
    // `//` divides here, and outside a call a name before `=` is a variable.
    assert_eq!(c("2"), theme().number);
    assert_eq!(c("plain"), theme().text);
    // A comparison inside brackets names no argument.
    assert_eq!(colour_of("f(a == b)", Syntax::Starlark, "a"), theme().text);
    tiled("x = \"\"\"open", Syntax::Starlark, "open string");
}

#[test]
fn json_colours() {
    let src = "{\n  \"name\": \"a \\\"b\\\": c\",\n  \"on\": true, \"none\": null,\n  \"list\": [1.5e3, \"item\"], // note\n  \"open\"\n}";
    let c = |needle: &str| colour_of(src, Syntax::Json, needle);
    assert_eq!(Syntax::from_path(std::path::Path::new("google-services.json")), Syntax::Json);
    assert_eq!(c("\"name\""), theme().property);
    assert_eq!(c("\"a \\\"b\\\": c\""), theme().string);
    assert_eq!(c("true"), theme().keyword);
    assert_eq!(c("null"), theme().keyword);
    assert_eq!(c("1.5e3"), theme().number);
    assert_eq!(c("\"item\""), theme().string);
    assert_eq!(c("// note"), theme().comment);
    assert_eq!(c("\"open\""), theme().string);
    // A word in a string is still found in the rest of the file.
    assert_eq!(same_name("{\"id\": 1, \"x\": \"id\"}", Syntax::Json, 2).0.len(), 2);
}

#[test]
fn toml_colours() {
    let src = "# catalog\n[versions]\nkotlin = \"2.1.0\" # why\nn = 12\non = true\n\n[libraries]\nandroidx-core = { module = \"a:b\", version.ref = \"kt\" }\nraw = 'C:\\'\nlist = [\n  \"x\",\n]\n[plugins]\n";
    let c = |needle: &str| colour_of(src, Syntax::Toml, needle);
    assert_eq!(Syntax::from_path(std::path::Path::new("gradle/libs.versions.toml")), Syntax::Toml);
    assert_eq!(c("# catalog"), theme().comment);
    assert_eq!(c("# why"), theme().comment);
    assert_eq!(c("[versions]"), theme().annotation);
    assert_eq!(c("[plugins]"), theme().annotation, "after an array that closed");
    for key in ["kotlin", "androidx-core", "module", "ref"] {
        assert_eq!(c(key), theme().property, "{key}");
    }
    assert_eq!(c("\"2.1.0\""), theme().string);
    assert_eq!(c("'C:\\'"), theme().string);
    assert_eq!(c("\"x\""), theme().string);
    assert_eq!(c("12"), theme().number);
    assert_eq!(c("true"), theme().keyword);
}

#[test]
fn dart_colours() {
    let src = "import 'package:flutter/material.dart';\n\n@override\nclass _State extends State<Home> {\n  /* a /* nested */ comment */\n  final count = 42;\n  String get label => 'n: ${items.map((i) => \"$i\").join(', ')}';\n  void build() => print(r'raw $x');\n  static const MAX_SIZE = 3;\n}\n";
    let c = |needle: &str| colour_of(src, Syntax::Dart, needle);
    assert_eq!(Syntax::from_path(std::path::Path::new("lib/main.dart")), Syntax::Dart);
    assert_eq!(c("import"), theme().keyword);
    assert_eq!(c("'package:flutter/material.dart'"), theme().string);
    assert_eq!(c("@override"), theme().annotation);
    assert_eq!(c("State<"), theme().type_name);
    assert_eq!(c("/* a /* nested */ comment */"), theme().comment);
    assert_eq!(c("42"), theme().number);
    assert_eq!(c("get"), theme().keyword);
    assert_eq!(c("'n: ${items.map((i) => \"$i\").join(', ')}'"), theme().string);
    assert_eq!(c("print"), theme().function);
    assert_eq!(c("r'raw $x'"), theme().string);
    assert_eq!(c("MAX_SIZE"), theme().property);
}

#[test]
fn yaml_colours() {
    let src = "name: my_app # the app\nversion: 1.0.0+1\n\ndependencies:\n  flutter:\n    sdk: flutter\n  http: ^1.2.0\n  path: \"a#b\"\n  ok: true\n";
    let c = |needle: &str| colour_of(src, Syntax::Yaml, needle);
    assert_eq!(Syntax::from_path(std::path::Path::new("pubspec.yaml")), Syntax::Yaml);
    for key in ["name", "version", "dependencies", "sdk", "http", "path"] {
        assert_eq!(c(key), theme().property, "{key}");
    }
    assert_eq!(c("# the app"), theme().comment);
    assert_eq!(c("\"a#b\""), theme().string);
    assert_eq!(c("true"), theme().keyword);
    assert_eq!(c("my_app"), theme().text);
}

#[test]
fn cpp_colours() {
    let src = r#"
#include <jni.h>
#include "engine.h"
#define LIMIT 0x1f
namespace audio {
template <typename T> class Engine final : public Base<T> {
public:
    explicit Engine(size_t count) : count_{count} {}
    void stop() override { player->Close(1'000); }
};
}
extern "C" JNIEXPORT jstring JNICALL
Java_com_example_Audio_start(JNIEnv *env, jobject thiz) {
    const char *raw = R"x(a "quoted" )" class)x"; char q = '"'; // it's done
    auto n = static_cast<int>(3.5f); /* a comment */
    return env->NewStringUTF(raw);
}
"#;
    let c = |needle: &str| colour_of(src, Syntax::Cpp, needle);
    assert_eq!(c("#include"), theme().annotation);
    assert_eq!(c("<jni.h>"), theme().string);
    assert_eq!(c("\"engine.h\""), theme().string);
    assert_eq!(c("LIMIT"), theme().property);
    assert_eq!(c("0x1f"), theme().number);
    for word in ["namespace", "template", "typename", "class", "final", "public", "explicit", "override", "extern"] {
        assert_eq!(c(word), theme().keyword, "{word}");
    }
    assert_eq!(c("Engine"), theme().type_name);
    assert_eq!(c("size_t"), theme().type_name);
    assert_eq!(c("stop"), theme().function);
    assert_eq!(c("Close"), theme().function);
    assert_eq!(c("1'000"), theme().number);
    assert_eq!(c("Java_com_example_Audio_start"), theme().function);
    assert_eq!(c("R\"x(a \"quoted\" )\" class)x\""), theme().string);
    assert_eq!(c("'\"'"), theme().string);
    assert_eq!(c("// it's done"), theme().comment);
    assert_eq!(c("static_cast"), theme().keyword);
    assert_eq!(c("3.5f"), theme().number);
    assert_eq!(c("/* a comment */"), theme().comment);
    assert_eq!(c("NewStringUTF"), theme().function);
    assert_eq!(colour_of("int f() { return a < b; }", Syntax::Cpp, "b"), theme().text);
    assert_eq!(colour_of("x = p->count;", Syntax::Cpp, "count"), theme().property);
    assert_eq!(colour_of("x = p > count;", Syntax::Cpp, "count"), theme().text);
    // A header may be Objective-C's.
    let header = "#import <UIKit/UIKit.h>\n@interface View : UIView\n@property (nonatomic) NSString *name;\n@end\n";
    assert_eq!(colour_of(header, Syntax::Cpp, "<UIKit/UIKit.h>"), theme().string);
    assert_eq!(colour_of(header, Syntax::Cpp, "@interface"), theme().keyword);
    assert_eq!(colour_of(header, Syntax::Cpp, "nonatomic"), theme().keyword);
    // One left open does not reach over the rest of the file.
    assert_eq!(colour_of("char *a = \"open;\nreturn 1;", Syntax::Cpp, "return"), theme().keyword);
}

#[test]
fn javascript_and_typescript_colours() {
    let src = r#"#!/usr/bin/env node
import React, { useState } from 'react';
import type { Props } from "./types";
export default function App({ name, ...rest }: Props) {
  const [count, setCount] = useState<number>(0);
  const label = `Hi ${name ? `dear ${name}` : "}"} there`;
  const clean = label.replace(/['"/]\/+[/]/gi, '');
  const half = count / 2 / 1; // it's half
  type Id = string;
  return (
    <View style={styles.root} testID="app">
      <Text>Don't stop</Text>
      <br />
    </View>
  );
}
@Component
class Store { async load() { await fetch(API_URL); } }
"#;
    let c = |needle: &str| colour_of(src, Syntax::Script, needle);
    assert_eq!(c("#!/usr/bin/env node"), theme().comment);
    for word in
        ["import", "from", "type", "export", "default", "function", "const", "number", "return", "async", "await"]
    {
        assert_eq!(c(word), theme().keyword, "{word}");
    }
    assert_eq!(c("'react'"), theme().string);
    assert_eq!(c("Props"), theme().type_name);
    assert_eq!(c("App"), theme().function);
    assert_eq!(c("rest"), theme().text);
    assert_eq!(c("setCount"), theme().text);
    assert_eq!(c("`Hi ${name ? `dear ${name}` : \"}\"} there`"), theme().string);
    assert_eq!(c("replace"), theme().function);
    assert_eq!(c("/['\"/]\\/+[/]/gi"), theme().string);
    assert_eq!(c("2"), theme().number);
    assert_eq!(c("// it's half"), theme().comment);
    assert_eq!(c("View"), theme().type_name);
    assert_eq!(c("style"), theme().property);
    assert_eq!(c("\"app\""), theme().string);
    assert_eq!(c("br"), theme().type_name);
    assert_eq!(c("@Component"), theme().annotation);
    assert_eq!(c("fetch"), theme().function);
    assert_eq!(c("API_URL"), theme().property);
    // The apostrophe in the text between two tags opens no string.
    assert_eq!(c("stop"), theme().text);
}

#[test]
fn javascript_words_that_are_also_names() {
    let of = |src: &str, needle: &str| colour_of(src, Syntax::Script, needle);
    assert_eq!(of("f({ type: 'x', of: 1 })", "type"), theme().text);
    assert_eq!(of("for (const a of list) {}", "of"), theme().keyword);
    assert_eq!(of("total(number)", "number"), theme().text);
    assert_eq!(of("let number = 1", "number"), theme().text);
    assert_eq!(of("x as number", "number"), theme().keyword);
    assert_eq!(of("get(x)", "get"), theme().function);
    assert_eq!(of("p.catch(e)", "catch"), theme().function);
    // Dividing, comparing and types between angle brackets.
    assert_eq!(of("(a) / b / c", "b"), theme().text);
    assert_eq!(of("if (a <b) {}", "b"), theme().text);
    assert_eq!(of("x = a / 2 // half / of", "// half / of"), theme().comment);
    assert_eq!(of("return /a b/.test(s)", "/a b/"), theme().string);
    // Templates as deep as anyone can write them.
    tiled(&"`${".repeat(100_000), Syntax::Script, "deep templates");
}

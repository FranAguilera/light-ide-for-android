use super::*;
use crate::fuzz::Rng;

fn declared(file: File, src: &str) -> Vec<String> {
    extract(file, src.as_bytes()).symbols.iter().map(|s| format!("{} {}", s.kind, s.name)).collect()
}

fn used(file: File, src: &str) -> Vec<String> {
    extract(file, src.as_bytes()).refs.iter().map(|r| format!("{} {}", r.kind.label(), r.name)).collect()
}

#[test]
fn the_name_says_what_a_file_is() {
    let of = |name: &str| File::from_path(Path::new(name));
    assert_eq!(of("app/BUILD"), Some(File::Build));
    assert_eq!(of("app/BUILD.bazel"), Some(File::Build));
    for name in ["tools/rules.bzl", "MODULE.bazel", "WORKSPACE", "WORKSPACE.bazel"] {
        assert_eq!(of(name), Some(File::Other), "{name}");
    }
    for name in ["build", "BUILD.txt", "build.gradle", "Main.kt"] {
        assert_eq!(of(name), None, "{name}");
    }
}

#[test]
fn labels() {
    let label = |repo, package, name| Some(Label { repo, package, name });
    assert_eq!(Label::parse("//app/ui:lib"), label(None, Some("app/ui"), "lib"));
    assert_eq!(Label::parse("//app/ui"), label(None, Some("app/ui"), "ui"));
    assert_eq!(Label::parse("//:top"), label(None, Some(""), "top"));
    assert_eq!(Label::parse(":lib-debug"), label(None, None, "lib-debug"));
    assert_eq!(Label::parse("@maven//:okhttp"), label(Some("maven"), Some(""), "okhttp"));
    assert_eq!(Label::parse("@@rules//a:b.bzl"), label(Some("rules"), Some("a"), "b.bzl"));
    assert_eq!(Label::parse("@//app:lib"), label(None, Some("app"), "lib"));
    for text in [
        "lib",
        "",
        ":",
        "//",
        "//app:",
        "https://x.org",
        "//app/...",
        "//app:a b",
        "//app:{}",
        "//app:%s",
        "@maven",
        "//visibility:public",
        "//conditions:default",
        "com.google:gson",
    ] {
        assert_eq!(Label::parse(text), None, "{text:?}");
    }
}

const BUILD: &str = r#"
load("@rules_android//android:rules.bzl", "android_binary", lib = "kt_android_library")
load("//bazel:app.bzl", "my_macro")

package(default_visibility = ["//visibility:public"])

_deps = [artifact("androidx.core:core")]  # name = "no"

lib(
    name = "ui-lib",
    srcs = glob(["*.kt"]),
    deps = [":core", "//other/pkg"] + _deps,
)

android_binary(name = "app", deps = [":ui-lib", "@maven//:gson"])

[genrule(name = "gen", cmd = "x") for x in [1]]

my_macro(
    name = "a" + SUFFIX,
    config = struct(name = "inner"),
)
"#;

#[test]
fn a_build_file_declares_its_targets() {
    assert_eq!(declared(File::Build, BUILD), ["property _deps", "target ui-lib", "target app", "target gen"]);
    let idx = extract(File::Build, BUILD.as_bytes());
    let lib = idx.symbols.iter().find(|s| s.name == "ui-lib").unwrap();
    assert_eq!((lib.line, lib.col), (10, 13));
    assert_eq!(lib.signature, r#"lib(name = "ui-lib")"#);
    // Elsewhere a `name` is not a target: `bazel_dep(name = …)`.
    assert_eq!(declared(File::Other, "bazel_dep(name = \"rules_kotlin\", version = \"1\")\n"), Vec::<String>::new());
}

#[test]
fn a_build_file_uses_labels_rules_and_names() {
    assert_eq!(
        used(File::Build, BUILD),
        [
            "import rules.bzl",
            "import android_binary",
            "import kt_android_library",
            "import app.bzl",
            "import my_macro",
            "call package",
            "call artifact",
            "call lib",
            "call glob",
            "name core",
            "name pkg",
            "name _deps",
            "call android_binary",
            "name ui-lib",
            "name gson",
            "call genrule",
            "call my_macro",
            "call struct",
        ]
    );
    // The place is the name's, not the label's.
    let idx = extract(File::Build, b"a(deps = [\"//x/y:lib\"])\n");
    let lib = idx.refs.iter().find(|r| r.name == "lib").unwrap();
    assert_eq!((lib.line, lib.col), (1, 18));
}

#[test]
fn an_extension_declares_macros_rules_and_constants() {
    let src = r#"
"""Docs: def not_this(): pass"""
load(":config.bzl", "LEVELS")
VERSION = "1.0"
LibInfo = provider(fields = ["jar"])
my_rule = rule(implementation = _impl, attrs = {"dep": attr.label(default = Label("//tools:zip"))})
ext = module_extension(implementation = _impl)

def _impl(ctx):
    inner = VERSION
    def nested(): pass
    return [LibInfo(jar = ctx.file.jar), LEVELS]

def my_macro(name, **kwargs):
    my_rule(name = name + "_x", **kwargs)
    my_rule(name = "fixed")
"#;
    assert_eq!(
        declared(File::Other, src),
        ["property VERSION", "class LibInfo", "fun my_rule", "fun ext", "fun _impl", "fun my_macro"]
    );
    let refs = used(File::Other, src);
    for expected in
        ["import LEVELS", "name LEVELS", "name VERSION", "name _impl", "call LibInfo", "call my_rule", "name zip"]
    {
        assert!(refs.contains(&expected.to_string()), "{expected} in {refs:?}");
    }
    for absent in ["name ctx", "name inner", "call not_this", "name jar"] {
        assert!(!refs.contains(&absent.to_string()), "{absent} in {refs:?}");
    }
}

#[test]
fn the_string_at_a_place() {
    let src = "a(x = \"//app:lib\", y = '', z = \"\"\"one\ntwo\"\"\") # \"no\"";
    let at = |needle: &str| string_at(src, src.find(needle).unwrap()).map(|r| &src[r]);
    assert_eq!(at("//app"), Some("//app:lib"));
    assert_eq!(at("lib"), Some("//app:lib"));
    assert_eq!(at("\", y"), Some("//app:lib"), "just past its end");
    assert_eq!(at("x ="), None);
    assert_eq!(at("''"), None);
    assert_eq!(at("two"), None, "a text over several lines is no label");
    assert_eq!(at("no"), None, "in a comment");
}

const PIECES: &[&str] = &[
    "load(",
    "def ",
    "name = ",
    "rule(",
    "glob(",
    "x",
    "_A",
    "é",
    "\"",
    "'",
    "\"\"\"",
    "'''",
    "r\"",
    "b'",
    "\"//a:b\"",
    "\":c\"",
    "\"@r//d\"",
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    "=",
    "==",
    ",",
    ".",
    "+",
    "#",
    "\\",
    "\n",
    "    ",
    "1",
    ":",
    "//",
    "\r\n",
];

#[test]
fn fuzz_token_soup_never_panics_and_positions_stay_inside() {
    for seed in 0..800u64 {
        let mut rng = Rng::new(seed);
        let src = rng.text(PIECES, 100);
        for file in [File::Build, File::Other] {
            let idx = extract(file, src.as_bytes());
            let lines: Vec<&str> = src.split('\n').collect();
            let symbols = idx.symbols.iter().map(|s| (&s.name, s.line, s.col));
            for (name, line, col) in symbols.chain(idx.refs.iter().map(|r| (&r.name, r.line, r.col))) {
                let rest = lines[line as usize - 1].get(col as usize - 1..).unwrap_or("");
                let first = name.lines().next().unwrap_or("");
                assert!(rest.starts_with(first), "seed {seed}: {name:?} at {line}:{col} in {src:?}");
            }
        }
        for at in 0..=src.len() {
            string_at(&src, at);
        }
    }
    for seed in 0..300u64 {
        let bytes = Rng::new(seed).bytes(200);
        extract(File::Build, &bytes);
    }
}

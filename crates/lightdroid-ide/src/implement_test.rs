use super::*;
use std::path::PathBuf;

/// An indexed project of these files.
fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!("lightdroid-implement-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (rel, text) in files {
        std::fs::create_dir_all(root.join(rel).parent().unwrap()).unwrap();
        std::fs::write(root.join(rel), text).unwrap();
    }
    lightdroid_core::index::index(&root, &root.join(".lightdroid/index.db"), |_, _| {}).unwrap();
    root
}

fn in_world<T>(name: &str, files: &[(&str, &str)], look: impl FnOnce(&mut World) -> T) -> T {
    let root = project(name, files);
    let index = Index::open(&root.join(".lightdroid/index.db")).unwrap();
    let open = HashMap::new();
    let out = look(&mut World::new(&root, &index, &open));
    std::fs::remove_dir_all(&root).unwrap();
    out
}

fn said(name: &str, files: &[(&str, &str)]) -> Vec<String> {
    let (rel, text) = files[0];
    in_world(name, files, |w| marks(w, rel, text))
        .into_iter()
        .map(|m| format!("{}: {}", &text[m.range], m.message.replace(".  ⌃I to implement", "")))
        .collect()
}

/// The first file with everything offered written into the class at `|`.
fn wrote(name: &str, files: &[(&str, &str)], overriding: bool, only: &[&str]) -> String {
    let (rel, text) = files[0];
    let at = text.find('|').unwrap_or(0);
    let text = text.replacen('|', "", 1);
    let mut files = files.to_vec();
    files[0].1 = &text;
    let offer = in_world(name, &files, |w| offer(w, rel, &text, at, overriding)).unwrap();
    let chosen: Vec<&Choice> =
        offer.choices.iter().filter(|c| only.is_empty() || only.iter().any(|o| c.label.starts_with(o))).collect();
    let syntax = if rel.ends_with(".java") { Syntax::Java } else { Syntax::Kotlin };
    let (out, spot) = write(&text, syntax, &offer, &chosen);
    assert!(["TODO", "throw", "super", "get()"].iter().any(|w| out[spot.clone()].starts_with(w)), "{:?}", &out[spot]);
    out
}

const API: (&str, &str) = (
    "api/Payments.kt",
    "package api\n\nimport api.model.Amount\nimport kotlinx.coroutines.flow.Flow\n\ninterface Payments<T : Any> {\n    val total: Int\n    var note: String?\n    \
     suspend fun charge(amount: Amount, vararg tags: String): Result<T>\n    fun watch(): Flow<List<T>>\n    fun <R : Any> map(by: (T) -> R): R? where R : Comparable<R>\n    \
     fun optional() {}\n    fun reset()\n    class Receipt\n    fun last(): Receipt\n}\n",
);
const MODEL: (&str, &str) = ("api/model/Amount.kt", "package api.model\n\nclass Amount\n");

#[test]
fn what_an_interface_asks_for_is_missed() {
    let shop = "package shop\n\nimport api.Payments\n\nclass Shop : Payments<String> {\n    override val total = 1\n    override fun reset() {}\n}\n";
    assert_eq!(
        said("missed", &[("shop/Shop.kt", shop), API, MODEL]),
        ["Shop: Not implemented: note, charge(amount, tags), watch() and 2 more"]
    );
    let object = "package shop\n\nimport api.*\n\nval x = object : Gate {\n}\n";
    let gate = ("api/Gate.kt", "package api\n\nfun interface Gate {\n    fun open()\n}\n");
    assert_eq!(said("object", &[("shop/A.kt", object), gate]), ["object: Not implemented: open()"]);
}

#[test]
fn nothing_is_said_of_a_class_that_has_everything_or_need_not() {
    let base = (
        "a/Base.kt",
        "package a\n\ninterface One {\n    val id: String\n    fun one()\n    fun two(a: Int)\n    override fun toString(): String\n}\n\n\
         abstract class Half(override val id: String) : One {\n    override fun one() {}\n    abstract fun three()\n}\n",
    );
    for (what, class) in [
        ("whole", "class A(id: String) : Half(id) {\n    override fun two(a: Int) {}\n    override fun three() = Unit\n}"),
        ("abstract", "abstract class A : One"),
        ("sealed", "sealed class A : One"),
        ("interface", "interface A : One"),
        ("delegated", "class A(one: One) : One by one"),
        ("constructor", "class A(override val id: String) : One {\n    override fun one() {}\n    override fun two(b: Int) {}\n}"),
        ("library", "class A : One, androidx.lifecycle.ViewModel()"),
        ("typed", "class A : One {\n    override fun one( {\n}"),
        ("expect", "expect class A : One"),
        ("entries", "enum class A : One {\n    X {\n        override fun one() {}\n    }\n}"),
        ("data", "data class A(override val id: String) : Copied\n\ninterface Copied {\n    val id: String\n    operator fun component1(): String\n}"),
        ("enum", "enum class A : Named { X }\n\ninterface Named {\n    val name: String\n    val ordinal: Int\n}"),
        ("local", "fun f() {\n    abstract class One {\n        abstract fun x()\n    }\n    class A : One()\n}"),
    ] {
        let text = format!("package a\n\n{class}\n");
        assert_eq!(said(what, &[("a/A.kt", &text), base]), [""; 0], "{what}");
    }
    let missing = "package a\n\nclass A : Half(\"\")\n";
    assert_eq!(said("missing", &[("a/A.kt", missing), base]), ["A: Not implemented: three(), two(a)"]);
}

#[test]
fn a_parent_there_are_two_of_is_not_judged_by() {
    let (one, two) = ("package a\n\ninterface P {\n    fun x()\n}\n", "package a\n\ninterface P\n");
    let class = "package a\n\nclass A : P\n";
    assert_eq!(said("two", &[("a/A.kt", class), ("demo/P.kt", one), ("prod/P.kt", two)]), [""; 0]);
    // Of two names alike, the one that is imported is meant.
    let class = "package b\n\nimport a.P\n\nclass A : P\n";
    assert_eq!(
        said("imported", &[("b/A.kt", class), ("a/P.kt", one), ("b/P.kt", "package b\n\ninterface P\n")]).len(),
        1
    );
}

#[test]
fn a_parent_open_in_another_tab_is_read_as_it_is_there() {
    let class = "package a\n\nclass A : P\n";
    let root = project("open", &[("a/A.kt", class), ("a/P.kt", "package a\n\ninterface P\n")]);
    let index = Index::open(&root.join(".lightdroid/index.db")).unwrap();
    let open = HashMap::from([("a/P.kt".to_string(), "package a\n\ninterface P {\n    fun x()\n}\n".to_string())]);
    assert_eq!(marks(&mut World::new(&root, &index, &open), "a/A.kt", class).len(), 1);
    assert_eq!(marks(&mut World::new(&root, &index, &HashMap::new()), "a/A.kt", class).len(), 0);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn kotlin_members_are_written_with_types_and_imports() {
    let shop =
        "package shop\n\nimport api.Payments\n\nclass Shop : Payments<List<Int>> {|\n    override fun reset() {}\n}\n";
    let want = "package shop\n\nimport api.Payments\nimport api.Payments.Receipt\nimport api.model.Amount\nimport kotlinx.coroutines.flow.Flow\n\n\
class Shop : Payments<List<Int>> {
    override fun reset() {}

    override val total: Int
        get() = TODO(\"Not yet implemented\")

    override var note: String?
        get() = TODO(\"Not yet implemented\")
        set(value) {
            TODO(\"Not yet implemented\")
        }

    override suspend fun charge(amount: Amount, vararg tags: String): Result<List<Int>> {
        TODO(\"Not yet implemented\")
    }

    override fun watch(): Flow<List<List<Int>>> {
        TODO(\"Not yet implemented\")
    }

    override fun <R : Any> map(by: (List<Int>) -> R): R? where R : Comparable<R> {
        TODO(\"Not yet implemented\")
    }

    override fun last(): Receipt {
        TODO(\"Not yet implemented\")
    }
}
";
    assert_eq!(wrote("kotlin", &[("shop/Shop.kt", shop), API, MODEL], false, &[]), want);
}

#[test]
fn a_class_without_braces_gets_them() {
    let gate = ("a/Gate.kt", "package a\n\ninterface Gate {\n    fun open()\n}\n");
    let body = "    override fun open() {\n        TODO(\"Not yet implemented\")\n    }\n}\n";
    for class in ["class A : Gate|", "class A : Gate {|}", "class A : Gate {|\n\n}"] {
        let text = format!("package a\n\n{class}\n");
        assert_eq!(
            wrote("braces", &[("a/A.kt", &text), gate], false, &[]),
            format!("package a\n\nclass A : Gate {{\n{body}")
        );
    }
    let nested = "package a\n\nobject O {\n    val g = object : Gate {|}\n}\n";
    let got = wrote("nested", &[("a/A.kt", nested), gate], false, &[]);
    assert!(
        got.contains(
            "Gate {\n        override fun open() {\n            TODO(\"Not yet implemented\")\n        }\n    }\n}\n"
        ),
        "{got}"
    );
    let entries = "package a\n\nenum class E : Gate {|\n    X, Y\n}\n";
    let got = wrote("entries", &[("a/A.kt", entries), gate], false, &[]);
    assert!(got.contains("    X, Y;\n\n    override fun open()"), "{got}");
}

#[test]
fn overriding_calls_the_parent() {
    let base = (
        "b/Base.kt",
        "package b\n\nopen class Base {\n    open val size = 1\n    open var text: String = \"\"\n    protected open fun start(at: Int, `in`: String) {}\n    \
         open fun next() = 2\n    open fun name(): String = \"\"\n    fun closed() {}\n    private fun hidden() {}\n}\n\nopen class Mid : Base() {\n    final override fun name() = \"\"\n}\n",
    );
    let got = wrote("override", &[("a/A.kt", "package a\n\nimport b.Mid\n\nclass A : Mid() {|\n}\n"), base], true, &[]);
    let want = "class A : Mid() {
    override val size
        get() = super.size

    override var text: String
        get() = super.text
        set(value) {
            super.text = value
        }

    override fun start(at: Int, `in`: String) {
        super.start(at, `in`)
    }

    override fun next() = super.next()

    override fun equals(other: Any?): Boolean {
        return super.equals(other)
    }

    override fun hashCode(): Int {
        return super.hashCode()
    }

    override fun toString(): String {
        return super.toString()
    }
}
";
    assert_eq!(got.split_once("\n\nclass").map(|(_, c)| format!("class{c}")).unwrap(), want);
}

const LISTENER: (&str, &str) = (
    "j/Listener.java",
    "package j;\n\nimport java.util.List;\nimport java.io.IOException;\nimport k.Event;\n\npublic interface Listener<T> {\n    \
     void on(T item, int count, @NonNull Event event, List<? extends Event> all, int[] ids, String... rest) throws IOException;\n    \
     @Nullable Object find(boolean deep);\n    default int size() { return 0; }\n    static void none() {}\n}\n",
);
const EVENT: (&str, &str) = ("k/Event.java", "package k;\n\npublic class Event {}\n");

#[test]
fn java_parents_are_written_in_kotlin() {
    let got = wrote(
        "java-kotlin",
        &[("a/A.kt", "package a\n\nimport j.Listener\n\nclass A : Listener<String>|\n"), LISTENER, EVENT],
        false,
        &[],
    );
    let want = "package a

import j.Listener
import k.Event

class A : Listener<String> {
    override fun on(item: String?, count: Int, event: Event, all: List<out Event>?, ids: IntArray?, vararg rest: String) {
        TODO(\"Not yet implemented\")
    }

    override fun find(deep: Boolean): Any? {
        TODO(\"Not yet implemented\")
    }
}
";
    assert_eq!(got, want);
}

#[test]
fn java_classes_get_java() {
    let class = "package a;\n\nimport j.Listener;\n\npublic class A implements Listener<String> {|\n}\n";
    let files = [("a/A.java", class), LISTENER, EVENT];
    let want = "package a;

import j.Listener;
import java.io.IOException;
import java.util.List;
import k.Event;

public class A implements Listener<String> {
    @Override
    public void on(String item, int count, Event event, List<? extends Event> all, int[] ids, String... rest) throws IOException {
        throw new UnsupportedOperationException(\"Not yet implemented\");
    }

    @Override
    public Object find(boolean deep) {
        throw new UnsupportedOperationException(\"Not yet implemented\");
    }
}
";
    assert_eq!(wrote("java", &files, false, &[]), want);
    let got = wrote("java-super", &files, true, &["size"]);
    assert!(got.contains("public int size() {\n        return Listener.super.size();\n    }"), "{got}");
    let clean = class.replace('|', "");
    assert_eq!(
        said("java-marks", &[("a/A.java", &clean), LISTENER, EVENT]),
        ["A: Not implemented: on(item, count, event, all, ids, rest), find(deep)"]
    );
}

#[test]
fn a_name_already_taken_is_written_in_full() {
    let class = "package a\n\nimport api.Till\nimport other.Amount\n\nclass A : Till|\n";
    let till = (
        "api/Till.kt",
        "package api\n\nimport api.model.Amount\n\ninterface Till {\n    fun take(amount: Amount)\n}\n",
    );
    let other = ("other/Amount.kt", "package other\n\nclass Amount\n");
    let got = wrote("taken", &[("a/A.kt", class), till, MODEL, other], false, &[]);
    assert!(got.contains("take(amount: api.model.Amount)") && !got.contains("import api.model"), "{got}");
}

#[test]
fn what_cannot_be_offered_is_explained() {
    let class = "package a\n\nclass A : P, androidx.Gone {\n    override fun x() {}\n}\n";
    let files = [("a/A.kt", class), ("a/P.kt", "package a\n\ninterface P {\n    fun x()\n}\n")];
    let got = in_world("explained", &files, |w| offer(w, "a/A.kt", class, 15, false)).unwrap_err();
    assert_eq!(got, "A has nothing left to implement that can be seen: Gone is not in this project's code.");
    let got = in_world("nothing", &files, |w| offer(w, "a/A.kt", "package a\n", 0, false)).unwrap_err();
    assert_eq!(got, "There is no class here.");
}

#[test]
fn java_types_become_kotlin_ones() {
    for (java, kotlin) in [
        ("Map<String, List<? super Integer>>", "Map<String, List<in Int>>"),
        ("String[]", "Array<String>"),
        ("int[][]", "Array<IntArray>"),
        ("Class<?>", "Class<*>"),
        ("@Nullable Object", "Any"),
        ("Map.Entry<K, V>", "Map.Entry<K, V>"),
        ("float @NonNull []", "FloatArray"),
        ("Outer.@Nullable Inner<@NonNull String>", "Outer.Inner<String>"),
        ("@Size(max = 2) int", "Int"),
    ] {
        assert_eq!(kotlin_type(java), kotlin);
    }
}

#[test]
fn java_says_what_may_be_null() {
    let said = |ty: &str| (is_said(ty, &["NonNull"]), is_said(ty, &["Nullable"]));
    assert_eq!(said("float @NonNull []"), (true, false));
    assert_eq!(said("Outer.@Nullable Inner<@NonNull String>"), (false, true));
    assert_eq!(said("List<@NonNull String>"), (false, false));
}

#[test]
fn half_typed_files_are_safe_to_ask_about() {
    let text =
        "package a\n\nclass A : P<Int>, Q by q {\n    override fun x() {}\n    enum class E : P<E> { X, Y }\n}\n";
    in_world("half", &[("a/P.kt", "package a\n\ninterface P<T> {\n    fun x()\n    fun y(t: T)\n}\n")], |w| {
        for end in 0..=text.len() {
            let text = &text[..end];
            marks(w, "a/A.kt", text);
            for overriding in [false, true] {
                if let Ok(offer) = offer(w, "a/A.kt", text, end, overriding) {
                    write(text, Syntax::Kotlin, &offer, &offer.choices.iter().collect::<Vec<_>>());
                }
            }
        }
    });
}

/// The marks on real projects that compile, where each is a false alarm:
/// LIGHTDROID_PROJECTS holds their folders, with `:` between, each indexed
/// into `.lightdroid/index.db`.
#[test]
#[ignore = "needs indexed projects"]
fn no_false_alarms_on_real_projects() {
    for root in std::env::var("LIGHTDROID_PROJECTS").unwrap().split(':') {
        let root = Path::new(root).canonicalize().unwrap();
        let db = root.join(".lightdroid/index.db");
        let files: Vec<PathBuf> = ignore::WalkBuilder::new(&root)
            .build()
            .flatten()
            .map(|e| e.into_path())
            .filter(|p| p.extension().is_some_and(|e| e == "kt" || e == "java"))
            .collect();
        let threads = 8;
        let start = std::time::Instant::now();
        let parts: Vec<_> = std::thread::scope(|s| {
            let run = |n: usize| {
                let (files, root, db) = (&files, &root, &db);
                s.spawn(move || {
                    let index = Index::open(db).unwrap();
                    let open = HashMap::new();
                    let (mut found, mut judged, mut slowest) = (Vec::new(), 0, std::time::Duration::ZERO);
                    for path in files.iter().skip(n).step_by(threads) {
                        let Ok(text) = std::fs::read_to_string(path) else { continue };
                        let rel = path.strip_prefix(root).unwrap().to_string_lossy().to_string();
                        let mut world = World::new(root, &index, &open);
                        let at = std::time::Instant::now();
                        for mark in marks(&mut world, &rel, &text) {
                            let line = text[..mark.range.start].matches('\n').count() + 1;
                            found.push(format!("{rel}:{line} {} {}", &text[mark.range], mark.message));
                        }
                        slowest = slowest.max(at.elapsed());
                        if let Some(file) = world.parse(&rel, &text) {
                            for at in 0..file.types.types.len() {
                                let place = Place { file: file.clone(), at };
                                let whole = must_be_whole(place.decl());
                                judged += (whole && world.family(&place, file.types.lang).sure()) as usize;
                            }
                        }
                    }
                    (found, judged, slowest)
                })
            };
            let handles: Vec<_> = (0..threads).map(run).collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let judged: usize = parts.iter().map(|p| p.1).sum();
        let slowest = parts.iter().map(|p| p.2).max().unwrap();
        let mut found: Vec<String> = parts.into_iter().flat_map(|p| p.0).collect();
        found.sort();
        println!(
            "== {}: {} files, {judged} classes judged, {} marks, slowest file {slowest:?}, all in {:?}",
            root.display(),
            files.len(),
            found.len(),
            start.elapsed()
        );
        found.iter().for_each(|f| println!("{f}"));
    }
}

/// What would be written for the classes of real projects, against what
/// their authors wrote.
#[test]
#[ignore = "needs indexed projects"]
fn real_overrides_are_as_they_would_be_written() {
    for root in std::env::var("LIGHTDROID_PROJECTS").unwrap().split(':') {
        let root = Path::new(root).canonicalize().unwrap();
        let db = root.join(".lightdroid/index.db");
        let walk = ignore::WalkBuilder::new(&root).build().flatten().map(|e| e.into_path());
        let files: Vec<PathBuf> = walk.filter(|p| p.extension().is_some_and(|e| e == "kt" || e == "java")).collect();
        let threads = 8;
        let parts: Vec<_> = std::thread::scope(|s| {
            let run = |n: usize| {
                let (files, root, db) = (&files, &root, &db);
                s.spawn(move || {
                    let index = Index::open(db).unwrap();
                    let open = HashMap::new();
                    let (mut classes, mut caught, mut same, mut other) = (0, 0, 0, Vec::new());
                    for path in files.iter().skip(n).step_by(threads) {
                        let Ok(text) = std::fs::read_to_string(path) else { continue };
                        let rel = path.strip_prefix(root).unwrap().to_string_lossy().to_string();
                        let mut world = World::new(root, &index, &open);
                        let Some(file) = world.parse(&rel, &text) else { continue };
                        for at in 0..file.types.types.len() {
                            let place = Place { file: file.clone(), at };
                            let own = place.decl().clone();
                            let family = world.family(&place, file.types.lang);
                            if !must_be_whole(&own) || !family.sure() {
                                continue;
                            }
                            let empty = TypeDecl { members: Vec::new(), ..own.clone() };
                            let wanted: Vec<Inherited> = missing(&empty, &family, true).into_iter().cloned().collect();
                            classes += !wanted.is_empty() as usize;
                            caught += !missing(&empty, &family, false).is_empty() as usize;
                            for one in wanted {
                                let Some(mine) = own.members.iter().find(|m| stands_in(m, &one, true)) else {
                                    continue;
                                };
                                let nulls = |m: &Member| {
                                    let mut all: Vec<String> = shape(m);
                                    all.push(
                                        m.ty.clone().unwrap_or_default().replace("Unit", "").replace(['?', ' '], ""),
                                    );
                                    all
                                };
                                if nulls(mine) == nulls(&one.member) || (mine.is_expression && mine.ty.is_none()) {
                                    same += 1;
                                } else if mine.ty.is_some() || mine.kind == MemberKind::Fun {
                                    other.push(format!(
                                        "{rel} {}: {:?} / {:?}",
                                        own.name,
                                        nulls(mine),
                                        nulls(&one.member)
                                    ));
                                }
                            }
                        }
                    }
                    (classes, caught, same, other)
                })
            };
            let handles: Vec<_> = (0..threads).map(run).collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        type Part = (usize, usize, usize, Vec<String>);
        let sum = |f: fn(&Part) -> usize| parts.iter().map(f).sum::<usize>();
        println!(
            "== {}: {} classes with something to implement, {} marked when emptied; {} members alike, {} not",
            root.display(),
            sum(|p| p.0),
            sum(|p| p.1),
            sum(|p| p.2),
            sum(|p| p.3.len())
        );
        parts.iter().flat_map(|p| &p.3).for_each(|line| println!("~ {line}"));
    }
}

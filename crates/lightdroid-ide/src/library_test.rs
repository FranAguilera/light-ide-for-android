use super::*;
use crate::complete::starts;
use crate::fuzz::Rng;
use std::collections::HashSet;

const SMALL: &str = "# a comment
#library\tkotlin\tKotlin 2.5.0\thttps://example.invalid/kotlin.jar
#library\tcoroutines\tcoroutines 1.11.0\thttps://example.invalid/coroutines.jar
Flow\tinterface\tkotlinx.coroutines.flow\t\tcoroutines
MutableStateFlow\tfun\tkotlinx.coroutines.flow\t\tcoroutines
MutableStateFlow\tinterface\tkotlinx.coroutines.flow\t\tcoroutines
flowOf\tfun\tkotlinx.coroutines.flow\t\tcoroutines
listOf\tfun\tkotlin.collections\t\tkotlin
lastIndex\tproperty\tkotlin.collections\tList<T>\tkotlin
Unknown\tclass\tsomewhere\t\tnot-a-library
too\tfew\tparts
";

fn names(found: Vec<&Name>) -> Vec<String> {
    found.iter().map(|n| format!("{} {}", n.name, n.kind)).collect()
}

#[test]
fn the_list_reads_names_and_their_library() {
    let pack = Pack::parse(SMALL);
    // "flowOf" too: the first letter matches in either case.
    let flow = pack.starting("Flow");
    assert_eq!(names(flow.clone()), ["Flow interface", "flowOf fun"]);
    assert_eq!(flow[0].library, "coroutines 1.11.0");
    assert_eq!(flow[0].package, "kotlinx.coroutines.flow");
    let last = pack.starting("lastIndex");
    assert_eq!((last[0].receiver, last[0].library), ("List<T>", "Kotlin 2.5.0"));
    // A line of an unknown library, or with parts missing, is left out.
    assert!(pack.starting("Unknown").is_empty());
    assert!(pack.starting("too").is_empty());
}

#[test]
fn a_prefix_matches_its_first_letter_in_either_case() {
    let pack = Pack::parse(SMALL);
    assert_eq!(names(pack.starting("flow")), ["Flow interface", "flowOf fun"]);
    assert_eq!(names(pack.starting("Mut")), ["MutableStateFlow fun", "MutableStateFlow interface"]);
    assert_eq!(names(pack.starting("mUT")), Vec::<String>::new());
    assert!(pack.starting("").is_empty());
    assert!(pack.starting("\u{e9}").is_empty());
}

#[test]
fn the_built_in_list_has_the_names_kotlin_code_uses() {
    let pack = pack();
    let find = |name: &str, package: &str| {
        pack.starting(name).into_iter().find(|n| n.name == name && n.package == package).copied()
    };
    let flow = find("StateFlow", "kotlinx.coroutines.flow").expect("StateFlow");
    assert_eq!((flow.kind, pack.label(&flow).as_str()), ("interface", "coroutines 1.11.0"));
    let launch = find("launch", "kotlinx.coroutines").expect("launch");
    assert_eq!(launch.receiver, "CoroutineScope");
    assert!(find("withContext", "kotlinx.coroutines").is_some_and(|n| n.receiver.is_empty()));
    assert!(find("listOf", "kotlin.collections").is_some_and(|n| pack.label(&n) == "Kotlin 2.5.0"));
    assert!(find("Dispatchers", "kotlinx.coroutines").is_some());
    let compose = [
        ("remember", "androidx.compose.runtime"),
        ("LaunchedEffect", "androidx.compose.runtime"),
        ("Modifier", "androidx.compose.ui"),
        ("Color", "androidx.compose.ui.graphics"),
        ("Column", "androidx.compose.foundation.layout"),
        ("LazyColumn", "androidx.compose.foundation.lazy"),
        ("Text", "androidx.compose.material3"),
        ("AnimatedVisibility", "androidx.compose.animation"),
        ("setContent", "androidx.activity.compose"),
        ("ContextCompat", "androidx.core.content"),
    ];
    for (name, package) in compose {
        assert!(find(name, package).is_some(), "{name}");
    }
    assert_eq!(find("padding", "androidx.compose.foundation.layout").map(|n| n.receiver), Some("Modifier"));
    let scope = find("viewModelScope", "androidx.lifecycle").map(|n| pack.label(&n));
    assert_eq!(scope.as_deref(), Some("lifecycle 2.11.1"));
    // Only what code outside the library can use.
    assert!(pack.starting("StateFlowImpl").is_empty());
    let all = pack.starting("a").into_iter().chain(pack.starting("S")).chain(pack.starting("m"));
    for n in all {
        assert!(!n.package.split('.').any(|p| p == "internal"), "{n:?}");
        assert!(n.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'), "{n:?}");
    }
}

#[test]
fn every_line_of_the_built_in_lists_is_read() {
    let lines: Vec<&str> =
        BUILT_IN.iter().flat_map(|t| t.lines()).filter(|l| !l.starts_with('#') && !l.is_empty()).collect();
    assert!(lines.iter().all(|l| l.split('\t').count() == 8), "eight parts to a line");
    let top = lines.iter().filter(|l| l.split('\t').nth(5) == Some("")).count();
    // A pack of its own: the names of every version, whichever is offered.
    let pack = Pack::parse_all(&BUILT_IN);
    assert_eq!(pack.names.len(), top);
    assert!(top > 3000, "{top}");
    let members: usize = pack.members.values().map(Vec::len).sum();
    assert_eq!(members, lines.len() - top);
    assert!(members > 5000, "{members}");
    assert!(pack.names.iter().chain(pack.members.values().flatten()).all(|n| n.versions != 0), "a version each");
    let families: Vec<&str> = pack.families().iter().map(|f| f.id).collect();
    assert_eq!(families, ["kotlin", "coroutines", "compose", "material3", "lifecycle", "activity", "core", "android"]);
    for f in pack.families() {
        assert!(f.versions.len() >= 3, "{}", f.id);
        assert!(f.versions.windows(2).all(|w| version_key(w[0]) < version_key(w[1])), "{}: oldest first", f.id);
    }
}

const VERSIONED: &str = "#family\tcoroutines\tcoroutines\t1.7.3 1.9.0 1.11.0
#library\tcoroutines\tcoroutines
#bom\t2024.09.00\t1.7.0\t1.3.0
#bom\t2023.10.01\t1.5.4\t1.1.2
Flow\tinterface\tkotlinx.coroutines.flow\t\tcoroutines\t\t\t
oldOnly\tfun\tkotlinx.coroutines\t\tcoroutines\t\t\t-1.7.3
newSince\tfun\tkotlinx.coroutines\t\tcoroutines\t\t\t1.9.0+
middle\tfun\tkotlinx.coroutines\t\tcoroutines\t\t\t1.9.0
gap\tfun\tkotlinx.coroutines\t\tcoroutines\t\t\t1.7.3,1.11.0
span\tfun\tkotlinx.coroutines\t\tcoroutines\t\t\t1.7.3-1.9.0
value\tproperty\tkotlinx.coroutines.flow\t\tcoroutines\tFlow\t\t1.11.0+
";

#[test]
fn a_version_offers_the_names_it_has() {
    let pack = Pack::parse(VERSIONED);
    let top = |pack: &Pack| {
        let mut all: Vec<&str> = ('a'..='z').flat_map(|c| pack.starting(&c.to_string())).map(|n| n.name).collect();
        all.sort();
        all
    };
    let members = |pack: &Pack| pack.on_type("Flow").into_iter().map(|(n, _)| n.name).collect::<Vec<_>>();
    // The newest, until one is chosen.
    assert_eq!(top(&pack), ["Flow", "gap", "newSince"]);
    assert_eq!(members(&pack), ["value"]);
    assert_eq!(pack.label(pack.named("Flow").next().unwrap()), "coroutines 1.11.0");
    // A version between two in the list counts as the older one.
    pack.choose("coroutines", Some("1.8.1"));
    assert_eq!(top(&pack), ["Flow", "gap", "oldOnly", "span"]);
    assert!(members(&pack).is_empty());
    assert_eq!(pack.label(pack.named("Flow").next().unwrap()), "coroutines 1.7.3");
    pack.choose("coroutines", Some("1.10.2"));
    assert_eq!(top(&pack), ["Flow", "middle", "newSince", "span"]);
    // Older than all: the oldest. Newer than all: the newest.
    pack.choose("coroutines", Some("1.0"));
    assert_eq!(pack.families()[0].chosen(), "1.7.3");
    pack.choose("coroutines", Some("2.0.0"));
    assert_eq!(pack.families()[0].chosen(), "1.11.0");
    pack.choose("coroutines", Some("1.7.3"));
    pack.choose("coroutines", None);
    assert_eq!(pack.families()[0].chosen(), "1.11.0");
    // A family the pack lacks changes nothing.
    pack.choose("nothing", Some("1.0"));
}

#[test]
fn an_older_version_lacks_what_came_later() {
    let pack = Pack::parse_all(&BUILT_IN);
    let has = |name: &str| pack.named(name).next().is_some();
    assert!(has("SharedTransitionLayout"), "Compose 1.7");
    pack.choose("compose", Some("1.6.8"));
    assert!(!has("SharedTransitionLayout"));
    assert!(has("LazyColumn") && has("remember"));
    let label = pack.label(pack.named("remember").next().unwrap());
    assert_eq!(label, "Compose runtime 1.5.4");
}

#[test]
fn the_android_sdk_has_its_classes_members_and_java() {
    let pack = Pack::parse_all(&BUILT_IN);
    let names = |ty: &str| pack.on_type(ty).into_iter().map(|(n, _)| n.name).collect::<HashSet<_>>();
    let system = pack.named("System").find(|n| n.package == "java.lang").expect("System");
    assert_eq!(pack.label(system), "Android API 37");
    assert!(names("System").is_superset(&HashSet::from(["out", "err", "currentTimeMillis", "nanoTime"])));
    assert!(names("PrintStream").contains("println"));
    assert!(names("VERSION").contains("SDK_INT"));
    assert!(names("Build").contains("VERSION"));
    assert!(names("permission").contains("CAMERA"));
    // Kotlin reads getPackageName() as packageName too.
    assert!(names("Context").is_superset(&HashSet::from(["getPackageName", "packageName", "getSystemService"])));
    assert!(names("Activity").contains("packageName"), "through its supertypes");
    // Java's String and List are Kotlin's own; java.lang needs no import.
    assert!(pack.named("String").all(|n| n.package != "java.lang"));
    assert!(pack.named("List").all(|n| n.package != "java.util"));
    assert!(imported_by_default("java.lang"));
    assert!(!names("R").is_empty() && pack.on_type("attr").iter().all(|(n, _)| n.package != "android"));
    // An API level older than a name's lacks it.
    let has = |ty: &str, name: &str| pack.on_type(ty).iter().any(|(n, _)| n.name == name);
    assert!(has("Context", "getColor"));
    pack.choose("android", Some("22"));
    assert!(!has("Context", "getColor"), "added in API 23");
    assert!(has("Context", "getString"));
}

#[test]
fn a_name_newer_than_the_min_sdk_says_so() {
    let pack = Pack::parse_all(&BUILT_IN);
    let on = |ty: &str, name: &str| *pack.on_type(ty).iter().find(|(n, _)| n.name == name).unwrap().0;
    let (color, string) = (on("Context", "getColor"), on("Context", "getString"));
    // No minSdk known: nothing said.
    assert_eq!(pack.newer_than_floor(&color), None);
    assert_eq!(pack.note(&color), "Android API 37");
    pack.set_floor("android", Some("21"));
    assert_eq!(pack.newer_than_floor(&color), Some("23"));
    assert_eq!(pack.note(&color), "Android API 37 · API 23+");
    assert!(pack.describe(&color).contains("It needs API 23, newer than the project's minSdk"));
    // There since before the oldest level listed: older than any minSdk.
    assert_eq!(pack.newer_than_floor(&string), None);
    pack.set_floor("android", Some("23"));
    assert_eq!(pack.newer_than_floor(&color), None, "API 23 with a minSdk of 23");
    // The other families have no minSdk.
    let launch = pack.named("launch").next().unwrap();
    assert_eq!(pack.newer_than_floor(launch), None);
    pack.set_floor("android", None);
    assert_eq!(pack.newer_than_floor(&color), None);
}

#[test]
fn none_offers_no_names_of_that_library() {
    let pack = Pack::parse_all(&BUILT_IN);
    assert!(pack.named("launch").next().is_some());
    pack.choose("coroutines", Some(NONE));
    assert!(pack.named("launch").next().is_none());
    assert!(pack.on_type("Flow").iter().all(|(n, _)| n.name != "collect"), "only Kotlin's own Any members");
    assert!(pack.named("System").next().is_some(), "the others stay");
    pack.choose("coroutines", None);
    assert!(pack.named("launch").next().is_some());
}

#[test]
fn a_compose_bom_names_compose_and_material_versions() {
    let pack = Pack::parse(VERSIONED);
    assert_eq!(pack.bom("2024.09.00"), Some(("1.7.0", "1.3.0")));
    assert_eq!(pack.bom("2024.06.00"), Some(("1.5.4", "1.1.2")), "the newest BOM not newer");
    assert_eq!(pack.bom("2026.01.01"), Some(("1.7.0", "1.3.0")));
    assert_eq!(pack.bom("2023.01.00"), None);
    assert!(Pack::parse_all(&BUILT_IN).bom("2024.09.00").is_some_and(|(compose, _)| compose.starts_with("1.7.")));
}

#[test]
fn versions_are_ordered_by_their_numbers() {
    let mut list = ["1.10.2", "1.9.0", "1.11.0", "2.0.21", "1.9.25", "1.7.3-native"];
    list.sort_by_key(|v| version_key(v));
    assert_eq!(list, ["1.7.3-native", "1.9.0", "1.9.25", "1.10.2", "1.11.0", "2.0.21"]);
    assert_eq!(versions_in("", &["1"]), ALL);
    assert_eq!(versions_in("2+", &["1", "2", "3"]), 0b110);
    assert_eq!(versions_in("-2", &["1", "2", "3"]), 0b011);
    assert_eq!(versions_in("2-3", &["1", "2", "3"]), 0b110);
    assert_eq!(versions_in("1,3", &["1", "2", "3"]), 0b101);
    assert_eq!(versions_in("9+", &["1", "2", "3"]), 0, "a version not in the list");
}

const TYPES: &str = "#library\tcoroutines\tcoroutines 1.11.0\tx
#library\tkotlin\tKotlin 2.5.0\tx
Flow\tinterface\tkotlinx.coroutines.flow\t\tcoroutines\t\t
SharedFlow\tinterface\tkotlinx.coroutines.flow\t\tcoroutines\t\tFlow
StateFlow\tinterface\tkotlinx.coroutines.flow\t\tcoroutines\t\tSharedFlow
MutableStateFlow\tinterface\tkotlinx.coroutines.flow\t\tcoroutines\t\tStateFlow MutableSharedFlow
MutableSharedFlow\tinterface\tkotlinx.coroutines.flow\t\tcoroutines\t\tSharedFlow
MutableStateFlow\tfun\tkotlinx.coroutines.flow\t\tcoroutines\t\tMutableStateFlow
value\tproperty\tkotlinx.coroutines.flow\t\tcoroutines\tStateFlow\t
collect\tfun\tkotlinx.coroutines.flow\t\tcoroutines\tFlow\t
tryEmit\tfun\tkotlinx.coroutines.flow\t\tcoroutines\tMutableSharedFlow\tBoolean
update\tfun\tkotlinx.coroutines.flow\tMutableStateFlow<T>\tcoroutines\t\t
let\tfun\tkotlin\tT\tkotlin\t\t
first\tfun\tkotlin.collections\tList<T>\tkotlin\t\tT
first\tfun\tkotlin.collections\tIterable<T>\tkotlin\t\tT
";

#[test]
fn a_type_has_its_members_those_of_its_supertypes_and_extensions() {
    let pack = Pack::parse(TYPES);
    let family: Vec<(&str, usize)> = pack.family("MutableStateFlow");
    assert_eq!(
        family,
        [
            ("MutableStateFlow", 0),
            ("StateFlow", 1),
            ("MutableSharedFlow", 1),
            ("SharedFlow", 2),
            ("Flow", 3),
            ("Any", 4)
        ]
    );
    let on: Vec<(&str, usize)> = pack.on_type("MutableStateFlow").iter().map(|(n, far)| (n.name, *far)).collect();
    assert_eq!(on, [("update", 0), ("value", 1), ("tryEmit", 1), ("collect", 3), ("let", 4)]);
    // Members are not offered where a name starts.
    assert!(pack.starting("val").is_empty() && pack.starting("tryE").is_empty());
    assert!(pack.knows("Flow") && pack.knows("MutableStateFlow") && !pack.knows("Unknown") && !pack.knows("Any"));
}

#[test]
fn a_function_returns_a_type_when_every_one_by_its_name_agrees() {
    let pack = Pack::parse(TYPES);
    assert_eq!(pack.returns("MutableStateFlow"), Some("MutableStateFlow"));
    // An extension is not called on its own, and `collect` says no type.
    assert_eq!(pack.returns("first"), None);
    assert_eq!(pack.returns("collect"), None);
    assert_eq!(pack.returns("nothing"), None);
}

#[test]
fn a_name_reads_as_what_it_is() {
    let pack = Pack::parse(TYPES);
    let flow = pack.named("Flow").next().unwrap();
    assert_eq!(pack.describe(flow), "an interface in kotlinx.coroutines.flow, from coroutines 1.11.0");
    let first = pack.on_type("List").into_iter().find(|(n, _)| n.name == "first").unwrap().0;
    assert_eq!(pack.describe(first), "a function on List<T> in kotlin.collections, from Kotlin 2.5.0");
    let value = pack.on_type("StateFlow").into_iter().find(|(n, _)| n.name == "value").unwrap().0;
    assert_eq!(pack.describe(value), "a property of StateFlow in kotlinx.coroutines.flow, from coroutines 1.11.0");
    assert_eq!(simple("kotlinx.coroutines.flow.StateFlow<List<Int>>?"), "StateFlow");
}

#[test]
fn the_built_in_types_have_their_members() {
    let pack = pack();
    let names = |ty: &str| pack.on_type(ty).into_iter().map(|(n, _)| n.name).collect::<HashSet<_>>();
    let flow = names("MutableStateFlow");
    for want in ["value", "compareAndSet", "emit", "tryEmit", "update", "asStateFlow", "collect", "map", "let"] {
        assert!(flow.contains(want), "MutableStateFlow.{want}");
    }
    assert!(names("Dispatchers").is_superset(&HashSet::from(["IO", "Main", "Default"])));
    assert!(names("Color").contains("Red"), "a companion's members are its class's");
    assert!(names("Int").contains("dp"));
    assert!(names("Modifier").is_superset(&HashSet::from(["padding", "fillMaxSize", "then"])));
    assert!(names("List").is_superset(&HashSet::from(["size", "get", "filter", "map", "first"])));
    assert_eq!(pack.returns("listOf"), Some("List"));
    assert_eq!(pack.returns("mutableStateOf"), Some("MutableState"));
}

#[test]
fn a_prefix_finds_what_reading_every_name_finds() {
    let pack = pack();
    let every: Vec<&Name> = ('A'..='Z').flat_map(|c| pack.starting(&c.to_string())).collect();
    let mut rng = Rng::new(7);
    for _ in 0..300 {
        let from = rng.pick(&every).name;
        let cut = rng.below(from.len()) + 1;
        let mut prefix = from[..cut].to_string();
        if rng.one_in(2) {
            prefix = prefix.to_lowercase();
        }
        let mut want: Vec<&Name> = every.iter().copied().filter(|n| starts(n.name, &prefix)).collect();
        let mut got = pack.starting(&prefix);
        want.sort_by_key(|n| (n.name, n.package, n.kind, n.receiver));
        got.sort_by_key(|n| (n.name, n.package, n.kind, n.receiver));
        assert_eq!(got, want, "{prefix}");
    }
}

#[test]
fn some_packages_need_no_import() {
    assert!(imported_by_default("kotlin.collections"));
    assert!(imported_by_default("kotlin"));
    assert!(!imported_by_default("kotlinx.coroutines"));
    assert!(!imported_by_default("kotlin.coroutines"));
}

#[test]
fn extensions_of_a_scope_or_a_view_model_are_called_without_a_dot() {
    assert!(called_without_dot("CoroutineScope"));
    assert!(called_without_dot("LazyListScope"));
    assert!(called_without_dot("ViewModel"));
    assert!(called_without_dot("AnimatedContentScope<S>"));
    assert!(!called_without_dot("Modifier"));
    assert!(!called_without_dot("Flow<T>"));
    assert!(!called_without_dot("T"));
    assert!(!called_without_dot(""));
}

use super::*;
use crate::extract::ANONYMOUS;
use crate::fuzz::Rng;
use crate::index::testing::*;

fn indexed(name: &str) -> (Project, Index) {
    let p = Project::sample(name);
    p.index();
    let idx = p.open();
    (p, idx)
}

fn names(hits: &[SymbolHit]) -> Vec<String> {
    hits.iter().map(SymbolHit::qualified).collect()
}

/// `path:line:col kind` of each hit, with only the file's name.
fn places(hits: &[RefHit]) -> Vec<String> {
    hits.iter()
        .map(|h| format!("{}:{}:{} {}", h.path.rsplit('/').next().unwrap(), h.line, h.col, h.kind.label()))
        .collect()
}

#[test]
fn module_names_are_normalised() {
    assert_eq!(normalize_module(":core:network"), ":core:network");
    assert_eq!(normalize_module("core:network"), ":core:network");
    assert_eq!(normalize_module("core/network"), ":core:network");
    assert_eq!(normalize_module("  :core:network:  "), ":core:network");
    assert_eq!(normalize_module("core/network/"), ":core:network");
    assert_eq!(normalize_module("app"), ":app");
    assert_eq!(normalize_module(":"), ":");
    assert_eq!(normalize_module(""), ":");
}

#[test]
fn glob_becomes_a_like_pattern_with_everything_else_literal() {
    assert_eq!(like_pattern("Foo"), "Foo");
    assert_eq!(like_pattern("*Repo*"), "%Repo%");
    assert_eq!(like_pattern("a_b"), "a\\_b");
    assert_eq!(like_pattern("100%"), "100\\%");
    assert_eq!(like_pattern("a\\b"), "a\\\\b");
    assert_eq!(like_pattern(""), "");
    assert_eq!(like_pattern("ñ*é"), "ñ%é");
}

#[test]
fn opening_what_is_not_an_index_is_an_error() {
    let p = Project::new("open");
    let err = Index::open(&p.db()).err().unwrap();
    assert!(format!("{err:#}").contains("no index at"), "{err:#}");
    // A database with no root recorded.
    std::fs::create_dir_all(p.db().parent().unwrap()).unwrap();
    Connection::open(p.db()).unwrap().execute_batch("CREATE TABLE meta(key TEXT, value TEXT)").unwrap();
    let err = Index::open(&p.db()).err().unwrap();
    assert!(format!("{err:#}").contains("incomplete"), "{err:#}");
    // Not a database.
    std::fs::write(p.path("junk.db"), b"junk junk junk junk junk").unwrap();
    assert!(Index::open(&p.path("junk.db")).is_err());
}

#[test]
fn opening_reads_and_never_writes() {
    let (p, idx) = indexed("readonly");
    assert_eq!(idx.root, p.root);
    assert!(idx.conn.execute("DELETE FROM files", []).is_err());
    assert_eq!(idx.stats().unwrap().files, 6);
}

#[test]
fn go_to_declaration_by_exact_name() {
    let (_p, idx) = indexed("defs");
    let hits = idx.defs("PaymentRepository", None, None, 10).unwrap();
    assert_eq!(hits.len(), 1);
    let h = &hits[0];
    assert_eq!((h.path.as_str(), h.line, h.col), (REPOSITORY, 6, 11));
    assert_eq!(
        (h.kind.as_str(), h.module.as_str(), h.package.as_str()),
        ("interface", ":feature:pay-api", "com.example.pay")
    );
    assert_eq!((h.container.as_str(), h.signature.as_str()), ("", "interface PaymentRepository {"));
    assert_eq!(h.qualified(), "PaymentRepository");

    // A Java declaration, and a member.
    let money = idx.defs("Money", None, None, 10).unwrap();
    assert_eq!(money.len(), 1);
    assert_eq!((money[0].path.as_str(), money[0].line, money[0].col, money[0].kind.as_str()), (MONEY, 3, 14, "class"));
    let cents = idx.defs("cents", None, None, 10).unwrap();
    assert_eq!((cents[0].qualified().as_str(), cents[0].line, cents[0].col), ("Money.cents", 4, 23));

    // Every declaration of a name, in path then line order. Names are
    // matched as text: nothing says which `pay` is meant.
    let pay = idx.defs("pay", None, None, 10).unwrap();
    assert_eq!(names(&pay), ["PaymentRepository.pay", "LegacyRepository.pay", "RealPaymentRepository.pay"]);
    assert_eq!(
        pay.iter().map(|h| (h.path.as_str(), h.line, h.col)).collect::<Vec<_>>(),
        [(REPOSITORY, 7, 9), (LEGACY, 8, 22), (REAL, 8, 18)]
    );

    // Exact means exact.
    for miss in ["money", "Mone", "Moneyy", "", " Money", "Money ", "com.example.model.Money"] {
        assert!(idx.defs(miss, None, None, 10).unwrap().is_empty(), "{miss:?}");
    }
}

#[test]
fn declarations_narrowed_by_owner_kind_and_module() {
    let (_p, idx) = indexed("narrow");
    assert_eq!(names(&idx.defs("PaymentRepository.pay", None, None, 10).unwrap()), ["PaymentRepository.pay"]);
    assert_eq!(names(&idx.defs("Ok", None, None, 10).unwrap()), ["PayResult.Ok"]);
    // The owner may be the end of a longer chain of enclosing types.
    assert_eq!(names(&idx.defs("Ok.payment", None, None, 10).unwrap()), ["PayResult.Ok.payment"]);
    assert_eq!(names(&idx.defs("PayResult.Ok.payment", None, None, 10).unwrap()), ["PayResult.Ok.payment"]);
    assert!(idx.defs("PayResult.payment", None, None, 10).unwrap().is_empty());
    assert!(idx.defs("Result.Ok", None, None, 10).unwrap().is_empty());
    assert!(idx.defs("Main.pay", None, None, 10).unwrap().is_empty());
    // A dot at either end is part of the name, which then matches nothing.
    assert!(idx.defs(".pay", None, None, 10).unwrap().is_empty());
    assert!(idx.defs("pay.", None, None, 10).unwrap().is_empty());

    assert_eq!(names(&idx.defs("pay", Some("fun"), None, 10).unwrap()).len(), 3);
    assert!(idx.defs("pay", Some("class"), None, 10).unwrap().is_empty());
    assert_eq!(names(&idx.defs("*", Some("interface"), None, 10).unwrap()), ["PayResult", "PaymentRepository"]);
    assert_eq!(names(&idx.defs("*", Some("object"), None, 10).unwrap()), ["PayResult.Declined"]);

    assert_eq!(
        names(&idx.defs("pay", None, Some(":feature:pay-impl"), 10).unwrap()),
        ["LegacyRepository.pay", "RealPaymentRepository.pay"]
    );
    // A module stands for its submodules too, and can be given loosely.
    assert_eq!(idx.defs("pay", None, Some("feature"), 10).unwrap().len(), 3);
    assert_eq!(idx.defs("pay", None, Some("pay-api"), 10).unwrap().len(), 1);
    assert_eq!(idx.defs("pay", None, Some("feature/pay-api"), 10).unwrap().len(), 1);
    assert!(idx.defs("pay", None, Some(":core:model"), 10).unwrap().is_empty());
    assert!(idx.defs("pay", None, Some(":nowhere"), 10).is_err());
    assert_eq!(names(&idx.defs("*.pay", Some("fun"), Some(":app"), 10).unwrap()), Vec::<String>::new());
    assert_eq!(names(&idx.defs("Money.*", Some("fun"), Some("core"), 10).unwrap()), ["Money.plus"]);
}

#[test]
fn declarations_by_wildcard() {
    let (_p, idx) = indexed("wild");
    assert_eq!(names(&idx.defs("Real*", None, None, 10).unwrap()), ["RealPaymentRepository"]);
    assert_eq!(
        names(&idx.defs("*Repository", None, None, 10).unwrap()),
        ["PaymentRepository", "BaseRepository", "LegacyRepository", "RealPaymentRepository", "CachingRepository"]
    );
    assert_eq!(names(&idx.defs("Pay*R*", None, None, 10).unwrap()), ["PayResult", "PaymentRepository"]);
    // Letters match whatever their case, as the fallback for a name that
    // is not found relies on.
    assert_eq!(names(&idx.defs("Pay*t", None, None, 10).unwrap()), ["Payment", "PayResult", "PayResult.Ok.payment"]);
    assert_eq!(names(&idx.defs("*money*", None, None, 10).unwrap()), ["Money"]);
    assert_eq!(idx.defs("*REPOSITORY", None, None, 10).unwrap().len(), 5);
    assert_eq!(idx.defs("*", None, None, 1000).unwrap().len(), 22);
    assert!(idx.defs("*Nothing*", None, None, 10).unwrap().is_empty());
    // Only `*` is special.
    for literal in ["Mone_", "%", "M%", "_____", "Money?", "[M]oney"] {
        assert!(idx.defs(literal, None, None, 10).unwrap().is_empty(), "{literal:?}");
        assert!(idx.defs(&format!("{literal}*"), None, None, 10).unwrap().is_empty(), "{literal:?}*");
    }
    assert_eq!(names(&idx.defs("PayResult.*", None, None, 10).unwrap()), ["PayResult.Ok", "PayResult.Declined"]);
    assert_eq!(names(&idx.defs("PaymentRepository.p*", None, None, 10).unwrap()), ["PaymentRepository.pay"]);
}

#[test]
fn declarations_stop_at_the_limit() {
    let (_p, idx) = indexed("limit");
    assert_eq!(idx.defs("pay", None, None, 2).unwrap().len(), 2);
    assert_eq!(idx.defs("pay", None, None, 1).unwrap().len(), 1);
    assert_eq!(idx.defs("pay", Some("fun"), None, 2).unwrap().len(), 2);
    assert_eq!(idx.defs("*", None, None, 5).unwrap().len(), 5);
    assert_eq!(idx.defs("*", Some("class"), None, 3).unwrap().len(), 3);
    assert_eq!(idx.defs("*", None, None, 0).unwrap().len(), 0);
    assert_eq!(idx.defs("pay", None, None, 0).unwrap().len(), 0);
}

#[test]
fn names_with_quotes_and_sql_in_them_are_only_names() {
    let (_p, idx) = indexed("quotes");
    for name in ["'", "\"", "x' OR '1'='1", "'; DROP TABLE symbols; --", "\\", "a\0b", "%' ESCAPE '"] {
        assert!(idx.defs(name, None, None, 10).unwrap().is_empty(), "{name:?}");
        assert!(idx.defs(name, Some(name), None, 10).unwrap().is_empty(), "{name:?}");
        assert!(idx.impls(name, None).unwrap().is_empty(), "{name:?}");
        assert!(idx.supers(name).unwrap().is_empty(), "{name:?}");
        assert_eq!(idx.refs(name, None, None, 10).unwrap().1, 0, "{name:?}");
        assert!(idx.refs_near(name, &[name.to_string()], 10).unwrap().is_empty(), "{name:?}");
        assert_eq!(idx.family(name).unwrap(), [name], "{name:?}");
        assert!(idx.files(name, 10).unwrap().is_empty(), "{name:?}");
        assert!(idx.outline(name).unwrap().is_empty(), "{name:?}");
        assert!(idx.modules(Some(name)).unwrap().is_empty(), "{name:?}");
        assert!(idx.resolve_module(name).is_err(), "{name:?}");
    }
    assert_eq!(idx.stats().unwrap().symbols, 22);
}

#[test]
fn find_implementations() {
    let (_p, idx) = indexed("impls");
    let hits = idx.impls("PaymentRepository", None).unwrap();
    assert_eq!(names(&hits), ["BaseRepository", "CachingRepository"]);
    assert_eq!((hits[0].path.as_str(), hits[0].line, hits[0].col), (REPOSITORY, 10, 16));
    assert_eq!((hits[1].path.as_str(), hits[1].line, hits[1].col), (REAL, 13, 7));
    // Kotlin extending Kotlin, Java extending Kotlin, nested types.
    assert_eq!(names(&idx.impls("BaseRepository", None).unwrap()), ["RealPaymentRepository"]);
    assert_eq!(names(&idx.impls("RealPaymentRepository", None).unwrap()), ["LegacyRepository"]);
    assert_eq!(names(&idx.impls("PayResult", None).unwrap()), ["PayResult.Ok", "PayResult.Declined"]);
    // Direct subtypes only.
    assert!(!names(&hits).contains(&"RealPaymentRepository".to_string()));
    assert!(idx.impls("LegacyRepository", None).unwrap().is_empty());
    assert!(idx.impls("Unknown", None).unwrap().is_empty());
    assert!(idx.impls("paymentrepository", None).unwrap().is_empty());

    assert_eq!(names(&idx.impls("PaymentRepository", Some("pay-impl")).unwrap()), ["CachingRepository"]);
    assert_eq!(names(&idx.impls("PaymentRepository", Some(":feature")).unwrap()).len(), 2);
    assert!(idx.impls("PaymentRepository", Some(":app")).unwrap().is_empty());
    assert!(idx.impls("PaymentRepository", Some(":nowhere")).is_err());
}

#[test]
fn find_implementations_all_the_way_down() {
    let (_p, idx) = indexed("transitive");
    let tree = |name: &str, module: Option<&str>| -> Vec<(usize, String)> {
        idx.impls_transitive(name, module).unwrap().into_iter().map(|(d, h)| (d, h.name)).collect()
    };
    let s = |d: usize, n: &str| (d, n.to_string());
    assert_eq!(
        tree("PaymentRepository", None),
        [s(0, "BaseRepository"), s(1, "RealPaymentRepository"), s(2, "LegacyRepository"), s(0, "CachingRepository")]
    );
    assert_eq!(tree("BaseRepository", None), [s(0, "RealPaymentRepository"), s(1, "LegacyRepository")]);
    assert_eq!(tree("LegacyRepository", None), []);
    assert_eq!(tree("Unknown", None), []);
    // The module narrows what is shown, not what is walked through:
    // `BaseRepository` is elsewhere but its subtypes are still reached.
    assert_eq!(
        tree("PaymentRepository", Some(":feature:pay-impl")),
        [s(1, "RealPaymentRepository"), s(2, "LegacyRepository"), s(0, "CachingRepository")]
    );
    assert_eq!(tree("PaymentRepository", Some("pay-api")), [s(0, "BaseRepository")]);
    assert_eq!(tree("PaymentRepository", Some(":app")), []);
}

#[test]
fn supertype_cycles_and_anonymous_implementations_end() {
    let p = Project::new("cycle");
    p.write("A.kt", "class A : B()\nclass B : C()\nclass C : A()\nclass Self : Self()\n");
    p.write(
        "Use.kt",
        "val one = object : A() {}\nval two = object : Listener {}\nfun f() {\n    register(object : Listener {})\n}\n",
    );
    p.write("Deep.java", &(0..80).map(|i| format!("class D{} extends D{i} {{}}\n", i + 1)).collect::<String>());
    p.index();
    let idx = p.open();
    let tree = |name: &str| -> Vec<(usize, String)> {
        idx.impls_transitive(name, None).unwrap().into_iter().map(|(d, h)| (d, h.name)).collect()
    };
    // Round the circle once: each type is walked into only the first time.
    let around = tree("A");
    assert_eq!(
        around.iter().filter(|(_, n)| n != ANONYMOUS).cloned().collect::<Vec<_>>(),
        [(0, "C".to_string()), (1, "B".to_string()), (2, "A".to_string())]
    );
    assert_eq!(tree("Self"), [(0, "Self".to_string())]);
    // Anonymous objects are implementations, and nothing extends them.
    let listeners = idx.impls("Listener", None).unwrap();
    assert_eq!(listeners.len(), 2);
    assert!(listeners.iter().all(|h| h.name == ANONYMOUS && h.kind == "object" && h.path == "Use.kt"));
    assert_eq!(listeners.iter().map(|h| (h.line, h.col)).collect::<Vec<_>>(), [(2, 11), (4, 14)]);
    assert_eq!(around.iter().filter(|(_, n)| n == ANONYMOUS).count(), 1);
    assert!(idx.impls(ANONYMOUS, None).unwrap().is_empty());
    assert_eq!(idx.family("A").unwrap(), ["A", "B", "C"]);
    assert_eq!(idx.family("Listener").unwrap(), ["Listener"]);
    // A chain far deeper than any real one stops at a fixed depth.
    let deep = tree("D0");
    assert_eq!(deep.len(), 65);
    assert_eq!(deep.last().unwrap(), &(64, "D65".to_string()));
    assert!(deep.iter().enumerate().all(|(i, (depth, name))| *depth == i && name == &format!("D{}", i + 1)));
}

#[test]
fn supertypes_and_family() {
    let (_p, idx) = indexed("family");
    assert_eq!(idx.supers("RealPaymentRepository").unwrap(), ["BaseRepository"]);
    assert_eq!(idx.supers("CachingRepository").unwrap(), ["PaymentRepository"]);
    assert_eq!(idx.supers("Ok").unwrap(), ["PayResult"]);
    assert_eq!(idx.supers("PaymentRepository").unwrap(), Vec::<String>::new());
    assert_eq!(idx.supers("Unknown").unwrap(), Vec::<String>::new());

    // The name itself, then what is above it, then what is below it.
    assert_eq!(
        idx.family("RealPaymentRepository").unwrap(),
        ["RealPaymentRepository", "BaseRepository", "PaymentRepository", "LegacyRepository"]
    );
    assert_eq!(
        idx.family("PaymentRepository").unwrap(),
        ["PaymentRepository", "BaseRepository", "RealPaymentRepository", "LegacyRepository", "CachingRepository"]
    );
    assert_eq!(
        idx.family("LegacyRepository").unwrap(),
        ["LegacyRepository", "RealPaymentRepository", "BaseRepository", "PaymentRepository"]
    );
    assert_eq!(idx.family("Money").unwrap(), ["Money"]);
    assert_eq!(idx.family("Unknown").unwrap(), ["Unknown"]);
}

#[test]
fn same_name_in_two_places_is_one_name() {
    // No resolution: two unrelated types called `Util` cannot be told apart.
    let p = Project::new("twins");
    p.write("a/build.gradle", "");
    p.write("b/build.gradle", "");
    p.write("a/src/Util.kt", "package a\n\nobject Util : Helper {\n    fun go() {}\n}\n");
    p.write("b/src/Util.java", "package b;\n\nclass Util extends Other {\n    void go() {}\n}\n");
    p.write("b/src/Use.kt", "package b\n\nfun use() = Util.go()\n");
    p.index();
    let idx = p.open();
    let util = idx.defs("Util", None, None, 10).unwrap();
    assert_eq!(
        util.iter().map(|h| (h.path.as_str(), h.package.as_str())).collect::<Vec<_>>(),
        [("a/src/Util.kt", "a"), ("b/src/Util.java", "b")]
    );
    assert_eq!(names(&idx.defs("Util.go", None, None, 10).unwrap()), ["Util.go", "Util.go"]);
    assert_eq!(idx.supers("Util").unwrap(), ["Helper", "Other"]);
    assert_eq!(idx.family("Util").unwrap(), ["Util", "Helper", "Other"]);
    // A module is what tells them apart.
    assert_eq!(idx.defs("Util", None, Some(":a"), 10).unwrap().len(), 1);
    assert_eq!(idx.defs("Util", Some("object"), None, 10).unwrap()[0].path, "a/src/Util.kt");
}

#[test]
fn find_usages() {
    let (_p, idx) = indexed("refs");
    let (hits, total) = idx.refs("Money", None, None, 1000).unwrap();
    assert_eq!(total, 13);
    // In path, line and column order.
    assert_eq!(
        places(&hits),
        [
            "Main.kt:3:8 import",
            "Main.kt:7:16 type",
            "Main.kt:8:21 call",
            "Money.java:10:12 type",
            "Money.java:10:23 type",
            "Money.java:11:20 type",
            "Payment.kt:3:48 type",
            "PaymentRepository.kt:3:8 import",
            "PaymentRepository.kt:7:21 type",
            "LegacyRepository.java:3:8 import",
            "LegacyRepository.java:8:26 type",
            "RealPaymentRepository.kt:3:8 import",
            "RealPaymentRepository.kt:8:30 type"
        ]
    );
    assert_eq!(hits[0].path, MAIN);
    assert_eq!(hits[0].module, ":app");
    assert_eq!(hits[3].module, ":core:model");

    let (hits, total) = idx.refs("pay", None, None, 1000).unwrap();
    assert_eq!(total, 2);
    assert_eq!(places(&hits), ["Main.kt:9:14 call", "LegacyRepository.java:9:22 call"]);

    // Unknown names, names that are only declared, and wrong case.
    for name in ["Unknown", "run", "money", "", "Money "] {
        let (hits, total) = idx.refs(name, None, None, 1000).unwrap();
        assert!(hits.is_empty() && total == 0, "{name:?}");
    }
}

#[test]
fn usages_narrowed_by_kind() {
    let (_p, idx) = indexed("kinds");
    let count = |kind| {
        let (hits, total) = idx.refs("Money", Some(kind), None, 1000).unwrap();
        assert_eq!(hits.len() as u64, total);
        assert!(hits.iter().all(|h| h.kind == kind));
        total
    };
    assert_eq!(count(RefKind::Import), 4);
    assert_eq!(count(RefKind::Type), 8);
    assert_eq!(count(RefKind::Call), 1);
    assert_eq!(count(RefKind::Name), 0);
    let (hits, _) = idx.refs("Money", Some(RefKind::Call), None, 1000).unwrap();
    assert_eq!(places(&hits), ["Main.kt:8:21 call"]);
    let (hits, total) = idx.refs("PayResult", Some(RefKind::Name), None, 1000).unwrap();
    assert_eq!((places(&hits), total), (vec!["RealPaymentRepository.kt:9:16 name".to_string()], 1));
}

#[test]
fn usages_narrowed_by_module() {
    let (_p, idx) = indexed("refs-module");
    let total = |module: &str| idx.refs("Money", None, Some(module), 1000).unwrap().1;
    assert_eq!(total(":app"), 3);
    assert_eq!(total(":core:model"), 4);
    assert_eq!(total("core"), 4);
    assert_eq!(total(":feature:pay-api"), 2);
    assert_eq!(total("pay-impl"), 4);
    assert_eq!(total(":feature"), 6);
    assert!(idx.refs("Money", None, Some(":nowhere"), 10).is_err());
    let (hits, total) = idx.refs("Money", Some(RefKind::Import), Some("feature"), 1000).unwrap();
    assert_eq!(total, 3);
    assert!(hits.iter().all(|h| h.module.starts_with(":feature:")));
    // A name that is used, but not there.
    let (hits, total) = idx.refs("pay", None, Some(":core:model"), 1000).unwrap();
    assert!(hits.is_empty() && total == 0);
}

#[test]
fn usages_stop_at_the_limit_but_count_everything() {
    let (_p, idx) = indexed("refs-limit");
    let (all, _) = idx.refs("Money", None, None, 1000).unwrap();
    let all = places(&all);
    for limit in [0, 1, 2, 3, 4, 12, 13, 14, usize::MAX] {
        let (hits, total) = idx.refs("Money", None, None, limit).unwrap();
        assert_eq!(total, 13, "limit {limit}");
        assert_eq!(hits.len(), limit.min(13), "limit {limit}");
        // Which ones are kept is up to the order files went into the
        // index, so only this holds: they are usages, each once, in order.
        let shown = places(&hits);
        let mut at = all.iter();
        assert!(shown.iter().all(|h| at.any(|a| a == h)), "limit {limit}: {shown:?}");
    }
    let (hits, total) = idx.refs("Money", Some(RefKind::Type), None, 3).unwrap();
    assert_eq!((hits.len(), total), (3, 8));
    assert!(hits.iter().all(|h| h.kind == RefKind::Type));
    let (hits, total) = idx.refs("Money", None, Some("feature"), 5).unwrap();
    assert_eq!((hits.len(), total), (5, 6));
    assert!(hits.iter().all(|h| h.module.starts_with(":feature:")));
    let (hits, total) = idx.refs("Money", Some(RefKind::Import), Some("feature"), 2).unwrap();
    assert_eq!((hits.len(), total), (2, 3));
}

#[test]
fn usages_near_the_types_a_member_belongs_to() {
    let (_p, idx) = indexed("near");
    // Only files that mention or declare an owner count: the call in
    // `LegacyRepository` is in a file that never names `PaymentRepository`.
    let near = idx.refs_near("pay", &["PaymentRepository".to_string()], 100).unwrap();
    assert_eq!(places(&near), ["Main.kt:9:14 call"]);
    // With the whole family it is found.
    let family = idx.family("PaymentRepository").unwrap();
    let near = idx.refs_near("pay", &family, 100).unwrap();
    assert_eq!(places(&near), ["Main.kt:9:14 call", "LegacyRepository.java:9:22 call"]);
    assert_eq!(idx.refs_near("pay", &family, 1).unwrap().len(), 1);
    assert!(idx.refs_near("pay", &family, 0).unwrap().is_empty());
    // A file that declares the owner counts even if nothing there refers to it.
    let near = idx.refs_near("Money", &["LegacyRepository".to_string()], 100).unwrap();
    assert_eq!(places(&near), ["LegacyRepository.java:3:8 import", "LegacyRepository.java:8:26 type"]);
    assert!(idx.refs_near("pay", &[], 100).unwrap().is_empty());
    assert!(idx.refs_near("pay", &["Unknown".to_string()], 100).unwrap().is_empty());
    assert!(idx.refs_near("unknown", &family, 100).unwrap().is_empty());
}

#[test]
fn file_search() {
    let (_p, idx) = indexed("files");
    // Shortest path first.
    let found = idx.files("repository", 10).unwrap();
    assert_eq!(found, [REPOSITORY, LEGACY, REAL]);
    assert!(found.windows(2).all(|w| w[0].len() <= w[1].len()));
    assert_eq!(idx.files("Payment", 10).unwrap(), [PAYMENT, REPOSITORY, REAL]);
    assert_eq!(idx.files("MAIN.KT", 10).unwrap(), [MAIN]);
    assert_eq!(idx.files(".java", 10).unwrap(), [MONEY, LEGACY]);
    assert_eq!(idx.files("repository", 2).unwrap(), [REPOSITORY, LEGACY]);
    assert_eq!(idx.files("", 100).unwrap().len(), 6);
    // Only the file's name is searched, not the folders above it.
    for miss in ["example", "feature", "src/main", "pay-impl", "/Main", "nothing", "*", "%", "_", "M_in"] {
        assert!(idx.files(miss, 10).unwrap().is_empty(), "{miss:?}");
    }
    assert!(idx.files("Main", 0).unwrap().is_empty() || idx.files("Main", 0).unwrap() == [MAIN]);
}

#[test]
fn file_search_ignores_case_for_ascii_letters_only() {
    let p = Project::new("case");
    p.write("src/Ñandú.kt", "class A\n");
    p.write("src/straße_100%.kt", "class B\n");
    p.index();
    let idx = p.open();
    assert_eq!(idx.files("Ñandú", 10).unwrap(), ["src/Ñandú.kt"]);
    assert_eq!(idx.files("ÑANDú", 10).unwrap(), ["src/Ñandú.kt"]);
    // The database compares letters outside ASCII exactly.
    assert_eq!(idx.files("ñandú", 10).unwrap(), Vec::<String>::new());
    // `_` and `%` in a file name are found as themselves.
    assert_eq!(idx.files("e_1", 10).unwrap(), ["src/straße_100%.kt"]);
    assert_eq!(idx.files("0%", 10).unwrap(), ["src/straße_100%.kt"]);
    assert_eq!(idx.files("STRAßE", 10).unwrap(), ["src/straße_100%.kt"]);
    assert_eq!(idx.files("ße_", 10).unwrap(), ["src/straße_100%.kt"]);
    assert_eq!(idx.files("ß%", 10).unwrap(), Vec::<String>::new());
}

#[test]
fn outline_lists_a_file_in_source_order() {
    let (p, idx) = indexed("outline");
    let hits = idx.outline(PAYMENT).unwrap();
    assert_eq!(
        names(&hits),
        [
            "Payment",
            "Payment.id",
            "Payment.amount",
            "PayResult",
            "PayResult.Ok",
            "PayResult.Ok.payment",
            "PayResult.Declined"
        ]
    );
    assert_eq!(
        hits.iter().map(|h| (h.line, h.col)).collect::<Vec<_>>(),
        [(3, 12), (3, 24), (3, 40), (5, 18), (6, 16), (6, 23), (7, 12)]
    );
    assert!(hits.iter().all(|h| h.path == PAYMENT && h.module == ":core:model" && h.package == "com.example.model"));
    assert_eq!(hits[4].kind, "class");
    assert_eq!(hits[6].kind, "object");
    assert_eq!(hits[4].signature, "data class Ok(val payment: Payment) : PayResult");
    assert_eq!(names(&idx.outline(MONEY).unwrap()), ["Money", "Money.cents", "Money.plus"]);

    // Only a path as the index stores it names a file: nothing here
    // reaches outside the project, or reads the disk at all.
    let absolute = p.path(PAYMENT).to_string_lossy().into_owned();
    let outside = format!("../{}/{PAYMENT}", p.root.file_name().unwrap().to_string_lossy());
    let upper = PAYMENT.to_uppercase();
    for other in [absolute.as_str(), outside.as_str(), upper.as_str(), "", "/", "..", "/etc/passwd", "Payment.kt"] {
        assert!(idx.outline(other).unwrap().is_empty(), "{other:?}");
    }
    assert!(idx.outline(&format!("./{PAYMENT}")).unwrap().is_empty());
    assert!(idx.outline(&PAYMENT.replace('/', "\\")).unwrap().is_empty());
}

#[test]
fn modules_and_their_files() {
    let (_p, idx) = indexed("modules");
    let list = |filter: Option<&str>| -> Vec<String> {
        idx.modules(filter).unwrap().into_iter().map(|m| format!("{} {} {}", m.name, m.dir, m.files)).collect()
    };
    assert_eq!(
        list(None),
        [
            ":app app 1",
            ":core:model core/model 2",
            ":feature:pay-api feature/pay-api 1",
            ":feature:pay-impl feature/pay-impl 2"
        ]
    );
    assert_eq!(list(Some("pay")), [":feature:pay-api feature/pay-api 1", ":feature:pay-impl feature/pay-impl 2"]);
    assert_eq!(list(Some("PAY-API")), [":feature:pay-api feature/pay-api 1"]);
    assert_eq!(list(Some(":core:")), [":core:model core/model 2"]);
    assert_eq!(list(Some("")).len(), 4);
    assert_eq!(list(Some("nothing")), Vec::<String>::new());
    assert_eq!(list(Some("%")), Vec::<String>::new());
    assert_eq!(list(Some("pay_api")), Vec::<String>::new());
}

#[test]
fn module_given_loosely_is_resolved() {
    let (_p, idx) = indexed("resolve");
    for exact in [":app", "app", " app ", ":core:model", "core:model", "core/model", ":feature:pay-impl:"] {
        let want = normalize_module(exact);
        assert_eq!(idx.resolve_module(exact).unwrap(), want, "{exact:?}");
    }
    // A parent of modules that is not one itself.
    assert_eq!(idx.resolve_module("feature").unwrap(), ":feature");
    assert_eq!(idx.resolve_module("core").unwrap(), ":core");
    // The only module that ends so.
    assert_eq!(idx.resolve_module("pay-impl").unwrap(), ":feature:pay-impl");
    assert_eq!(idx.resolve_module("model").unwrap(), ":core:model");
    // What a build file depends on, though it is not in the repository.
    assert_eq!(idx.resolve_module(":external:lib").unwrap(), ":external:lib");
    // Whole segments only, and no wildcards.
    for miss in ["pay", "impl", "ap", "pay-ap", "mode", "pay_api", "%", "pay-%", "nowhere", "external"] {
        let err = idx.resolve_module(miss).unwrap_err();
        assert!(format!("{err:#}").contains("no module"), "{miss:?}: {err:#}");
    }
}

#[test]
fn module_that_could_be_several_is_refused() {
    let p = Project::new("ambiguous");
    for dir in ["a/util", "b/util", "b/more_util", "c"] {
        p.write(&format!("{dir}/build.gradle"), "");
        p.write(&format!("{dir}/src/In.kt"), "class In\n");
    }
    p.index();
    let idx = p.open();
    let err = idx.resolve_module("util").unwrap_err();
    let message = format!("{err:#}");
    assert!(message.contains("matches several modules"), "{message}");
    assert!(message.contains(":a:util") && message.contains(":b:util") && !message.contains("more_util"), "{message}");
    assert!(idx.defs("In", None, Some("util"), 10).is_err());
    assert_eq!(idx.resolve_module("a:util").unwrap(), ":a:util");
    assert_eq!(idx.resolve_module("more_util").unwrap(), ":b:more_util");
    // `_` is a character, not a wildcard.
    assert!(idx.resolve_module("more-util").is_err());
    assert_eq!(idx.defs("In", None, Some("b"), 10).unwrap().len(), 2);
    assert_eq!(idx.defs("In", None, Some("c"), 10).unwrap().len(), 1);
}

#[test]
fn dependencies_and_dependents() {
    let (_p, idx) = indexed("rdeps");
    let pairs = |rows: Vec<(String, String)>| rows.into_iter().map(|(m, c)| format!("{m} {c}")).collect::<Vec<_>>();
    assert_eq!(
        pairs(idx.deps("app").unwrap()),
        [":core:model implementation", ":core:model testImplementation", ":feature:pay-api implementation"]
    );
    assert_eq!(
        pairs(idx.deps("pay-impl").unwrap()),
        [":core:model implementation", ":external:lib implementation", ":feature:pay-api api"]
    );
    assert_eq!(
        pairs(idx.rdeps("core:model").unwrap()),
        [":app implementation", ":app testImplementation", ":feature:pay-api api", ":feature:pay-impl implementation"]
    );
    assert_eq!(pairs(idx.rdeps("pay-api").unwrap()), [":app implementation", ":feature:pay-impl api"]);
    assert_eq!(pairs(idx.rdeps(":external:lib").unwrap()), [":feature:pay-impl implementation"]);
    assert_eq!(pairs(idx.rdeps(":app").unwrap()), Vec::<String>::new());
    assert_eq!(pairs(idx.deps(":core:model").unwrap()), Vec::<String>::new());
    assert!(idx.deps("nowhere").is_err());
    assert!(idx.rdeps("nowhere").is_err());
}

#[test]
fn stats_count_what_is_stored() {
    let (_p, idx) = indexed("stats");
    let s = idx.stats().unwrap();
    assert_eq!((s.files, s.symbols, s.modules, s.module_deps), (6, 22, 4, 7));
    // Every usage is listed once under its name: the sum over a few names
    // cannot exceed the total, and the total is what the queries add up to.
    let known = ["Money", "pay", "PayResult", "PaymentRepository", "Payment", "String", "BaseRepository"];
    let sum: u64 = known.iter().map(|n| idx.refs(n, None, None, 0).unwrap().1).sum();
    assert!(sum <= s.refs, "{sum} of {}", s.refs);
    let mut stmt = idx.conn.prepare("SELECT name FROM names").unwrap();
    let all: Vec<String> = stmt.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    let sum: u64 = all.iter().map(|n| idx.refs(n, None, None, 0).unwrap().1).sum();
    assert_eq!(sum, s.refs);
}

#[test]
fn total_of_usages_is_the_number_of_hits_for_every_name() {
    let (_p, idx) = indexed("totals");
    let mut stmt = idx.conn.prepare("SELECT name FROM names").unwrap();
    let all: Vec<String> = stmt.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert!(all.len() >= 10, "{all:?}");
    for name in &all {
        let (hits, total) = idx.refs(name, None, None, 10_000).unwrap();
        assert_eq!(hits.len() as u64, total, "{name}");
        assert!(total > 0, "{name}");
        let mut by_kind = 0;
        use RefKind::{Argument, Call, Import, Name, Read, Type};
        for kind in [Type, Call, Name, Import, Read, Argument] {
            let (of_kind, n) = idx.refs(name, Some(kind), None, 10_000).unwrap();
            assert_eq!(of_kind.len() as u64, n, "{name}");
            by_kind += n;
        }
        assert_eq!(by_kind, total, "{name}");
        let by_module: u64 =
            idx.modules(None).unwrap().iter().map(|m| idx.refs(name, None, Some(&m.name), 10_000).unwrap().1).sum();
        assert_eq!(by_module, total, "{name}");
    }
}

const TYPE_NAMES: &[&str] = &["Alpha", "Beta", "Gamma", "Delta", "Ñu", "Base", "Api"];
const MEMBER_NAMES: &[&str] = &["run", "load", "save", "value", "größe"];

fn random_source(rng: &mut Rng, java: bool) -> String {
    let mut out = String::new();
    let package = *rng.pick(&["p", "p.q", "señal"]);
    if rng.one_in(8) {
        return out;
    }
    if java {
        out.push_str(&format!("package {package};\n\nimport lib.{};\n\n", rng.pick(TYPE_NAMES)));
        for _ in 0..1 + rng.below(2) {
            let (name, base, api) = (rng.pick(TYPE_NAMES), rng.pick(TYPE_NAMES), rng.pick(TYPE_NAMES));
            out.push_str(&format!("class {name} extends {base} implements {api} {{\n"));
            for _ in 0..rng.below(4) {
                let (t, m, call) = (rng.pick(TYPE_NAMES), rng.pick(MEMBER_NAMES), rng.pick(MEMBER_NAMES));
                match rng.below(3) {
                    0 => out.push_str(&format!("    {t} {m} = new {t}();\n")),
                    1 => out.push_str(&format!("    void {m}({t} x) {{ x.{call}(); {t}.{call}(); }}\n")),
                    _ => out.push_str(&format!("    Object {m} = new {t}() {{ }};\n")),
                }
            }
            out.push_str("}\n");
        }
    } else {
        out.push_str(&format!("package {package}\n\nimport lib.{}\n\n", rng.pick(TYPE_NAMES)));
        for _ in 0..1 + rng.below(2) {
            let (name, base, api) = (rng.pick(TYPE_NAMES), rng.pick(TYPE_NAMES), rng.pick(TYPE_NAMES));
            let kind = *rng.pick(&["class", "interface", "object", "data class"]);
            out.push_str(&format!("{kind} {name} : {base}, {api} {{\n"));
            for _ in 0..rng.below(4) {
                let (t, m, call) = (rng.pick(TYPE_NAMES), rng.pick(MEMBER_NAMES), rng.pick(MEMBER_NAMES));
                match rng.below(3) {
                    0 => out.push_str(&format!("    val {m}: {t} = {t}()\n")),
                    1 => out.push_str(&format!("    fun {m}(x: {t}) = x.{call}({t}.{call}())\n")),
                    _ => out.push_str(&format!("    val {m} = object : {t} {{ }}\n")),
                }
            }
            out.push_str("}\n");
        }
    }
    if rng.one_in(4) {
        out = rng.damage(&out);
    }
    out
}

/// Everything the queries say about a project, for comparing two indexes.
fn answers(idx: &Index) -> Vec<String> {
    let mut out = Vec::new();
    let modules = idx.modules(None).unwrap();
    out.push(format!("modules {modules:?}"));
    out.push(format!("stats {:?}", idx.stats().unwrap()));
    out.push(format!("files {:?}", idx.files("", 1000).unwrap()));
    out.push(format!("defs * {:?}", idx.defs("*", None, None, 10_000).unwrap()));
    for name in TYPE_NAMES.iter().chain(MEMBER_NAMES) {
        out.push(format!("defs {name} {:?}", idx.defs(name, None, None, 1000).unwrap()));
        out.push(format!("impls {name} {:?}", idx.impls(name, None).unwrap()));
        out.push(format!("tree {name} {:?}", idx.impls_transitive(name, None).unwrap()));
        out.push(format!("supers {name} {:?}", idx.supers(name).unwrap()));
        out.push(format!("family {name} {:?}", idx.family(name).unwrap()));
        out.push(format!("refs {name} {:?}", idx.refs(name, None, None, 10_000).unwrap()));
        out.push(format!("calls {name} {:?}", idx.refs(name, Some(RefKind::Call), None, 10_000).unwrap()));
        // Cut short, the hits kept depend on the order the files went in; their number does not.
        let (some, total) = idx.refs(name, None, None, 3).unwrap();
        out.push(format!("some {name} {} of {total}", some.len()));
        out.push(format!("near {name} {:?}", idx.refs_near(name, &["Base".to_string()], 1000).unwrap()));
        for m in &modules {
            out.push(format!("refs {name} in {} {:?}", m.name, idx.refs(name, None, Some(&m.name), 1000).unwrap()));
            out.push(format!("defs {name} in {} {:?}", m.name, idx.defs(name, None, Some(&m.name), 1000).unwrap()));
        }
    }
    for path in idx.files("", 1000).unwrap() {
        out.push(format!("outline {path} {:?}", idx.outline(&path).unwrap()));
    }
    for m in &modules {
        out.push(format!("deps {} {:?} {:?}", m.name, idx.deps(&m.name).unwrap(), idx.rdeps(&m.name).unwrap()));
    }
    out
}

#[test]
fn fuzz_incremental_index_answers_like_a_full_index() {
    let dirs = ["", "app/src", "app/src/deep dir", "core/model/src", "lib", "lib/ñ"];
    let files = ["A.kt", "B.kt", "C.java", "D.java", "Ñ file.kt"];
    let build_dirs = ["", "app", "core/model", "lib", "lib/ñ"];
    let targets = ["project(\":app\")", "project(':core:model')", "projects.lib", "project(\":ñ\")", "projects.gone"];
    for seed in 0..3 {
        let p = Project::new("fuzz");
        let mut rng = Rng::new(seed);
        let mut live: Vec<String> = Vec::new();
        for round in 0..14 {
            for _ in 0..1 + rng.below(4) {
                let dir = *rng.pick(&dirs);
                let rel = format!("{dir}{}{}", if dir.is_empty() { "" } else { "/" }, rng.pick(&files));
                match rng.below(10) {
                    0..=3 => {
                        p.write(&rel, &random_source(&mut rng, rel.ends_with(".java")));
                        live.push(rel);
                    }
                    4 if !live.is_empty() => {
                        let gone = live.swap_remove(rng.below(live.len()));
                        p.remove(&gone);
                    }
                    5 if !live.is_empty() => {
                        // Onto a new path or over another file.
                        let from = live.swap_remove(rng.below(live.len()));
                        if from != rel {
                            p.rename(&from, &rel);
                        }
                        live.push(rel);
                    }
                    6 if !live.is_empty() => p.touch(rng.pick(&live)),
                    7 => {
                        let mut bytes = random_source(&mut rng, rel.ends_with(".java")).into_bytes();
                        for _ in 0..rng.below(4) {
                            let at = rng.below(bytes.len() + 1);
                            bytes.insert(at, rng.next() as u8);
                        }
                        p.write_bytes(&rel, &bytes);
                        live.push(rel);
                    }
                    _ => {
                        // A module appears, changes or goes away.
                        let dir = *rng.pick(&build_dirs);
                        let build = format!("{dir}{}build.gradle.kts", if dir.is_empty() { "" } else { "/" });
                        if p.path(&build).exists() && rng.one_in(2) {
                            p.remove(&build);
                        } else {
                            let deps: String = (0..rng.below(4))
                                .map(|_| {
                                    format!("    {}({})\n", rng.pick(&["api", "implementation"]), rng.pick(&targets))
                                })
                                .collect();
                            p.write(&build, &format!("dependencies {{\n{deps}}}\n"));
                        }
                    }
                }
                live.sort();
                live.dedup();
            }
            let stats = p.index();
            assert_eq!(stats.files_seen, live.len(), "seed {seed} round {round}");
            let full = p.full_index(&format!("full-{round}.db"));
            assert_eq!(snapshot(&p.db()), snapshot(&full), "seed {seed} round {round}: stored");
            let updated = answers(&p.open());
            let fresh = answers(&Index::open(&full).unwrap());
            for (a, b) in updated.iter().zip(&fresh) {
                assert_eq!(a, b, "seed {seed} round {round}: answers");
            }
            assert_eq!(updated.len(), fresh.len(), "seed {seed} round {round}: answers");
            // Nothing changed since: nothing to do, and nothing changes.
            if rng.one_in(4) {
                let again = p.index();
                assert_eq!((again.files_parsed, again.files_removed), (0, 0), "seed {seed} round {round}");
                assert_eq!(answers(&p.open()), updated, "seed {seed} round {round}: second run");
            }
        }
    }
}

#[test]
fn names_starting_finds_top_level_declarations_by_prefix() {
    let (_p, idx) = indexed("names-starting");
    let all = |prefix: &str| -> Vec<String> {
        idx.names_starting(prefix, &["kt", "java"], 50)
            .unwrap()
            .iter()
            .map(|h| format!("{} {}", h.kind, h.name))
            .collect()
    };
    let payment = all("Pay");
    assert!(!payment.is_empty(), "the sample has names that start with Pay");
    assert!(payment.iter().all(|n| n.split(' ').nth(1).unwrap().starts_with("Pay")), "{payment:?}");
    // The first letter in either case; the rest as written.
    assert_eq!(all("pay"), payment);
    assert!(all("PAY").is_empty());
    assert!(all("").is_empty());
    assert!(all("NoSuchName").is_empty());
    assert!(all("%").is_empty() && all("_").is_empty() && all("'").is_empty());
}

#[test]
fn names_starting_leaves_out_members_and_stops_at_the_limit() {
    let p = Project::new("names-members");
    p.write("settings.gradle.kts", "include(\":app\")\n");
    p.write("app/build.gradle.kts", "");
    p.write(
        "app/src/main/kotlin/a/Loader.kt",
        "package a\n\nclass Loader {\n    fun load() {}\n    class LoadState\n}\n\nfun loadAll() {}\nval loaded = 1\n",
    );
    // Not something Kotlin or Java can name.
    p.write("native/src/lib.rs", "pub fn load_native() {}\npub struct LoadNative;\n");
    p.write("ios/Load.swift", "class LoadSwift {}\n");
    p.write("app/src/main/java/b/LoadJava.java", "package b;\n\npublic class LoadJava {\n    void loadIt() {}\n}\n");
    p.index();
    let idx = p.open();
    let names = |limit| -> Vec<String> {
        idx.names_starting("load", &["kt", "java"], limit)
            .unwrap()
            .iter()
            .map(|h| format!("{}.{}", h.package, h.name))
            .collect()
    };
    assert_eq!(names(50), ["b.LoadJava", "a.Loader", "a.loadAll", "a.loaded"]);
    assert_eq!(names(1), ["b.LoadJava", "a.loadAll"], "the limit is for each spelling");
    p.write("app/lib/loader.dart", "class LoadDart {}\nvoid loadAllDart() {}\n");
    p.index();
    let idx = p.open();
    let dart: Vec<String> = idx.names_starting("load", &["dart"], 50).unwrap().iter().map(|h| h.name.clone()).collect();
    assert_eq!(dart, ["LoadDart", "loadAllDart"], "Dart files only");
}

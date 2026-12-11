use super::testing::*;
use super::*;

#[test]
fn parent_dir_of_relative_paths() {
    assert_eq!(parent_dir("a/b/C.kt"), "a/b");
    assert_eq!(parent_dir("a/b"), "a");
    assert_eq!(parent_dir("C.kt"), "");
    assert_eq!(parent_dir(""), "");
    assert_eq!(parent_dir("my dir/ñ/C.kt"), "my dir/ñ");
}

#[test]
fn build_files_are_recognised_by_exact_name() {
    assert!(is_build_file("build.gradle"));
    assert!(is_build_file("build.gradle.kts"));
    for other in ["settings.gradle", "settings.gradle.kts", "Build.gradle", "build.gradle.bak", "my.build.gradle", ""] {
        assert!(!is_build_file(other), "{other}");
    }
}

#[test]
fn a_file_belongs_to_the_nearest_module_above_it() {
    let dirs: HashSet<String> = ["", "app", "feature", "feature/pay/impl"].map(String::from).into();
    assert_eq!(module_for("app/src/main/A.kt", &dirs), "app");
    assert_eq!(module_for("app/A.kt", &dirs), "app");
    assert_eq!(module_for("feature/pay/impl/src/A.kt", &dirs), "feature/pay/impl");
    assert_eq!(module_for("feature/pay/api/src/A.kt", &dirs), "feature");
    assert_eq!(module_for("A.kt", &dirs), "");
    assert_eq!(module_for("other/A.kt", &dirs), "");
    // A folder whose name only starts like a module's is not inside it.
    assert_eq!(module_for("app2/A.kt", &dirs), "");
    // Without a build file at the root, such files are in no module.
    let dirs: HashSet<String> = ["app"].map(String::from).into();
    assert_eq!(module_for("other/A.kt", &dirs), "");
    assert_eq!(module_for("A.kt", &HashSet::new()), "");
}

#[test]
fn paths_are_stored_relative_to_the_root_with_forward_slashes() {
    let root = Path::new("/repo/root");
    assert_eq!(rel_string(root, Path::new("/repo/root/a/b/C.kt")).as_deref(), Some("a/b/C.kt"));
    assert_eq!(rel_string(root, Path::new("/repo/root/my dir/Ñ.kt")).as_deref(), Some("my dir/Ñ.kt"));
    assert_eq!(rel_string(root, Path::new("/repo/root")).as_deref(), Some(""));
    // Anything outside the root has no place in the index.
    assert_eq!(rel_string(root, Path::new("/repo/other/C.kt")), None);
    assert_eq!(rel_string(root, Path::new("/repo/root2/C.kt")), None);
    assert_eq!(rel_string(root, Path::new("/repo")), None);
    assert_eq!(rel_string(root, Path::new("a/C.kt")), None);
}

#[test]
fn first_index_reports_what_it_did() {
    let p = Project::sample("first");
    let mut calls = Vec::new();
    let stats = index(&p.root, &p.db(), |done, total| calls.push((done, total))).unwrap();
    assert_eq!(stats.files_seen, 6);
    assert_eq!(stats.files_parsed, 6);
    assert_eq!(stats.files_removed, 0);
    assert_eq!(stats.modules, 4);
    assert_eq!(stats.symbols, 22);
    // Progress ends with everything done.
    assert_eq!(calls, [(6, 6)]);
    let idx = p.open();
    let stored = idx.stats().unwrap();
    assert_eq!(stored.files, 6);
    assert_eq!(stored.symbols, 22);
    assert_eq!(stored.refs as usize, stats.refs);
    assert_eq!(stored.modules, 4);
    assert_eq!(idx.root, p.root);
    // The index folder ignores itself.
    let ignore = std::fs::read_to_string(p.path(".lightdroid/.gitignore")).unwrap();
    assert!(ignore.lines().any(|l| l == "*"), "{ignore}");
}

#[test]
fn indexing_twice_parses_nothing_and_changes_nothing() {
    let p = Project::sample("twice");
    let first = p.index();
    let before = snapshot(&p.db());
    assert_eq!(before.iter().filter(|l| l.starts_with("file ")).count(), 6);
    assert_eq!(before.iter().filter(|l| l.starts_with("symbol ")).count(), 22);
    assert_eq!(before.iter().filter(|l| l.starts_with("ref ")).count(), first.refs);
    for _ in 0..2 {
        let mut calls = 0;
        let stats = index(&p.root, &p.db(), |_, _| calls += 1).unwrap();
        assert_eq!((stats.files_seen, stats.files_parsed, stats.files_removed), (6, 0, 0));
        assert_eq!((stats.symbols, stats.refs, stats.modules), (0, 0, 4));
        assert_eq!(calls, 0);
        assert_eq!(snapshot(&p.db()), before);
    }
    // And a second index from nothing holds the same.
    assert_eq!(snapshot(&p.full_index("full.db")), before);
}

#[test]
fn root_may_be_given_in_a_roundabout_way() {
    let p = Project::sample("roundabout");
    let stats = index(&p.root.join("app").join(".."), &p.db(), |_, _| {}).unwrap();
    assert_eq!(stats.files_seen, 6);
    assert_eq!(p.open().root, p.root);
    assert_eq!(p.open().files("Main", 10).unwrap(), [MAIN]);
}

#[test]
fn edited_file_is_parsed_again_and_results_follow() {
    let p = Project::sample("edit");
    p.index();
    p.write(MAIN, &MAIN_KT.replace("class Main(", "class Launcher(").replace("repo.pay(money)", "repo.refund(money)"));
    let stats = p.index();
    assert_eq!((stats.files_seen, stats.files_parsed, stats.files_removed), (6, 1, 0));
    assert_eq!(stats.symbols, 3);
    let idx = p.open();
    assert!(idx.defs("Main", None, None, 10).unwrap().is_empty());
    let launcher = idx.defs("Launcher", None, None, 10).unwrap();
    assert_eq!(launcher.len(), 1);
    assert_eq!((launcher[0].path.as_str(), launcher[0].line, launcher[0].col), (MAIN, 6, 7));
    // The call that is gone is gone, the new one is there, and usages in
    // other files stay.
    let (pay, total) = idx.refs("pay", None, None, 100).unwrap();
    assert_eq!(total, 1);
    assert_eq!(pay.iter().map(|h| h.path.as_str()).collect::<Vec<_>>(), [LEGACY]);
    let (refund, total) = idx.refs("refund", None, None, 100).unwrap();
    assert_eq!(total, 1);
    assert_eq!((refund[0].path.as_str(), refund[0].line, refund[0].col), (MAIN, 9, 14));
    assert_eq!(idx.stats().unwrap().symbols, 22);
    assert_eq!(snapshot(&p.db()), snapshot(&p.full_index("full.db")));
}

#[test]
fn deleted_file_takes_its_declarations_and_usages_with_it() {
    let p = Project::sample("delete");
    let first = p.index();
    p.remove(REAL);
    let stats = p.index();
    assert_eq!((stats.files_seen, stats.files_parsed, stats.files_removed), (5, 0, 1));
    let idx = p.open();
    assert!(idx.defs("RealPaymentRepository", None, None, 10).unwrap().is_empty());
    assert!(idx.defs("CachingRepository", None, None, 10).unwrap().is_empty());
    assert!(idx.outline(REAL).unwrap().is_empty());
    assert!(idx.files("RealPayment", 10).unwrap().is_empty());
    let names = |hits: Vec<crate::query::SymbolHit>| hits.into_iter().map(|h| h.name).collect::<Vec<_>>();
    assert_eq!(names(idx.impls("PaymentRepository", None).unwrap()), ["BaseRepository"]);
    assert!(idx.impls("BaseRepository", None).unwrap().is_empty());
    // `Payment` was only used as a call there.
    let (hits, total) = idx.refs("Payment", Some(crate::extract::RefKind::Call), None, 100).unwrap();
    assert!(hits.is_empty() && total == 0);
    // `Ok` was only ever mentioned there: the name stays known but lists no file.
    let (hits, total) = idx.refs("Ok", None, None, 100).unwrap();
    assert!(hits.is_empty() && total == 0);
    let stored = idx.stats().unwrap();
    assert_eq!((stored.files, stored.symbols), (5, 18));
    assert!((stored.refs as usize) < first.refs);
    assert_eq!(snapshot(&p.db()), snapshot(&p.full_index("full.db")));
}

#[test]
fn added_file_is_found() {
    let p = Project::sample("add");
    p.index();
    p.write(
        "feature/pay-impl/src/main/kotlin/com/example/pay/FakeRepository.kt",
        "package com.example.pay\n\nclass FakeRepository : PaymentRepository {\n    fun reset(): Money = Money(0)\n}\n",
    );
    let stats = p.index();
    assert_eq!((stats.files_seen, stats.files_parsed, stats.files_removed), (7, 1, 0));
    assert_eq!(stats.symbols, 2);
    let idx = p.open();
    let fake = idx.defs("FakeRepository", None, None, 10).unwrap();
    assert_eq!(fake.len(), 1);
    assert_eq!(fake[0].module, ":feature:pay-impl");
    assert_eq!(fake[0].package, "com.example.pay");
    let impls: Vec<_> = idx.impls("PaymentRepository", None).unwrap().into_iter().map(|h| h.name).collect();
    assert_eq!(impls, ["BaseRepository", "FakeRepository", "CachingRepository"]);
    assert_eq!(idx.refs("Money", None, None, 100).unwrap().1, 15);
    assert_eq!(snapshot(&p.db()), snapshot(&p.full_index("full.db")));
}

#[test]
fn renamed_file_is_found_under_its_new_path_only() {
    let p = Project::sample("rename");
    p.index();
    let moved = "core/model/src/main/kotlin/com/example/model/renamed dir/Pagos.kt";
    p.rename(PAYMENT, moved);
    let stats = p.index();
    assert_eq!((stats.files_seen, stats.files_parsed, stats.files_removed), (6, 1, 1));
    let idx = p.open();
    assert!(idx.outline(PAYMENT).unwrap().is_empty());
    assert_eq!(idx.outline(moved).unwrap().len(), 7);
    let payment = idx.defs("Payment", None, None, 10).unwrap();
    assert_eq!(payment.iter().map(|h| h.path.as_str()).collect::<Vec<_>>(), [moved]);
    assert_eq!(idx.files("Payment.kt", 10).unwrap(), Vec::<String>::new());
    assert_eq!(idx.files("pagos", 10).unwrap(), [moved]);
    let (hits, total) = idx.refs("PayResult", None, None, 100).unwrap();
    assert_eq!(total as usize, hits.len());
    assert!(hits.iter().any(|h| h.path == moved) && hits.iter().all(|h| h.path != PAYMENT));
    assert_eq!(idx.stats().unwrap().symbols, 22);
    assert_eq!(snapshot(&p.db()), snapshot(&p.full_index("full.db")));

    // Moved into another module: the module follows.
    let elsewhere = "app/src/main/kotlin/Pagos.kt";
    p.rename(moved, elsewhere);
    p.index();
    let payment = p.open().defs("Payment", None, None, 10).unwrap();
    assert_eq!((payment[0].path.as_str(), payment[0].module.as_str()), (elsewhere, ":app"));
    assert_eq!(snapshot(&p.db()), snapshot(&p.full_index("full2.db")));
}

#[test]
fn a_change_of_time_or_of_size_alone_is_noticed() {
    let p = Project::sample("touch");
    p.index();
    let before = snapshot(&p.db());
    // A later time, the same bytes: parsed again, with the same result.
    p.touch(MAIN);
    let stats = p.index();
    assert_eq!((stats.files_parsed, stats.files_removed), (1, 0));
    assert_eq!(snapshot(&p.db()), before);
    // The same size, other bytes.
    p.write(MAIN, &MAIN_KT.replace("class Main(", "class Mian("));
    assert_eq!(p.index().files_parsed, 1);
    let idx = p.open();
    assert!(idx.defs("Main", None, None, 10).unwrap().is_empty());
    assert_eq!(idx.defs("Mian", None, None, 10).unwrap().len(), 1);
    // Back to what it was: back to the first index.
    p.write(MAIN, MAIN_KT);
    assert_eq!(p.index().files_parsed, 1);
    assert_eq!(snapshot(&p.db()), before);
}

#[test]
fn a_run_of_changes_ends_like_a_full_index() {
    let p = Project::sample("series");
    p.index();
    p.write(MAIN, "package com.example.app\n\nclass Main : Runnable\n");
    p.remove(LEGACY);
    p.write("app/src/main/java/New.java", "class New extends Main { Money m = new Money(1); }\n");
    p.rename(REAL, "feature/pay-impl/src/main/kotlin/Real.kt");
    p.write("feature/pay-impl/src/main/kotlin/Empty.kt", "");
    p.index();
    assert_eq!(snapshot(&p.db()), snapshot(&p.full_index("full1.db")));
    // Everything goes.
    for rel in [MAIN, MONEY, PAYMENT, REPOSITORY, "app/src/main/java/New.java"] {
        p.remove(rel);
    }
    p.remove("feature/pay-impl/src/main/kotlin/Real.kt");
    p.remove("feature/pay-impl/src/main/kotlin/Empty.kt");
    let stats = p.index();
    assert_eq!((stats.files_seen, stats.files_parsed, stats.files_removed), (0, 0, 7));
    let stored = p.open().stats().unwrap();
    assert_eq!((stored.files, stored.symbols, stored.refs, stored.modules), (0, 0, 0, 4));
    assert_eq!(snapshot(&p.db()), snapshot(&p.full_index("full2.db")));
    // And comes back.
    p.write(MAIN, MAIN_KT);
    assert_eq!(p.index().files_parsed, 1);
    assert_eq!(p.open().refs("Money", None, None, 100).unwrap().1, 3);
    assert_eq!(snapshot(&p.db()), snapshot(&p.full_index("full3.db")));
}

#[test]
fn a_new_or_removed_build_file_moves_files_between_modules_without_parsing() {
    let p = Project::sample("modules");
    p.index();
    let module_of = |rel: &str| p.open().outline(rel).unwrap()[0].module.clone();
    assert_eq!(module_of(MAIN), ":app");
    // A module inside a module takes the files below it.
    p.write("app/src/main/build.gradle", "dependencies {\n    implementation project(':core:model')\n}\n");
    let stats = p.index();
    assert_eq!((stats.files_parsed, stats.files_removed, stats.modules), (0, 0, 5));
    assert_eq!(module_of(MAIN), ":app:src:main");
    let idx = p.open();
    assert_eq!(idx.deps(":app:src:main").unwrap(), [(":core:model".to_string(), "implementation".to_string())]);
    assert_eq!(idx.defs("Main", None, Some(":app"), 10).unwrap().len(), 1);
    assert_eq!(snapshot(&p.db()), snapshot(&p.full_index("full1.db")));
    // Both gone: the file is in no module, which is shown as the root.
    p.remove("app/src/main/build.gradle");
    p.remove("app/build.gradle.kts");
    let stats = p.index();
    assert_eq!((stats.files_parsed, stats.modules), (0, 3));
    assert_eq!(module_of(MAIN), ":");
    assert!(p.open().resolve_module(":app").is_err());
    assert_eq!(snapshot(&p.db()), snapshot(&p.full_index("full2.db")));
}

#[test]
fn module_dependencies_are_resolved_deduplicated_and_never_point_at_themselves() {
    let p = Project::sample("deps");
    p.index();
    let idx = p.open();
    let pairs = |rows: Vec<(String, String)>| rows.into_iter().map(|(m, c)| format!("{m} {c}")).collect::<Vec<_>>();
    assert_eq!(
        pairs(idx.deps(":app").unwrap()),
        [":core:model implementation", ":core:model testImplementation", ":feature:pay-api implementation"]
    );
    assert_eq!(pairs(idx.deps(":core:model").unwrap()), Vec::<String>::new());
    // `:pay-api` is the flat name of `:feature:pay-api`; `:external:lib`
    // is not in the repository and stays as written.
    assert_eq!(
        pairs(idx.deps(":feature:pay-impl").unwrap()),
        [":core:model implementation", ":external:lib implementation", ":feature:pay-api api"]
    );
    assert_eq!(idx.stats().unwrap().module_deps, 7);
    // A changed build file is read again even when no source changed.
    p.write("feature/pay-api/build.gradle.kts", "dependencies {\n    implementation(projects.app)\n}\n");
    assert_eq!(p.index().files_parsed, 0);
    assert_eq!(pairs(p.open().deps(":feature:pay-api").unwrap()), [":app implementation"]);
    assert_eq!(p.open().stats().unwrap().module_deps, 7);
}

#[test]
fn files_that_are_not_utf8_are_indexed_as_far_as_they_can_be() {
    let p = Project::sample("bytes");
    p.write_bytes("app/src/Latin.kt", b"// caf\xe9\nclass Good : Base\nval s = \"\xff\xfe\"\n");
    p.write_bytes("app/src/Noise.kt", &[0xff, 0xfe, 0x00, 0x80, 0xc3, 0x28, b'\n', 0xf0, 0x9f]);
    p.write_bytes(
        "app/src/Utf16.java",
        &"class Wide {}".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>(),
    );
    let stats = p.index();
    assert_eq!((stats.files_seen, stats.files_parsed), (9, 9));
    let idx = p.open();
    let good = idx.defs("Good", None, None, 10).unwrap();
    assert_eq!((good[0].path.as_str(), good[0].line, good[0].col), ("app/src/Latin.kt", 2, 7));
    assert_eq!(idx.impls("Base", None).unwrap().len(), 1);
    // The other files are listed, and the rest of the project is whole.
    assert_eq!(idx.files("Noise", 10).unwrap(), ["app/src/Noise.kt"]);
    assert_eq!(idx.files("Utf16", 10).unwrap(), ["app/src/Utf16.java"]);
    assert_eq!(idx.refs("Money", None, None, 100).unwrap().1, 13);
    assert_eq!(p.index().files_parsed, 0);
    assert_eq!(snapshot(&p.db()), snapshot(&p.full_index("full.db")));
}

#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_read_does_not_stop_the_index() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::sample("unreadable");
    let locked = "app/src/Locked.kt";
    p.write(locked, "class Locked\n");
    let set_mode = |mode: u32| std::fs::set_permissions(p.path(locked), std::fs::Permissions::from_mode(mode)).unwrap();
    set_mode(0o000);
    // Someone who may read everything sees no difference.
    let unreadable = std::fs::read(p.path(locked)).is_err();
    let stats = p.index();
    set_mode(0o644);
    assert_eq!((stats.files_seen, stats.files_parsed), (7, 7));
    let idx = p.open();
    // It is listed as a file, with nothing in it.
    assert_eq!(idx.files("Locked", 10).unwrap(), [locked]);
    assert_eq!(idx.defs("Locked", None, None, 10).unwrap().is_empty(), unreadable);
    assert_eq!(idx.defs("Main", None, None, 10).unwrap().len(), 1);
    assert_eq!(idx.refs("Money", None, None, 100).unwrap().1, 13);
}

#[test]
fn paths_with_spaces_and_non_ascii_names() {
    let p = Project::new("names with spaces ñ");
    p.write("my app/build.gradle.kts", "dependencies {\n    implementation(project(\":módulo núcleo\"))\n}\n");
    p.write("módulo núcleo/build.gradle", "");
    p.write("my app/src/main dir/Ñandú Service.kt", "package señal\n\nclass ÑandúService : Größe\n");
    p.write("módulo núcleo/src/Größe.java", "package señal;\n\npublic interface Größe {}\n");
    let stats = p.index();
    assert_eq!((stats.files_seen, stats.files_parsed, stats.modules), (2, 2, 2));
    let idx = p.open();
    assert_eq!(idx.root, p.root);
    let service = idx.defs("ÑandúService", None, None, 10).unwrap();
    assert_eq!(service.len(), 1);
    assert_eq!(service[0].path, "my app/src/main dir/Ñandú Service.kt");
    assert_eq!(service[0].module, ":my app");
    assert_eq!(service[0].package, "señal");
    assert!(p.path(&service[0].path).is_file());
    let impls = idx.impls("Größe", None).unwrap();
    assert_eq!(impls.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["ÑandúService"]);
    let (hits, total) = idx.refs("Größe", None, Some("my app"), 10).unwrap();
    assert_eq!((hits.len(), total), (1, 1));
    assert_eq!((hits[0].path.as_str(), hits[0].line, hits[0].col), ("my app/src/main dir/Ñandú Service.kt", 3, 24));
    assert_eq!(idx.outline("módulo núcleo/src/Größe.java").unwrap().len(), 1);
    assert_eq!(idx.files("Service", 10).unwrap(), ["my app/src/main dir/Ñandú Service.kt"]);
    assert_eq!(idx.files("ú S", 10).unwrap(), ["my app/src/main dir/Ñandú Service.kt"]);
    assert_eq!(idx.files("Größe", 10).unwrap(), ["módulo núcleo/src/Größe.java"]);
    assert_eq!(idx.resolve_module("módulo núcleo").unwrap(), ":módulo núcleo");
    assert_eq!(idx.deps("my app").unwrap(), [(":módulo núcleo".to_string(), "implementation".to_string())]);
    assert_eq!(p.index().files_parsed, 0);
    assert_eq!(snapshot(&p.db()), snapshot(&p.full_index("full.db")));
}

#[test]
fn only_sources_outside_hidden_and_output_folders_are_indexed() {
    let p = Project::new("skipped");
    p.write("app/build.gradle.kts", "");
    p.write("app/src/Kept.kt", "class Kept\n");
    p.write("app/src/pkg/build/InPackage.kt", "class InPackage\n");
    // Gradle output beside a build file, generated or not.
    p.write("app/build/generated/Generated.kt", "class Generated\n");
    p.write("app/build/Output.java", "class Output {}\n");
    // A folder called `build` with no build file beside it is a package.
    p.write("docs/build/Sample.kt", "class Sample\n");
    p.write("web/node_modules/dep/Dep.java", "class Dep {}\n");
    p.write(".hidden/Hidden.kt", "class Hidden\n");
    p.write("app/.idea/Ide.kt", "class Ide\n");
    p.write("app/src/.Dot.kt", "class Dot\n");
    // Other kinds of file.
    p.write("app/src/script.kts", "class Script\n");
    p.write("app/src/Upper.KT", "class Upper\n");
    p.write("app/src/notes.txt", "class Notes\n");
    p.write("app/src/Backup.kt.orig", "class Backup\n");
    p.write("app/src/kt", "class NoExtension\n");
    let stats = p.index();
    let idx = p.open();
    let mut indexed = idx.files("", 100).unwrap();
    indexed.sort();
    assert_eq!(indexed, ["app/src/Kept.kt", "app/src/pkg/build/InPackage.kt", "docs/build/Sample.kt"]);
    assert_eq!((stats.files_seen, stats.files_parsed, stats.modules), (3, 3, 1));
    for gone in ["Generated", "Output", "Dep", "Hidden", "Ide", "Dot", "Script", "Upper", "Notes", "Backup"] {
        assert!(idx.defs(gone, None, None, 10).unwrap().is_empty(), "{gone}");
    }
    // The index itself, in its hidden folder, is not a source of anything.
    assert_eq!(p.index().files_seen, 3);
}

#[cfg(unix)]
#[test]
fn links_out_of_the_project_are_not_followed() {
    let outside = Project::new("outside");
    outside.write("secret/Secret.kt", "class Secret\n");
    outside.write("Lone.java", "class Lone {}\n");
    let p = Project::new("links");
    p.write("src/Inside.kt", "class Inside\n");
    std::os::unix::fs::symlink(outside.path("secret"), p.path("src/linked")).unwrap();
    std::os::unix::fs::symlink(outside.path("Lone.java"), p.path("src/Lone.java")).unwrap();
    std::os::unix::fs::symlink(outside.path("secret/Secret.kt"), p.path("Renamed.kt")).unwrap();
    // A link that goes round in a circle, and one to nothing.
    std::os::unix::fs::symlink(&p.root, p.path("src/loop")).unwrap();
    std::os::unix::fs::symlink(p.path("nowhere"), p.path("src/Broken.kt")).unwrap();
    let stats = p.index();
    assert_eq!(stats.files_seen, 1);
    let idx = p.open();
    assert_eq!(idx.files("", 100).unwrap(), ["src/Inside.kt"]);
    assert!(idx.defs("Secret", None, None, 10).unwrap().is_empty());
    assert!(idx.defs("Lone", None, None, 10).unwrap().is_empty());
    // Nothing was written through the links either.
    assert_eq!(std::fs::read_dir(outside.path("secret")).unwrap().count(), 1);
}

#[test]
fn empty_project_gives_an_empty_index() {
    let p = Project::new("empty");
    let mut calls = 0;
    let stats = index(&p.root, &p.db(), |_, _| calls += 1).unwrap();
    assert_eq!((stats.files_seen, stats.files_parsed, stats.files_removed, stats.modules), (0, 0, 0, 0));
    assert_eq!(calls, 0);
    let idx = p.open();
    let stored = idx.stats().unwrap();
    assert_eq!((stored.files, stored.symbols, stored.refs, stored.modules, stored.module_deps), (0, 0, 0, 0, 0));
    assert!(idx.defs("*", None, None, 10).unwrap().is_empty());
    assert!(idx.files("", 10).unwrap().is_empty());
    assert_eq!(idx.refs("Anything", None, None, 10).unwrap().1, 0);
    assert!(snapshot(&p.db()).is_empty());
    // The first file of a project that had none.
    p.write("A.kt", "class A\n");
    assert_eq!(p.index().files_parsed, 1);
    assert_eq!(p.open().defs("A", None, None, 10).unwrap()[0].module, ":");
}

#[test]
fn missing_root_is_an_error() {
    let p = Project::new("missing");
    let err = index(&p.root.join("nowhere"), &p.db(), |_, _| {}).unwrap_err();
    assert!(format!("{err:#}").contains("no such directory"), "{err:#}");
    // And nothing was created for it.
    assert!(!p.db().exists());
}

#[test]
fn index_of_another_version_or_a_damaged_one_is_built_again() {
    let p = Project::sample("schema");
    p.index();
    let before = snapshot(&p.db());
    {
        let conn = Connection::open(p.db()).unwrap();
        conn.execute("UPDATE meta SET value='0' WHERE key='schema'", []).unwrap();
        conn.execute("DELETE FROM symbols", []).unwrap();
    }
    let stats = p.index();
    assert_eq!((stats.files_parsed, stats.files_removed), (6, 0));
    assert_eq!(snapshot(&p.db()), before);

    // Not a database at all.
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", p.db().display()));
    }
    std::fs::write(p.db(), b"this is not an index").unwrap();
    assert_eq!(p.index().files_parsed, 6);
    assert_eq!(snapshot(&p.db()), before);

    // An empty file, as an interrupted first run can leave.
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", p.db().display()));
    }
    std::fs::write(p.db(), b"").unwrap();
    assert_eq!(p.index().files_parsed, 6);
    assert_eq!(snapshot(&p.db()), before);
}

#[test]
fn index_file_can_live_anywhere() {
    let p = Project::sample("elsewhere");
    let db = p.path("out dir/ñ/custom.db");
    let stats = index(&p.root, &db, |_, _| {}).unwrap();
    assert_eq!(stats.files_parsed, 6);
    // Only the index's own folder gets an ignore file.
    assert!(!p.path("out dir/ñ/.gitignore").exists());
    assert!(!p.path(".lightdroid").exists());
    let idx = crate::query::Index::open(&db).unwrap();
    assert_eq!(idx.root, p.root);
    assert_eq!(idx.stats().unwrap().files, 6);
    // An ignore file that is there is left alone.
    std::fs::create_dir_all(p.path(".lightdroid")).unwrap();
    std::fs::write(p.path(".lightdroid/.gitignore"), "mine\n").unwrap();
    p.index();
    assert_eq!(std::fs::read_to_string(p.path(".lightdroid/.gitignore")).unwrap(), "mine\n");
}

#[test]
fn many_files_are_all_indexed_and_progress_is_reported() {
    let p = Project::new("many");
    for i in 0..520 {
        p.write(&format!("src/pkg{}/Type{i}.kt", i % 7), &format!("class Type{i} : Base\nval v{i} = Shared.make()\n"));
    }
    let mut calls = Vec::new();
    let stats = index(&p.root, &p.db(), |done, total| calls.push((done, total))).unwrap();
    assert_eq!((stats.files_seen, stats.files_parsed, stats.symbols), (520, 520, 1040));
    assert_eq!(calls, [(500, 520), (520, 520)]);
    let idx = p.open();
    assert_eq!(idx.impls("Base", None).unwrap().len(), 520);
    let (hits, total) = idx.refs("Shared", None, None, 10_000).unwrap();
    assert_eq!((hits.len(), total), (520, 520));
    // In path order, whatever order the files were parsed in.
    assert!(hits.windows(2).all(|w| w[0].path < w[1].path));
    let (hits, total) = idx.refs("make", None, None, 7).unwrap();
    assert_eq!((hits.len(), total), (7, 520));
    assert_eq!(snapshot(&p.db()), snapshot(&p.full_index("full.db")));
}

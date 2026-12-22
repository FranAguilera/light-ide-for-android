use super::*;

#[test]
fn labels_are_the_part_that_tells_branches_apart() {
    for (branch, short) in [
        ("fix/login-bug", "login"),
        ("fix/inside", "inside"),
        ("feature/sync-batching", "sync"),
        ("main", "main"),
        ("feature/add-login", "login"),
        ("feature/add-logout", "logout"),
        ("Fix_The_Crash_on_start", "Crash_on"),
        ("fix/add-tabs", "add-tabs"),
        ("add-internationalisation", "interna…"),
        ("fix-1234", "1234"),
        ("release/v0.9.0", "v0.9.0"),
        ("PROJ-1336-support-the-dark-theme", "1336"),
        ("feature/proj-1336/dark-theme", "1336"),
        ("fran/PROJ-1336", "1336"),
        ("feature/proj-1232-part-1-adding-models", "1232-1"),
        ("feature/proj-1232-part-2-adding-logic", "1232-2"),
        ("PROJ-1232-pt3", "1232-3"),
        ("PROJ-1232/2-logic", "1232-2"),
        ("PROJ-1232-adding-part", "1232"),
        ("PROJ-1234567-part-12", "1234567"),
        ("fix/login-2", "login-2"),
        ("support-the-dark-theme", "dark"),
        ("user/a-b-c", "a-b-c"),
        ("internationalisation", "interna…"),
        ("日本語のブランチ名です", "日本語のブラン…"),
        ("trailing/", "trailing"),
        ("", ""),
    ] {
        assert_eq!(label(branch), short, "{branch}");
    }
}

#[test]
fn a_branch_keeps_its_colour() {
    assert_eq!(colour("fix/login-bug"), colour("fix/login-bug"));
    let used: std::collections::HashSet<_> = (0..200).map(|i| colour(&format!("fix/{i}"))).collect();
    assert_eq!(used.len(), COLOURS.len(), "all of them are used");
}

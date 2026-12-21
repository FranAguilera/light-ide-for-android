use super::*;

fn project(path: &str, name: &str, branch: &str) -> Project {
    Project { path: path.into(), name: name.into(), branch: branch.into(), missing: false }
}

#[test]
fn the_last_opened_is_first_and_listed_once() {
    let mut list = Vec::new();
    for path in ["/a", "/b", "/a"] {
        opened(&mut list, project(path, path, ""));
    }
    assert_eq!(list.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["/a", "/b"]);
    for i in 0..40 {
        opened(&mut list, project(&format!("/{i}"), "x", ""));
    }
    assert_eq!((list.len(), list[0].path.to_str()), (MOST, Some("/39")));
}

#[test]
fn projects_come_back_from_the_settings() {
    let list = vec![project("/a b/ñ", "Jam Tuner", "fix/login"), project("/c", "c", "")];
    assert_eq!(from_text(&to_text(&list)), list);
    assert_eq!(from_text(&to_text(&[project("/t", "a\tb\nc", "m")])), [project("/t", "a b c", "m")]);
    assert_eq!(to_text(&[project("/a\tb", "x", "")]), "");
    assert_eq!(from_text("\n\t\nonly-a-path\n/x\tname"), [project("/x", "name", "")]);
}

#[test]
fn what_is_read_again_replaces_what_was_known() {
    let dir = std::env::temp_dir().join(format!("lightdroid-projects-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("app/.git")).unwrap();
    std::fs::write(dir.join("app/.git/HEAD"), "ref: refs/heads/fix/login\n").unwrap();
    std::fs::write(dir.join("app/settings.gradle.kts"), "rootProject.name = \"Tuner\"\n").unwrap();
    let (app, gone) = (dir.join("app"), dir.join("gone"));
    let mut list = vec![project(app.to_str().unwrap(), "old", "main"), project(gone.to_str().unwrap(), "Gone", "dev")];
    let found = vec![Project::read(&gone), Project::read(&app), Project::read(&dir)];
    refreshed(&mut list, found);
    assert_eq!(list[0], project(app.to_str().unwrap(), "Tuner", "fix/login"));
    // Its name is kept for when it is back.
    assert_eq!((list[1].name.as_str(), list[1].missing, list.len()), ("Gone", true, 2));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_home_folder_is_shortened() {
    assert_eq!(shown(Path::new("/Users/me/dev/app"), "/Users/me"), "~/dev/app");
    assert_eq!(shown(Path::new("/Users/me"), "/Users/me"), "~");
    assert_eq!(shown(Path::new("/Users/meg/app"), "/Users/me"), "/Users/meg/app");
    assert_eq!(shown(Path::new("/x"), ""), "/x");
}

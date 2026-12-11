//! What "New" in the project tree writes: file names and starting contents.

use crate::tree::NewKind;
use std::path::{Path, PathBuf};

pub fn label(kind: NewKind) -> &'static str {
    match kind {
        NewKind::KotlinClass => "Kotlin Class",
        NewKind::KotlinInterface => "Kotlin Interface",
        NewKind::KotlinDataClass => "Kotlin Data Class",
        NewKind::KotlinEnum => "Kotlin Enum Class",
        NewKind::KotlinObject => "Kotlin Object",
        NewKind::KotlinFile => "Kotlin File",
        NewKind::JavaClass => "Java Class",
        NewKind::JavaInterface => "Java Interface",
        NewKind::JavaEnum => "Java Enum",
        NewKind::XmlResource => "XML File",
        NewKind::File => "File",
        NewKind::Directory => "Package / Directory",
    }
}

pub fn hint(kind: NewKind) -> &'static str {
    match kind {
        NewKind::XmlResource => "File name, such as activity_main",
        NewKind::File => "File name with its extension",
        NewKind::Directory => "Name, such as data.repository",
        _ => "Name",
    }
}

/// The package a source directory stands for: what follows the last `java` or
/// `kotlin` folder below `src`. `None` outside a source root.
pub fn package_of(dir: &Path) -> Option<String> {
    let parts: Vec<String> = dir.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    let root = parts.iter().rposition(|p| p == "java" || p == "kotlin")?;
    parts[..root].iter().any(|p| p == "src").then(|| parts[root + 1..].join("."))
}

/// The folders a new directory called `name` makes, below the one it is made
/// in: `a.b.c` is a package when `package` is set, nested folders. A name
/// that would land anywhere else (`..`, an absolute path, `.cache` as a
/// package) is refused.
pub fn directory(name: &str, package: bool) -> Result<PathBuf, String> {
    use std::path::Component;
    let nested = PathBuf::from(if package { name.replace('.', "/") } else { name.to_string() });
    let mut parts = nested.components().peekable();
    if parts.peek().is_none() || !parts.all(|c| matches!(c, Component::Normal(_))) {
        return Err(format!("“{name}” is not a name for a folder here"));
    }
    Ok(nested.components().collect())
}

/// File name and contents for a new file called `name` in `dir`.
pub fn template(kind: NewKind, name: &str, dir: &Path) -> Result<(String, String), String> {
    let stem = |ext: &str| name.strip_suffix(ext).unwrap_or(name).to_string();
    let identifier = |stem: &str| {
        let ok = !stem.is_empty()
            && !stem.as_bytes()[0].is_ascii_digit()
            && stem.chars().all(|c| c.is_alphanumeric() || c == '_');
        if ok {
            Ok(())
        } else {
            Err(format!("“{stem}” is not a valid name: use letters, digits and _"))
        }
    };
    if name.contains('/') {
        return Err("Enter a name without slashes".to_string());
    }
    let package = package_of(dir).filter(|p| !p.is_empty());
    let kotlin = |body: &str| {
        let stem = stem(".kt");
        identifier(&stem)?;
        let header = package.as_ref().map(|p| format!("package {p}\n\n")).unwrap_or_default();
        Ok((format!("{stem}.kt"), format!("{header}{}", body.replace("NAME", &stem))))
    };
    let java = |body: &str| {
        let stem = stem(".java");
        identifier(&stem)?;
        let header = package.as_ref().map(|p| format!("package {p};\n\n")).unwrap_or_default();
        Ok((format!("{stem}.java"), format!("{header}{}", body.replace("NAME", &stem))))
    };
    match kind {
        NewKind::KotlinClass => kotlin("class NAME {\n}\n"),
        NewKind::KotlinInterface => kotlin("interface NAME {\n}\n"),
        NewKind::KotlinDataClass => kotlin("data class NAME(\n)\n"),
        NewKind::KotlinEnum => kotlin("enum class NAME {\n}\n"),
        NewKind::KotlinObject => kotlin("object NAME {\n}\n"),
        NewKind::KotlinFile => kotlin(""),
        NewKind::JavaClass => java("public class NAME {\n}\n"),
        NewKind::JavaInterface => java("public interface NAME {\n}\n"),
        NewKind::JavaEnum => java("public enum NAME {\n}\n"),
        NewKind::XmlResource => {
            let stem = stem(".xml");
            const NS: &str = "xmlns:android=\"http://schemas.android.com/apk/res/android\"";
            // The kind of resource follows from the folder: layout, values-night, ...
            let folder = dir.file_name().unwrap_or_default().to_string_lossy().to_string();
            let body = match folder.split('-').next().unwrap_or("") {
                "layout" => format!(
                    "<LinearLayout {NS}\n    android:layout_width=\"match_parent\"\n    \
                     android:layout_height=\"match_parent\"\n    android:orientation=\"vertical\">\n\n</LinearLayout>\n"
                ),
                "values" => "<resources>\n</resources>\n".to_string(),
                "drawable" => format!("<shape {NS}\n    android:shape=\"rectangle\">\n\n</shape>\n"),
                "menu" => format!("<menu {NS}>\n\n</menu>\n"),
                _ => String::new(),
            };
            Ok((format!("{stem}.xml"), format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n{body}")))
        }
        NewKind::File => Ok((name.to_string(), String::new())),
        NewKind::Directory => Err("Not a file".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages_and_templates() {
        let src = Path::new("/p/app/src/main/java/com/example/data");
        assert_eq!(package_of(src).as_deref(), Some("com.example.data"));
        assert_eq!(package_of(Path::new("/p/app/src/main/kotlin")).as_deref(), Some(""));
        assert_eq!(package_of(Path::new("/p/app/src/main/res/layout")), None);
        assert_eq!(package_of(Path::new("/p/java/tools")), None, "not below src");

        let (file, text) = template(NewKind::KotlinDataClass, "User", src).unwrap();
        assert_eq!((file.as_str(), text.as_str()), ("User.kt", "package com.example.data\n\ndata class User(\n)\n"));
        let (file, text) = template(NewKind::KotlinInterface, "Repo.kt", src).unwrap();
        assert_eq!((file.as_str(), text.as_str()), ("Repo.kt", "package com.example.data\n\ninterface Repo {\n}\n"));
        let (file, text) = template(NewKind::JavaClass, "Old", src).unwrap();
        assert_eq!(
            (file.as_str(), text.as_str()),
            ("Old.java", "package com.example.data;\n\npublic class Old {\n}\n")
        );
        let (_, text) = template(NewKind::KotlinFile, "Util", Path::new("/p/scripts")).unwrap();
        assert_eq!(text, "", "no package outside a source root");
        assert!(template(NewKind::KotlinClass, "9lives", src).is_err());
        assert!(template(NewKind::KotlinClass, "a/b", src).is_err());

        let (file, text) =
            template(NewKind::XmlResource, "strings", Path::new("/p/app/src/main/res/values-night")).unwrap();
        assert_eq!(file, "strings.xml");
        assert!(text.ends_with("<resources>\n</resources>\n"));
        let (file, text) = template(NewKind::File, "notes.md", src).unwrap();
        assert_eq!((file.as_str(), text.as_str()), ("notes.md", ""));
    }

    use crate::fuzz::Rng;

    const KOTLIN: [NewKind; 6] = [
        NewKind::KotlinClass,
        NewKind::KotlinInterface,
        NewKind::KotlinDataClass,
        NewKind::KotlinEnum,
        NewKind::KotlinObject,
        NewKind::KotlinFile,
    ];
    const JAVA: [NewKind; 3] = [NewKind::JavaClass, NewKind::JavaInterface, NewKind::JavaEnum];

    #[test]
    fn packages_from_paths() {
        let package = |dir: &str| package_of(Path::new(dir));
        assert_eq!(package("app/src/main/java/a/b").as_deref(), Some("a.b"), "a path from the project works too");
        assert_eq!(package("/p/app/src/test/kotlin/a").as_deref(), Some("a"));
        assert_eq!(package("/p/app/src/main/java/com/java/util").as_deref(), Some("util"), "the last java folder");
        assert_eq!(package("/p/src/main/kotlin/java/a"), Some("a".to_string()));
        assert_eq!(package("/p/app/src/main/javax/a"), None, "a longer name is another folder");
        assert_eq!(package("/p/app/src/main"), None);
        assert_eq!(package("/p/java/src/a"), None, "src has to come first");
        assert_eq!(package("/p/src/main/java/é/日本").as_deref(), Some("é.日本"));
        assert_eq!(package(""), None);
        assert_eq!(package("/"), None);
    }

    #[test]
    fn every_kind_has_a_template() {
        let src = Path::new("/p/app/src/main/kotlin/dev/app");
        let made = |kind, name: &str| template(kind, name, src).unwrap();
        assert_eq!(made(NewKind::KotlinClass, "A"), ("A.kt".into(), "package dev.app\n\nclass A {\n}\n".into()));
        assert_eq!(made(NewKind::KotlinEnum, "A"), ("A.kt".into(), "package dev.app\n\nenum class A {\n}\n".into()));
        assert_eq!(made(NewKind::KotlinObject, "A"), ("A.kt".into(), "package dev.app\n\nobject A {\n}\n".into()));
        assert_eq!(made(NewKind::KotlinFile, "util"), ("util.kt".into(), "package dev.app\n\n".into()));
        assert_eq!(
            made(NewKind::JavaInterface, "A.java"),
            ("A.java".into(), "package dev.app;\n\npublic interface A {\n}\n".into())
        );
        assert_eq!(made(NewKind::JavaEnum, "A"), ("A.java".into(), "package dev.app;\n\npublic enum A {\n}\n".into()));
        // Names in other alphabets are names; the name stands wherever the template has it.
        assert_eq!(made(NewKind::KotlinClass, "Größe_2").1, "package dev.app\n\nclass Größe_2 {\n}\n");
        assert_eq!(made(NewKind::KotlinClass, "NAME").1, "package dev.app\n\nclass NAME {\n}\n");
        // Right at the source root there is no package to name.
        let (_, text) = template(NewKind::JavaClass, "A", Path::new("/p/app/src/main/java")).unwrap();
        assert_eq!(text, "public class A {\n}\n");
        assert_eq!(template(NewKind::Directory, "a", src), Err("Not a file".to_string()));
        for kind in NewKind::ALL {
            assert!(!label(kind).is_empty() && !hint(kind).is_empty());
        }
    }

    #[test]
    fn names_that_are_not_names() {
        let src = Path::new("/p/app/src/main/java/a");
        let bad = [
            "",
            ".kt",
            ".java",
            "9a",
            "a b",
            "a-b",
            "a.b",
            "A.kt.kt",
            "a$b",
            "..",
            ".",
            "a\n",
            "\u{1F600}",
            "a\0",
            " A",
        ];
        for name in bad {
            for kind in KOTLIN.into_iter().chain(JAVA) {
                assert!(template(kind, name, src).is_err(), "{kind:?} {name:?}");
            }
        }
        // The other language's extension is not taken off: it is part of a bad name.
        assert!(template(NewKind::KotlinClass, "A.java", src).is_err());
        assert!(template(NewKind::JavaClass, "A.kt", src).is_err());
        // A slash, wherever it is and whatever the kind: the file goes in this folder.
        for name in ["a/b", "/a", "a/", "../a", "/", "/etc/passwd", "~/a", "./a"] {
            for kind in NewKind::ALL {
                assert!(template(kind, name, src).is_err(), "{kind:?} {name:?}");
            }
        }
        let message = template(NewKind::KotlinClass, "9lives", src).unwrap_err();
        assert!(message.contains("9lives"), "{message}");
    }

    #[test]
    fn resources_follow_their_folder() {
        let made = |folder: &str, name: &str| {
            template(NewKind::XmlResource, name, &Path::new("/p/app/src/main/res").join(folder))
        };
        const HEAD: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n";
        let (file, text) = made("layout", "activity_main").unwrap();
        assert_eq!(file, "activity_main.xml");
        assert!(
            text.starts_with(&format!("{HEAD}<LinearLayout xmlns:android=")) && text.ends_with("</LinearLayout>\n")
        );
        assert!(made("layout-land", "a.xml").unwrap().1.contains("<LinearLayout"), "a qualifier changes nothing");
        assert_eq!(made("layout-land", "a.xml").unwrap().0, "a.xml");
        assert_eq!(made("values", "colors").unwrap().1, format!("{HEAD}<resources>\n</resources>\n"));
        assert!(made("drawable-v24", "bg").unwrap().1.contains("<shape xmlns:android="));
        assert!(made("menu", "main")
            .unwrap()
            .1
            .ends_with("<menu xmlns:android=\"http://schemas.android.com/apk/res/android\">\n\n</menu>\n"));
        assert_eq!(made("xml", "paths").unwrap().1, HEAD, "any other folder gets the heading alone");
        assert_eq!(made("layouts", "a").unwrap().1, HEAD);
        assert_eq!(template(NewKind::XmlResource, "a", Path::new("/")).unwrap().1, HEAD);
        assert_eq!(template(NewKind::XmlResource, "a", Path::new("")).unwrap().1, HEAD);
    }

    #[test]
    fn new_folders_stay_in_their_folder() {
        let ok = |name: &str, package: bool| directory(name, package).map(|p| p.to_string_lossy().to_string());
        assert_eq!(ok("data", false).as_deref(), Ok("data"));
        assert_eq!(ok("data.repository", true).as_deref(), Ok("data/repository"), "a package is nested folders");
        assert_eq!(ok("data.repository", false).as_deref(), Ok("data.repository"), "anywhere else a dot is a dot");
        assert_eq!(ok("values-night", false).as_deref(), Ok("values-night"));
        assert_eq!(ok(".github", false).as_deref(), Ok(".github"));
        assert_eq!(ok("a/b", false).as_deref(), Ok("a/b"), "several levels at once are fine");
        assert_eq!(ok("日本.é", true).as_deref(), Ok("日本/é"));
        assert_eq!(ok("...", false).as_deref(), Ok("..."));
        // Up, out, or nowhere.
        for name in ["", "..", "../x", "a/../../x", "a/..", "/", "/tmp/x", "//x", ".", "./a"] {
            assert!(directory(name, false).is_err(), "{name:?}");
        }
        // As a package, dots only part the names: there is no way up to spell.
        assert_eq!(ok("a/../../x", true).as_deref(), Ok("a/x"));
        for name in ["", "..", "../x", "/", "/tmp/x", "//x", ".", "./a"] {
            assert!(directory(name, true).is_err(), "{name:?} as a package");
        }
        // As a package, a leading dot would make the name start at the top of the disk.
        for name in [".cache", "..a", "...", ".a.b"] {
            assert!(directory(name, true).is_err(), "{name:?} as a package");
        }
        let joined = |name: &str| Path::new("/p/src/main/java").join(directory(name, true).unwrap());
        assert_eq!(joined("a..b"), Path::new("/p/src/main/java/a/b"));
        assert_eq!(joined("a.b."), Path::new("/p/src/main/java/a/b"));
    }

    #[test]
    fn fuzz_new_names_never_leave_the_folder() {
        const PIECES: &[&str] = &[
            "a",
            "B",
            "Foo",
            "9",
            "_",
            ".",
            "..",
            "/",
            "//",
            "\\",
            "~",
            " ",
            "-",
            ".kt",
            ".java",
            ".xml",
            "é",
            "日本",
            "\u{1F600}",
            "\0",
            "\n",
            "NAME",
            "$",
            ":",
            "src",
            "java",
        ];
        const SEED: u64 = 0xF11E;
        let mut rng = Rng::new(SEED);
        let dir = Path::new("/p/app/src/main/java/a");
        for round in 0..3000 {
            let note = format!("seed {SEED:#x} round {round}");
            let name = rng.text(PIECES, 6);
            for kind in NewKind::ALL {
                let Ok((file, text)) = template(kind, &name, dir) else { continue };
                assert!(!file.contains('/'), "{note}: {kind:?} {name:?} gives {file:?}");
                if kind != NewKind::File && kind != NewKind::XmlResource {
                    let stem = file.rsplit_once('.').unwrap().0;
                    assert!(
                        !stem.is_empty() && stem.chars().all(|c| c.is_alphanumeric() || c == '_'),
                        "{note}: {file:?}"
                    );
                    assert!(text.starts_with("package a"), "{note}");
                }
            }
            for package in [false, true] {
                let Ok(nested) = directory(&name, package) else { continue };
                // Worked out by hand: no step of the path goes up or starts again from the top.
                let target = dir.join(&nested);
                let mut depth = 0i32;
                for part in nested.to_string_lossy().split('/') {
                    match part {
                        "" | "." => {}
                        ".." => depth -= 1,
                        _ => depth += 1,
                    }
                    assert!(depth >= 0, "{note}: {name:?} goes up");
                }
                assert!(depth > 0 && target.starts_with(dir) && target != dir, "{note}: {name:?} gives {target:?}");
            }
            let _ = package_of(Path::new(&name));
        }
    }
}

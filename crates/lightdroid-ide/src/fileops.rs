//! What "New" in the project tree writes: file names and starting contents.

use crate::tree::NewKind;
use std::path::Path;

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
}

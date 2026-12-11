//! Best-effort reading of module dependencies from Gradle build files.
//! Text scanning only: Gradle itself is never run.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawDep {
    /// `implementation`, `api`, ... or empty when unknown.
    pub config: String,
    pub target: DepTarget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DepTarget {
    /// `project(":core:network")`
    Path(String),
    /// `projects.core.network` (type-safe accessor)
    Accessor(String),
}

/// Module name for a directory relative to the repo root: `core/network` -> `:core:network`.
pub fn module_name(rel_dir: &str) -> String {
    if rel_dir.is_empty() {
        ":".to_string()
    } else {
        format!(":{}", rel_dir.replace(['/', '\\'], ":"))
    }
}

pub fn parse_deps(text: &str) -> Vec<RawDep> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("//") || line.starts_with('*') || line.starts_with("/*") {
            continue;
        }
        let config: String = line.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        let config = if !config.is_empty()
            && line[config.len()..].starts_with(['(', ' ', '"', '\''])
            && !matches!(config.as_str(), "project" | "projects" | "include" | "val" | "var" | "def")
        {
            config
        } else {
            String::new()
        };

        let mut rest = line;
        while let Some(pos) = rest.find("project(") {
            let before_ok = !rest[..pos].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_');
            let after = &rest[pos + "project(".len()..];
            if before_ok {
                if let Some(path) = quoted_path(after) {
                    out.push(RawDep { config: config.clone(), target: DepTarget::Path(path) });
                }
            }
            rest = after;
        }

        let mut rest = line;
        while let Some(pos) = rest.find("projects.") {
            let before_ok =
                !rest[..pos].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.');
            let after = &rest[pos + "projects.".len()..];
            let acc: String = after.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.').collect();
            let acc = acc.trim_end_matches('.');
            let acc = acc.strip_suffix(".dependencyProject").unwrap_or(acc).trim_end_matches('.');
            if before_ok && !acc.is_empty() {
                out.push(RawDep { config: config.clone(), target: DepTarget::Accessor(acc.to_string()) });
            }
            rest = after;
        }
    }
    out
}

/// Reads `":a:b"` / `path = ":a:b"` / `':a:b'` at the start of `s`.
fn quoted_path(s: &str) -> Option<String> {
    let s = s.trim_start();
    let s = match s.strip_prefix("path") {
        Some(r) => r.trim_start().strip_prefix(['=', ':'])?.trim_start(),
        None => s,
    };
    let quote = s.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let body = &s[1..];
    let end = body.find(quote)?;
    let path = &body[..end];
    if path.is_empty() || path.contains('$') {
        return None;
    }
    Some(if path.starts_with(':') { path.to_string() } else { format!(":{path}") })
}

fn accessor_key(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, '-' | '_'))
        .map(|c| if c == ':' { '.' } else { c.to_ascii_lowercase() })
        .collect::<String>()
        .trim_matches('.')
        .to_string()
}

/// Maps what a build file says (`project(":x")`, `projects.x`) to an indexed
/// module. Module names here come from directories; Gradle project paths can
/// differ (a `settings.gradle` may include `feature/pay/impl` as `:pay-impl`),
/// so when there is no exact match the nearest module with a matching name
/// ending is used.
pub struct Resolver {
    names: Vec<(String, String)>,
    exact: HashMap<String, usize>,
    by_key: HashMap<String, usize>,
}

fn common_segments(a: &str, b: &str) -> usize {
    a.split(':').zip(b.split(':')).take_while(|(x, y)| x == y).count()
}

impl Resolver {
    pub fn new<'a>(modules: impl Iterator<Item = &'a str>) -> Resolver {
        let names: Vec<(String, String)> = modules.map(|m| (m.to_string(), accessor_key(m))).collect();
        let exact = names.iter().enumerate().map(|(i, n)| (n.0.clone(), i)).collect();
        let by_key = names.iter().enumerate().map(|(i, n)| (n.1.clone(), i)).collect();
        Resolver { names, exact, by_key }
    }

    fn nearest(&self, from: &str, matches: impl Fn(&(String, String)) -> bool) -> Option<&str> {
        self.names
            .iter()
            .filter(|n| matches(n))
            .max_by_key(|n| (common_segments(from, &n.0), std::cmp::Reverse(n.0.len())))
            .map(|n| n.0.as_str())
    }

    /// `from` is the module whose build file mentions `target`.
    pub fn resolve(&self, from: &str, target: &DepTarget) -> String {
        match target {
            DepTarget::Path(p) => {
                if self.exact.contains_key(p) {
                    return p.clone();
                }
                self.nearest(from, |n| n.0.ends_with(p.as_str())).unwrap_or(p).to_string()
            }
            DepTarget::Accessor(a) => {
                let key = accessor_key(a);
                if let Some(&i) = self.by_key.get(&key) {
                    return self.names[i].0.clone();
                }
                let suffix = format!(".{key}");
                self.nearest(from, |n| n.1.ends_with(&suffix))
                    .map(str::to_string)
                    .unwrap_or_else(|| format!(":{}", a.replace('.', ":")))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dependency_styles() {
        let text = r#"
dependencies {
    implementation(project(":core:network"))
    api project(':core:model')
    testImplementation(project(path = ":test-utils", configuration = "x"))
    implementation(projects.feature.paymentsApi)
    // implementation(project(":ignored"))
    implementation(libs.okhttp)
    implementation(project(":dyn-$name"))
}
"#;
        let deps = parse_deps(text);
        assert_eq!(
            deps,
            vec![
                RawDep { config: "implementation".into(), target: DepTarget::Path(":core:network".into()) },
                RawDep { config: "api".into(), target: DepTarget::Path(":core:model".into()) },
                RawDep { config: "testImplementation".into(), target: DepTarget::Path(":test-utils".into()) },
                RawDep { config: "implementation".into(), target: DepTarget::Accessor("feature.paymentsApi".into()) },
            ]
        );
        let r = Resolver::new([":feature:payments-api", ":core:network"].into_iter());
        assert_eq!(r.resolve(":app", &deps[3].target), ":feature:payments-api");
        assert_eq!(r.resolve(":app", &deps[0].target), ":core:network");

        // Flat Gradle names resolve to the nearest directory-named module.
        let r = Resolver::new([":pay:pay-impl", ":copy:pay:pay-impl", ":copy:app", ":app"].into_iter());
        let flat = DepTarget::Path(":pay-impl".into());
        assert_eq!(r.resolve(":app", &flat), ":pay:pay-impl");
        assert_eq!(r.resolve(":copy:app", &flat), ":copy:pay:pay-impl");
        assert_eq!(r.resolve(":app", &DepTarget::Accessor("payImpl".into())), ":pay:pay-impl");
        assert_eq!(r.resolve(":app", &DepTarget::Path(":missing".into())), ":missing");
        assert_eq!(module_name("core/network"), ":core:network");
        assert_eq!(module_name(""), ":");
    }

    fn path(config: &str, target: &str) -> RawDep {
        RawDep { config: config.into(), target: DepTarget::Path(target.into()) }
    }

    fn accessor(config: &str, target: &str) -> RawDep {
        RawDep { config: config.into(), target: DepTarget::Accessor(target.into()) }
    }

    #[test]
    fn kotlin_dsl_configurations() {
        let text = r#"
plugins { id("com.android.library") }
dependencies {
    api(project(":core:model"))
    implementation(project(":core:network"))
    compileOnly(project(":stubs"))
    runtimeOnly(project(":runtime"))
    testImplementation(project(":core:testing"))
    androidTestImplementation(project(":core:ui-testing"))
    debugImplementation(project(":debug-tools"))
    kapt(project(":processor"))
    ksp(project(":ksp_processor"))
    implementation( project( ":spaced" ) )
    implementation(project(path = ":named"))
    implementation(project(path = ":shadow", configuration = "shadow"))
}
"#;
        assert_eq!(
            parse_deps(text),
            vec![
                path("api", ":core:model"),
                path("implementation", ":core:network"),
                path("compileOnly", ":stubs"),
                path("runtimeOnly", ":runtime"),
                path("testImplementation", ":core:testing"),
                path("androidTestImplementation", ":core:ui-testing"),
                path("debugImplementation", ":debug-tools"),
                path("kapt", ":processor"),
                path("ksp", ":ksp_processor"),
                path("implementation", ":spaced"),
                path("implementation", ":named"),
                path("implementation", ":shadow"),
            ]
        );
    }

    #[test]
    fn groovy_dsl_forms() {
        let text = "
dependencies {
    implementation project(':core:model')
    api project(\":core:network\")
    implementation project(path: ':core:db')
    testImplementation project(path: ':core:testing', configuration: 'default')
    implementation(project(':parens'))
    androidTestImplementation project(':a'), project(':b')
}
";
        assert_eq!(
            parse_deps(text),
            vec![
                path("implementation", ":core:model"),
                path("api", ":core:network"),
                path("implementation", ":core:db"),
                path("testImplementation", ":core:testing"),
                path("implementation", ":parens"),
                path("androidTestImplementation", ":a"),
                path("androidTestImplementation", ":b"),
            ]
        );
    }

    #[test]
    fn wrapped_dependencies_keep_the_outer_configuration() {
        let text = r#"
    implementation(platform(project(":bom")))
    testImplementation(testFixtures(project(":core:model")))
    api(platform(projects.build.bom))
    implementation(project(":with-block")) {
        exclude(group = "com.example")
    }
"#;
        assert_eq!(
            parse_deps(text),
            vec![
                path("implementation", ":bom"),
                path("testImplementation", ":core:model"),
                accessor("api", "build.bom"),
                path("implementation", ":with-block"),
            ]
        );
    }

    #[test]
    fn a_path_without_a_leading_colon_gets_one() {
        assert_eq!(parse_deps("implementation(project(\"core\"))"), vec![path("implementation", ":core")]);
        assert_eq!(parse_deps("api project('a:b')"), vec![path("api", ":a:b")]);
    }

    #[test]
    fn type_safe_accessors() {
        let text = r#"
    implementation(projects.app)
    implementation(projects.core.network)
    api(projects.feature.payApi)
    implementation(projects.core.network.dependencyProject)
    testImplementation(projects.core.test_utils) {
    implementation projects.groovy.style
"#;
        assert_eq!(
            parse_deps(text),
            vec![
                accessor("implementation", "app"),
                accessor("implementation", "core.network"),
                accessor("api", "feature.payApi"),
                accessor("implementation", "core.network"),
                accessor("testImplementation", "core.test_utils"),
                accessor("implementation", "groovy.style"),
            ]
        );
    }

    #[test]
    fn things_that_only_look_like_project_dependencies() {
        let text = r#"
subprojects.forEach { it.tasks.register("x") }
allprojects { repositories { google() } }
rootProject.name = "demo"
implementation(libs.projects.core)
implementation(subproject(":a"))
implementation(my_project(":b"))
implementation(project(name))
implementation(project(":dyn-$name"))
implementation(project(":dyn-${name}"))
implementation(project(""))
implementation(project(":unterminated))
implementation(project())
implementation(projects.)
implementation("com.squareup.okhttp3:okhttp:4.12.0")
evaluationDependsOn(":other")
include(":app", ":core:model")
include ':app', ':lib'
"#;
        assert_eq!(parse_deps(text), vec![]);
    }

    #[test]
    fn commented_out_lines_are_skipped() {
        let text = r#"
// implementation(project(":a"))
    // api(projects.b)
/* implementation(project(":c")) */
/*
 * implementation(project(":d"))
 * api(projects.e)
 */
implementation(project(":kept"))
"#;
        assert_eq!(parse_deps(text), vec![path("implementation", ":kept")]);
    }

    #[test]
    fn dependency_split_over_lines_is_found_without_its_configuration() {
        // Lines are read one at a time, so the configuration on the line
        // above is not seen.
        let text = "implementation(\n    project(\":core:network\")\n)\napi(\n    projects.core.model,\n)\n";
        assert_eq!(parse_deps(text), vec![path("", ":core:network"), accessor("", "core.model")]);
    }

    #[test]
    fn words_that_are_not_configurations_give_none() {
        assert_eq!(parse_deps("val model = project(\":core:model\")"), vec![path("", ":core:model")]);
        assert_eq!(parse_deps("def model = project(':core:model')"), vec![path("", ":core:model")]);
        assert_eq!(parse_deps("project(\":core:model\")"), vec![path("", ":core:model")]);
        assert_eq!(parse_deps("\"implementation\"(project(\":core:model\"))"), vec![path("", ":core:model")]);
        assert_eq!(parse_deps("projects.core.model"), vec![accessor("", "core.model")]);
    }

    #[test]
    fn crlf_tabs_and_non_ascii_text() {
        let text = "dependencies {\r\n\timplementation(project(\":core:model\"))\r\n\tapi(projects.core.ui)\r\n}\r\n";
        assert_eq!(parse_deps(text), vec![path("implementation", ":core:model"), accessor("api", "core.ui")]);
        let text = "// módulo de señales ✓\nimplementación(project(\":señales\")) // ✓\n";
        assert_eq!(parse_deps(text), vec![path("implementación", ":señales")]);
    }

    #[test]
    fn empty_and_blank_build_files() {
        assert_eq!(parse_deps(""), vec![]);
        assert_eq!(parse_deps("\n\n   \n\t\n"), vec![]);
        assert_eq!(parse_deps("dependencies {\n}\n"), vec![]);
    }

    #[test]
    fn quoted_path_forms() {
        assert_eq!(quoted_path("\":a:b\"))"), Some(":a:b".to_string()));
        assert_eq!(quoted_path("':a:b')"), Some(":a:b".to_string()));
        assert_eq!(quoted_path("  \":a\""), Some(":a".to_string()));
        assert_eq!(quoted_path("path = \":a\""), Some(":a".to_string()));
        assert_eq!(quoted_path("path: ':a'"), Some(":a".to_string()));
        assert_eq!(quoted_path("path=':a'"), Some(":a".to_string()));
        assert_eq!(quoted_path("a"), None);
        assert_eq!(quoted_path(""), None);
        assert_eq!(quoted_path("\""), None);
        assert_eq!(quoted_path("\"\""), None);
        assert_eq!(quoted_path("\":a'"), None);
        assert_eq!(quoted_path("path \":a\""), None);
        assert_eq!(quoted_path("\"$x\""), None);
    }

    #[test]
    fn module_names_from_directories() {
        assert_eq!(module_name("app"), ":app");
        assert_eq!(module_name("feature/pay/pay-impl"), ":feature:pay:pay-impl");
        assert_eq!(module_name("windows\\style\\dir"), ":windows:style:dir");
        assert_eq!(module_name("my app/módulo"), ":my app:módulo");
    }

    #[test]
    fn accessor_keys_ignore_case_dashes_and_underscores() {
        assert_eq!(accessor_key(":feature:pay-api"), "feature.payapi");
        assert_eq!(accessor_key("feature.payApi"), "feature.payapi");
        assert_eq!(accessor_key(":core_ui"), "coreui");
        assert_eq!(accessor_key(":"), "");
        assert_eq!(accessor_key(""), "");
    }

    #[test]
    fn resolver_matches_accessors_to_directory_names() {
        let modules = [":", ":app", ":core:network", ":core:test_utils", ":feature:pay:pay-api", ":feature:pay-impl"];
        let r = Resolver::new(modules.into_iter());
        let acc = |from: &str, a: &str| r.resolve(from, &DepTarget::Accessor(a.into()));
        assert_eq!(acc(":app", "app"), ":app");
        assert_eq!(acc(":app", "core.network"), ":core:network");
        assert_eq!(acc(":app", "core.testUtils"), ":core:test_utils");
        assert_eq!(acc(":app", "feature.payImpl"), ":feature:pay-impl");
        assert_eq!(acc(":app", "feature.pay.payApi"), ":feature:pay:pay-api");
        // Only the end of the path given: the one module that ends so.
        assert_eq!(acc(":app", "pay.payApi"), ":feature:pay:pay-api");
        assert_eq!(acc(":app", "payApi"), ":feature:pay:pay-api");
        // Part of a segment is not a match.
        assert_eq!(acc(":app", "api"), ":api");
        assert_eq!(acc(":app", "missing.module"), ":missing:module");
    }

    #[test]
    fn resolver_matches_paths() {
        let modules = [":app", ":core:network", ":libs:core:network", ":feature:pay-impl"];
        let r = Resolver::new(modules.into_iter());
        let p = |from: &str, path: &str| r.resolve(from, &DepTarget::Path(path.into()));
        // An exact name wins over a longer one with the same ending.
        assert_eq!(p(":libs:app", ":core:network"), ":core:network");
        assert_eq!(p(":app", ":pay-impl"), ":feature:pay-impl");
        // Only whole segments: `:impl` is not the end of `:pay-impl`.
        assert_eq!(p(":app", ":impl"), ":impl");
        // Among several, the one that shares most of the path with the asker,
        // then the shortest.
        assert_eq!(p(":libs:x", ":network"), ":libs:core:network");
        assert_eq!(p(":app", ":network"), ":core:network");
        assert_eq!(p(":app", ":nowhere"), ":nowhere");
    }

    #[test]
    fn resolver_without_modules_passes_targets_through() {
        let r = Resolver::new(std::iter::empty());
        assert_eq!(r.resolve(":app", &DepTarget::Path(":core:model".into())), ":core:model");
        assert_eq!(r.resolve(":app", &DepTarget::Accessor("core.model".into())), ":core:model");
    }

    const BUILD_FILE: &str = r#"
plugins {
    id("com.android.library")
    alias(libs.plugins.kotlin.android)
}

android {
    namespace = "com.example.pay"
    defaultConfig { minSdk = 24 }
}

dependencies {
    api(project(":core:model"))
    implementation(project(path = ":core:network", configuration = "default"))
    implementation(projects.feature.payApi)
    implementation(projects.core.ui.dependencyProject)
    // implementation(project(":ignored"))
    /* api(projects.alsoIgnored) */
    testImplementation(testFixtures(project(":core:testing")))
    implementation project(':groovy:style')
    implementation(libs.okhttp)
    implementation(
        project(":wrapped")
    )
}
"#;

    #[test]
    fn fuzz_damaged_build_files_never_panic() {
        use crate::fuzz::Rng;
        let pieces = [
            "project(",
            "projects.",
            "project",
            "projects",
            "path",
            " = ",
            ": ",
            "\"",
            "'",
            ":",
            ".",
            "(",
            ")",
            "{",
            "}",
            "\n",
            "\r\n",
            " ",
            "\t",
            "//",
            "/*",
            "*/",
            "*",
            "$",
            "implementation",
            "api",
            "val ",
            "include",
            "a",
            "core",
            "payApi",
            "dependencyProject",
            ".dependencyProject",
            "é",
            "\u{1F600}",
            "-",
            "_",
            ",",
        ];
        let modules = [":", ":app", ":core:model", ":core:network", ":feature:pay-api", ":core:ui", ":wrapped"];
        let resolver = Resolver::new(modules.into_iter());
        for seed in 0..4 {
            let mut rng = Rng::new(seed);
            for round in 0..1500 {
                let text = match rng.below(3) {
                    0 => rng.text(&pieces, 60),
                    1 => rng.damage(BUILD_FILE),
                    _ => {
                        let once = rng.damage(BUILD_FILE);
                        rng.damage(&once)
                    }
                };
                for dep in parse_deps(&text) {
                    let at = format!("seed {seed} round {round}: {dep:?}");
                    // A configuration is one word.
                    assert!(dep.config.chars().all(|c| c.is_alphanumeric() || c == '_'), "{at}");
                    match &dep.target {
                        DepTarget::Path(p) => {
                            assert!(p.starts_with(':') && !p.contains('$'), "{at}");
                            assert!(p.len() > 1 || p == ":", "{at}");
                            assert!(!p.contains('\n'), "{at}");
                        }
                        DepTarget::Accessor(a) => {
                            assert!(!a.is_empty() && !a.ends_with('.'), "{at}");
                            assert!(a.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.'), "{at}");
                        }
                    }
                    let resolved = resolver.resolve(":app", &dep.target);
                    assert!(resolved.starts_with(':'), "{at} resolved to {resolved:?}");
                }
            }
        }
    }

    #[test]
    fn fuzz_resolver_agrees_with_itself() {
        use crate::fuzz::Rng;
        let segments = ["app", "core", "pay", "pay-api", "pay_api", "payApi", "impl", "ui", "é"];
        for seed in 0..4 {
            let mut rng = Rng::new(seed);
            for round in 0..500 {
                let mut modules: Vec<String> = (0..rng.below(8))
                    .map(|_| (0..1 + rng.below(3)).map(|_| format!(":{}", rng.pick(&segments))).collect())
                    .collect();
                modules.sort();
                modules.dedup();
                let r = Resolver::new(modules.iter().map(String::as_str));
                for m in &modules {
                    // A module's own full name always resolves to itself, from anywhere.
                    let from = if modules.is_empty() { ":" } else { rng.pick(&modules).as_str() };
                    let got = r.resolve(from, &DepTarget::Path(m.clone()));
                    assert_eq!(&got, m, "seed {seed} round {round}: modules {modules:?}");
                }
                let target: String = (0..1 + rng.below(3)).map(|_| format!(":{}", rng.pick(&segments))).collect();
                let got = r.resolve(":app", &DepTarget::Path(target.clone()));
                // What comes back is the target itself or a module that ends with it.
                assert!(
                    got == target || (modules.contains(&got) && got.ends_with(&target)),
                    "seed {seed} round {round}: {target} resolved to {got} among {modules:?}"
                );
            }
        }
    }
}

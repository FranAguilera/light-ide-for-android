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
            let acc = acc.strip_suffix(".dependencyProject").unwrap_or(acc);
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
}

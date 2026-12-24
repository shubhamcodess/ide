//! Run and debug lenses for one file: a lens above each test class and test
//! method (from discovery) and above each `main` the JVM can launch (from
//! the file's own source). Lenses say what would run; running tests goes
//! through `test.run`, launching a `main` and debugging arrive with the run
//! manager and debugger (Phase 5).

use serde_json::{Value, json};

use crate::Discovery;
use crate::parse::{Class, Lang, Method, TypeKind, Unit};

/// How a `main` starts.
fn java_main(m: &Method) -> Option<&'static str> {
    if m.name != "main" || !m.returns_void || m.private || m.is_abstract {
        return None;
    }
    match (m.params, m.first_param.as_deref()) {
        (0, _) => Some("instance"),
        (1, Some(p)) if p.contains("String") && (p.contains('[') || p.contains("...")) => {
            Some(if m.is_static && m.public {
                "static"
            } else {
                "instance"
            })
        }
        _ => None,
    }
}

fn kotlin_main(m: &Method) -> bool {
    m.name == "main"
        && m.returns_void
        && !m.private
        && !m.is_abstract
        && match (m.params, m.first_param.as_deref()) {
            (0, _) => true,
            (1, Some(p)) => p.contains("Array<String>") || p.starts_with("vararg"),
            _ => false,
        }
}

/// Kotlin's class name for top-level declarations of `file_stem.kt`.
fn kotlin_facade(stem: &str) -> String {
    let mut chars: Vec<char> = stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if let Some(first) = chars.first_mut() {
        *first = first.to_ascii_uppercase();
    }
    format!("{}Kt", chars.into_iter().collect::<String>())
}

fn qualified(package: Option<&str>, name: &str) -> String {
    match package {
        Some(p) if !p.is_empty() => format!("{p}.{name}"),
        _ => name.to_owned(),
    }
}

/// Mains in a class and its static nested classes; `outer` is the binary
/// name prefix (`a.Outer$`).
fn class_mains(lang: Lang, c: &Class, outer: &str, out: &mut Vec<(u32, String, &'static str)>) {
    let binary = format!("{outer}{}", c.name);
    for m in &c.methods {
        let how = match lang {
            Lang::Java => java_main(m),
            // `object App { @JvmStatic fun main(...) }`.
            Lang::Kotlin => (c.kind == TypeKind::Other
                && m.anns.iter().any(|a| a.simple() == "JvmStatic")
                && kotlin_main(m))
            .then_some("static"),
        };
        if let Some(how) = how {
            out.push((m.line, binary.clone(), how));
        }
    }
    for n in &c.nested {
        if n.is_static {
            class_mains(lang, n, &format!("{binary}$"), out);
        }
    }
}

/// `(line, main class, how)` for each launchable `main` in a parsed file.
#[must_use]
pub fn mains(lang: Lang, unit: &Unit, file_stem: &str) -> Vec<(u32, String, &'static str)> {
    let mut out = Vec::new();
    let pkg = unit.package.as_deref();
    for c in &unit.classes {
        class_mains(lang, c, &qualified(pkg, ""), &mut out);
    }
    if lang == Lang::Kotlin {
        let facade = unit
            .jvm_name
            .clone()
            .unwrap_or_else(|| kotlin_facade(file_stem));
        for f in unit.functions.iter().filter(|f| kotlin_main(f)) {
            out.push((f.line, qualified(pkg, &facade), "static"));
        }
    }
    out.sort();
    out
}

/// Lenses for `rel` (a file relative to `root`): tests from `found` (already
/// limited to that file), mains from `unit`. `main_module` names the build
/// module that holds the file.
#[must_use]
pub fn lenses(
    root: &std::path::Path,
    rel: &str,
    found: &Discovery,
    mains: &[(u32, String, &'static str)],
    main_module: Option<&str>,
) -> Vec<Value> {
    let mut out = Vec::new();
    for m in &found.modules {
        for c in &m.classes {
            let run = |method: Option<&str>, debug: bool| {
                json!({
                    "command": "test.run",
                    "params": { "path": root, "tests": [{ "module": m.module, "class": c.id, "method": method }], "debug": debug },
                })
            };
            out.push(json!({
                "line": c.line,
                "kind": "test_class",
                "title": format!("Run tests in {}", c.name),
                "target": { "module": m.module, "class": c.id },
                "disabled": c.disabled,
                "run": run(None, false),
                "debug": run(None, true),
            }));
            // Kotest picks single tests by name only through its own filters,
            // so a spec gets one lens for the whole class.
            for t in c
                .methods
                .iter()
                .filter(|t| t.file == rel && t.framework != crate::discover::Framework::Kotest)
            {
                out.push(json!({
                    "line": t.line,
                    "kind": "test_method",
                    "title": format!("Run {}", t.display.as_deref().unwrap_or(&t.name)),
                    "target": { "module": m.module, "class": c.id, "method": t.name },
                    "disabled": t.disabled,
                    "run": run(Some(&t.name), false),
                    "debug": run(Some(&t.name), true),
                }));
            }
        }
    }
    for (line, class, how) in mains {
        let simple = class.rsplit(['.', '$']).next().unwrap_or(class);
        out.push(json!({
            "line": line,
            "kind": "main",
            "title": format!("Run {simple}"),
            "target": { "module": main_module, "main_class": class, "launch": how },
            "disabled": null,
            "run": null,
            "debug": null,
        }));
    }
    out.sort_by_key(|l| l["line"].as_u64().unwrap_or(0));
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn parse(lang: Lang, src: &str) -> Unit {
        let mut p = tree_sitter::Parser::new();
        crate::parse::parse(&mut p, lang, src).unwrap()
    }

    #[test]
    fn java_mains() {
        let u = parse(
            Lang::Java,
            "package a;\npublic class App {\n  public static void main(String[] args) {}\n  static class Inner { public static void main(String... a) {} }\n  class NotStatic { public static void main(String[] a) {} }\n}\nclass Modern {\n  void main() {}\n  private static void main(String[] a, int b) {}\n}\nclass NotMain { public static int main(String[] a) { return 0; } }\n",
        );
        let m = mains(Lang::Java, &u, "App");
        assert_eq!(
            m,
            vec![
                (2, "a.App".to_owned(), "static"),
                (3, "a.App$Inner".to_owned(), "static"),
                (7, "a.Modern".to_owned(), "instance"),
            ]
        );
    }

    #[test]
    fn kotlin_mains() {
        let u = parse(
            Lang::Kotlin,
            "package a.b\nfun main(args: Array<String>) {}\nprivate fun helper(): Int = 1\nobject Tool {\n  @JvmStatic fun main(args: Array<String>) {}\n}\n",
        );
        assert_eq!(
            mains(Lang::Kotlin, &u, "server-app"),
            vec![
                (1, "a.b.Server_appKt".to_owned(), "static"),
                (4, "a.b.Tool".to_owned(), "static"),
            ]
        );
        let u = parse(
            Lang::Kotlin,
            "@file:JvmName(\"Boot\")\npackage a\nfun main() {}\nfun main(x: Int): Int = x\n",
        );
        assert_eq!(
            mains(Lang::Kotlin, &u, "app"),
            vec![(2, "a.Boot".to_owned(), "static")]
        );
    }
}

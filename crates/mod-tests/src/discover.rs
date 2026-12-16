//! Finding tests: which classes and methods JUnit 5, JUnit 4, JUnit 3,
//! TestNG or kotlin.test would run, from the parsed declarations of a
//! module's test sources. Annotation names are resolved through the file's
//! imports, so a `@Test` from an unrelated library is not taken for a test.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::parse::{Ann, Class, Method, TypeKind, Unit};

/// A test framework.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Framework {
    /// JUnit Jupiter (JUnit 5 and later).
    Junit5,
    /// JUnit 4.
    Junit4,
    /// JUnit 3 (`extends TestCase`, `testXxx` methods).
    Junit3,
    /// TestNG.
    Testng,
    /// kotlin.test annotations (run by the JUnit or TestNG engine underneath).
    Kotlintest,
    /// Kotest specs (`FunSpec`, `StringSpec`, …), run on the JUnit Platform.
    Kotest,
}

/// What a test method is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TestKind {
    /// A single test.
    Test,
    /// Runs once per argument set.
    Parameterized,
    /// Runs a fixed number of times.
    Repeated,
    /// Produces tests at run time.
    Factory,
    /// A template filled in by an extension.
    Template,
}

/// A test method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestMethod {
    /// Method name as the JVM sees it.
    pub name: String,
    /// `@DisplayName`, when it is a plain string.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    /// 0-based line of the declaration (in `file`).
    pub line: u32,
    /// Kind.
    pub kind: TestKind,
    /// Framework.
    pub framework: Framework,
    /// Disabled, with the reason when one is given (`""` when none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<String>,
    /// Declared in this supertype, not in the class itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inherited_from: Option<String>,
    /// File it is declared in, relative to the worktree.
    pub file: String,
}

/// A class with tests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestClass {
    /// Binary name (`a.b.Outer$Inner`), as runners and reports use it.
    pub id: String,
    /// Simple name.
    pub name: String,
    /// File, relative to the worktree, `/` separators.
    pub file: String,
    /// 0-based line of the declaration.
    pub line: u32,
    /// Framework of most of its tests.
    pub framework: Framework,
    /// `@DisplayName`, when it is a plain string.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    /// Disabled as a whole, with the reason (`""` when none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<String>,
    /// Binary name of the enclosing class, for JUnit 5 `@Nested` classes,
    /// which run as part of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nested_in: Option<String>,
    /// Tests.
    pub methods: Vec<TestMethod>,
}

/// A parsed file of a module.
#[derive(Debug, Clone)]
pub struct SourceFile {
    /// Relative path, `/` separators.
    pub rel: String,
    /// Declarations.
    pub unit: std::sync::Arc<Unit>,
}

const ANN_TESTS: &[(&str, Framework, TestKind)] = &[
    (
        "org.junit.jupiter.api.Test",
        Framework::Junit5,
        TestKind::Test,
    ),
    (
        "org.junit.jupiter.params.ParameterizedTest",
        Framework::Junit5,
        TestKind::Parameterized,
    ),
    (
        "org.junit.jupiter.api.RepeatedTest",
        Framework::Junit5,
        TestKind::Repeated,
    ),
    (
        "org.junit.jupiter.api.TestFactory",
        Framework::Junit5,
        TestKind::Factory,
    ),
    (
        "org.junit.jupiter.api.TestTemplate",
        Framework::Junit5,
        TestKind::Template,
    ),
    ("org.junit.Test", Framework::Junit4, TestKind::Test),
    (
        "org.testng.annotations.Test",
        Framework::Testng,
        TestKind::Test,
    ),
    ("kotlin.test.Test", Framework::Kotlintest, TestKind::Test),
];

const ANN_DISABLED: &[&str] = &[
    "org.junit.jupiter.api.Disabled",
    "org.junit.Ignore",
    "kotlin.test.Ignore",
];
const ANN_NESTED: &str = "org.junit.jupiter.api.Nested";
const ANN_DISPLAY: &str = "org.junit.jupiter.api.DisplayName";
const TESTNG_PREFIX: &str = "org.testng.annotations.";
const JUNIT3_BASES: &[&str] = &["junit.framework.TestCase"];
const KOTEST_STYLES: &str = "io.kotest.core.spec.style.";

/// Name resolution inside one file.
struct Scope<'u> {
    unit: &'u Unit,
}

impl Scope<'_> {
    /// Fully qualified names `written` may stand for, most likely first.
    fn candidates(&self, written: &str) -> Vec<String> {
        if written.contains('.') {
            let mut out = vec![written.to_owned()];
            // `Outer.Inner` relative to an import of `Outer`.
            if let Some((head, tail)) = written.split_once('.') {
                for i in &self.unit.imports {
                    if !i.wildcard && i.path.rsplit('.').next() == Some(head) {
                        out.push(format!("{}.{tail}", i.path));
                    }
                }
            }
            return out;
        }
        let mut out = Vec::new();
        for i in &self.unit.imports {
            if !i.wildcard && i.path.rsplit('.').next() == Some(written) {
                out.push(i.path.clone());
            }
        }
        for i in &self.unit.imports {
            if i.wildcard {
                out.push(format!("{}.{written}", i.path));
            }
        }
        if let Some(p) = &self.unit.package {
            out.push(format!("{p}.{written}"));
        }
        out.push(written.to_owned());
        out
    }

    fn resolves_to(&self, ann: &Ann, fqn: &str) -> bool {
        self.candidates(&ann.name).iter().any(|c| c == fqn)
    }

    fn test_ann<'a>(&self, anns: &'a [Ann]) -> Option<(Framework, TestKind, &'a Ann)> {
        anns.iter().find_map(|a| {
            let c = self.candidates(&a.name);
            ANN_TESTS
                .iter()
                .find(|(fqn, _, _)| c.iter().any(|x| x == fqn))
                .map(|(_, f, k)| (*f, *k, a))
        })
    }

    fn disabled(&self, anns: &[Ann]) -> Option<String> {
        anns.iter().find_map(|a| {
            ANN_DISABLED
                .iter()
                .any(|d| self.resolves_to(a, d))
                .then(|| a.arg("value").map(string_value).unwrap_or_default())
        })
    }

    fn display(&self, anns: &[Ann]) -> Option<String> {
        anns.iter()
            .find(|a| self.resolves_to(a, ANN_DISPLAY))
            .and_then(|a| a.arg("value"))
            .map(string_value)
            .filter(|s| !s.is_empty())
    }

    fn testng_config(&self, anns: &[Ann]) -> bool {
        anns.iter().any(|a| {
            self.candidates(&a.name).iter().any(|c| {
                c.strip_prefix(TESTNG_PREFIX)
                    .is_some_and(|rest| rest != "Test" && rest != "Ignore")
            })
        })
    }
}

/// The text of a string literal, or `""` when it is not a plain one.
fn string_value(src: &str) -> String {
    let t = src.trim();
    t.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .filter(|s| !s.contains("\"") && !s.contains('$'))
        .map(|s| s.replace("\\\"", "\""))
        .unwrap_or_default()
}

/// One declared type with what discovery needs, before inheritance.
#[derive(Debug, Clone)]
struct Decl {
    id: String,
    fqn: String,
    file: usize,
    class: Class,
    outer: Option<String>,
    own: Vec<TestMethod>,
    framework_hint: Option<Framework>,
}

/// Finds the tests among `files` (one module's test sources).
#[must_use]
pub fn discover(files: &[SourceFile]) -> Vec<TestClass> {
    let mut decls: Vec<Decl> = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let scope = Scope { unit: &f.unit };
        let pkg = f.unit.package.clone();
        for c in &f.unit.classes {
            collect(&scope, &f.rel, i, c, pkg.as_deref(), None, None, &mut decls);
        }
    }
    let by_fqn: HashMap<&str, usize> = decls
        .iter()
        .enumerate()
        .map(|(i, d)| (d.fqn.as_str(), i))
        .collect();
    let mut by_simple: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, d) in decls.iter().enumerate() {
        by_simple.entry(d.class.name.as_str()).or_default().push(i);
    }
    let resolve_super = |from: &Decl, written: &str| -> Option<usize> {
        let scope = Scope {
            unit: &files[from.file].unit,
        };
        for c in scope.candidates(written) {
            if let Some(&i) = by_fqn.get(c.as_str()) {
                return Some(i);
            }
        }
        // A sibling nested type (`Outer.Base` written as `Base`).
        if let Some(outer) = &from.outer {
            let fqn = format!("{}.{written}", outer.replace('$', "."));
            if let Some(&i) = by_fqn.get(fqn.as_str()) {
                return Some(i);
            }
        }
        match by_simple.get(written.rsplit('.').next().unwrap_or(written)) {
            Some(v) if v.len() == 1 => v.first().copied(),
            _ => None,
        }
    };
    let mut out = Vec::new();
    for (i, d) in decls.iter().enumerate() {
        if d.class.kind != TypeKind::Class || d.class.is_abstract {
            continue;
        }
        let scope = Scope {
            unit: &files[d.file].unit,
        };
        let mut methods = d.own.clone();
        let mut seen: HashSet<String> = d.class.methods.iter().map(|m| m.name.clone()).collect();
        let mut queue: Vec<usize> = d
            .class
            .supers
            .iter()
            .filter_map(|s| resolve_super(d, s))
            .collect();
        let mut visited: HashSet<usize> = HashSet::from([i]);
        let mut junit3 = d.class.supers.iter().any(|s| {
            scope
                .candidates(s)
                .iter()
                .any(|c| JUNIT3_BASES.contains(&c.as_str()))
        });
        let is_kotest = |sc: &Scope<'_>, supers: &[String]| {
            supers.iter().any(|s| {
                sc.candidates(s)
                    .iter()
                    .any(|c| c.starts_with(KOTEST_STYLES))
            })
        };
        let mut kotest = is_kotest(&scope, &d.class.supers);
        while let Some(j) = queue.pop() {
            if !visited.insert(j) || visited.len() > 32 {
                continue;
            }
            let Some(base) = decls.get(j) else { continue };
            let base_scope = Scope {
                unit: &files[base.file].unit,
            };
            kotest |= is_kotest(&base_scope, &base.class.supers);
            junit3 |= base.class.supers.iter().any(|s| {
                base_scope
                    .candidates(s)
                    .iter()
                    .any(|c| JUNIT3_BASES.contains(&c.as_str()))
            });
            for m in &base.own {
                if seen.insert(m.name.clone()) {
                    let mut m = m.clone();
                    m.inherited_from = Some(base.id.clone());
                    methods.push(m);
                }
            }
            for m in &base.class.methods {
                seen.insert(m.name.clone());
            }
            queue.extend(
                base.class
                    .supers
                    .iter()
                    .filter_map(|s| resolve_super(base, s)),
            );
        }
        if junit3 && methods.is_empty() {
            methods.extend(junit3_methods(&d.class, &files[d.file].rel));
        }
        let nested_in = d.outer.clone().filter(|_| {
            !d.class.is_static
                && d.class
                    .anns
                    .iter()
                    .any(|a| scope.resolves_to(a, ANN_NESTED))
        });
        if kotest && methods.is_empty() {
            methods.extend(d.class.spec_tests.iter().map(|t| TestMethod {
                name: t.name.clone(),
                display:
                    (!t.path.is_empty()).then(|| format!("{} > {}", t.path.join(" > "), t.name)),
                line: t.line,
                kind: TestKind::Test,
                framework: Framework::Kotest,
                disabled: t.disabled.then(String::new),
                inherited_from: None,
                file: files[d.file].rel.clone(),
            }));
        }
        if methods.is_empty() && !kotest {
            continue;
        }
        let framework = d
            .framework_hint
            .or_else(|| kotest.then_some(Framework::Kotest))
            .or_else(|| methods.first().map(|m| m.framework))
            .unwrap_or(Framework::Junit5);
        out.push(TestClass {
            id: d.id.clone(),
            name: d.class.name.clone(),
            file: files[d.file].rel.clone(),
            line: d.class.line,
            framework,
            display: scope.display(&d.class.anns),
            disabled: scope.disabled(&d.class.anns),
            nested_in,
            methods,
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

#[allow(clippy::too_many_arguments)]
fn collect(
    scope: &Scope<'_>,
    rel: &str,
    file: usize,
    c: &Class,
    pkg: Option<&str>,
    outer_id: Option<&str>,
    outer_fqn: Option<&str>,
    out: &mut Vec<Decl>,
) {
    let (id, fqn) = match (outer_id, outer_fqn) {
        (Some(oi), Some(of)) => (format!("{oi}${}", c.name), format!("{of}.{}", c.name)),
        _ => {
            let fqn = pkg.map_or_else(|| c.name.clone(), |p| format!("{p}.{}", c.name));
            (fqn.clone(), fqn)
        }
    };
    let class_testng = c.anns.iter().find_map(|a| {
        scope
            .test_ann(std::slice::from_ref(a))
            .filter(|(f, _, _)| *f == Framework::Testng)
            .map(|(_, _, a)| a.clone())
    });
    let mut own = Vec::new();
    for m in &c.methods {
        if let Some(t) = test_method(scope, rel, m, class_testng.as_ref()) {
            own.push(t);
        }
    }
    out.push(Decl {
        id: id.clone(),
        fqn: fqn.clone(),
        file,
        class: c.clone(),
        outer: outer_id.map(str::to_owned),
        own,
        framework_hint: class_testng.map(|_| Framework::Testng),
    });
    for n in &c.nested {
        collect(scope, rel, file, n, pkg, Some(&id), Some(&fqn), out);
    }
}

fn test_method(
    scope: &Scope<'_>,
    rel: &str,
    m: &Method,
    class_testng: Option<&Ann>,
) -> Option<TestMethod> {
    if m.is_static || m.private {
        return None;
    }
    let (framework, kind, ann) = match scope.test_ann(&m.anns) {
        Some((f, k, a)) => (f, k, Some(a)),
        // TestNG: `@Test` on the class makes every public method a test.
        None if class_testng.is_some() && m.public && !scope.testng_config(&m.anns) => {
            (Framework::Testng, TestKind::Test, class_testng)
        }
        None => return None,
    };
    let mut disabled = scope.disabled(&m.anns);
    if framework == Framework::Testng
        && ann
            .and_then(|a| a.arg("enabled"))
            .is_some_and(|v| v.trim() == "false")
    {
        disabled = Some(String::new());
    }
    Some(TestMethod {
        name: m.name.clone(),
        display: scope.display(&m.anns),
        line: m.line,
        kind,
        framework,
        disabled,
        inherited_from: None,
        file: rel.to_owned(),
    })
}

fn junit3_methods(c: &Class, rel: &str) -> Vec<TestMethod> {
    c.methods
        .iter()
        .filter(|m| {
            m.public
                && !m.is_static
                && m.params == 0
                && m.name.starts_with("test")
                && !m.is_abstract
        })
        .map(|m| TestMethod {
            name: m.name.clone(),
            display: None,
            line: m.line,
            kind: TestKind::Test,
            framework: Framework::Junit3,
            disabled: None,
            inherited_from: None,
            file: rel.to_owned(),
        })
        .collect()
}

/// Test sources under `dirs` (absolute), with paths relative to `root`.
#[must_use]
pub fn source_files(root: &Path, dirs: &[PathBuf]) -> Vec<(PathBuf, String)> {
    let mut out = BTreeMap::new();
    let mut stack: Vec<PathBuf> = dirs.to_vec();
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if !e.file_name().to_string_lossy().starts_with('.') {
                    stack.push(p);
                }
            } else if ft.is_file() && crate::parse::Lang::of(&p).is_some() {
                let rel = p
                    .strip_prefix(root)
                    .unwrap_or(&p)
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                out.insert(p, rel);
            }
        }
    }
    out.into_iter().collect()
}

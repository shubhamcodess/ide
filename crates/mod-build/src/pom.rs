//! A `pom.xml` as it is being edited: what its parents and BOMs give it, what is wrong in
//! it, what can be typed at a place, and where a name leads (ADR-0053).
//!
//! Parents and BOMs come from the checkout and from the libraries this computer has. When
//! one is not here, nothing is said about what it may hold.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::local::Local;
use crate::xml::{Tree, tree};

/// A problem, by bytes of the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// First byte.
    pub from: usize,
    /// After the last byte.
    pub to: usize,
    /// What is wrong.
    pub message: String,
    /// Not an error.
    pub warning: bool,
}

/// Something that can be typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Choice {
    /// What is shown.
    pub label: String,
    /// Beside it.
    pub detail: String,
    /// `element`, `library`, `version`, `property`, `value` or `module`.
    pub kind: &'static str,
    /// What is typed; `|` is where the cursor goes.
    pub insert: String,
}

/// Where a name leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The file.
    pub file: PathBuf,
    /// Byte in its text.
    pub at: usize,
}

/// A version a parent or BOM gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Managed {
    /// The version.
    pub version: String,
    /// `artifact version` of the pom it is in.
    pub by: String,
}

#[derive(Debug, Default)]
struct One {
    file: PathBuf,
    text: String,
    label: String,
}

/// What applies in a pom, with everything it inherits.
#[derive(Debug, Default)]
pub(crate) struct Applies {
    props: BTreeMap<String, String>,
    /// Where each property is written.
    places: HashMap<String, Target>,
    managed: HashMap<String, Managed>,
    /// The parents, the nearest first.
    parents: Vec<PathBuf>,
    /// Every parent and BOM was found.
    pub(crate) complete: bool,
}

const FAR: usize = 20;

fn fill(s: &str, props: &BTreeMap<String, String>) -> String {
    let mut out = s.to_owned();
    for _ in 0..12 {
        let Some(a) = out.find("${") else { break };
        let Some(n) = out.get(a..).and_then(|r| r.find('}')) else {
            break;
        };
        let Some(v) = out.get(a + 2..a + n).and_then(|k| props.get(k)) else {
            break;
        };
        out.replace_range(a..=a + n, &v.clone());
    }
    out
}

fn pom_in(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if Path::new(name).extension().is_some_and(|e| e == "xml") {
        p
    } else {
        p.join("pom.xml")
    }
}

/// `(group, artifact, version)` as written, the first two also from the parent.
fn own(t: &Tree<'_>) -> Option<(String, String, Option<String>)> {
    let p = t.root()?;
    let parent = t.child(p, "parent");
    let of = |n: &str| {
        t.text_of(p, n)
            .or_else(|| t.text_of(parent?, n))
            .map(str::to_owned)
    };
    Some((
        of("groupId")?,
        t.text_of(p, "artifactId")?.to_owned(),
        of("version"),
    ))
}

/// The file of the parent a pom names.
fn parent_file(file: &Path, t: &Tree<'_>, local: &Local) -> Option<PathBuf> {
    let p = t.child(t.root()?, "parent")?;
    let (g, a) = (t.text_of(p, "groupId")?, t.text_of(p, "artifactId")?);
    let v = t.text_of(p, "version");
    let near = match t.child(p, "relativePath") {
        Some(r) => Some(t.value(r).0).filter(|r| !r.is_empty()),
        None => Some("../pom.xml"),
    };
    if let Some(f) = near.and_then(|r| Some(pom_in(file.parent()?, r)))
        && let Ok(text) = std::fs::read_to_string(&f)
        && let Some(o) = own(&tree(&text))
        && (o.0 == g && o.1 == a)
        && (v.is_none() || o.2.as_deref() == v || v.is_some_and(|v| v.contains("${")))
    {
        return Some(f.canonicalize().unwrap_or(f));
    }
    local.pom(g, a, v?)
}

/// Follows parents and imported BOMs from the pom at `file`, whose text is `text`.
pub(crate) fn applies(file: &Path, text: &str, local: &Local, depth: usize) -> Applies {
    let mut out = Applies {
        complete: true,
        ..Applies::default()
    };
    let mut chain = vec![One {
        file: file.to_path_buf(),
        text: text.to_owned(),
        label: String::new(),
    }];
    // The pom and its parents, the nearest first.
    while let Some(last) = chain.last() {
        let t = tree(&last.text);
        if t.root().and_then(|r| t.child(r, "parent")).is_none() {
            break;
        }
        let next = parent_file(&last.file, &t, local)
            .filter(|f| chain.len() < FAR && !chain.iter().any(|c| c.file == *f));
        let Some((f, text)) = next.and_then(|f| {
            let text = std::fs::read_to_string(&f).ok()?;
            Some((f, text))
        }) else {
            out.complete = false;
            break;
        };
        out.parents.push(f.clone());
        chain.push(One {
            file: f,
            text,
            label: String::new(),
        });
    }
    for one in &mut chain {
        let t = tree(&one.text);
        if let Some((_, a, v)) = own(&t) {
            one.label = format!("{a} {}", v.unwrap_or_default()).trim().to_owned();
        }
    }
    // The farthest first: a nearer one writes over it.
    for one in chain.iter().rev() {
        let t = tree(&one.text);
        let Some(r) = t.root() else { continue };
        for p in t
            .child(r, "properties")
            .into_iter()
            .flat_map(|p| t.children(p))
        {
            let (v, at, _) = t.value(p);
            if let Some(e) = t.el(p) {
                out.props.insert(e.name.clone(), v.to_owned());
                out.places.insert(
                    e.name.clone(),
                    Target {
                        file: one.file.clone(),
                        at,
                    },
                );
            }
        }
    }
    if let Some(one) = chain.first() {
        let t = tree(&one.text);
        if let Some((g, a, v)) = own(&t) {
            let parent = t
                .root()
                .and_then(|r| t.child(r, "parent"))
                .and_then(|p| t.text_of(p, "version"));
            for (k, v) in [
                ("groupId", Some(g)),
                ("artifactId", Some(a)),
                ("version", v),
                ("parent.version", parent.map(str::to_owned)),
            ] {
                if let Some(v) = v {
                    out.props.insert(format!("project.{k}"), v.clone());
                    out.props.insert(format!("pom.{k}"), v);
                }
            }
        }
    }
    let mut boms = Vec::new();
    for one in &chain {
        let t = tree(&one.text);
        let list = t
            .root()
            .and_then(|r| t.path(r, &["dependencyManagement", "dependencies"]));
        for d in list.into_iter().flat_map(|l| t.children(l)) {
            let of = |n: &str| t.text_of(d, n).map(|v| fill(v, &out.props));
            let (Some(g), Some(a), Some(v)) = (of("groupId"), of("artifactId"), of("version"))
            else {
                continue;
            };
            if t.text_of(d, "scope") == Some("import") {
                boms.push((g, a, v));
            } else {
                out.managed
                    .entry(format!("{g}:{a}"))
                    .or_insert_with(|| Managed {
                        version: v,
                        by: one.label.clone(),
                    });
            }
        }
    }
    for (g, a, v) in boms {
        let found = local
            .pom(&g, &a, &v)
            .filter(|_| depth < 6)
            .and_then(|f| Some((std::fs::read_to_string(&f).ok()?, f)));
        let Some((text, f)) = found else {
            out.complete = false;
            continue;
        };
        let bom = applies(&f, &text, local, depth + 1);
        out.complete &= bom.complete;
        for (k, m) in bom.managed {
            out.managed.entry(k).or_insert(m);
        }
    }
    out
}

/// The version parents and BOMs give a library.
#[must_use]
pub fn managed(file: &Path, text: &str, local: &Local, key: &str) -> Option<Managed> {
    applies(file, text, local, 0).managed.get(key).cloned()
}

/// Names Maven, the shell or a plugin fill in, not a pom.
fn from_elsewhere(name: &str) -> bool {
    const STARTS: [&str; 14] = [
        "env.",
        "settings.",
        "project.",
        "pom.",
        "java.",
        "user.",
        "os.",
        "maven.",
        "file.",
        "line.",
        "path.",
        "sun.",
        "git.",
        "session.",
    ];
    STARTS.iter().any(|s| name.starts_with(s))
        || matches!(
            name,
            "revision" | "sha1" | "changelist" | "basedir" | "version" | "groupId" | "artifactId"
        )
}

/// What is wrong in the build model of a pom.
#[must_use]
pub fn check(file: &Path, text: &str, local: &Local) -> Vec<Problem> {
    let mut out = Vec::new();
    // Half-written XML is told by the XML check; elements would only be guessed here.
    if roxmltree::Document::parse(text).is_err() {
        return out;
    }
    let t = tree(text);
    let Some(root) = t
        .root()
        .filter(|r| t.el(*r).is_some_and(|e| e.name == "project"))
    else {
        return out;
    };
    let all = applies(file, text, local, 0);
    // Properties of profiles count when their profile runs, and `-D` ones always.
    let config = file
        .parent()
        .and_then(|d| std::fs::read_to_string(d.join(".mvn/maven.config")).ok())
        .unwrap_or_default();
    let mut extra = HashSet::new();
    let profiles: Vec<usize> = t
        .child(root, "profiles")
        .map(|p| t.children(p).collect())
        .unwrap_or_default();
    for p in &profiles {
        for e in t
            .child(*p, "properties")
            .into_iter()
            .flat_map(|p| t.children(p))
        {
            extra.extend(t.el(e).map(|e| e.name.clone()));
        }
    }
    for one in std::iter::once(&root).chain(&profiles) {
        for (path, may_miss) in [
            (&["dependencies"][..], true),
            (&["dependencyManagement", "dependencies"][..], false),
        ] {
            if let Some(list) = t.path(*one, path) {
                dependencies(&t, list, may_miss, &all, &mut out);
            }
        }
    }
    for (i, e) in t.els.iter().enumerate() {
        if !matches!(e.name.as_str(), "version" | "groupId" | "artifactId") || !all.complete {
            continue;
        }
        let (v, at, _) = t.value(i);
        let mut from = 0;
        while let Some(n) = v.get(from..).and_then(|r| r.find("${")) {
            let a = from + n;
            let Some(len) = v.get(a..).and_then(|r| r.find('}')) else {
                break;
            };
            let name = v.get(a + 2..a + len).unwrap_or_default();
            if !all.props.contains_key(name)
                && !extra.contains(name)
                && !from_elsewhere(name)
                && !config.contains(&format!("-D{name}"))
            {
                out.push(Problem {
                    from: at + a,
                    to: at + a + len + 1,
                    message: format!("There is no property `{name}` here or in the parents"),
                    warning: true,
                });
            }
            from = a + len;
        }
    }
    for m in t
        .child(root, "modules")
        .into_iter()
        .flat_map(|m| t.children(m))
    {
        let (v, from, to) = t.value(m);
        if v.is_empty() || v.contains("${") {
            continue;
        }
        if file.parent().is_some_and(|d| !pom_in(d, v).is_file()) {
            out.push(Problem {
                from,
                to,
                message: format!("There is no module here: `{v}` has no pom.xml"),
                warning: false,
            });
        }
    }
    out
}

fn dependencies(t: &Tree<'_>, list: usize, may_miss: bool, all: &Applies, out: &mut Vec<Problem>) {
    let mut seen: HashMap<String, usize> = HashMap::new();
    for d in t.children(list) {
        let Some(e) = t.el(d).filter(|e| e.name == "dependency") else {
            continue;
        };
        let head = (e.from, e.inner.0.max(e.from + 1));
        let mut say = |from, to, message: String, warning| {
            out.push(Problem {
                from,
                to,
                message,
                warning,
            });
        };
        let (g, a) = (t.text_of(d, "groupId"), t.text_of(d, "artifactId"));
        let (Some(g), Some(a)) = (g, a) else {
            let what = if g.is_none() { "groupId" } else { "artifactId" };
            say(
                head.0,
                head.1,
                format!("This dependency needs a `{what}`"),
                false,
            );
            continue;
        };
        let (g, a) = (fill(g, &all.props), fill(a, &all.props));
        let name = t.child(d, "artifactId").map_or(head, |i| {
            let v = t.value(i);
            (v.1, v.2)
        });
        let key = format!("{g}:{a}");
        if t.text_of(d, "version").is_none()
            && !key.contains("${")
            && (!may_miss || (all.complete && !all.managed.contains_key(&key)))
        {
            let why = if may_miss {
                format!("`{key}` needs a version: no parent or BOM gives it one")
            } else {
                format!("`{key}` needs a version: this list is where versions are given")
            };
            say(name.0, name.1, why, false);
        }
        let kind = |n: &str| t.text_of(d, n).unwrap_or_default().to_owned();
        let full = format!("{key}:{}:{}", kind("type"), kind("classifier"));
        if let Some(first) = seen.get(&full) {
            let line = t
                .text
                .get(..*first)
                .map_or(1, |s| s.matches('\n').count() + 1);
            say(
                name.0,
                name.1,
                format!("`{key}` is there already, on line {line}; the last one counts"),
                true,
            );
        } else {
            seen.insert(full, e.from);
        }
    }
}

const INSIDE: &[(&str, &[&str])] = &[
    (
        "project",
        &[
            "modelVersion",
            "parent",
            "groupId",
            "artifactId",
            "version",
            "packaging",
            "name",
            "description",
            "url",
            "properties",
            "dependencyManagement",
            "dependencies",
            "build",
            "modules",
            "repositories",
            "pluginRepositories",
            "profiles",
            "distributionManagement",
            "reporting",
            "licenses",
            "developers",
            "scm",
            "organization",
        ],
    ),
    (
        "parent",
        &["groupId", "artifactId", "version", "relativePath"],
    ),
    ("dependencyManagement", &["dependencies"]),
    ("dependencies", &["dependency"]),
    (
        "dependency",
        &[
            "groupId",
            "artifactId",
            "version",
            "scope",
            "type",
            "classifier",
            "optional",
            "exclusions",
        ],
    ),
    ("exclusions", &["exclusion"]),
    ("exclusion", &["groupId", "artifactId"]),
    (
        "build",
        &[
            "plugins",
            "pluginManagement",
            "finalName",
            "resources",
            "testResources",
            "sourceDirectory",
            "testSourceDirectory",
            "directory",
            "outputDirectory",
            "extensions",
            "defaultGoal",
            "filters",
        ],
    ),
    ("pluginManagement", &["plugins"]),
    ("plugins", &["plugin"]),
    (
        "plugin",
        &[
            "groupId",
            "artifactId",
            "version",
            "configuration",
            "executions",
            "dependencies",
            "extensions",
            "inherited",
        ],
    ),
    ("executions", &["execution"]),
    (
        "execution",
        &["id", "phase", "goals", "configuration", "inherited"],
    ),
    ("goals", &["goal"]),
    ("resources", &["resource"]),
    ("testResources", &["testResource"]),
    (
        "resource",
        &[
            "directory",
            "filtering",
            "includes",
            "excludes",
            "targetPath",
        ],
    ),
    (
        "testResource",
        &[
            "directory",
            "filtering",
            "includes",
            "excludes",
            "targetPath",
        ],
    ),
    ("includes", &["include"]),
    ("excludes", &["exclude"]),
    ("modules", &["module"]),
    ("profiles", &["profile"]),
    (
        "profile",
        &[
            "id",
            "activation",
            "properties",
            "dependencies",
            "dependencyManagement",
            "build",
            "modules",
            "repositories",
        ],
    ),
    (
        "activation",
        &["activeByDefault", "jdk", "os", "property", "file"],
    ),
    ("repositories", &["repository"]),
    ("pluginRepositories", &["pluginRepository"]),
    (
        "repository",
        &["id", "name", "url", "releases", "snapshots", "layout"],
    ),
    (
        "pluginRepository",
        &["id", "name", "url", "releases", "snapshots", "layout"],
    ),
    ("releases", &["enabled", "updatePolicy", "checksumPolicy"]),
    ("snapshots", &["enabled", "updatePolicy", "checksumPolicy"]),
    (
        "distributionManagement",
        &["repository", "snapshotRepository", "site"],
    ),
];

/// Elements that may stand more than once beside each other.
const MANY: &[&str] = &[
    "dependency",
    "exclusion",
    "plugin",
    "execution",
    "goal",
    "resource",
    "testResource",
    "include",
    "exclude",
    "module",
    "profile",
    "repository",
    "pluginRepository",
    "license",
    "developer",
];

fn values(name: &str) -> &'static [&'static str] {
    match name {
        "scope" => &["compile", "provided", "runtime", "test", "import", "system"],
        "packaging" => &["jar", "war", "pom", "ear", "maven-plugin"],
        "type" => &["jar", "pom", "test-jar", "war", "zip"],
        "optional" | "filtering" | "enabled" | "activeByDefault" | "inherited" | "extensions" => {
            &["true", "false"]
        }
        "phase" => &[
            "validate",
            "initialize",
            "generate-sources",
            "process-sources",
            "generate-resources",
            "process-resources",
            "compile",
            "process-classes",
            "generate-test-sources",
            "test-compile",
            "test",
            "prepare-package",
            "package",
            "pre-integration-test",
            "integration-test",
            "post-integration-test",
            "verify",
            "install",
            "deploy",
            "clean",
            "site",
            "none",
        ],
        _ => &[],
    }
}

/// How an element is typed: with what always belongs in it.
fn template(name: &str, lead: &str) -> String {
    let inside: &[&str] = match name {
        "dependency" | "plugin" | "exclusion" => &["groupId", "artifactId"],
        "parent" => &["groupId", "artifactId", "version"],
        "execution" => &["id", "phase"],
        _ => &[],
    };
    if inside.is_empty() {
        let holds = INSIDE.iter().any(|(n, _)| *n == name)
            || matches!(name, "properties" | "configuration");
        if holds {
            return format!("<{name}>\n{lead}    |\n{lead}</{name}>");
        }
        return format!("<{name}>|</{name}>");
    }
    let mut out = format!("<{name}>");
    for (i, n) in inside.iter().enumerate() {
        let cursor = if i == 0 { "|" } else { "" };
        out.push_str(&format!("\n{lead}    <{n}>{cursor}</{n}>"));
    }
    out.push_str(&format!("\n{lead}</{name}>"));
    out
}

/// Most entries of one answer.
const MOST: usize = 200;

/// What can be typed at `at`: the bytes it takes the place of, and the choices.
#[must_use]
pub fn complete(file: &Path, text: &str, at: usize, local: &Local) -> (usize, usize, Vec<Choice>) {
    let none = (at, at, Vec::new());
    let t = tree(text);
    let before = text.get(..at).unwrap_or_default();
    let line = before.rfind('\n').map_or(0, |i| i + 1);
    let lead: String = before
        .get(line..)
        .unwrap_or_default()
        .chars()
        .take_while(|c| c.is_whitespace())
        .collect();
    let word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
    let from = at
        - before
            .chars()
            .rev()
            .take_while(|c| word(*c))
            .map(char::len_utf8)
            .sum::<usize>();
    let typed = text.get(from..at).unwrap_or_default().to_lowercase();
    let tag = before.get(..from).is_some_and(|b| b.ends_with('<'));
    let start = if tag { from - 1 } else { from };
    let Some(here) = t.around(start) else {
        return none;
    };
    let Some(el) = t.el(here) else { return none };
    let names = t.names(here);
    let inside = INSIDE.iter().find(|(n, _)| *n == el.name).map(|(_, l)| *l);
    if let Some(list) = inside {
        // Between elements only, not in the middle of one.
        let there: HashSet<&str> = t
            .children(here)
            .filter_map(|c| t.el(c).map(|e| e.name.as_str()))
            .collect();
        let end = if tag && text.get(at..).is_some_and(|r| r.starts_with('>')) {
            at + 1
        } else {
            at
        };
        let choices = list
            .iter()
            .filter(|n| MANY.contains(n) || !there.contains(**n))
            .filter(|n| n.to_lowercase().contains(&typed))
            .map(|n| Choice {
                label: (*n).to_owned(),
                detail: String::new(),
                kind: "element",
                insert: template(n, &lead),
            })
            .collect();
        return (start, end, choices);
    }
    if tag {
        return none;
    }
    // In a value: from its start, up to its end.
    let (_, a, b) = t.value(here);
    let (a, b) = (a.min(at), b.max(at));
    if text.get(a..b).is_some_and(|v| v.contains('\n')) {
        return none;
    }
    let head = text.get(a..at).unwrap_or_default();
    let all = applies(file, text, local, 0);
    // `${` asks for a property.
    if let Some(n) = head
        .rfind("${")
        .filter(|n| head.get(*n..).is_some_and(|h| !h.contains('}')))
    {
        let from = a + n;
        let part = head.get(n + 2..).unwrap_or_default().to_lowercase();
        let end = text
            .get(at..b)
            .and_then(|r| r.find('}'))
            .map_or(at, |i| at + i + 1);
        let mut choices: Vec<Choice> = all
            .props
            .iter()
            .filter(|(k, _)| !k.starts_with("pom.") && k.to_lowercase().contains(&part))
            .map(|(k, v)| Choice {
                label: format!("${{{k}}}"),
                detail: v.clone(),
                kind: "property",
                insert: format!("${{{k}}}|"),
            })
            .collect();
        choices.truncate(MOST);
        return (from, end, choices);
    }
    let low = head.to_lowercase();
    let mut choices = Vec::new();
    let mut add = |label: &str, detail: &str, kind: &'static str| {
        choices.push(Choice {
            label: label.to_owned(),
            detail: detail.to_owned(),
            kind,
            insert: format!("{label}|"),
        });
    };
    let around = el.parent;
    let near = |n: &str| {
        around
            .and_then(|p| t.text_of(p, n))
            .map(|v| fill(v, &all.props))
    };
    match el.name.as_str() {
        "groupId" => {
            let artifact = near("artifactId");
            let mut last = "";
            let list = local.libraries();
            for l in list.iter() {
                if l.group != last
                    && l.group.to_lowercase().contains(&low)
                    && artifact.as_ref().is_none_or(|a| *a == l.artifact)
                {
                    add(&l.group, "", "library");
                    last = &l.group;
                }
            }
        }
        "artifactId" => {
            let group = near("groupId");
            for l in local.libraries().iter() {
                if group.as_ref().is_none_or(|g| *g == l.group)
                    && l.artifact.to_lowercase().contains(&low)
                {
                    let given = all.managed.get(&format!("{}:{}", l.group, l.artifact));
                    let v = given.map(|m| m.version.as_str());
                    let detail = v
                        .or(l.versions.first().map(String::as_str))
                        .unwrap_or_default();
                    add(&l.artifact, detail, "library");
                }
            }
        }
        "version"
            if names
                .get(1)
                .is_some_and(|n| matches!(*n, "dependency" | "plugin" | "parent")) =>
        {
            let group = near("groupId").or_else(|| {
                (names.get(1) == Some(&"plugin")).then(|| "org.apache.maven.plugins".to_owned())
            });
            if let (Some(g), Some(a)) = (group, near("artifactId")) {
                let given = all.managed.get(&format!("{g}:{a}")).cloned();
                for v in local.versions(&g, &a) {
                    let note = given
                        .as_ref()
                        .filter(|m| m.version == v)
                        .map(|m| format!("given by {}", m.by));
                    add(&v, note.as_deref().unwrap_or("on this computer"), "version");
                }
            }
        }
        "module" => {
            if let Some(dir) = file.parent() {
                let mut found: Vec<String> = std::fs::read_dir(dir)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| e.path().join("pom.xml").is_file())
                    .filter_map(|e| e.file_name().into_string().ok())
                    .collect();
                found.sort();
                for m in found {
                    add(&m, "", "module");
                }
            }
        }
        n => {
            for v in values(n) {
                add(v, "", "value");
            }
        }
    }
    choices.truncate(MOST);
    (a, b, choices)
}

/// Where the name at `at` leads: a parent, a module, a library's pom or a property.
#[must_use]
pub fn target(root: &Path, file: &Path, text: &str, at: usize, local: &Local) -> Option<Target> {
    let t = tree(text);
    let here = t.around(at)?;
    let all = applies(file, text, local, 0);
    let (v, a, _) = t.value(here);
    // `${name}` under the cursor.
    let col = at.saturating_sub(a);
    if let Some(n) = v.get(..col.min(v.len())).and_then(|h| h.rfind("${"))
        && let Some(len) = v.get(n..).and_then(|r| r.find('}'))
        && n + len >= col.saturating_sub(1)
    {
        return all.places.get(v.get(n + 2..n + len)?).cloned();
    }
    let up = file.parent()?;
    let start = |file: PathBuf| Some(Target { file, at: 0 });
    let names = t.names(here);
    if names.first() == Some(&"module") {
        return start(pom_in(up, v)).filter(|t| t.file.is_file());
    }
    let holder = (0..names.len()).zip(std::iter::successors(Some(here), |i| t.el(*i)?.parent));
    for (k, i) in holder {
        match names.get(k).copied() {
            Some("parent") => return start(all.parents.first()?.clone()),
            Some("dependency") => {
                let of = |n: &str| t.text_of(i, n).map(|v| fill(v, &all.props));
                let (g, a) = (of("groupId")?, of("artifactId")?);
                // A module of this repository comes before what was published.
                if let Ok(Some(p)) = crate::read(root)
                    && let Some(m) = p.modules.iter().find(|m| {
                        m.coords
                            .as_ref()
                            .is_some_and(|c| c.group == g && c.artifact == a)
                    })
                {
                    return start(root.join(&m.dir).join("pom.xml"));
                }
                let given = all
                    .managed
                    .get(&format!("{g}:{a}"))
                    .map(|m| m.version.clone());
                return start(local.pom(&g, &a, &of("version").or(given)?)?);
            }
            _ => {}
        }
    }
    None
}

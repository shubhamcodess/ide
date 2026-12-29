//! What only Maven or Gradle can say, asked for once and kept: Gradle's tasks,
//! the tree of dependencies with what was left out and why, the whole POM; and
//! the sources of the libraries, fetched for the editor.

use std::path::{Path, PathBuf};

use plugin_sdk::JobSpec;
use serde::{Deserialize, Serialize};

use crate::classpath::{MAVEN_DEPENDENCY_PLUGIN, tool_launcher};
use crate::model::{Project, Tool};
use crate::{BuildError, panel};

const HELP_PLUGIN: &str = "org.apache.maven.plugins:maven-help-plugin:3.5.1";
/// Where Maven writes each module's tree; no place outside `target` is touched.
const TREE_OUT: &str = "target/dependency-tree.txt";

const INIT: &str = r#"// Written for one question of the IDE; builds nothing.
def outDir = new File(System.getProperty("asked.out"))
def fileOf = { p -> new File(outDir, (p.path == ":" ? "_root" : p.path.substring(1).replace(':', '.')) + ".json") }
allprojects { p ->
    p.tasks.register("ideTasks") {
        doLast {
            def all = p.tasks.collect { [name: it.name, group: it.group, about: it.description] }
            outDir.mkdirs()
            fileOf(p).text = groovy.json.JsonOutput.toJson([path: p.path, tasks: all.findAll { !it.name.startsWith("ide") }])
        }
    }
    p.tasks.register("ideTree") {
        doLast {
            def sets = []
            def wanted = p.configurations.findAll { it.canBeResolved && it.name ==~ /(?i)(.*compileClasspath|.*runtimeClasspath|.*annotationProcessor|kapt.*|ksp.*Classpath)/ }
            wanted.each { c ->
                def seen = [] as Set
                def walk
                walk = { from, depth ->
                    from.dependencies.collect { d ->
                        def one = [asked: d.requested.displayName]
                        if (d instanceof org.gradle.api.artifacts.result.UnresolvedDependencyResult) {
                            one.name = d.requested.displayName
                            one.missing = d.failure?.message ?: "not found"
                            return one
                        }
                        def id = d.selected.id
                        def m = d.selected.moduleVersion
                        one.own = id instanceof org.gradle.api.artifacts.component.ProjectComponentIdentifier
                        one.name = one.own ? id.projectPath : m.group + ":" + m.name
                        one.version = one.own ? null : m.version
                        one.constraint = d.constraint
                        if (!seen.add(id.displayName)) one.again = true
                        else if (depth < 60) one.children = walk(d.selected, depth + 1)
                        return one
                    }
                }
                try { sets << [name: c.name, nodes: walk(c.incoming.resolutionResult.root, 0)] }
                catch (Exception e) { sets << [name: c.name, nodes: [], error: e.message] }
            }
            outDir.mkdirs()
            fileOf(p).text = groovy.json.JsonOutput.toJson([path: p.path, sets: sets])
        }
    }
    p.tasks.register("ideSources") {
        doLast {
            def docs = System.getProperty("asked.docs") == "true"
            def ids = [] as Set
            p.configurations.findAll { it.canBeResolved && it.name ==~ /(?i).*(compile|runtime)Classpath/ }.each { c ->
                try { c.incoming.resolutionResult.allComponents.each { if (it.id instanceof org.gradle.api.artifacts.component.ModuleComponentIdentifier) ids << it.id } }
                catch (Exception ignored) { }
            }
            def kinds = docs ? [org.gradle.jvm.JvmLibrary, org.gradle.language.base.artifact.SourcesArtifact, org.gradle.language.java.artifact.JavadocArtifact] : [org.gradle.jvm.JvmLibrary, org.gradle.language.base.artifact.SourcesArtifact]
            if (!ids.isEmpty()) {
                def r = p.dependencies.createArtifactResolutionQuery().forComponents(ids).withArtifacts(kinds[0], *kinds[1..-1]).execute()
                r.resolvedComponents.each { it.getArtifacts(org.gradle.language.base.artifact.SourcesArtifact).each { a -> if (a instanceof org.gradle.api.artifacts.result.ResolvedArtifactResult) a.file } }
            }
        }
    }
}
"#;

/// The questions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    /// Gradle's tasks by project.
    Tasks,
    /// The tree of dependencies of every module.
    Tree,
    /// The whole POM of a module, with all it inherits.
    Effective,
    /// Fetch the sources, with or without the documentation.
    Sources { docs: bool },
}

impl Question {
    /// Its name in jobs and files.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Tasks => "tasks",
            Self::Tree => "tree",
            Self::Effective => "effective",
            Self::Sources { .. } => "sources",
        }
    }
}

/// A dependency as the build tool sees it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    /// `group:artifact`, or the path of a module of this build.
    pub name: String,
    /// The version that is used, or was wanted when it is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Maven's scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Another version is used in its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lost_to: Option<String>,
    /// The version that was asked for, when another is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<String>,
    /// It is shown with its own dependencies at another place.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub again: bool,
    /// Nobody gets it who depends on this module.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    /// A module of this build.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
    /// Why it could not be found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
    /// What it needs itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
}

/// The trees of one module; Maven has one, Gradle one for each class path.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetTree {
    /// `compileClasspath`; empty for Maven.
    pub name: String,
    /// Its direct dependencies.
    pub nodes: Vec<Node>,
    /// Why it could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A task of a Gradle project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    /// Its name.
    pub name: String,
    /// The group it is listed in.
    pub group: Option<String>,
    /// What it does.
    pub about: Option<String>,
}

/// The job that answers `q` for `project`; `module` is the folder of one module.
///
/// # Errors
/// No build tool to run, the question does not fit it, or `work` cannot be written.
pub fn plan(
    project: &Project,
    q: Question,
    module: Option<&str>,
    java_home: Option<&Path>,
    work: &Path,
) -> Result<JobSpec, BuildError> {
    let io = |p: &Path| {
        let p = p.to_path_buf();
        move |e| BuildError::Io { path: p, source: e }
    };
    let (program, mut args) = tool_launcher(project)?;
    std::fs::create_dir_all(work).map_err(io(work))?;
    let out = out_dir(work, q);
    if out.exists() {
        std::fs::remove_dir_all(&out).map_err(io(&out))?;
    }
    std::fs::create_dir_all(&out).map_err(io(&out))?;
    let mut add = |a: &[&str]| args.extend(a.iter().map(|s| (*s).to_owned()));
    match (project.tool, q) {
        (Tool::Maven, Question::Tasks) | (Tool::Gradle, Question::Effective) => {
            return Err(BuildError::Tool(
                "this build has nothing of the kind".to_owned(),
            ));
        }
        (Tool::Maven, _) => {
            add(&["-B"]);
            if let Some(m) = module.filter(|m| !m.is_empty()) {
                add(&["-pl", m]);
                if q != Question::Effective {
                    add(&["-am"]);
                }
            }
            // The phase makes sibling modules known without building them.
            let skip = [
                "-Dmaven.main.skip=true",
                "-Dmaven.test.skip=true",
                "compile",
            ];
            match q {
                Question::Effective => {
                    let f = out.join("pom.xml");
                    add(&[
                        "-q",
                        &format!("{HELP_PLUGIN}:effective-pom"),
                        &format!("-Doutput={}", f.display()),
                    ]);
                }
                Question::Sources { docs } => {
                    add(&skip);
                    add(&[
                        &format!("{MAVEN_DEPENDENCY_PLUGIN}:sources"),
                        "-Dsilent=true",
                    ]);
                    if docs {
                        add(&[
                            &format!("{MAVEN_DEPENDENCY_PLUGIN}:resolve"),
                            "-Dclassifier=javadoc",
                        ]);
                    }
                }
                _ => {
                    for m in &project.modules {
                        let _ = std::fs::remove_file(project.root.join(&m.dir).join(TREE_OUT));
                    }
                    add(&["-q"]);
                    add(&skip);
                    add(&[
                        &format!("{MAVEN_DEPENDENCY_PLUGIN}:tree"),
                        "-Dverbose",
                        &format!("-DoutputFile={TREE_OUT}"),
                    ]);
                }
            }
        }
        (Tool::Gradle, _) => {
            let init = work.join("asked.gradle");
            std::fs::write(&init, INIT).map_err(io(&init))?;
            add(&[
                "-q",
                "--console=plain",
                "--no-configuration-cache",
                "--continue",
                "--init-script",
                &init.to_string_lossy(),
                &format!("-Dasked.out={}", out.display()),
            ]);
            match q {
                Question::Sources { docs } => {
                    add(&[&format!("-Dasked.docs={docs}"), "ideSources"]);
                }
                Question::Tree => add(&["ideTree"]),
                _ => add(&["ideTasks"]),
            }
        }
    }
    let mut env = std::collections::BTreeMap::new();
    if let Some(h) = java_home {
        env.insert("JAVA_HOME".to_owned(), h.to_string_lossy().into_owned());
    }
    project.options.env(project.tool, &mut env);
    Ok(JobSpec {
        name: format!("build-{}-{}", q.name(), crate::cache_key(&project.root)),
        program,
        args,
        cwd: Some(project.root.clone()),
        env,
        timeout_ms: 600_000,
        memory_bytes: None,
        tail_lines: 80,
    })
}

fn out_dir(work: &Path, q: Question) -> PathBuf {
    work.join(format!("asked-{}", q.name()))
}

/// The text of the whole POM.
#[must_use]
pub fn effective(work: &Path) -> Option<String> {
    std::fs::read_to_string(out_dir(work, Question::Effective).join("pom.xml")).ok()
}

#[derive(Deserialize)]
struct TasksOut {
    path: String,
    tasks: Vec<Task>,
}
#[derive(Deserialize)]
struct TreeOut {
    path: String,
    sets: Vec<RawSet>,
}
#[derive(Deserialize)]
struct RawSet {
    name: String,
    nodes: Vec<RawNode>,
    #[serde(default)]
    error: Option<String>,
}
#[derive(Deserialize)]
struct RawNode {
    name: String,
    #[serde(default)]
    asked: String,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    own: bool,
    #[serde(default)]
    again: bool,
    #[serde(default)]
    constraint: bool,
    #[serde(default)]
    missing: Option<String>,
    #[serde(default)]
    children: Vec<RawNode>,
}

fn from_gradle(raw: Vec<RawNode>) -> Vec<Node> {
    raw.into_iter()
        .filter(|n| !n.constraint)
        .map(|n| {
            // `group:name:1.0`, or `group:name:{strictly 1.0}`.
            let asked = n
                .asked
                .strip_prefix(&n.name)
                .and_then(|r| r.strip_prefix(':'))
                .filter(|v| !v.is_empty() && Some(*v) != n.version.as_deref())
                .map(str::to_owned);
            Node {
                name: n.name,
                version: n.version,
                asked: asked.filter(|_| !n.own && n.missing.is_none()),
                own: n.own,
                again: n.again,
                missing: n.missing.map(|m| m.lines().next().unwrap_or("").to_owned()),
                children: from_gradle(n.children),
                ..Node::default()
            }
        })
        .collect()
}

fn files(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.ok()?.path()).ok())
        .collect()
}

/// Gradle's tasks: project path → tasks.
#[must_use]
pub fn tasks(work: &Path) -> std::collections::BTreeMap<String, Vec<Task>> {
    files(&out_dir(work, Question::Tasks))
        .iter()
        .filter_map(|t| serde_json::from_str::<TasksOut>(t).ok())
        .map(|mut t| {
            t.tasks.sort_by(|a, b| a.name.cmp(&b.name));
            (t.path, t.tasks)
        })
        .collect()
}

/// The trees: module name → trees.
#[must_use]
pub fn trees(project: &Project, work: &Path) -> std::collections::BTreeMap<String, Vec<SetTree>> {
    match project.tool {
        Tool::Gradle => files(&out_dir(work, Question::Tree))
            .iter()
            .filter_map(|t| serde_json::from_str::<TreeOut>(t).ok())
            .map(|t| {
                let sets = t.sets.into_iter().map(|s| SetTree {
                    name: s.name,
                    nodes: from_gradle(s.nodes),
                    error: s.error,
                });
                (t.path, sets.collect())
            })
            .collect(),
        Tool::Maven => project
            .modules
            .iter()
            .filter_map(|m| {
                let f = project.root.join(&m.dir).join(TREE_OUT);
                let text = std::fs::read_to_string(&f).ok()?;
                let _ = std::fs::remove_file(&f);
                let set = SetTree {
                    nodes: maven_tree(&text, project),
                    ..SetTree::default()
                };
                Some((m.name.clone(), vec![set]))
            })
            .collect(),
    }
}

/// One line of Maven's tree without its lines and corners.
fn maven_node(line: &str, project: &Project) -> Option<Node> {
    let line = line.trim();
    let (line, out) = match line.strip_prefix('(').and_then(|l| l.strip_suffix(')')) {
        Some(l) => (l, true),
        None => (line, false),
    };
    let (coords, notes) = match line.split_once(' ') {
        Some((c, n)) => (c, n),
        None => (line, ""),
    };
    let t: Vec<&str> = coords.split(':').collect();
    let (version, scope) = match t.len() {
        // group:artifact:type:version:scope, or with a classifier before the version
        5 => (t.get(3), t.get(4)),
        6 => (t.get(4), t.get(5)),
        _ => return None,
    };
    let name = format!("{}:{}", t.first()?, t.get(1)?);
    let after = |what: &str| {
        let r = notes.split_once(what)?.1;
        let v: String = r
            .chars()
            .take_while(|c| !c.is_whitespace() && !matches!(c, ';' | ')' | ','))
            .collect();
        (!v.is_empty()).then_some(v)
    };
    Some(Node {
        own: project
            .modules
            .iter()
            .any(|m| m.coords.as_ref().is_some_and(|c| c.key() == name)),
        name,
        version: version.map(|s| (*s).to_owned()),
        scope: scope.map(|s| (*s).to_owned()),
        lost_to: after("omitted for conflict with "),
        asked: after("version managed from ").filter(|a| version.is_none_or(|v| v != a)),
        again: out && notes.contains("omitted for duplicate"),
        optional: notes.contains("(optional"),
        ..Node::default()
    })
}

/// Reads the text of `dependency:tree -Dverbose`.
#[must_use]
pub fn maven_tree(text: &str, project: &Project) -> Vec<Node> {
    // The nodes from the module down to the last one, each still without its children.
    let mut open: Vec<Node> = vec![Node::default()];
    let close = |open: &mut Vec<Node>, to: usize| {
        while open.len() > to.max(1) {
            let Some(n) = open.pop() else { break };
            if let Some(up) = open.last_mut() {
                up.children.push(n);
            }
        }
    };
    for line in text.lines().skip(1) {
        let Some(at) = line.find(|c: char| !matches!(c, '|' | '+' | '\\' | '-' | ' ')) else {
            continue;
        };
        let Some(node) = line.get(at..).and_then(|l| maven_node(l, project)) else {
            continue;
        };
        close(&mut open, (at / 3).max(1));
        open.push(node);
    }
    close(&mut open, 1);
    open.pop().map(|n| n.children).unwrap_or_default()
}

/// Where the person's `settings.xml` is.
#[must_use]
pub fn settings_file(project: &Project) -> Option<PathBuf> {
    let own = project
        .options
        .args
        .windows(2)
        .find(|w| w.first().is_some_and(|a| a == "-s" || a == "--settings"));
    own.and_then(|w| w.get(1)).map(PathBuf::from).or_else(|| {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
        Some(PathBuf::from(home).join(".m2/settings.xml"))
    })
}

/// The build file of a module, from the project's folder.
pub(crate) fn build_file(project: &Project, dir: &str) -> String {
    let names: &[&str] = match project.tool {
        Tool::Maven => &["pom.xml"],
        Tool::Gradle => &[
            "build.gradle.kts",
            "build.gradle",
            "settings.gradle.kts",
            "settings.gradle",
        ],
    };
    let join = |n: &str| {
        if dir.is_empty() {
            n.to_owned()
        } else {
            format!("{dir}/{n}")
        }
    };
    names
        .iter()
        .map(|n| join(n))
        .find(|p| project.root.join(p).is_file())
        .unwrap_or_else(|| join(names.first().copied().unwrap_or_default()))
}

/// The part of the window that needs no build tool.
#[must_use]
pub fn still(project: &Project, local: &crate::local::Local) -> serde_json::Value {
    let maven = project.tool == Tool::Maven;
    let mut plugins = if maven {
        panel::plugins_of(project, local)
    } else {
        std::collections::BTreeMap::new()
    };
    let modules: Vec<_> = project
        .modules
        .iter()
        .map(|m| {
            serde_json::json!({
                "name": m.name,
                "dir": m.dir,
                "coords": m.coords,
                "packaging": m.packaging,
                "file": build_file(project, &m.dir),
                "plugins": plugins.remove(&m.dir).unwrap_or_default(),
            })
        })
        .collect();
    serde_json::json!({
        "root": project.root,
        "tool": project.tool,
        "wrapper": project.wrapper,
        "modules": modules,
        "profiles": if maven { panel::profiles(project, settings_file(project).as_deref()) } else { Vec::new() },
        "fingerprint": project.fingerprint,
        "notes": project.notes,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn mavens_tree_is_read_with_what_was_left_out() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(
            t.path().join("pom.xml"),
            "<project><groupId>shop</groupId><artifactId>core</artifactId><version>1</version></project>",
        )
        .unwrap();
        let p = crate::read(t.path()).unwrap().unwrap();
        let text = "shop:app:jar:1\n\
            +- shop:core:jar:1:compile\n\
            |  +- org.a:b:jar:2.0:compile (version managed from 1.9)\n\
            |  |  \\- (org.c:d:jar:1.0:compile - omitted for conflict with 1.2)\n\
            |  \\- org.n:t:jar:osx-aarch_64:4.1:runtime (optional)\n\
            \\- org.c:d:jar:1.2:test\n   \\- (org.a:b:jar:2.0:test - omitted for duplicate)\n";
        let got = maven_tree(text, &p);
        assert_eq!(got.len(), 2);
        assert!(got[0].own && got[0].children.len() == 2);
        let b = &got[0].children[0];
        assert_eq!(
            (b.version.as_deref(), b.asked.as_deref()),
            (Some("2.0"), Some("1.9"))
        );
        assert_eq!(b.children[0].lost_to.as_deref(), Some("1.2"));
        let n = &got[0].children[1];
        assert!(n.optional && n.version.as_deref() == Some("4.1"));
        assert_eq!(got[1].scope.as_deref(), Some("test"));
        assert!(got[1].children[0].again);
    }

    #[test]
    fn gradles_tree_says_what_was_asked_for() {
        let raw: TreeOut = serde_json::from_str(
            r#"{"path":":app","sets":[{"name":"compileClasspath","nodes":[
              {"asked":"org.a:b:1.0","name":"org.a:b","version":"1.1","children":[
                {"asked":"org.c:d:2","name":"org.c:d","version":"2","again":true}]},
              {"asked":"org.x:y:9","name":"org.x:y:9","missing":"Could not find\nmore"},
              {"asked":"project :core","name":":core","own":true},
              {"asked":"org.a:b:1.1","name":"org.a:b","version":"1.1","constraint":true}]}]}"#,
        )
        .unwrap();
        let n = from_gradle(raw.sets.into_iter().next().unwrap().nodes);
        assert_eq!(n.len(), 3);
        assert_eq!(n[0].asked.as_deref(), Some("1.0"));
        assert!(n[0].children[0].again && n[0].children[0].asked.is_none());
        assert_eq!(n[1].missing.as_deref(), Some("Could not find"));
        assert!(n[2].own);
    }
}

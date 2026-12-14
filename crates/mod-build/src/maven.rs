//! Maven: the reactor read from `pom.xml` files, without running Maven.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::BuildError;
use crate::model::{
    BuildModule, Coords, Dependency, RootKind, Scope, SourceRoot, Tool, conventional_roots, join,
    rel,
};

#[derive(Debug, Clone, Default)]
struct RawDep {
    group: String,
    artifact: String,
    version: Option<String>,
    scope: Option<String>,
    kind: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct Pom {
    dir: PathBuf,
    group: Option<String>,
    artifact: String,
    version: Option<String>,
    packaging: Option<String>,
    parent: Option<(String, String, Option<String>, String)>,
    properties: BTreeMap<String, String>,
    modules: Vec<String>,
    deps: Vec<RawDep>,
    managed: Vec<RawDep>,
    source_dir: Option<String>,
    test_source_dir: Option<String>,
}

fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}

fn text(n: roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    child(n, name)
        .and_then(|c| c.text())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn deps_of(n: Option<roxmltree::Node<'_, '_>>) -> Vec<RawDep> {
    let Some(n) = n.and_then(|n| child(n, "dependencies")) else {
        return Vec::new();
    };
    n.children()
        .filter(|c| c.is_element() && c.tag_name().name() == "dependency")
        .filter_map(|d| {
            Some(RawDep {
                group: text(d, "groupId")?,
                artifact: text(d, "artifactId")?,
                version: text(d, "version"),
                scope: text(d, "scope"),
                kind: text(d, "type"),
            })
        })
        .collect()
}

fn parse(path: &Path) -> Result<Pom, BuildError> {
    let src = std::fs::read_to_string(path).map_err(|e| BuildError::Io {
        path: path.to_path_buf(),
        source: e,
    })?;
    let doc = roxmltree::Document::parse(&src).map_err(|e| BuildError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    let p = doc.root_element();
    let artifact = text(p, "artifactId").ok_or_else(|| BuildError::Parse {
        path: path.to_path_buf(),
        message: "no artifactId".to_owned(),
    })?;
    let parent = child(p, "parent").and_then(|n| {
        Some((
            text(n, "groupId")?,
            text(n, "artifactId")?,
            text(n, "version"),
            text(n, "relativePath").unwrap_or_else(|| "../pom.xml".to_owned()),
        ))
    });
    let properties = child(p, "properties")
        .map(|n| {
            n.children()
                .filter(roxmltree::Node::is_element)
                .map(|c| {
                    (
                        c.tag_name().name().to_owned(),
                        c.text().unwrap_or("").trim().to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let modules = child(p, "modules")
        .map(|n| {
            n.children()
                .filter(|c| c.tag_name().name() == "module")
                .filter_map(|c| c.text())
                .map(|t| t.trim().to_owned())
                .collect()
        })
        .unwrap_or_default();
    let build = child(p, "build");
    Ok(Pom {
        dir: path.parent().map(Path::to_path_buf).unwrap_or_default(),
        group: text(p, "groupId"),
        artifact,
        version: text(p, "version"),
        packaging: text(p, "packaging"),
        parent,
        properties,
        modules,
        deps: deps_of(Some(p)),
        managed: deps_of(child(p, "dependencyManagement")),
        source_dir: build.and_then(|b| text(b, "sourceDirectory")),
        test_source_dir: build.and_then(|b| text(b, "testSourceDirectory")),
    })
}

fn pom_file(dir: &Path, module: &str) -> PathBuf {
    let p = dir.join(module);
    if p.extension().is_some_and(|e| e == "xml") {
        p
    } else {
        p.join("pom.xml")
    }
}

/// A pom with what it inherits from parents in the same checkout.
struct Effective {
    pom: Pom,
    group: String,
    version: Option<String>,
    props: BTreeMap<String, String>,
    managed: Vec<RawDep>,
}

fn interpolate(s: &str, props: &BTreeMap<String, String>) -> String {
    let mut out = s.to_owned();
    for _ in 0..6 {
        let Some(start) = out.find("${") else { break };
        let Some(len) = out.get(start..).and_then(|r| r.find('}')) else {
            break;
        };
        let key = out
            .get(start + 2..start + len)
            .unwrap_or_default()
            .to_owned();
        let Some(v) = props.get(&key) else { break };
        out.replace_range(start..=start + len, v);
    }
    out
}

fn effective(
    path: &Path,
    root: &Path,
    cache: &mut HashMap<PathBuf, Pom>,
    depth: usize,
) -> Result<Effective, BuildError> {
    let pom = match cache.get(path) {
        Some(p) => p.clone(),
        None => {
            let p = parse(path)?;
            cache.insert(path.to_path_buf(), p.clone());
            p
        }
    };
    let parent = pom.parent.as_ref().and_then(|(g, a, _, rp)| {
        if depth > 20 {
            return None;
        }
        let file = pom_file(&pom.dir, rp);
        // Parents outside the checkout belong to another repository.
        let file = file.canonicalize().ok().filter(|f| f.starts_with(root))?;
        let e = effective(&file, root, cache, depth + 1).ok()?;
        (e.group == *g && e.pom.artifact == *a).then_some(e)
    });
    let group = pom
        .group
        .clone()
        .or_else(|| pom.parent.as_ref().map(|p| p.0.clone()))
        .unwrap_or_default();
    let version = pom
        .version
        .clone()
        .or_else(|| pom.parent.as_ref().and_then(|p| p.2.clone()));
    let mut props = parent.as_ref().map(|p| p.props.clone()).unwrap_or_default();
    props.extend(pom.properties.clone());
    for (k, v) in [
        ("project.groupId", Some(group.clone())),
        ("project.artifactId", Some(pom.artifact.clone())),
        ("project.version", version.clone()),
        (
            "project.parent.version",
            pom.parent.as_ref().and_then(|p| p.2.clone()),
        ),
    ] {
        if let Some(v) = v {
            props.insert(k.to_owned(), v.clone());
            props.insert(k.replacen("project.", "pom.", 1), v);
        }
    }
    let mut managed = pom.managed.clone();
    if let Some(p) = &parent {
        managed.extend(p.managed.iter().cloned());
    }
    let group = interpolate(&group, &props);
    let version = version.map(|v| interpolate(&v, &props));
    Ok(Effective {
        pom,
        group,
        version,
        props,
        managed,
    })
}

fn scope_of(s: Option<&str>) -> Scope {
    match s.unwrap_or("compile") {
        "runtime" => Scope::Runtime,
        "provided" => Scope::Provided,
        "test" => Scope::Test,
        "system" => Scope::System,
        "import" => Scope::Platform,
        _ => Scope::Compile,
    }
}

/// Reads the reactor that starts at `root/pom.xml`.
///
/// # Errors
/// The root pom cannot be read or parsed.
pub(crate) fn read(root: &Path) -> Result<crate::model::ReadBuild, BuildError> {
    let mut cache = HashMap::new();
    let mut order: Vec<PathBuf> = Vec::new();
    let mut queue = vec![root.join("pom.xml")];
    let mut notes = Vec::new();
    while let Some(file) = queue.pop() {
        let file = file.canonicalize().unwrap_or(file);
        if order.contains(&file) {
            continue;
        }
        let pom = match cache.get(&file) {
            Some(p) => Some(p),
            None => match parse(&file) {
                Ok(p) => {
                    cache.insert(file.clone(), p);
                    cache.get(&file)
                }
                Err(e) if !order.is_empty() => {
                    notes.push(format!("module skipped: {e}"));
                    None
                }
                Err(e) => return Err(e),
            },
        };
        let Some(pom) = pom else { continue };
        for m in pom.modules.iter().rev() {
            queue.push(pom_file(&pom.dir, m));
        }
        order.push(file);
    }
    let canon_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut effs = Vec::new();
    for f in &order {
        effs.push(effective(f, &canon_root, &mut cache, 0)?);
    }
    let reactor: HashMap<String, String> = effs
        .iter()
        .map(|e| {
            (
                format!("{}:{}", e.group, e.pom.artifact),
                e.pom.artifact.clone(),
            )
        })
        .collect();
    let mut modules = Vec::new();
    for e in &effs {
        let dir = rel(&canon_root, &e.pom.dir);
        let mut sources = Vec::new();
        for (decl, kind) in [
            (&e.pom.source_dir, RootKind::Main),
            (&e.pom.test_source_dir, RootKind::Test),
        ] {
            if let Some(d) = decl {
                let d = interpolate(d, &e.props)
                    .replace("${project.basedir}/", "")
                    .replace("${basedir}/", "");
                sources.push(SourceRoot {
                    path: join(&dir, &d.replace('\\', "/")),
                    kind,
                });
            }
        }
        for r in conventional_roots(&canon_root, &dir, Tool::Maven) {
            let overridden = matches!(r.kind, RootKind::Main if e.pom.source_dir.is_some())
                || matches!(r.kind, RootKind::Test if e.pom.test_source_dir.is_some());
            if !overridden && !sources.iter().any(|s| s.path == r.path) {
                sources.push(r);
            }
        }
        let mut depends_on = Vec::new();
        let mut dependencies = Vec::new();
        for d in &e.pom.deps {
            let group = interpolate(&d.group, &e.props);
            let artifact = interpolate(&d.artifact, &e.props);
            if let Some(name) = reactor.get(&format!("{group}:{artifact}")) {
                if d.kind.as_deref() != Some("test-jar") && !depends_on.contains(name) {
                    depends_on.push(name.clone());
                }
                continue;
            }
            let version = d
                .version
                .clone()
                .or_else(|| {
                    e.managed
                        .iter()
                        .find(|m| {
                            interpolate(&m.group, &e.props) == group
                                && interpolate(&m.artifact, &e.props) == artifact
                        })
                        .and_then(|m| m.version.clone())
                })
                .map(|v| interpolate(&v, &e.props));
            dependencies.push(Dependency {
                coords: Coords {
                    group,
                    artifact,
                    version,
                },
                scope: scope_of(d.scope.as_deref()),
            });
        }
        if e.managed
            .iter()
            .any(|m| m.scope.as_deref() == Some("import"))
        {
            notes.push(format!(
                "{}: versions from imported BOMs are known only after resolving",
                e.pom.artifact
            ));
        }
        if let Some((g, a, _, _)) = &e.pom.parent
            && !effs.iter().any(|p| p.group == *g && p.pom.artifact == *a)
        {
            notes.push(format!("{}: parent {g}:{a} is outside the checkout; inherited settings are known only after resolving", e.pom.artifact));
        }
        modules.push(BuildModule {
            name: e.pom.artifact.clone(),
            dir,
            coords: Some(Coords {
                group: e.group.clone(),
                artifact: e.pom.artifact.clone(),
                version: e.version.clone(),
            }),
            packaging: Some(e.pom.packaging.clone().unwrap_or_else(|| "jar".to_owned())),
            sources,
            depends_on,
            dependencies,
        });
    }
    let mut files: Vec<String> = order.iter().map(|f| rel(&canon_root, f)).collect();
    for extra in [
        ".mvn/wrapper/maven-wrapper.properties",
        ".mvn/maven.config",
        ".mvn/jvm.config",
        ".mvn/extensions.xml",
    ] {
        if root.join(extra).is_file() {
            files.push(extra.to_owned());
        }
    }
    notes.dedup();
    Ok((modules, files, notes))
}

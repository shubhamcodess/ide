//! Gradle: projects and declared dependencies read from the build scripts,
//! without running Gradle. Scripts are code, so this is a good reading of
//! the usual forms, not an evaluation; the resolved classpath comes from
//! Gradle itself.

use std::collections::BTreeMap;
use std::path::Path;

use regex::Regex;

use crate::BuildError;
use crate::model::{BuildModule, Coords, Dependency, Scope, Tool, conventional_roots};

fn read(root: &Path, rel: &str) -> Option<String> {
    std::fs::read_to_string(root.join(rel)).ok()
}

fn first_existing(root: &Path, names: &[String]) -> Option<String> {
    names.iter().find(|n| root.join(n).is_file()).cloned()
}

fn re(s: &str) -> Result<Regex, BuildError> {
    Regex::new(s).map_err(|e| BuildError::Parse {
        path: s.into(),
        message: e.to_string(),
    })
}

/// Library aliases from `gradle/libs.versions.toml`, keyed by accessor
/// (`spring.boot.starter`), and bundles.
#[derive(Debug, Default)]
struct Catalog {
    libs: BTreeMap<String, Coords>,
    bundles: BTreeMap<String, Vec<String>>,
}

fn accessor(alias: &str) -> String {
    alias.replace(['-', '_'], ".")
}

fn catalog(root: &Path) -> Catalog {
    let mut c = Catalog::default();
    let Some(text) = read(root, "gradle/libs.versions.toml") else {
        return c;
    };
    let Ok(doc) = text.parse::<toml::Table>() else {
        return c;
    };
    let versions = doc.get("versions").and_then(toml::Value::as_table);
    let version_of = |v: Option<&toml::Value>| -> Option<String> {
        match v? {
            toml::Value::String(s) => Some(s.clone()),
            toml::Value::Table(t) => {
                if let Some(r) = t.get("ref").and_then(toml::Value::as_str) {
                    versions?.get(r)?.as_str().map(str::to_owned)
                } else {
                    ["strictly", "require", "prefer"]
                        .iter()
                        .find_map(|k| t.get(*k).and_then(toml::Value::as_str).map(str::to_owned))
                }
            }
            _ => None,
        }
    };
    if let Some(libs) = doc.get("libraries").and_then(toml::Value::as_table) {
        for (alias, v) in libs {
            let coords = match v {
                toml::Value::String(s) => {
                    let mut it = s.split(':');
                    match (it.next(), it.next()) {
                        (Some(g), Some(a)) => Some(Coords {
                            group: g.to_owned(),
                            artifact: a.to_owned(),
                            version: it.next().map(str::to_owned),
                        }),
                        _ => None,
                    }
                }
                toml::Value::Table(t) => {
                    let ga = t
                        .get("module")
                        .and_then(toml::Value::as_str)
                        .and_then(|m| m.split_once(':'))
                        .map(|(g, a)| (g.to_owned(), a.to_owned()))
                        .or_else(|| {
                            Some((
                                t.get("group")?.as_str()?.to_owned(),
                                t.get("name")?.as_str()?.to_owned(),
                            ))
                        });
                    let version = version_of(t.get("version")).or_else(|| {
                        t.get("version.ref")
                            .and_then(toml::Value::as_str)
                            .and_then(|r| versions?.get(r)?.as_str().map(str::to_owned))
                    });
                    ga.map(|(group, artifact)| Coords {
                        group,
                        artifact,
                        version,
                    })
                }
                _ => None,
            };
            if let Some(c2) = coords {
                c.libs.insert(accessor(alias), c2);
            }
        }
    }
    if let Some(b) = doc.get("bundles").and_then(toml::Value::as_table) {
        for (alias, v) in b {
            let items = v
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(toml::Value::as_str)
                        .map(accessor)
                        .collect()
                })
                .unwrap_or_default();
            c.bundles.insert(accessor(alias), items);
        }
    }
    c
}

fn scope_of(config: &str) -> Scope {
    let lower = config.to_ascii_lowercase();
    if lower.contains("test") {
        Scope::Test
    } else if lower.contains("annotationprocessor") || lower == "kapt" || lower == "ksp" {
        Scope::Processor
    } else if lower.ends_with("compileonly") {
        Scope::Provided
    } else if lower.ends_with("runtimeonly") || lower == "developmentonly" {
        Scope::Runtime
    } else {
        Scope::Compile
    }
}

struct Script {
    group: Option<String>,
    version: Option<String>,
    projects: Vec<String>,
    deps: Vec<Dependency>,
    unknown: Vec<String>,
}

fn read_script(text: &str, cat: &Catalog) -> Result<Script, BuildError> {
    let quoted = re(r#"["']([^"'$]+)["']"#)?;
    let assign = |key: &str| -> Result<Option<String>, BuildError> {
        Ok(re(&format!(
            r#"(?m)^\s*(?:project\.)?{key}\s*=\s*["']([^"'$]+)["']"#
        ))?
        .captures(text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_owned()))
    };
    let decl = re(r"(?m)^\s*([A-Za-z][A-Za-z0-9]*)\s*[( ]\s*(.+?)\s*$")?;
    let project = re(r#"project\(\s*(?:path\s*[:=]\s*)?["']([^"']+)["']"#)?;
    let map_form = re(
        r#"group\s*[:=]\s*["']([^"']+)["']\s*,\s*name\s*[:=]\s*["']([^"']+)["'](?:\s*,\s*version\s*[:=]\s*["']([^"']+)["'])?"#,
    )?;
    let catalog_ref =
        re(r"\blibs\.((?:bundles\.)?[A-Za-z0-9_.]+?)(?:\.get\(\))?\b(?:\s*[),]|\s*$)")?;
    let mut s = Script {
        group: assign("group")?,
        version: assign("version")?,
        projects: Vec::new(),
        deps: Vec::new(),
        unknown: Vec::new(),
    };
    let mut in_deps = 0usize;
    // A block written in one line is read as if it were in several.
    let lines = text.lines().map(str::trim).flat_map(|t| {
        let one = t
            .strip_prefix("dependencies")
            .and_then(|r| r.trim_start().strip_prefix('{'))
            .and_then(|r| r.strip_suffix('}'));
        one.map_or_else(
            || vec![t],
            |r| {
                let mut all = vec!["dependencies {"];
                all.extend(r.split(';').map(str::trim));
                all.push("}");
                all
            },
        )
    });
    for t in lines {
        if t.starts_with("dependencies") && t.contains('{') {
            in_deps = 1;
            continue;
        }
        if in_deps == 0 {
            continue;
        }
        in_deps += t.matches('{').count();
        in_deps = in_deps.saturating_sub(t.matches('}').count());
        let Some(c) = decl.captures(t) else { continue };
        let (config, arg) = (
            c.get(1).map_or("", |m| m.as_str()),
            c.get(2).map_or("", |m| m.as_str()),
        );
        if matches!(config, "classpath" | "exclude" | "constraints" | "because") {
            continue;
        }
        let platform = arg.starts_with("platform(") || arg.starts_with("enforcedPlatform(");
        let scope = if platform {
            Scope::Platform
        } else {
            scope_of(config)
        };
        if let Some(p) = project.captures(arg).and_then(|c| c.get(1)) {
            let p = if p.as_str().starts_with(':') {
                p.as_str().to_owned()
            } else {
                format!(":{}", p.as_str())
            };
            if !s.projects.contains(&p) {
                s.projects.push(p);
            }
        } else if let Some(m) = map_form.captures(arg) {
            let g = |i| m.get(i).map(|x: regex::Match<'_>| x.as_str().to_owned());
            s.deps.push(Dependency {
                coords: Coords {
                    group: g(1).unwrap_or_default(),
                    artifact: g(2).unwrap_or_default(),
                    version: g(3),
                },
                scope,
            });
        } else if let Some(q) = quoted
            .captures(arg)
            .and_then(|c| c.get(1))
            .filter(|q| q.as_str().split(':').count() >= 2)
        {
            let mut it = q.as_str().split(':');
            let (g, a, v) = (
                it.next().unwrap_or_default(),
                it.next().unwrap_or_default(),
                it.next(),
            );
            s.deps.push(Dependency {
                coords: Coords {
                    group: g.to_owned(),
                    artifact: a.to_owned(),
                    version: v.map(str::to_owned),
                },
                scope,
            });
        } else if let Some(r) = catalog_ref.captures(arg).and_then(|c| c.get(1)) {
            let key = r.as_str();
            let keys = match key.strip_prefix("bundles.") {
                Some(b) => cat.bundles.get(b).cloned().unwrap_or_default(),
                None => vec![key.to_owned()],
            };
            if keys.is_empty() {
                s.unknown.push(format!("libs.{key}"));
            }
            for k in keys {
                match cat.libs.get(&k) {
                    Some(c) => s.deps.push(Dependency {
                        coords: c.clone(),
                        scope,
                    }),
                    None => s.unknown.push(format!("libs.{k}")),
                }
            }
        }
    }
    Ok(s)
}

/// Reads the build that starts at `root`.
///
/// # Errors
/// A regular expression failed to build (a bug).
pub(crate) fn read_build(root: &Path) -> Result<crate::model::ReadBuild, BuildError> {
    let mut files = Vec::new();
    let mut notes = Vec::new();
    let settings = first_existing(
        root,
        &[
            "settings.gradle.kts".to_owned(),
            "settings.gradle".to_owned(),
        ],
    );
    let text = settings
        .as_deref()
        .and_then(|f| read(root, f))
        .unwrap_or_default();
    if let Some(f) = &settings {
        files.push(f.clone());
    }
    let root_name = re(r#"rootProject\.name\s*=\s*["']([^"']+)["']"#)?
        .captures(&text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_owned())
        .or_else(|| {
            root.canonicalize()
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        })
        .unwrap_or_else(|| "root".to_owned());
    // include("a", ":b:c") / include 'a', 'b', over one line or several.
    let include = re(r"(?m)^\s*include\b")?;
    let quoted = re(r#"["']([^"']+)["']"#)?;
    let mut paths: Vec<String> = vec![":".to_owned()];
    for m in include.find_iter(&text) {
        for q in quoted.captures_iter(include_args(&text[m.end()..])) {
            if let Some(name) = q.get(1) {
                let p = if name.as_str().starts_with(':') {
                    name.as_str().to_owned()
                } else {
                    format!(":{}", name.as_str())
                };
                if !paths.contains(&p) {
                    paths.push(p);
                }
            }
        }
    }
    let dir_override = re(
        r#"project\(\s*["']([^"']+)["']\s*\)\.projectDir\s*=\s*(?:file\(\s*)?(?:File\(\s*rootDir\s*,\s*)?["']([^"']+)["']"#,
    )?;
    let mut dirs: BTreeMap<String, String> = BTreeMap::new();
    for c in dir_override.captures_iter(&text) {
        if let (Some(p), Some(d)) = (c.get(1), c.get(2)) {
            let p = if p.as_str().starts_with(':') {
                p.as_str().to_owned()
            } else {
                format!(":{}", p.as_str())
            };
            dirs.insert(p, d.as_str().trim_start_matches("./").to_owned());
        }
    }
    for c in re(r#"includeBuild\(\s*["']([^"']+)["']"#)?.captures_iter(&text) {
        notes.push(format!(
            "included build {} is not read",
            c.get(1).map_or("", |m| m.as_str())
        ));
    }
    if root.join("buildSrc").is_dir() {
        notes.push("buildSrc conventions are applied only when resolving".to_owned());
    }
    let cat = catalog(root);
    if root.join("gradle/libs.versions.toml").is_file() {
        files.push("gradle/libs.versions.toml".to_owned());
    }
    let props = read(root, "gradle.properties").unwrap_or_default();
    if !props.is_empty() {
        files.push("gradle.properties".to_owned());
    }
    let prop = |k: &str| {
        props.lines().find_map(|l| {
            let (key, v) = l.split_once('=')?;
            (key.trim() == k).then(|| v.trim().to_owned())
        })
    };
    if root
        .join("gradle/wrapper/gradle-wrapper.properties")
        .is_file()
    {
        files.push("gradle/wrapper/gradle-wrapper.properties".to_owned());
    }
    let mut scripts = Vec::new();
    for p in &paths {
        let dir = dirs
            .get(p)
            .cloned()
            .unwrap_or_else(|| p.trim_start_matches(':').replace(':', "/"));
        let names: Vec<String> = ["build.gradle.kts", "build.gradle"]
            .iter()
            .map(|n| crate::model::join(&dir, n))
            .collect();
        let file = first_existing(root, &names);
        let script = match file.as_deref().and_then(|f| read(root, f)) {
            Some(t) => read_script(&t, &cat)?,
            None => Script {
                group: None,
                version: None,
                projects: Vec::new(),
                deps: Vec::new(),
                unknown: Vec::new(),
            },
        };
        if let Some(f) = file {
            files.push(f);
        }
        scripts.push((p.clone(), dir, script));
    }
    let (root_group, root_version) = scripts
        .first()
        .map(|(_, _, s)| (s.group.clone(), s.version.clone()))
        .unwrap_or_default();
    let group = root_group.or_else(|| prop("group"));
    let version = root_version.or_else(|| prop("version"));
    let mut modules = Vec::new();
    for (path, dir, s) in scripts {
        if !s.unknown.is_empty() {
            notes.push(format!(
                "{path}: not in the version catalog: {}",
                s.unknown.join(", ")
            ));
        }
        let artifact = if path == ":" {
            root_name.clone()
        } else {
            path.rsplit(':').next().unwrap_or_default().to_owned()
        };
        let g = s.group.or_else(|| group.clone());
        modules.push(BuildModule {
            name: path,
            coords: g.map(|group| Coords {
                group,
                artifact,
                version: s.version.or_else(|| version.clone()),
            }),
            packaging: None,
            sources: conventional_roots(root, &dir, Tool::Gradle),
            dir,
            depends_on: s.projects,
            dependencies: s.deps,
        });
    }
    Ok((modules, files, notes))
}

/// The argument text of an `include` call: up to the matching `)` when it
/// opens with a parenthesis, otherwise the line plus any lines that follow a
/// trailing comma (Groovy's `include 'a',\n    'b'`).
fn include_args(rest: &str) -> &str {
    let trimmed = rest.trim_start_matches([' ', '\t']);
    let start = rest.len() - trimmed.len();
    if trimmed.starts_with('(') {
        let mut depth = 0usize;
        let mut quote: Option<char> = None;
        for (i, ch) in trimmed.char_indices() {
            match (quote, ch) {
                (Some(q), c) if c == q => quote = None,
                (Some(_), _) => {}
                (None, '"' | '\'') => quote = Some(ch),
                (None, '(') => depth += 1,
                (None, ')') => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return &rest[start..start + i];
                    }
                }
                _ => {}
            }
        }
        return &rest[start..];
    }
    let mut end = 0;
    for line in rest.split_inclusive('\n') {
        end += line.len();
        let code = line.split("//").next().unwrap_or("").trim_end();
        if !code.ends_with(',') {
            break;
        }
    }
    &rest[..end]
}

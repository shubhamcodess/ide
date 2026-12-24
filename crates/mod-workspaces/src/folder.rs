//! An organisation is a folder with projects in it (ADR-0067). These commands
//! say what a folder holds, make one, and bring projects into it. They write
//! only where the person pointed, and never over something that is there.

use std::path::{Path, PathBuf};

use core_git::remote_parts;
use plugin_sdk::ModuleContext;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{R, WorkspacesModule, blocking, fail, git_for, params};

/// Files that say "a project starts here", and what builds it.
const BUILDS: &[(&str, &str)] = &[
    ("pom.xml", "Maven"),
    ("build.gradle", "Gradle"),
    ("build.gradle.kts", "Gradle"),
    ("settings.gradle", "Gradle"),
    ("settings.gradle.kts", "Gradle"),
    ("package.json", "Node"),
    ("go.mod", "Go"),
    ("Cargo.toml", "Cargo"),
    ("pyproject.toml", "Python"),
];
/// Where people keep their code, looked for in the home folder in this order.
const USUAL: &[&str] = &[
    "Development",
    "Projects",
    "dev",
    "code",
    "src",
    "IdeaProjects",
    "workspace",
];
/// Folders read at one level; more is not a folder of projects.
const MOST: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Project {
    name: String,
    path: PathBuf,
    build: Option<&'static str>,
    git: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Group {
    name: String,
    path: PathBuf,
    projects: usize,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Look {
    /// `project`, `organisation` (projects inside), `group` (several folders
    /// with projects inside), `plain`, `empty` or `missing`.
    kind: &'static str,
    projects: Vec<Project>,
    groups: Vec<Group>,
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn project_at(path: &Path) -> Option<Project> {
    let git = path.join(".git").exists();
    let build = BUILDS
        .iter()
        .find(|(f, _)| path.join(f).is_file())
        .map(|(_, b)| *b);
    (git || build.is_some()).then(|| Project {
        name: name_of(path),
        path: path.to_path_buf(),
        build,
        git,
    })
}

fn folders(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| {
            let n = e.file_name();
            let n = n.to_string_lossy();
            !n.starts_with('.') && n != "node_modules" && n != "target"
        })
        .take(MOST)
        .map(|e| e.path())
        .collect();
    out.sort_by_key(|p| name_of(p).to_lowercase());
    out
}

/// What a folder holds, two levels down.
fn look(root: &Path) -> Look {
    let of = |kind, projects, groups| Look {
        kind,
        projects,
        groups,
    };
    if !root.is_dir() {
        return of("missing", vec![], vec![]);
    }
    if let Some(p) = project_at(root) {
        return of("project", vec![p], vec![]);
    }
    let (mut projects, mut groups, mut deeper) = (vec![], vec![], vec![]);
    for dir in folders(root) {
        if let Some(p) = project_at(&dir) {
            projects.push(p);
            continue;
        }
        let inside: Vec<Project> = folders(&dir).iter().filter_map(|d| project_at(d)).collect();
        if !inside.is_empty() {
            groups.push(Group {
                name: name_of(&dir),
                path: dir,
                projects: inside.len(),
            });
            deeper.extend(inside);
        }
    }
    let kind = if projects.is_empty() && groups.len() > 1 {
        "group"
    } else if !projects.is_empty() || !groups.is_empty() {
        "organisation"
    } else if std::fs::read_dir(root).is_ok_and(|mut d| {
        d.all(|e| e.is_ok_and(|e| e.file_name() == ".DS_Store" || e.file_name() == "desktop.ini"))
    }) {
        "empty"
    } else {
        "plain"
    };
    projects.extend(deeper);
    of(kind, projects, groups)
}

#[derive(Deserialize)]
struct At {
    path: PathBuf,
}

pub(crate) async fn look_at(p: Value) -> R<Value> {
    let p: At = params(p)?;
    let at = p.path.clone();
    let seen = tokio::task::spawn_blocking(move || look(&at))
        .await
        .map_err(|e| fail(e.to_string()))?;
    let mut out = serde_json::to_value(seen).map_err(|e| fail(e.to_string()))?;
    out["path"] = json!(p.path);
    out["name"] = json!(name_of(&p.path));
    Ok(out)
}

/// The home folder and the place a new organisation is suggested in.
pub(crate) fn home() -> Value {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let suggested = home.as_ref().map(|h| {
        USUAL
            .iter()
            .map(|n| h.join(n))
            .find(|p| p.is_dir())
            .unwrap_or_else(|| h.clone())
    });
    json!({ "home": home, "suggested": suggested, "separator": std::path::MAIN_SEPARATOR.to_string() })
}

/// A name every system takes as one folder.
fn folder_name(name: &str) -> R<&str> {
    let name = name.trim();
    if name.is_empty() {
        return Err(fail("the folder needs a name"));
    }
    if name.chars().count() > 80 {
        return Err(fail("the name is too long; 80 characters at most"));
    }
    if name.starts_with('.') || name.ends_with('.') {
        return Err(fail("the name cannot start or end with a dot"));
    }
    if let Some(c) = name
        .chars()
        .find(|c| c.is_control() || r#"/\:*?"<>|"#.contains(*c))
    {
        return Err(fail(format!("a folder name cannot hold `{c}`")));
    }
    Ok(name)
}

#[derive(Deserialize)]
struct Make {
    parent: PathBuf,
    name: String,
}

/// Makes the folder of a new organisation; one that is there is taken as it is.
pub(crate) fn make(p: Value) -> R<Value> {
    let p: Make = params(p)?;
    let name = folder_name(&p.name)?;
    if !p.parent.is_absolute() {
        return Err(fail("give the full path of the place"));
    }
    let path = p.parent.join(name);
    if path.exists() && !path.is_dir() {
        return Err(fail(format!("{} is a file", path.display())));
    }
    let existed = path.is_dir();
    std::fs::create_dir_all(&path)
        .map_err(|e| fail(format!("cannot create {}: {e}", path.display())))?;
    Ok(json!({ "path": path, "name": name, "existed": existed }))
}

/// What a person types or copies from a browser, as an address Git takes.
fn address(typed: &str) -> R<String> {
    let t = typed.trim();
    let t = t.strip_prefix("git clone ").unwrap_or(t).trim();
    if t.is_empty() {
        return Err(fail("give the address of the repository"));
    }
    if t.starts_with('-') || t.contains("::") || t.chars().any(char::is_whitespace) {
        return Err(fail(format!("`{t}` is not the address of a repository")));
    }
    if let Some((scheme, rest)) = t.split_once("://") {
        if !matches!(scheme, "https" | "http" | "ssh" | "git" | "file") {
            return Err(fail(format!("`{scheme}` is not a way to get a repository")));
        }
        // A page of the repository in a browser: what comes after its name goes.
        if scheme.starts_with("http") {
            let rest = rest.split(['?', '#']).next().unwrap_or(rest);
            let parts: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
            let end = parts
                .iter()
                .enumerate()
                .skip(3)
                .find(|(_, s)| {
                    matches!(
                        **s,
                        "-" | "tree" | "blob" | "pull" | "pulls" | "issues" | "commit" | "commits"
                    )
                })
                .map_or(parts.len(), |(i, _)| i);
            return Ok(format!("{scheme}://{}", parts[..end].join("/")));
        }
        return Ok(t.to_owned());
    }
    // `owner/name` alone is one on GitHub.
    let short = t.split('/').count() == 2
        && !t.starts_with(['.', '~', '/'])
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c));
    if short {
        return Ok(format!("https://github.com/{t}"));
    }
    if t.contains(':') || Path::new(t).is_absolute() {
        return Ok(t.to_owned());
    }
    Err(fail(format!("`{t}` is not the address of a repository")))
}

#[derive(Deserialize)]
struct Get {
    into: PathBuf,
    /// An address, or `owner/name` of the list from GitHub.
    url: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    branch: Option<String>,
}

/// Clones a repository into an organisation, with the key it needs. A refusal
/// comes back with its repairs, as for every other work with a server.
pub(crate) async fn clone(m: &WorkspacesModule, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: Get = params(p)?;
    if !p.into.is_dir() {
        return Err(fail(format!("{} is not there", p.into.display())));
    }
    let known = m.find_repo(ctx, p.url.trim()).await?;
    let (url, source) = match known {
        Some((source, r)) => (r.clone_url, Some(source)),
        None => (address(&p.url)?, None),
    };
    if p.branch.as_deref().is_some_and(|b| b.starts_with('-')) {
        return Err(fail("that is not a branch"));
    }
    let parts = remote_parts(&url);
    let name = p
        .name
        .filter(|n| !n.trim().is_empty())
        .or_else(|| parts.name.clone())
        .unwrap_or_default();
    let dest = p.into.join(folder_name(&name)?);
    if dest.exists() {
        return Err(fail(format!(
            "{} is already in {}",
            name_of(&dest),
            name_of(&p.into)
        )));
    }
    let repo = parts.full().unwrap_or_else(|| name.clone());
    let git = git_for(ctx, &repo, Some((&url, source.as_deref()))).await?;
    let (u, d, b) = (url.clone(), dest.clone(), p.branch.clone());
    if let Err(e) = blocking(move || git.clone_to(&u, &d, b.as_deref())).await {
        let said = ctx
            .invoke(
                "access.explain",
                json!({ "url": url, "repo": repo, "text": e.to_string() }),
            )
            .await;
        return match said {
            Ok(v) if v["blocked"] == "access" => Ok(v),
            _ => Err(e),
        };
    }
    Ok(json!({ "path": dest, "name": name_of(&dest) }))
}

#[derive(Deserialize)]
struct Move {
    into: PathBuf,
    path: PathBuf,
}

/// Why a folder must stay where it is.
fn stays(from: &Path, into: &Path) -> Option<String> {
    let name = name_of(from);
    if !from.is_dir() {
        return Some(format!("{} is not there", from.display()));
    }
    if !into.is_dir() {
        return Some(format!("{} is not there", into.display()));
    }
    if into.starts_with(from) {
        return Some(format!("{name} holds this organisation"));
    }
    if from.parent() == Some(into) {
        return Some(format!("{name} is already here"));
    }
    if into.join(&name).exists() {
        return Some(format!("there already is a {name} here"));
    }
    // Git writes the full path of both sides of a worktree down.
    let git = from.join(".git");
    let has_trees = std::fs::read_dir(git.join("worktrees")).is_ok_and(|mut d| d.next().is_some());
    (git.is_file() || has_trees).then(|| {
        format!("{name} shares its history with other worktrees, and moving it would cut them off")
    })
}

/// Moves a project into an organisation. Nothing is copied or overwritten.
pub(crate) async fn bring(p: Value) -> R<Value> {
    let p: Move = params(p)?;
    tokio::task::spawn_blocking(move || {
        if let Some(why) = stays(&p.path, &p.into) {
            return Err(fail(why));
        }
        let dest = p.into.join(name_of(&p.path));
        std::fs::rename(&p.path, &dest).map_err(|e| {
            fail(if e.kind() == std::io::ErrorKind::CrossesDevices {
                "it is on another disk; move it with the file manager, it shows up here by itself"
                    .to_owned()
            } else {
                format!("cannot move {}: {e}", p.path.display())
            })
        })?;
        Ok(json!({ "path": dest, "name": name_of(&dest) }))
    })
    .await
    .map_err(|e| fail(e.to_string()))?
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn dir(root: &Path, files: &[&str]) {
        for f in files {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        }
    }

    #[test]
    fn a_folder_is_told_by_what_is_in_it() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        assert_eq!(look(r).kind, "empty");
        assert_eq!(look(&r.join("nowhere")).kind, "missing");
        dir(
            r,
            &[
                "acme/pay/pom.xml",
                "acme/pay/.git/HEAD",
                "acme/shop/build.gradle.kts",
                "beta/ui/package.json",
                "notes/a.txt",
                ".hidden/x/pom.xml",
            ],
        );
        let all = look(r);
        assert_eq!(all.kind, "group");
        let names: Vec<_> = all.groups.iter().map(|g| (&*g.name, g.projects)).collect();
        assert_eq!(names, [("acme", 2), ("beta", 1)]);
        assert_eq!(all.projects.len(), 3);
        let acme = look(&r.join("acme"));
        assert_eq!(acme.kind, "organisation");
        assert_eq!(
            acme.projects
                .iter()
                .map(|p| (p.build, p.git))
                .collect::<Vec<_>>(),
            [(Some("Maven"), true), (Some("Gradle"), false)]
        );
        assert_eq!(look(&r.join("acme/pay")).kind, "project");
        assert_eq!(look(&r.join("notes")).kind, "plain");
        // One project beside the folders makes it an organisation itself.
        dir(r, &["tool/go.mod"]);
        assert_eq!(look(r).kind, "organisation");
    }

    #[test]
    fn addresses_come_as_people_copy_them() {
        let ok = |s: &str| address(s).unwrap();
        assert_eq!(ok("acme/pay"), "https://github.com/acme/pay");
        assert_eq!(
            ok("https://github.com/acme/pay/tree/main/src?tab=x"),
            "https://github.com/acme/pay"
        );
        assert_eq!(
            ok("https://git.corp/team/sub/pay/-/issues"),
            "https://git.corp/team/sub/pay"
        );
        assert_eq!(
            ok(" git clone git@git.corp:acme/pay.git "),
            "git@git.corp:acme/pay.git"
        );
        // A repository may be called like a page.
        assert_eq!(
            ok("https://github.com/acme/tree"),
            "https://github.com/acme/tree"
        );
        for bad in [
            "",
            "pay",
            "--upload-pack=x",
            "ext::sh -c x",
            "data://x/y",
            "a b/c",
        ] {
            assert!(address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn names_that_are_not_one_folder_are_refused() {
        assert_eq!(folder_name(" Acme Pay ").unwrap(), "Acme Pay");
        for bad in ["", "..", ".git", "a/b", r"a\b", "a:b", "end."] {
            assert!(folder_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_project_stays_when_moving_would_harm() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        dir(
            r,
            &[
                "org/pay/a",
                "pay/a",
                "ok/a",
                "tree/.git",
                "main/.git/worktrees/x/HEAD",
            ],
        );
        let org = r.join("org");
        let why = |n: &str| stays(&r.join(n), &org);
        assert!(why("ok").is_none());
        assert!(why("pay").unwrap().contains("already is"));
        assert!(why("org/pay").unwrap().contains("already here"));
        assert!(why("tree").unwrap().contains("worktrees"));
        assert!(why("main").unwrap().contains("worktrees"));
        assert!(stays(r, &org).unwrap().contains("holds"));
    }
}

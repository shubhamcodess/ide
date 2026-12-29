//! The libraries this computer has already: Maven's local repository and Gradle's cache.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a listing is used again.
const FRESH: Duration = Duration::from_secs(30);
/// Folders below the repository a library can be: `org/a/b/c/…`.
const DEEPEST: usize = 14;

/// One library with the versions that are here, the newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Library {
    /// `groupId`.
    pub group: String,
    /// `artifactId`.
    pub artifact: String,
    /// Versions, the newest first.
    pub versions: Vec<String>,
}

type Listing = Option<(Instant, Arc<Vec<Library>>)>;

/// Where libraries are kept on this computer.
#[derive(Debug, Default)]
pub struct Local {
    maven: Option<PathBuf>,
    gradle: Option<PathBuf>,
    known: Mutex<Listing>,
}

impl Local {
    /// Folders given by the caller.
    #[must_use]
    pub fn new(maven: Option<PathBuf>, gradle: Option<PathBuf>) -> Self {
        Self {
            maven,
            gradle,
            known: Mutex::new(None),
        }
    }

    /// The folders of the user who runs this; `settings.xml` may name another one.
    #[must_use]
    pub fn from_env() -> Self {
        let var = |n: &str| {
            std::env::var_os(n)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let home = var("HOME").or_else(|| var("USERPROFILE"));
        let maven = home.as_ref().map(|h| {
            let m2 = h.join(".m2");
            std::fs::read_to_string(m2.join("settings.xml"))
                .ok()
                .and_then(|s| {
                    let t = crate::xml::tree(&s);
                    let v = t.text_of(t.root()?, "localRepository")?;
                    Some(PathBuf::from(
                        v.replace("${user.home}", &h.to_string_lossy()),
                    ))
                })
                .filter(|p| p.is_dir())
                .unwrap_or_else(|| m2.join("repository"))
        });
        let gradle = var("GRADLE_USER_HOME").or_else(|| home.map(|h| h.join(".gradle")));
        Self::new(maven, gradle)
    }

    /// The pom of a library, when it is here.
    #[must_use]
    pub fn pom(&self, group: &str, artifact: &str, version: &str) -> Option<PathBuf> {
        self.file(group, artifact, version, "pom")
    }

    /// Its jar, when it is here.
    #[must_use]
    pub fn jar(&self, group: &str, artifact: &str, version: &str) -> Option<PathBuf> {
        self.file(group, artifact, version, "jar")
    }

    fn file(&self, group: &str, artifact: &str, version: &str, ending: &str) -> Option<PathBuf> {
        // Names from a file make a path: nothing may lead out of the folder.
        let safe = |s: &str| {
            !s.is_empty()
                && !s.contains("..")
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+'))
        };
        if ![group, artifact, version].into_iter().all(safe) {
            return None;
        }
        let name = format!("{artifact}-{version}.{ending}");
        let maven = self.maven.as_ref().map(|m| {
            m.join(group.replace('.', "/"))
                .join(artifact)
                .join(version)
                .join(&name)
        });
        if let Some(p) = maven.filter(|p| p.is_file()) {
            return Some(p);
        }
        let dir = self
            .gradle_files()?
            .join(group)
            .join(artifact)
            .join(version);
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .map(|e| e.path().join(&name))
            .find(|p| p.is_file())
    }

    fn gradle_files(&self) -> Option<PathBuf> {
        Some(self.gradle.as_ref()?.join("caches/modules-2/files-2.1"))
    }

    /// Every library that is here.
    #[must_use]
    pub fn libraries(&self) -> Arc<Vec<Library>> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, list)) = known.as_ref()
            && at.elapsed() < FRESH
        {
            return Arc::clone(list);
        }
        let mut all = std::collections::BTreeMap::<(String, String), Vec<String>>::new();
        if let Some(m) = &self.maven {
            walk(m, &mut Vec::new(), &mut all);
        }
        if let Some(g) = self.gradle_files() {
            for group in dirs(&g) {
                for artifact in dirs(&g.join(&group)) {
                    let versions = dirs(&g.join(&group).join(&artifact));
                    all.entry((group.clone(), artifact))
                        .or_default()
                        .extend(versions);
                }
            }
        }
        let list: Vec<Library> = all
            .into_iter()
            .map(|((group, artifact), mut versions)| {
                versions.sort_by(|a, b| newer(a, b));
                versions.dedup();
                Library {
                    group,
                    artifact,
                    versions,
                }
            })
            .collect();
        let list = Arc::new(list);
        *known = Some((Instant::now(), Arc::clone(&list)));
        list
    }

    /// The versions of one library that are here, the newest first.
    #[must_use]
    pub fn versions(&self, group: &str, artifact: &str) -> Vec<String> {
        self.libraries()
            .iter()
            .find(|l| l.group == group && l.artifact == artifact)
            .map(|l| l.versions.clone())
            .unwrap_or_default()
    }
}

/// The sources of a library, beside its jar: in the same folder as Maven keeps
/// them, or in one of the folders next to it as Gradle does.
#[must_use]
pub fn sources_of(jar: &Path) -> Option<PathBuf> {
    let stem = jar.file_name()?.to_str()?.strip_suffix(".jar")?;
    let name = format!("{stem}-sources.jar");
    let near = jar.with_file_name(&name);
    if near.is_file() {
        return Some(near);
    }
    let version = jar.parent()?.parent()?;
    let gradle = jar
        .components()
        .any(|c| c.as_os_str().to_string_lossy() == "files-2.1");
    if !gradle {
        return None;
    }
    std::fs::read_dir(version)
        .ok()?
        .flatten()
        .map(|e| e.path().join(&name))
        .find(|p| p.is_file())
}

fn dirs(at: &Path) -> Vec<String> {
    std::fs::read_dir(at)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
        .collect()
}

fn walk(
    at: &Path,
    names: &mut Vec<String>,
    out: &mut std::collections::BTreeMap<(String, String), Vec<String>>,
) {
    if names.len() > DEEPEST {
        return;
    }
    for d in dirs(at) {
        let here = at.join(&d);
        // `…/artifact/version/artifact-version.pom`
        if let Some((artifact, group)) = names.split_last()
            && !group.is_empty()
            && here.join(format!("{artifact}-{d}.pom")).is_file()
        {
            out.entry((group.join("."), artifact.clone()))
                .or_default()
                .push(d);
            continue;
        }
        names.push(d);
        walk(&here, names, out);
        names.pop();
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Piece {
    /// Lower comes before a release: alpha, beta, milestone, candidate, snapshot.
    Word(u8, String),
    Number(u128),
}

fn pieces(v: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut run = String::new();
    let mut digits = false;
    let push = |run: &mut String, digits: bool, out: &mut Vec<Piece>| {
        if run.is_empty() {
            return;
        }
        let w = std::mem::take(run);
        if digits {
            out.push(Piece::Number(w.parse().unwrap_or(u128::MAX)));
        } else {
            let rank = match w.as_str() {
                "alpha" | "a" | "dev" | "ea" | "preview" | "pre" => 0,
                "beta" | "b" => 1,
                "milestone" | "m" => 2,
                "rc" | "cr" => 3,
                "snapshot" => 4,
                "final" | "ga" | "release" => 5,
                "sp" => 6,
                _ => 7,
            };
            out.push(Piece::Word(rank, w));
        }
    };
    for c in v.to_lowercase().chars() {
        if matches!(c, '.' | '-' | '_' | '+') {
            push(&mut run, digits, &mut out);
            continue;
        }
        if c.is_ascii_digit() != digits {
            push(&mut run, digits, &mut out);
            digits = c.is_ascii_digit();
        }
        run.push(c);
    }
    push(&mut run, digits, &mut out);
    out
}

/// Orders versions as Maven does, the newest first.
#[must_use]
pub fn newer(a: &str, b: &str) -> Ordering {
    let (x, y) = (pieces(a), pieces(b));
    let release = Piece::Word(5, String::new());
    for i in 0..x.len().max(y.len()) {
        let (p, q) = (x.get(i).unwrap_or(&release), y.get(i).unwrap_or(&release));
        let o = match (p, q) {
            (Piece::Number(m), Piece::Number(n)) => m.cmp(n),
            (Piece::Number(0), Piece::Word(5, _)) | (Piece::Word(5, _), Piece::Number(0)) => {
                Ordering::Equal
            }
            (Piece::Number(_), Piece::Word(..)) => Ordering::Greater,
            (Piece::Word(..), Piece::Number(_)) => Ordering::Less,
            (Piece::Word(5, _), Piece::Word(5, _)) => Ordering::Equal,
            (Piece::Word(r, m), Piece::Word(s, n)) => r.cmp(s).then_with(|| m.cmp(n)),
        };
        if o != Ordering::Equal {
            return o.reverse();
        }
    }
    Ordering::Equal
}

/// A finished version: no candidate, no snapshot.
#[must_use]
pub fn finished(v: &str) -> bool {
    !pieces(v).iter().any(|p| matches!(p, Piece::Word(0..=4, _)))
}

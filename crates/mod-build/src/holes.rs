//! Known security holes of the libraries a build uses, as the open database OSV has them.
//!
//! It is told names and versions of libraries, so it is asked only when the person or their
//! organisation allows it. What it said is kept, and build files are marked from that alone.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use core_fetch::{FetchError, Fetcher};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::classpath::Classpath;
use crate::local::newer;
use crate::pom::Problem;

/// The host this asks.
pub const HOST: &str = "api.osv.dev:443";
const API: &str = "https://api.osv.dev/v1";
/// Whether it may be asked at all.
pub const SETTING: &str = "build.library_holes";
/// Where a copy of the database answers, for organisations that have one.
pub const ADDRESS: &str = "build.library_holes_url";

const MAX_BYTES: u64 = 16 * 1024 * 1024;
/// What one question may hold.
const AT_ONCE: usize = 500;
/// How long an answer about a library holds.
const FRESH_MS: u64 = 24 * 60 * 60 * 1000;

/// A library as a build uses it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Used {
    /// `group:artifact`.
    pub name: String,
    /// The version that is used.
    pub version: String,
}

/// The versions in which something is open: from the first on, until before the second
/// (or up to and with the third).
type Range = (String, Option<String>, Option<String>);

/// One known hole.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hole {
    /// Its number in the database.
    pub id: String,
    /// The number people know it by.
    pub cve: String,
    /// In one line.
    pub summary: String,
    /// `critical`, `high`, `moderate`, `low` or empty.
    pub severity: String,
    modified: String,
    ranges: BTreeMap<String, Vec<Range>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Said {
    at_ms: u64,
    ids: Vec<String>,
}

/// All that was said so far.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Known {
    asked: HashMap<String, Said>,
    holes: HashMap<String, Hole>,
    /// What each folder used when it was looked at last.
    used: HashMap<String, Vec<Used>>,
}

/// What was said, in memory and in the cache folder.
#[derive(Debug, Default)]
pub struct Store(Mutex<Option<Arc<Known>>>);

impl Store {
    /// What is known, read once.
    pub fn known(&self, dir: &Path) -> Arc<Known> {
        let mut have = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(have.get_or_insert_with(|| {
            Arc::new(
                std::fs::read(dir.join("holes.json"))
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
                    .unwrap_or_default(),
            )
        }))
    }

    /// Keeps it.
    pub fn keep(&self, dir: &Path, k: Known) -> Arc<Known> {
        let k = Arc::new(k);
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&k));
        let file = dir.join("holes.json");
        let part = dir.join("holes.json.part");
        let kept = std::fs::create_dir_all(dir)
            .and_then(|()| std::fs::write(&part, serde_json::to_vec(&*k).unwrap_or_default()))
            .and_then(|()| std::fs::rename(&part, &file));
        if let Err(e) = kept {
            tracing::debug!(error = %e, "what is known of libraries was not kept");
        }
        k
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The library a jar of a local repository is.
#[must_use]
pub fn of_jar(jar: &Path) -> Option<Used> {
    let parts: Vec<&str> = jar.iter().filter_map(|c| c.to_str()).collect();
    if let Some(i) = parts.iter().rposition(|p| *p == "files-2.1") {
        let [group, artifact, version] = parts.get(i + 1..i + 4)? else {
            return None;
        };
        return Some(Used {
            name: format!("{group}:{artifact}"),
            version: (*version).to_owned(),
        });
    }
    let i = parts.iter().rposition(|p| *p == "repository")?;
    let [group @ .., artifact, version, file] = parts.get(i + 1..)? else {
        return None;
    };
    (!group.is_empty() && file.starts_with(&format!("{artifact}-"))).then(|| Used {
        name: format!("{}:{artifact}", group.join(".")),
        version: (*version).to_owned(),
    })
}

/// All libraries of a build, each with whether only tests use it.
#[must_use]
pub fn of_classpath(c: &Classpath) -> BTreeMap<Used, bool> {
    let mut out = BTreeMap::new();
    for (set, paths) in c.modules.values().flatten() {
        let test = set != "main";
        for jar in paths.compile.iter().chain(&paths.runtime) {
            if let Some(u) = of_jar(jar) {
                let only = out.entry(u).or_insert(true);
                *only = *only && test;
            }
        }
    }
    out
}

fn hole(v: &Value) -> Hole {
    let s = |p: &str| {
        v.pointer(p)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut ranges: BTreeMap<String, Vec<Range>> = BTreeMap::new();
    for a in list(&v["affected"]) {
        if a["package"]["ecosystem"] != "Maven" {
            continue;
        }
        let name = a["package"]["name"].as_str().unwrap_or("").to_owned();
        for r in list(&a["ranges"]) {
            let mut from: Option<String> = None;
            for e in list(&r["events"]) {
                let at = |k: &str| e[k].as_str().map(str::to_owned);
                if let Some(x) = at("introduced") {
                    from = Some(x);
                } else if let Some(start) = from.take() {
                    ranges.entry(name.clone()).or_default().push((
                        start,
                        at("fixed"),
                        at("last_affected"),
                    ));
                }
            }
            if let Some(start) = from {
                ranges
                    .entry(name.clone())
                    .or_default()
                    .push((start, None, None));
            }
        }
    }
    let id = s("/id");
    let cve = list(&v["aliases"])
        .iter()
        .filter_map(Value::as_str)
        .find(|a| a.starts_with("CVE-"))
        .map_or_else(|| id.clone(), str::to_owned);
    let summary = Some(s("/summary")).filter(|x| !x.is_empty());
    Hole {
        id,
        cve,
        summary: summary.unwrap_or_else(|| {
            s("/details")
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(200)
                .collect()
        }),
        severity: s("/database_specific/severity").to_lowercase(),
        modified: s("/modified"),
        ranges,
    }
}

impl Hole {
    /// The first version in which it is closed, for one who uses `version`.
    #[must_use]
    pub fn closed_in(&self, u: &Used) -> Option<&str> {
        // `newer` puts the newer one first.
        let before = |a: &str, b: &str| newer(a, b).is_gt();
        let ranges = self.ranges.get(&u.name)?;
        let own = ranges.iter().find(|(from, fixed, _)| {
            (from == "0" || !before(&u.version, from))
                && fixed.as_ref().is_none_or(|f| before(&u.version, f))
        });
        own.and_then(|r| r.1.as_deref()).or_else(|| {
            let later = ranges.iter().filter_map(|r| r.1.as_deref());
            later
                .filter(|f| before(&u.version, f))
                .min_by(|a, b| newer(b, a))
        })
    }
}

impl Known {
    /// The holes of a library, the worst first.
    #[must_use]
    pub fn of(&self, u: &Used) -> Vec<&Hole> {
        let mut out: Vec<&Hole> = self
            .asked
            .get(&format!("{}:{}", u.name, u.version))
            .into_iter()
            .flat_map(|s| &s.ids)
            .filter_map(|id| self.holes.get(id))
            .collect();
        out.sort_by_key(|h| (rank(&h.severity), h.cve.clone()));
        out
    }

    /// The first version that closes all of them; `None` when one stays open.
    #[must_use]
    pub fn closes(&self, u: &Used) -> Option<String> {
        let all: Option<Vec<&str>> = self.of(u).into_iter().map(|h| h.closed_in(u)).collect();
        all?.into_iter()
            .min_by(|a, b| newer(a, b))
            .map(str::to_owned)
    }

    /// Remembers what a folder uses.
    pub fn uses(&mut self, folder: &str, used: Vec<Used>) {
        self.used.insert(folder.to_owned(), used);
    }

    /// Whether this folder was looked at.
    #[must_use]
    pub fn has(&self, folder: &str) -> bool {
        self.used.contains_key(folder)
    }

    /// When the oldest of these answers was given; `None` when one is missing.
    #[must_use]
    pub fn since(&self, used: &[Used]) -> Option<u64> {
        used.iter()
            .map(|u| {
                self.asked
                    .get(&format!("{}:{}", u.name, u.version))
                    .map(|s| s.at_ms)
            })
            .min()
            .flatten()
    }
}

const fn rank(severity: &str) -> u8 {
    match severity.as_bytes() {
        b"critical" => 0,
        b"high" => 1,
        b"moderate" => 2,
        b"low" => 3,
        _ => 4,
    }
}

/// Asks about the libraries that were not asked about lately.
///
/// # Errors
/// The database cannot be reached or says something else.
pub fn ask(
    f: &Fetcher,
    base: &str,
    mut k: Known,
    used: &[Used],
    again: bool,
    allow: &dyn Fn(&str) -> bool,
) -> Result<Known, FetchError> {
    let base = if base.is_empty() { API } else { base }.trim_end_matches('/');
    let now = now_ms();
    let key = |u: &Used| format!("{}:{}", u.name, u.version);
    let want: Vec<&Used> = used
        .iter()
        .filter(|u| {
            again
                || k.asked
                    .get(&key(u))
                    .is_none_or(|s| now.saturating_sub(s.at_ms) > FRESH_MS)
        })
        .collect();
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    for part in want.chunks(AT_ONCE) {
        let queries: Vec<Value> = part
            .iter()
            .map(|u| {
                json!({ "version": u.version, "package": { "ecosystem": "Maven", "name": u.name } })
            })
            .collect();
        let url = format!("{base}/querybatch");
        let said = f.post_json(&url, &json!({ "queries": queries }), MAX_BYTES, allow)?;
        let results = said["results"].as_array().cloned().unwrap_or_default();
        for (u, r) in part.iter().zip(&results) {
            let mut own = Vec::new();
            for v in r["vulns"].as_array().into_iter().flatten() {
                // Numbers go into an address: only what a number may hold.
                let id = v["id"].as_str().unwrap_or("");
                let fine = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
                if !id.is_empty() && id.len() < 60 && id.bytes().all(fine) {
                    own.push(id.to_owned());
                    let modified = v["modified"].as_str().unwrap_or("");
                    ids.insert(id.to_owned(), modified.to_owned());
                }
            }
            let said = Said {
                at_ms: now,
                ids: own,
            };
            k.asked.insert(key(u), said);
        }
    }
    for (id, modified) in ids {
        if k.holes.get(&id).is_some_and(|h| h.modified == modified) {
            continue;
        }
        let v = f.get_json(&format!("{base}/vulns/{id}"), MAX_BYTES, allow)?;
        k.holes.insert(id, hole(&v));
    }
    Ok(k)
}

/// A place in a build file where a library is named.
struct Place {
    from: usize,
    to: usize,
    /// Where its version stands, if it stands there.
    version: Option<(usize, usize)>,
}

/// Where a build file names a library.
fn places(text: &str, xml: bool, name: &str) -> Vec<Place> {
    let Some((group, artifact)) = name.split_once(':') else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if xml {
        let t = crate::xml::tree(text);
        for (i, e) in t.els.iter().enumerate() {
            if e.name != "dependency" {
                continue;
            }
            let value = |n: &str| {
                t.child(i, n).map(|c| {
                    let (v, from, to) = t.value(c);
                    (v.to_owned(), from, to)
                })
            };
            let (Some(g), Some(a)) = (value("groupId"), value("artifactId")) else {
                continue;
            };
            if g.0 != group || a.0 != artifact {
                continue;
            }
            let version = value("version").and_then(|(v, from, to)| {
                let Some(prop) = v.strip_prefix("${").and_then(|p| p.strip_suffix('}')) else {
                    return Some((from, to));
                };
                let of = t.els.iter().position(|e| e.name == prop)?;
                let (_, from, to) = t.value(of);
                Some((from, to))
            });
            out.push(Place {
                from: a.1,
                to: a.2,
                version,
            });
        }
        return out;
    }
    let mut at = 0;
    while let Some(i) = text.get(at..).and_then(|t| t.find(name)) {
        let (from, to) = (at + i, at + i + name.len());
        at = to;
        let quote = |c: Option<char>| matches!(c, Some('"' | '\''));
        if !quote(text.get(..from).and_then(|t| t.chars().next_back())) {
            continue;
        }
        let rest = text.get(to..).unwrap_or_default();
        let version = rest.strip_prefix(':').and_then(|r| {
            let len = r.find(['"', '\'', ':', '@'])?;
            // A name of a variable has no version to change here.
            (len > 0 && !r.get(..len)?.contains('$')).then_some((to + 1, to + 1 + len))
        });
        if version.is_some() || quote(rest.chars().next()) || rest.starts_with(":$") {
            out.push(Place { from, to, version });
        }
    }
    out
}

/// What to write instead, and where.
pub type Change = (usize, usize, String);

/// What a build file is marked with, and the version to change to.
#[must_use]
pub fn marks(k: &Known, folder: &str, text: &str, xml: bool) -> Vec<(Problem, Option<Change>)> {
    let Some(used) = k.used.get(folder) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let names: BTreeSet<&str> = used.iter().map(|u| u.name.as_str()).collect();
    for name in names {
        for p in places(text, xml, name) {
            let written = p.version.and_then(|(a, b)| text.get(a..b));
            let u = match written {
                Some(v) => Used {
                    name: name.to_owned(),
                    version: v.to_owned(),
                },
                None => match used.iter().find(|u| u.name == name) {
                    Some(u) => u.clone(),
                    None => continue,
                },
            };
            let holes = k.of(&u);
            let Some(worst) = holes.first() else {
                continue;
            };
            let more = match holes.len() {
                1 => String::new(),
                n => format!(" and {} more", n - 1),
            };
            let closes = k.closes(&u);
            let then = closes.as_ref().map_or_else(
                || "No version closes all of it yet.".to_owned(),
                |v| format!("Closed from {v} on."),
            );
            let how = match worst.severity.as_str() {
                "" => String::new(),
                s => format!(", {s}"),
            };
            out.push((
                Problem {
                    from: p.from,
                    to: p.to,
                    message: format!(
                        "{} has a known security hole: {}{how}{more}. {}. {then}",
                        u.version,
                        worst.cve,
                        worst.summary.trim_end_matches('.')
                    ),
                    warning: true,
                },
                p.version.zip(closes).map(|((a, b), v)| (a, b, v)),
            ));
        }
    }
    out
}

/// Where a build file names a library: line and column, from zero.
#[must_use]
pub fn named_at(text: &str, xml: bool, name: &str) -> Option<(usize, usize)> {
    let at = places(text, xml, name).first()?.from;
    let before = text.get(..at)?;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    Some((
        before.matches('\n').count(),
        before.get(start..)?.encode_utf16().count(),
    ))
}

/// The answer for a folder.
#[must_use]
pub fn answer(k: &Known, used: &BTreeMap<Used, bool>, declared: &BTreeSet<String>) -> Value {
    let mut found: Vec<(u8, Value)> = used
        .iter()
        .filter_map(|(u, test)| {
            let holes = k.of(u);
            let worst = holes.first()?;
            let list: Vec<Value> = holes
                .iter()
                .map(|h| {
                    json!({ "id": h.id, "cve": h.cve, "summary": h.summary,
                        "severity": h.severity, "closed_in": h.closed_in(u) })
                })
                .collect();
            Some((
                rank(&worst.severity),
                json!({ "name": u.name, "version": u.version, "severity": worst.severity,
                    "test": test, "declared": declared.contains(&u.name),
                    "closes": k.closes(u), "holes": list }),
            ))
        })
        .collect();
    found.sort_by_key(|(r, v)| (*r, v["name"].as_str().unwrap_or("").to_owned()));
    let names: Vec<Used> = used.keys().cloned().collect();
    json!({
        "libraries": used.len(),
        "at_ms": k.since(&names),
        "found": found.into_iter().map(|f| f.1).collect::<Vec<_>>(),
    })
}

/// Where what is known is kept.
#[must_use]
pub fn folder(cache: &Path) -> PathBuf {
    cache.join("build")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn log4j() -> Known {
        let v = json!({
            "id": "GHSA-jfh8-c2jp-5v3q", "aliases": ["CVE-2021-44228"], "summary": "Code from outside runs",
            "modified": "x", "database_specific": {"severity": "CRITICAL"},
            "affected": [{"package": {"ecosystem": "Maven", "name": "org.a:core"}, "ranges": [
                {"type": "ECOSYSTEM", "events": [{"introduced": "2.13.0"}, {"fixed": "2.15.0"}]},
                {"type": "ECOSYSTEM", "events": [{"introduced": "0"}, {"fixed": "2.12.2"}]}]}]});
        let w = json!({"id": "GHSA-2", "modified": "y", "details": "Too deep\nmore",
            "affected": [{"package": {"ecosystem": "Maven", "name": "org.a:core"}, "ranges": [
                {"events": [{"introduced": "2.0"}, {"fixed": "2.17.1"}]}]}]});
        let mut k = Known::default();
        for x in [v, w] {
            let h = hole(&x);
            k.holes.insert(h.id.clone(), h);
        }
        let said = Said {
            at_ms: 1,
            ids: vec!["GHSA-2".into(), "GHSA-jfh8-c2jp-5v3q".into()],
        };
        k.asked.insert("org.a:core:2.14.1".into(), said);
        k.uses("f", vec![core()]);
        k
    }
    fn core() -> Used {
        Used {
            name: "org.a:core".into(),
            version: "2.14.1".into(),
        }
    }

    #[test]
    fn jars_have_names() {
        let m = of_jar(Path::new(
            "/h/.m2/repository/org/a/core/2.14.1/core-2.14.1.jar",
        ));
        assert_eq!(m, Some(core()));
        let g = of_jar(Path::new(
            "/h/caches/modules-2/files-2.1/org.a/core/2.14.1/ab12/core-2.14.1.jar",
        ));
        assert_eq!(g, Some(core()));
        assert_eq!(of_jar(Path::new("/w/app/target/classes")), None);
    }

    #[test]
    fn the_version_that_closes_all() {
        let k = log4j();
        assert_eq!(k.of(&core())[0].cve, "CVE-2021-44228");
        assert_eq!(k.of(&core())[1].summary, "Too deep");
        assert_eq!(k.of(&core())[0].closed_in(&core()), Some("2.15.0"));
        assert_eq!(k.closes(&core()).as_deref(), Some("2.17.1"));
        let old = Used {
            version: "2.11.0".into(),
            ..core()
        };
        assert_eq!(
            k.holes["GHSA-jfh8-c2jp-5v3q"].closed_in(&old),
            Some("2.12.2")
        );
    }

    #[test]
    fn marks_in_a_pom() {
        let k = log4j();
        let pom = |v: &str| {
            format!(
                "<project><properties><a.v>2.14.1</a.v></properties><dependencies><dependency><groupId>org.a</groupId><artifactId>core</artifactId>{v}</dependency></dependencies></project>"
            )
        };
        let text = pom("<version>2.14.1</version>");
        let m = marks(&k, "f", &text, true);
        assert_eq!(m.len(), 1);
        assert_eq!(&text[m[0].0.from..m[0].0.to], "core");
        assert!(
            m[0].0
                .message
                .contains("CVE-2021-44228, critical and 1 more")
        );
        let (a, b, v) = m[0].1.clone().unwrap();
        assert_eq!((&text[a..b], v.as_str()), ("2.14.1", "2.17.1"));
        // Through a property, the property is changed.
        let text = pom("<version>${a.v}</version>");
        let (a, _, _) = marks(&k, "f", &text, true)[0].1.clone().unwrap();
        assert!(a < text.find("<dependencies>").unwrap());
        // Another version is not known, and one that a parent gives has nothing to change.
        assert!(marks(&k, "f", &pom("<version>2.20.0</version>"), true).is_empty());
        assert!(marks(&k, "f", &pom(""), true)[0].1.is_none());
    }

    #[test]
    fn marks_in_gradle() {
        let k = log4j();
        let text = "implementation(\"org.a:core:2.14.1\")\nimplementation 'org.a:core-more:2.14.1'\napi(\"org.a:core:$v\")";
        let m = marks(&k, "f", text, false);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].1.as_ref().unwrap().2, "2.17.1");
        assert!(m[1].1.is_none());
    }
}

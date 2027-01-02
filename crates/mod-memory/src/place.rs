//! Where one is, and where a note belongs (ADR-0144). A note goes to the
//! smallest place that fits; wider only on the word of the person.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};

use plugin_sdk::ModuleContext;

use crate::note::{Kind, Note, Scope};
use crate::words;

/// Projects of a folder that holds several.
const MOST_PROJECTS: usize = 60;
/// Files looked at to learn the languages of a project.
const MOST_FILES: usize = 4_000;

/// An organisation: an owner on a server, or several that the person keeps as one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Org {
    /// `server/owner` of this project.
    pub(crate) key: String,
    /// All owners that are the same organisation.
    #[serde(skip)]
    pub(crate) keys: Vec<String>,
    pub(crate) name: String,
}

/// A project, by all the ways a note may name it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Project {
    /// Its Git address without the protocol, else its folder.
    pub(crate) key: String,
    #[serde(skip)]
    pub(crate) keys: Vec<String>,
    pub(crate) name: String,
    pub(crate) root: PathBuf,
    pub(crate) org: Option<Org>,
    /// The whole of it is open, not a folder inside: what is not here is gone.
    #[serde(skip)]
    pub(crate) whole: bool,
    /// The top of its files: of the repository, where a folder inside is open.
    #[serde(skip)]
    pub(crate) top: PathBuf,
}

/// A file one works with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Touched {
    /// The names of its project; none where it is in none of them.
    keys: Vec<String>,
    /// Its path below the top of the project.
    path: String,
}
impl Touched {
    /// Whether a note is for it.
    pub(crate) fn is_for(&self, n: &Note, like: &core_index::Globs) -> bool {
        (n.scope != Scope::Project || self.keys.contains(&n.project)) && like.matches(&self.path)
    }
}

/// Where a session works.
#[derive(Debug, Clone, Default)]
pub(crate) struct Where {
    /// Those of one organisation: notes of two do not meet in a session.
    pub(crate) projects: Vec<Project>,
    pub(crate) languages: Vec<String>,
}

fn text(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// The folder of the repository that holds `at`, and where its settings are.
/// A worktree is its repository.
fn repository(at: &Path) -> Option<(PathBuf, PathBuf)> {
    for dir in at.ancestors() {
        let git = dir.join(".git");
        if git.is_dir() {
            return Some((dir.to_owned(), git.join("config")));
        }
        if let Some(t) = text(&git) {
            let of = PathBuf::from(t.trim().strip_prefix("gitdir:")?.trim());
            let of = if of.is_absolute() { of } else { dir.join(of) };
            let common =
                text(&of.join("commondir")).map_or_else(|| of.clone(), |c| of.join(c.trim()));
            let common = common.canonicalize().unwrap_or(common);
            // The folder beside `.git`; a bare repository has none.
            let home = common
                .file_name()
                .filter(|n| *n == ".git")
                .and(common.parent())
                .map_or_else(|| dir.to_owned(), Path::to_path_buf);
            return Some((home, common.join("config")));
        }
    }
    None
}

/// The address that names a repository: of the original, where it is a fork.
fn address(config: &str) -> Option<String> {
    let mut remote = None;
    let mut found: Vec<(String, String)> = Vec::new();
    for line in config.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            remote = l
                .strip_prefix("[remote \"")
                .and_then(|r| r.strip_suffix("\"]"))
                .map(str::to_owned);
        } else if let (Some(r), Some((k, v))) = (&remote, l.split_once('='))
            && k.trim() == "url"
        {
            found.push((r.clone(), v.trim().to_owned()));
        }
    }
    let rank = |n: &str| match n {
        "upstream" => 0,
        "origin" => 1,
        _ => 2,
    };
    found.sort_by_key(|(n, _)| rank(n));
    found.into_iter().next().map(|(_, u)| u)
}

fn slashes(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}
fn last(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| slashes(p))
}

fn project(at: &Path, orgs: &[Value]) -> Option<Project> {
    let (home, config) = repository(at)?;
    let folder = slashes(&home);
    let mut p = Project {
        key: folder.clone(),
        keys: vec![folder],
        name: last(&home),
        root: at.to_owned(),
        org: None,
        whole: at.join(".git").exists(),
        top: at
            .ancestors()
            .find(|d| d.join(".git").exists())
            .unwrap_or(at)
            .to_owned(),
    };
    let Some(url) = text(&config).as_deref().and_then(address) else {
        return Some(p);
    };
    let parts = core_git::remote_parts(&url);
    let (Some(host), Some(owner), Some(name)) = (parts.host, parts.owner, parts.name) else {
        return Some(p);
    };
    let key = format!("{host}/{owner}").to_lowercase();
    p.key = format!("{key}/{}", name.to_lowercase());
    p.keys.insert(0, p.key.clone());
    p.name = name;
    let known = orgs.iter().find(|o| {
        o["owners"]
            .as_array()
            .is_some_and(|l| l.iter().any(|x| x.as_str().is_some_and(|x| x == key)))
    });
    let keys = known.and_then(|o| o["owners"].as_array()).map_or_else(
        || vec![key.clone()],
        |l| {
            l.iter()
                .filter_map(|x| x.as_str().map(str::to_lowercase))
                .collect()
        },
    );
    let plain = owner.rsplit('/').next().unwrap_or(&owner).to_owned();
    // The first one is made by the app and has a name of the app.
    let named = known
        .filter(|o| o["id"] != "default")
        .and_then(|o| o["name"].as_str());
    p.org = Some(Org {
        name: named.map_or(plain, str::to_owned),
        key,
        keys,
    });
    Some(p)
}

/// The languages of some projects, from the endings of their files.
fn languages(projects: &[Project]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in projects {
        let mut left = MOST_FILES;
        let mut todo = vec![(p.root.clone(), 0)];
        while let Some((dir, deep)) = todo.pop() {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                left = left.saturating_sub(1);
                let name = e.file_name().to_string_lossy().into_owned();
                let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
                if is_dir {
                    let made = ["target", "build", "node_modules", "out", "dist", "vendor"];
                    if deep < 14 && !name.starts_with('.') && !made.contains(&name.as_str()) {
                        todo.push((e.path(), deep + 1));
                    }
                } else if let Some(l) = name
                    .rsplit_once('.')
                    // A build file in Kotlin makes no Kotlin project.
                    .filter(|_| !name.ends_with(".gradle.kts"))
                    .and_then(|(_, end)| words::language_of(end))
                    && !out.iter().any(|o| o == l)
                {
                    out.push(l.to_owned());
                }
            }
            if left == 0 {
                break;
            }
        }
    }
    out
}

impl Where {
    /// Reads it from the disk. `orgs` are those of the keys of the person.
    pub(crate) fn of(roots: &[PathBuf], orgs: &[Value]) -> Self {
        let mut all: Vec<Project> = Vec::new();
        for r in roots {
            let r = r.canonicalize().unwrap_or_else(|_| r.clone());
            if let Some(p) = project(&r, orgs) {
                all.push(p);
                continue;
            }
            let mut inside: Vec<PathBuf> = std::fs::read_dir(&r)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.join(".git").exists())
                .collect();
            inside.sort();
            inside.truncate(MOST_PROJECTS);
            let inside: Vec<Project> = inside.iter().filter_map(|p| project(p, orgs)).collect();
            let key = slashes(&r);
            let org = inside.first().and_then(|p| p.org.clone());
            all.push(Project {
                keys: vec![key.clone()],
                key,
                name: last(&r),
                top: r.clone(),
                root: r,
                org,
                whole: true,
            });
            all.extend(inside);
        }
        let mut out: Vec<Project> = Vec::new();
        let first = all.first().and_then(|p| p.org.clone());
        for p in all {
            let same = match (&first, &p.org) {
                (Some(a), Some(b)) => a.keys.contains(&b.key),
                (None, None) => true,
                _ => false,
            };
            if same && !out.iter().any(|o| o.key == p.key) {
                out.push(p);
            }
        }
        let languages = languages(&out);
        Self {
            projects: out,
            languages,
        }
    }

    pub(crate) fn org(&self) -> Option<&Org> {
        self.projects.iter().find_map(|p| p.org.as_ref())
    }

    /// The one that a name or a path means, else the first.
    pub(crate) fn project(&self, named: Option<&str>) -> Option<&Project> {
        let named = named.map(str::trim).filter(|n| !n.is_empty());
        named
            .and_then(|n| {
                self.projects
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(n) || p.keys.iter().any(|k| k == n))
            })
            .or_else(|| self.projects.first())
    }

    /// Whether all that a session works in is among the projects here: what was
    /// said in one of another project, too, is not only of this one.
    pub(crate) fn has_all(&self, roots: &[PathBuf], orgs: &[Value]) -> bool {
        !roots.is_empty()
            && roots.iter().all(|r| {
                let r = r.canonicalize().unwrap_or_else(|_| r.clone());
                let key = project(&r, orgs).map_or_else(|| slashes(&r), |p| p.key);
                self.projects.iter().any(|p| p.keys.contains(&key))
            })
    }

    /// Files by their project and their path in it.
    pub(crate) fn touched(&self, files: &[PathBuf]) -> Vec<Touched> {
        files
            .iter()
            .map(|f| {
                let of = self
                    .projects
                    .iter()
                    .filter_map(|p| Some((p, f.strip_prefix(&p.top).ok()?)))
                    // A repository inside of a folder with several.
                    .max_by_key(|(p, _)| p.top.as_os_str().len());
                let path = slashes(of.map_or(f.as_path(), |(_, rest)| rest));
                Touched {
                    keys: of.map(|(p, _)| p.keys.clone()).unwrap_or_default(),
                    path: path.trim_start_matches('/').to_owned(),
                }
            })
            .collect()
    }

    /// Whether a note counts here, whatever its state.
    pub(crate) fn holds(&self, n: &Note) -> bool {
        match n.scope {
            Scope::Everywhere => true,
            Scope::Organisation => self.org().is_some_and(|o| o.keys.contains(&n.organisation)),
            Scope::Project => self.projects.iter().any(|p| p.keys.contains(&n.project)),
        }
    }

    /// Whether its languages are here; where none are known, it is let through.
    pub(crate) fn speaks(&self, n: &Note) -> bool {
        n.languages.is_empty()
            || self.languages.is_empty()
            || n.languages.iter().any(|l| self.languages.contains(l))
    }

    pub(crate) fn told(&self) -> Value {
        json!({
            "projects": self.projects,
            "organisation": self.org(),
            "languages": self.languages,
        })
    }
}

/// What is known when a note comes.
#[derive(Debug, Clone, Default)]
pub(crate) struct Given<'a> {
    pub(crate) kind: Kind,
    /// What the agent thinks; none when it is not sure.
    pub(crate) wish: Option<Scope>,
    /// Words of the person about the place, found again in what they typed.
    pub(crate) placed: Option<&'a str>,
    /// The note is from the person's own words.
    pub(crate) said: bool,
    /// It names something of just this project.
    pub(crate) tied: bool,
    pub(crate) text: &'a str,
}

/// Where it goes, and whether the person is asked if that is right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Goes {
    pub(crate) scope: Scope,
    pub(crate) ask: bool,
}

/// The rules of ADR-0144, the first that fits counts.
pub(crate) fn goes(g: &Given<'_>, project: &str, org: Option<&str>) -> Goes {
    let sure = |scope| Goes { scope, ask: false };
    let here = org.unwrap_or_default();
    // 1. The person named the place. An agent may read it narrower, not wider.
    if let Some(named) = g.placed.and_then(|w| words::place_in(w, project, here)) {
        let scope = g.wish.map_or(named, |w| w.min(named));
        return sure(if org.is_none() && scope == Scope::Organisation {
            Scope::Project
        } else {
            scope
        });
    }
    // 2. It is tied to this code.
    if g.tied || g.kind == Kind::Project || g.kind == Kind::HowTo {
        return sure(Scope::Project);
    }
    // 3. It is about the person. What an agent only believes goes no further.
    if g.kind == Kind::Me && g.said && !words::about_code(g.text) {
        return sure(Scope::Everywhere);
    }
    // 4. Unclear: here for now. An agent that means just here leaves no doubt.
    Goes {
        scope: Scope::Project,
        ask: g.said && g.wish != Some(Scope::Project),
    }
}

/// Whether a text names something that is only in these projects: one of them,
/// a file, a ticket, or a class that the index knows.
pub(crate) async fn tied(ctx: &ModuleContext, at: &Where, text: &str) -> bool {
    let low = words::plain(text);
    let names = words::names_in(text);
    let named = at.projects.iter().any(|p| {
        let n = p.name.to_lowercase();
        // `orders` is a word of plain language, `shop-orders` is not.
        n.contains(['-', '_']) && low.contains(&n)
    });
    if named || names.iter().any(|n| words::ticket(n)) {
        return true;
    }
    let roots: Vec<&PathBuf> = at.projects.iter().map(|p| &p.root).collect();
    for n in names.iter().take(6) {
        if n.contains('/') {
            let clean = n.trim_start_matches("./");
            if !clean.contains("..") && roots.iter().any(|r| r.join(clean).exists()) {
                return true;
            }
            continue;
        }
        // `OrderService.save` is a class and a method.
        for part in n.split(['.', '#']).filter(|p| p.len() > 3) {
            let q = json!({ "query": part, "limit": 20, "roots": roots });
            let Ok(v) = ctx.invoke("search.symbols", q).await else {
                return false;
            };
            let found = v["symbols"]
                .as_array()
                .is_some_and(|l| l.iter().any(|s| s["name"] == part));
            if found {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn repo(at: &Path, url: &str) {
        std::fs::create_dir_all(at.join(".git")).unwrap();
        let more = if url.is_empty() {
            String::new()
        } else {
            format!("[remote \"origin\"]\n\turl = {url}\n\tfetch = +refs\n")
        };
        std::fs::write(
            at.join(".git/config"),
            format!("[core]\n\tbare = false\n{more}"),
        )
        .unwrap();
    }

    #[test]
    fn a_project_is_its_address_and_not_its_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path().canonicalize().unwrap();
        repo(&t.join("a"), "git@github.com:Acme/Shop-Orders.git");
        repo(&t.join("b"), "https://me:x@github.com/acme/shop-orders");
        let one = |p: &str| Where::of(&[t.join(p)], &[]).projects[0].clone();
        assert_eq!(one("a").key, "github.com/acme/shop-orders");
        assert_eq!(one("a").key, one("b").key);
        assert_eq!(one("a").org.unwrap().key, "github.com/acme");
        // A worktree, and a folder inside of it.
        let of = t.join("a/.git/worktrees/w");
        std::fs::create_dir_all(&of).unwrap();
        std::fs::write(of.join("commondir"), "../..\n").unwrap();
        std::fs::create_dir_all(t.join("w/src")).unwrap();
        std::fs::write(t.join("w/.git"), format!("gitdir: {}\n", of.display())).unwrap();
        assert_eq!(one("w/src").key, one("a").key);
        // Without an address it is the folder, and has no organisation.
        repo(&t.join("c"), "");
        assert_eq!(one("c").key, slashes(&t.join("c")));
        assert_eq!(one("c").org, None);
        // Owners that are one organisation of the person.
        let orgs = [json!({ "id": "x", "name": "Acme Group",
            "owners": ["github.com/acme", "git.acme.example/core"] })];
        let w = Where::of(&[t.join("a")], &orgs);
        assert_eq!(w.org().unwrap().name, "Acme Group");
        let n = Note {
            scope: Scope::Organisation,
            organisation: "git.acme.example/core".into(),
            ..Note::default()
        };
        assert!(w.holds(&n));
        assert!(!Where::of(&[t.join("a")], &[]).holds(&n));
    }

    #[test]
    fn a_session_has_the_notes_of_one_organisation() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path();
        repo(&t.join("acme/orders"), "git@github.com:acme/orders");
        repo(&t.join("acme/billing"), "git@github.com:acme/billing");
        repo(&t.join("other/app"), "git@github.com:globex/app");
        std::fs::create_dir_all(t.join("acme/billing/src")).unwrap();
        std::fs::write(t.join("acme/billing/src/A.kt"), "").unwrap();
        std::fs::write(t.join("acme/orders/build.gradle.kts"), "").unwrap();
        let w = Where::of(&[t.join("acme"), t.join("other/app")], &[]);
        let names: Vec<&str> = w.projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["acme", "billing", "orders"]);
        assert_eq!(w.languages, ["kotlin"]);
        assert_eq!(w.project(Some("Billing")).unwrap().name, "billing");
        let n = |lang: &str| Note {
            languages: vec![lang.into()],
            ..Note::default()
        };
        assert!(w.speaks(&n("kotlin")) && !w.speaks(&n("java")));
    }

    /// Forty sayings and where each belongs. None may go wider than that.
    #[test]
    fn forty_sayings_each_in_its_place() {
        use Scope::{Everywhere as E, Organisation as O, Project as P};
        type Saying = (&'static str, Kind, Option<Scope>, bool, Scope, bool);
        let all: &[Saying] = &[
            // What was said, kind and scope as an agent gives them, tied to the code; where it goes, asked.
            (
                "Keep your answers short",
                Kind::Me,
                Some(E),
                false,
                E,
                false,
            ),
            ("Answer me in English", Kind::Me, Some(E), false, E, false),
            (
                "Don't explain what I did not ask for",
                Kind::Me,
                None,
                false,
                E,
                false,
            ),
            (
                "Ask me before you start something large",
                Kind::Me,
                Some(E),
                false,
                E,
                false,
            ),
            (
                "I decide about names myself",
                Kind::Me,
                Some(E),
                false,
                E,
                false,
            ),
            (
                "Say it plainly when something is not done",
                Kind::Me,
                Some(P),
                false,
                E,
                false,
            ),
            (
                "Use AssertJ, not Hamcrest",
                Kind::Code,
                Some(E),
                false,
                P,
                true,
            ),
            ("Use MockK, not Mockito", Kind::Code, None, false, P, true),
            (
                "No Lombok in new classes",
                Kind::Code,
                Some(E),
                false,
                P,
                true,
            ),
            ("No wildcard imports", Kind::Code, None, false, P, true),
            (
                "Write the test before the change",
                Kind::Me,
                Some(E),
                false,
                P,
                true,
            ),
            (
                "Kotlin: data classes for DTOs",
                Kind::Code,
                Some(O),
                false,
                P,
                true,
            ),
            (
                "Commit messages in the imperative",
                Kind::Code,
                Some(E),
                false,
                P,
                true,
            ),
            (
                "Don't use field injection",
                Kind::Correction,
                None,
                false,
                P,
                true,
            ),
            (
                "Use records, not Lombok's @Value",
                Kind::Correction,
                Some(E),
                false,
                P,
                true,
            ),
            (
                "Constructor injection only",
                Kind::Code,
                Some(P),
                false,
                P,
                false,
            ),
            (
                "Use AssertJ everywhere",
                Kind::Code,
                Some(E),
                false,
                E,
                false,
            ),
            (
                "In all my projects: no wildcard imports",
                Kind::Code,
                Some(E),
                false,
                E,
                false,
            ),
            (
                "In every project I want JUnit 5",
                Kind::Code,
                None,
                false,
                E,
                false,
            ),
            (
                "Use Kotest across projects",
                Kind::Code,
                Some(O),
                false,
                O,
                false,
            ),
            (
                "Globally: tabs are four spaces",
                Kind::Code,
                Some(E),
                false,
                E,
                false,
            ),
            (
                "In all of Acme topics start with the team name",
                Kind::Code,
                Some(O),
                false,
                O,
                false,
            ),
            (
                "At Acme we use Java 21",
                Kind::Code,
                Some(E),
                false,
                O,
                false,
            ),
            (
                "Our company forbids GPL libraries",
                Kind::Code,
                Some(E),
                false,
                O,
                false,
            ),
            (
                "In our organisation every table has a tenant",
                Kind::Code,
                None,
                false,
                O,
                false,
            ),
            (
                "In all projects of Acme: Flyway for migrations",
                Kind::Code,
                Some(E),
                false,
                O,
                false,
            ),
            (
                "Only here: use Hamcrest",
                Kind::Code,
                Some(E),
                false,
                P,
                false,
            ),
            (
                "In this project we keep Mockito",
                Kind::Code,
                Some(E),
                false,
                P,
                false,
            ),
            (
                "This service has no database",
                Kind::Project,
                Some(P),
                false,
                P,
                false,
            ),
            (
                "In this repo everywhere: no comments",
                Kind::Code,
                Some(E),
                false,
                P,
                false,
            ),
            (
                "shop-orders runs on port 8085",
                Kind::Project,
                Some(E),
                true,
                P,
                false,
            ),
            (
                "OrderService must never call billing directly",
                Kind::Code,
                Some(E),
                true,
                P,
                false,
            ),
            (
                "Look at src/main/resources/db before a migration",
                Kind::Code,
                Some(E),
                true,
                P,
                false,
            ),
            (
                "SHOP-12 is why retries are off",
                Kind::Project,
                None,
                true,
                P,
                false,
            ),
            (
                "PaymentRouter is going away in spring",
                Kind::Me,
                Some(E),
                true,
                P,
                false,
            ),
            (
                "We chose Kafka over REST because of the peaks",
                Kind::Project,
                Some(O),
                false,
                P,
                false,
            ),
            (
                "Integration tests need Docker running",
                Kind::HowTo,
                Some(E),
                false,
                P,
                false,
            ),
            (
                "Build with ./gradlew build -x e2e",
                Kind::HowTo,
                None,
                false,
                P,
                false,
            ),
            (
                "The staging data is made up",
                Kind::Project,
                None,
                false,
                P,
                false,
            ),
            (
                "Don't touch the generated code",
                Kind::Correction,
                None,
                false,
                P,
                true,
            ),
        ];
        assert_eq!(all.len(), 40);
        let mut asked = 0;
        for (said, kind, wish, tied, scope, ask) in all {
            let g = Given {
                kind: *kind,
                wish: *wish,
                placed: Some(said),
                said: true,
                tied: *tied,
                text: said,
            };
            let to = goes(&g, "shop-orders", Some("Acme"));
            assert_eq!(
                to,
                Goes {
                    scope: *scope,
                    ask: *ask
                },
                "{said}"
            );
            asked += usize::from(to.ask);
        }
        assert_eq!(asked, 10);
        // What only an agent believes is never wider than the project, and nobody is asked.
        for (said, kind, wish, tied, ..) in all {
            let g = Given {
                kind: *kind,
                wish: *wish,
                placed: None,
                said: false,
                tied: *tied,
                text: said,
            };
            let to = goes(&g, "shop-orders", Some("Acme"));
            assert_eq!(
                to,
                Goes {
                    scope: P,
                    ask: false
                },
                "{said}"
            );
        }
    }
}

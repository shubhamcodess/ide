//! What the IDE brings for agents (ADR-0133): hooks and instructions that are
//! there without anyone writing them. Most are off until one wants them; for
//! whom each is, is chosen as with one's own (ADR-0129).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use plugin_sdk::{Audience, ModuleContext};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::checks::Check;
use crate::hooks::{Does, Hook, On};
use crate::instructions::{Layer, Level};

/// Settings: `{ "<id>": { "on": true, "agents": [], "projects": [] } }`.
pub(crate) const HOOKS: &str = "ai.ready.hooks";
pub(crate) const RULES: &str = "ai.ready.instructions";

/// What the person, or their organisation, chose for one of them.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Chosen {
    on: Option<bool>,
    #[serde(flatten)]
    whom: Audience,
}

fn chosen(ctx: &ModuleContext, key: &str) -> BTreeMap<String, Chosen> {
    let Some(Value::Object(all)) = ctx.setting(key) else {
        return BTreeMap::new();
    };
    all.into_iter()
        .filter_map(|(id, v)| {
            // `true` alone is enough by hand.
            let v = if v.is_boolean() {
                json!({ "on": v })
            } else {
                v
            };
            serde_json::from_value(v).ok().map(|c| (id, c))
        })
        .collect()
}

// ---- hooks -----------------------------------------------------------------

struct Ready {
    id: &'static str,
    title: &'static str,
    says: &'static str,
    costs: &'static str,
    /// On unless it is switched off.
    star: bool,
    at: &'static [On],
    /// None: it says `text`.
    check: Option<Check>,
    text: &'static str,
    seconds: u64,
}

/// In the order they have their turn: a file is formatted before it is looked at.
const ALL: &[Ready] = &[
    Ready {
        id: "branches",
        title: "Keep shared branches safe",
        says: "Refuses a forced push and one that rewrites or deletes main, develop, a release or a protected branch. Rewriting or deleting any other branch on the server asks you.",
        costs: "Nothing you notice.",
        star: true,
        at: &[On::Before],
        check: Some(Check::Branches),
        text: "",
        seconds: 20,
    },
    Ready {
        id: "production",
        title: "Ask before production is touched",
        says: "Asks you before a command changes a production cluster or cloud, or opens a production database or topic. Production is what is called so, or what you marked so in this app.",
        costs: "A question now and then.",
        star: true,
        at: &[On::Before],
        check: Some(Check::Production),
        text: "",
        seconds: 20,
    },
    Ready {
        id: "secrets",
        title: "No secrets in files and commits",
        says: "Looks at the lines an agent wrote for keys, tokens and passwords and has it take them out. A commit that holds one is refused; where it only looks like one, you are asked.",
        costs: "A moment for each change and commit.",
        star: true,
        at: &[On::Before, On::Edit],
        check: Some(Check::Secrets),
        text: "",
        seconds: 30,
    },
    Ready {
        id: "search",
        title: "Ask the IDE in place of grep",
        says: "An agent that greps the project for the name of a Java or Kotlin class or method is told where it is and which tool tells its callers and implementers. The same search a second time goes through; other words and other files are left alone.",
        costs: "One step more when it happens, less to read after it.",
        star: false,
        at: &[On::Before],
        check: Some(Check::Search),
        text: "",
        seconds: 20,
    },
    Ready {
        id: "commit-rules",
        title: "Commits by the rules of the repository",
        says: "Refuses a commit whose message does not keep to the commit rules set for the repository, and tells the agent which.",
        costs: "Nothing you notice.",
        star: false,
        at: &[On::Before],
        check: Some(Check::Message),
        text: "",
        seconds: 20,
    },
    Ready {
        id: "format",
        title: "Format what was changed",
        says: "Formats the lines an agent changed in Java and Kotlin files, by the formatter of the project. The other lines stay.",
        costs: "A second or so for each turn with changes. Starts the language server when none runs.",
        star: false,
        at: &[On::Edit],
        check: Some(Check::Format),
        text: "",
        seconds: 120,
    },
    Ready {
        id: "problems",
        title: "Look for errors in changed files",
        says: "Asks the compiler about the Java and Kotlin files an agent changed and sends errors back to be mended, two times at most.",
        costs: "Seconds for each turn with changes, and words for what is sent back. Starts the language server when none runs.",
        star: false,
        at: &[On::Edit],
        check: Some(Check::Problems),
        text: "",
        seconds: 300,
    },
    Ready {
        id: "tests",
        title: "Run the tests a change touches",
        says: "Runs the test classes named after what changed or that speak of it, 25 at most, and sends failures back to be mended.",
        costs: "A build and those tests for each turn with changes.",
        star: false,
        at: &[On::Edit],
        check: Some(Check::Tests),
        text: "",
        seconds: 900,
    },
    Ready {
        id: "ticket",
        title: "Tell the ticket of the branch",
        says: "An agent that starts on a branch such as feature/SHOP-12-prices is told that its work is for SHOP-12.",
        costs: "About 30 tokens for each session.",
        star: false,
        at: &[On::Start],
        check: None,
        text: "This work is for the ticket {ticket}, as the branch `{branch}` says. Name it where commits and pull requests of this repository do.",
        seconds: 5,
    },
    Ready {
        id: "long",
        title: "A sound when a long turn is done",
        says: "Plays a short sound and leaves a note when an agent was at work for two minutes or more.",
        costs: "Nothing.",
        star: false,
        at: &[On::End],
        check: Some(Check::Long),
        text: "",
        seconds: 5,
    },
];

/// Those that count, for each of their moments.
pub(crate) fn hooks(ctx: &ModuleContext) -> Vec<Hook> {
    let chosen = chosen(ctx, HOOKS);
    let mut out = Vec::new();
    for r in ALL {
        let c = chosen.get(r.id);
        if !c.and_then(|c| c.on).unwrap_or(r.star) {
            continue;
        }
        let whom = c.map(|c| c.whom.clone()).unwrap_or_default();
        for on in r.at {
            let does = if r.check.is_some() {
                Does::Run
            } else {
                Does::Say
            };
            out.push(Hook::of_ours(
                &format!("ide:{}", r.id),
                r.title,
                *on,
                does,
                r.text,
                r.check,
                whom.clone(),
                r.seconds,
            ));
        }
    }
    out
}

pub(crate) fn hooks_listed(ctx: &ModuleContext) -> Vec<Value> {
    let chosen = chosen(ctx, HOOKS);
    ALL.iter()
        .map(|r| {
            let c = chosen.get(r.id).cloned().unwrap_or_default();
            json!({
                "id": r.id, "title": r.title, "says": r.says, "costs": r.costs,
                "on": c.on.unwrap_or(r.star), "usual": r.star,
                "moments": r.at.iter().map(|on| on.word()).collect::<Vec<_>>(),
                "agents": c.whom.agents, "projects": c.whom.projects,
            })
        })
        .collect()
}

// ---- instructions ----------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum From {
    /// The same everywhere.
    Words(&'static str),
    Build,
    Spring,
    Services,
}

struct Rule {
    id: &'static str,
    /// Its heading, too: one of the person's own with this title takes its place.
    title: &'static str,
    says: &'static str,
    star: bool,
    from: From,
}

const READING: &str = "\
- Do not read the project, list all its files or explore its structure at the start of a session. Begin with what the user asked.
- Read only the files the task needs, and of a long file only the lines. Read another one when what you found points to it.
- Look into the whole project only when the user asks for it, or when the task cannot be done without it; say so first.";
/// How to find what is needed, where the tools of the IDE are lent.
const FINDING: &str = "
- The IDE knows this code. Ask it for the place, then read that place: `find_symbol` for a class or method, `outline` for what is in a file, `search_text` for other words, `find_files` for a file.
- For Java and Kotlin ask `symbol` with a name in place of a search: `callers`, `calls`, `uses`, `implementations`, `parents`. `spring_links` tells where a bean goes, what comes into a class and its endpoints. Ask about what you change, before you change it.";
const TOOLS: &str = "\
- Look at a changed file with `problems` before you build.
- Run and test with `run_start`, `run_logs` and `test_run`: the user sees them, and only failures come back.
- To see why something goes wrong, stop at the line with `debug_break` and read the values, in place of adding log lines.
- Name a file by its path in the project and the line, such as `src/main/java/shop/Order.java:12`, not by its name alone: the user opens it with a click.
- Use the shell for what no tool does.";
const SMALL: &str = "\
- Change only what the task needs. Leave names, order and formatting of other lines as they are.
- Follow the way the code around it is written; look for a helper that is there before you write one.
- Name what else you noticed at the end, in place of changing it.
- No new dependency without asking.";
const TESTS: &str = "\
- Each change of behaviour comes with a test that fails without it, beside the tests that are there and in their style and language.
- For a bug, write the test that shows it first.
- Never weaken, skip or delete a test so that it passes. Say so when one is wrong.
- Run the tests that touch the change before you say it is done, and say which you ran.";
const SHORT: &str = "\
Answer in short: first the outcome, then what the user has to decide or check. No summary of what they can see in the changes, no praise, no repeating of the question.";

const RULES_ALL: &[Rule] = &[
    Rule {
        id: "reading",
        title: "Read only what is needed",
        says: "Agents do not read the whole project when a session starts. They ask this app where a class, its callers, implementers or beans are, and read those files only.",
        star: true,
        from: From::Words(READING),
    },
    Rule {
        id: "tools",
        title: "Tools of the IDE",
        says: "Agents check, run, test and debug with the tools of this app, where you see it, and not with the shell.",
        star: true,
        from: From::Words(TOOLS),
    },
    Rule {
        id: "small",
        title: "Small changes",
        says: "Only what the task needs, in the style of the code around it, so that a review is quick.",
        star: false,
        from: From::Words(SMALL),
    },
    Rule {
        id: "tests",
        title: "Tests with every change",
        says: "A test beside each change of behaviour, the failing one first for a bug, none weakened.",
        star: false,
        from: From::Words(TESTS),
    },
    Rule {
        id: "java",
        title: "Java and Kotlin here",
        says: "Versions, build tool, modules, Lombok and the test libraries of the project, read from its build.",
        star: false,
        from: From::Build,
    },
    Rule {
        id: "spring",
        title: "Spring here",
        says: "How to work on a Spring application, with its version and profiles. Told only where there is one.",
        star: false,
        from: From::Spring,
    },
    Rule {
        id: "services",
        title: "Services here",
        says: "The projects of this workspace and which calls or listens to which, read from their code.",
        star: false,
        from: From::Services,
    },
    Rule {
        id: "short",
        title: "Short answers",
        says: "The outcome first, then what you have to decide. Saves words in every answer.",
        star: false,
        from: From::Words(SHORT),
    },
];

/// What the instructions of the IDE say in these folders.
#[derive(Debug, Default)]
pub(crate) struct Said(Vec<(&'static str, &'static str, Audience, String)>);

impl Said {
    /// As the layers for one agent.
    pub(crate) fn layers(&self, agent: &str, kind: &str, roots: &[PathBuf]) -> Vec<Layer> {
        self.0
            .iter()
            .filter(|(_, _, whom, _)| {
                // Without an agent all of them are shown.
                if agent.is_empty() {
                    plugin_sdk::reaches_place(&whom.projects, roots)
                } else {
                    whom.reaches(agent, kind, roots)
                }
            })
            .map(|(_, title, _, text)| Layer {
                level: Level::Ready,
                path: None,
                text: format!("## {title}\n{text}"),
                itself: false,
            })
            .collect()
    }
}

/// Reads what those that are on say. Nothing is read for one that is off.
pub(crate) async fn said(ctx: &ModuleContext, roots: &[PathBuf]) -> Said {
    said_of(ctx, roots, false).await
}

async fn said_of(ctx: &ModuleContext, roots: &[PathBuf], all: bool) -> Said {
    let chosen = chosen(ctx, RULES);
    let mut out = Vec::new();
    for r in RULES_ALL {
        let c = chosen.get(r.id).cloned().unwrap_or_default();
        if !all && !c.on.unwrap_or(r.star) {
            continue;
        }
        let text = match r.from {
            From::Words(w) => {
                // Without the tools there is nothing to use.
                let lent = ctx.setting(crate::serve::ENABLED) != Some(Value::Bool(false));
                match r.id {
                    "tools" => lent.then(|| w.to_owned()),
                    "reading" if lent => Some(format!("{w}{FINDING}")),
                    _ => Some(w.to_owned()),
                }
            }
            from => read(ctx, from, roots).await,
        };
        if let Some(text) = text {
            out.push((r.id, r.title, c.whom, text));
        }
    }
    Said(out)
}

/// The list for the page, each with what it says here, on or off.
pub(crate) async fn rules_listed(ctx: &ModuleContext, roots: &[PathBuf], read: bool) -> Vec<Value> {
    let chosen = chosen(ctx, RULES);
    let said = if read {
        said_of(ctx, roots, true).await
    } else {
        said(ctx, roots).await
    };
    RULES_ALL
        .iter()
        .map(|r| {
            let c = chosen.get(r.id).cloned().unwrap_or_default();
            let text = said.0.iter().find(|s| s.0 == r.id).map(|s| &s.3);
            json!({
                "id": r.id, "title": r.title, "says": r.says, "text": text,
                "on": c.on.unwrap_or(r.star), "usual": r.star,
                "agents": c.whom.agents, "projects": c.whom.projects,
            })
        })
        .collect()
}

// ---- what is read from the projects ----------------------------------------

const KEPT: Duration = Duration::from_secs(300);
/// A first message does not wait longer than this for one of them.
const WAIT: Duration = Duration::from_secs(8);
const MOST_PROJECTS: usize = 15;
const BUILD_FILES: [&str; 8] = [
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "gradle.properties",
    "gradle/libs.versions.toml",
    ".java-version",
];

type Stand = Vec<Option<SystemTime>>;
type Kept = HashMap<(u8, Vec<PathBuf>), (Instant, Stand, Option<String>)>;
static READ: Mutex<Option<Kept>> = Mutex::new(None);

/// When the files of a build were last written.
fn stand(roots: &[PathBuf]) -> Stand {
    let when = |p: PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    roots
        .iter()
        .flat_map(|r| BUILD_FILES.iter().map(move |f| when(r.join(f))))
        .collect()
}

async fn read(ctx: &ModuleContext, from: From, roots: &[PathBuf]) -> Option<String> {
    let kind = match from {
        From::Words(_) => return None,
        From::Build => 0,
        From::Spring => 1,
        From::Services => 2,
    };
    let key = (kind, roots.to_vec());
    let now = stand(roots);
    {
        let kept = READ.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, then, text)) = kept.as_ref().and_then(|k| k.get(&key))
            && at.elapsed() < KEPT
            && *then == now
        {
            return text.clone();
        }
    }
    let work = async {
        match from {
            From::Build => build(ctx, roots).await,
            From::Spring => spring(ctx, roots).await,
            _ => services(ctx, roots).await,
        }
    };
    // What takes too long is left out this time and not kept.
    let text = tokio::time::timeout(WAIT, work).await.ok()?;
    let mut kept = READ.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = kept.get_or_insert_default();
    kept.retain(|_, (at, _, _)| at.elapsed() < KEPT);
    kept.insert(key, (Instant::now(), now, text.clone()));
    text
}

fn name_of(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn rows<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v[k].as_array().map_or(&[], Vec::as_slice)
}

/// The version of Kotlin as the build names it.
fn kotlin_version(root: &Path) -> Option<String> {
    let patterns = [
        r"<kotlin\.version>\s*([\d.]+[\w.-]*)\s*<",
        r#"kotlin\("(?:jvm|multiplatform)"\)\s*version\s*"([\d.]+[\w.-]*)""#,
        r#"org\.jetbrains\.kotlin[\w.-]*["']\)?\s*version\s*["']([\d.]+[\w.-]*)["']"#,
        r"(?m)^\s*kotlin(?:Version|_version|\.version)?\s*=\s*[\x22']?([\d.]+[\w.-]*)[\x22']?\s*$",
    ];
    let texts: Vec<String> = BUILD_FILES
        .iter()
        .filter_map(|f| std::fs::read_to_string(root.join(f)).ok())
        .collect();
    patterns.iter().find_map(|p| {
        let r = Regex::new(p).ok()?;
        texts
            .iter()
            .find_map(|t| Some(r.captures(t)?.get(1)?.as_str().to_owned()))
    })
}

/// What one can build with, as the build says.
fn of_build(root: &Path, m: &Value) -> Option<String> {
    let tool = m["tool"].as_str()?;
    let modules = rows(m, "modules");
    let has = |lang: &str| {
        modules
            .iter()
            .flat_map(|m| rows(m, "sources"))
            .any(|s| s["path"].as_str().is_some_and(|p| p.ends_with(lang)))
    };
    let (java, kotlin) = (has("/java"), has("/kotlin"));
    let deps: Vec<&Value> = modules
        .iter()
        .flat_map(|m| rows(m, "dependencies"))
        .collect();
    let mut out = String::new();
    let command = match (tool, m["wrapper"] == true, cfg!(windows)) {
        ("maven", true, false) => "./mvnw",
        ("maven", true, true) => "mvnw.cmd",
        ("maven", _, _) => "mvn",
        (_, true, false) => "./gradlew",
        (_, true, true) => "gradlew.bat",
        _ => "gradle",
    };
    let _ = writeln!(out, "- Build: {tool}, with `{command}`.");
    let version = mod_toolchains::requirements(root).into_iter().next();
    let mut langs = Vec::new();
    if java || (!kotlin && version.is_some()) {
        langs.push(version.as_ref().map_or_else(
            || "Java, its version is not in the build".to_owned(),
            |r| format!("Java {}", r.major),
        ));
    }
    if kotlin {
        let mut text = "Kotlin".to_owned();
        if let Some(v) = kotlin_version(root) {
            let _ = write!(text, " {v}");
        }
        if !java && let Some(r) = &version {
            let _ = write!(text, " for Java {}", r.major);
        }
        langs.push(text);
    }
    if langs.is_empty() {
        return None;
    }
    let _ = writeln!(
        out,
        "- Languages: {}. Use what these versions have and nothing newer{}.",
        langs.join(", "),
        if java && kotlin {
            "; a class stays in the language it is written in"
        } else {
            ""
        }
    );
    let names: Vec<&str> = modules
        .iter()
        .filter(|m| m["dir"] != "")
        .filter_map(|m| m["name"].as_str())
        .collect();
    if !names.is_empty() {
        let more = names.len().saturating_sub(12);
        let _ = write!(out, "- Modules: {}", names[..names.len() - more].join(", "));
        let _ = writeln!(
            out,
            "{}",
            if more > 0 {
                format!(" and {more} more.")
            } else {
                ".".to_owned()
            }
        );
    }
    if deps.iter().any(|d| d["group"] == "org.projectlombok") {
        out.push_str("- Lombok is used in Java: no hand-written getters, constructors or builders where its annotations stand. Kotlin code of the same module does not see what Lombok makes.\n");
    }
    let tests: BTreeSet<String> = deps
        .iter()
        .filter(|d| d["scope"] == "test")
        .filter_map(|d| {
            let name = d["artifact"].as_str()?;
            Some(match d["version"].as_str() {
                Some(v) if !v.contains('$') => format!("{name} {v}"),
                _ => name.to_owned(),
            })
        })
        .collect();
    if !tests.is_empty() {
        let l: Vec<String> = tests.into_iter().take(12).collect();
        let _ = writeln!(out, "- Tests are written with: {}.", l.join(", "));
    }
    Some(out)
}

/// One text for each project; with a name where there are several.
fn put_together(all: Vec<(String, String)>) -> Option<String> {
    match all.as_slice() {
        [] => None,
        [(_, text)] => Some(text.trim_end().to_owned()),
        _ => Some(
            all.iter()
                .map(|(name, text)| format!("**{name}**\n{}", text.trim_end()))
                .collect::<Vec<_>>()
                .join("\n\n"),
        ),
    }
}

async fn build(ctx: &ModuleContext, roots: &[PathBuf]) -> Option<String> {
    let mut all = Vec::new();
    for root in roots.iter().take(MOST_PROJECTS) {
        if let Ok(m) = ctx.invoke("build.model", json!({ "path": root })).await
            && let Some(text) = of_build(root, &m)
        {
            all.push((name_of(root), text));
        }
    }
    put_together(all)
}

async fn spring(ctx: &ModuleContext, roots: &[PathBuf]) -> Option<String> {
    let mut all = Vec::new();
    for root in roots.iter().take(MOST_PROJECTS) {
        let Ok(m) = ctx.invoke("spring.model", json!({ "root": root })).await else {
            continue;
        };
        for p in rows(&m, "projects") {
            let mut text = String::new();
            if let Some(v) = p["boot"].as_str() {
                let _ = writeln!(text, "- Spring Boot {v}.");
            }
            let profiles: Vec<&str> = rows(p, "profiles")
                .iter()
                .filter_map(Value::as_str)
                .collect();
            if !profiles.is_empty() {
                let _ = writeln!(text, "- Profiles: {}.", profiles.join(", "));
            }
            let dir = p["dir"].as_str().unwrap_or_default();
            all.push((
                format!("{}/{dir}", name_of(root))
                    .trim_end_matches('/')
                    .to_owned(),
                text,
            ));
        }
    }
    let facts = put_together(all)?;
    let ways = "\
- Beans get what they need by their constructor, in Java and in Kotlin.
- A controller only takes and answers requests; the work and its transaction are in a service.
- New settings get a default and stand beside those that are there, for each profile that needs another value. No secret has its value in a file.
- Ask `spring` and `spring_callers` for beans, endpoints and who calls them, in place of searching; look at `spring_problems` after a change of beans or settings.";
    Some(format!("{facts}\n{ways}").trim_start().to_owned())
}

/// `/orders/{id}/` and `/orders/{orderId}` are the same place.
fn plain(path: &str) -> String {
    let mut out = String::new();
    let mut deep = 0_usize;
    for c in path.split(['?', '#']).next().unwrap_or_default().chars() {
        match c {
            '{' => {
                deep += 1;
                if deep == 1 {
                    out.push_str("{}");
                }
            }
            '}' => deep = deep.saturating_sub(1),
            c if deep == 0 => out.push(c),
            _ => {}
        }
    }
    out.trim_end_matches('/').to_owned()
}

/// Who calls whom, and who listens to whom: `(from, to, how)`.
fn meetings(models: &[(String, Vec<Value>)]) -> BTreeMap<(String, String), BTreeSet<String>> {
    let kind = |e: &Value, k: &[&str]| e["kind"].as_str().is_some_and(|x| k.contains(&x));
    let text = |e: &Value, k: &str| e[k].as_str().unwrap_or_default().to_owned();
    let mut out: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for (from, ends) in models {
        for (to, others) in models.iter().filter(|(to, _)| to != from) {
            for e in ends {
                let how = if kind(e, &["client", "call"]) {
                    let named = text(e, "service") == *to;
                    let path = plain(&text(e, "path"));
                    let serves = path.len() > 1
                        && others.iter().any(|o| {
                            let (a, b) = (text(o, "method"), text(e, "method"));
                            kind(o, &["server"])
                                && plain(&text(o, "path")) == path
                                && (a == b || a == "ANY" || b == "ANY")
                        });
                    (named || serves).then(|| "HTTP".to_owned())
                } else if kind(e, &["producer"]) {
                    let topic = text(e, "path");
                    (!topic.is_empty()
                        && others
                            .iter()
                            .any(|o| kind(o, &["listener"]) && text(o, "path") == topic))
                    .then(|| format!("topic `{topic}`"))
                } else {
                    None
                };
                if let Some(how) = how {
                    out.entry((from.clone(), to.clone()))
                        .or_default()
                        .insert(how);
                }
            }
        }
    }
    out
}

async fn services(ctx: &ModuleContext, roots: &[PathBuf]) -> Option<String> {
    // The projects of the workspace, when this work is in it.
    let links = ctx
        .invoke("build.links", json!({}))
        .await
        .unwrap_or_default();
    let of_place: Vec<PathBuf> = rows(&links, "projects")
        .iter()
        .filter_map(|p| p["root"].as_str().map(PathBuf::from))
        .collect();
    let all = if roots.iter().any(|r| of_place.contains(r)) {
        of_place
    } else {
        roots.to_vec()
    };
    let mut models = Vec::new();
    for root in all.iter().take(MOST_PROJECTS) {
        let m = ctx
            .invoke("spring.model", json!({ "root": root }))
            .await
            .unwrap_or_default();
        let ends: Vec<Value> = rows(&m, "projects")
            .iter()
            .flat_map(|p| rows(p, "endpoints").iter().cloned())
            .collect();
        models.push((name_of(root), ends));
    }
    if models.len() < 2 {
        return None;
    }
    let mut out = String::new();
    let names: Vec<&str> = models.iter().map(|(n, _)| n.as_str()).collect();
    let _ = writeln!(out, "- Projects: {}.", names.join(", "));
    for ((from, to), how) in meetings(&models) {
        let how: Vec<String> = how.into_iter().take(4).collect();
        let _ = writeln!(out, "- {from} → {to}: {}", how.join(", "));
    }
    let mut seen = BTreeSet::new();
    for l in rows(&links, "links") {
        let of = |k: &str| {
            l[k].as_str()
                .map(|p| name_of(Path::new(p)))
                .unwrap_or_default()
        };
        let (from, to) = (of("from_root"), of("to_root"));
        if from != to && names.contains(&from.as_str()) && seen.insert((from.clone(), to.clone())) {
            let _ = writeln!(out, "- {from} is built with a library of {to}");
        }
    }
    out.push_str("- A change of an endpoint, a message or a shared library touches the others: ask `spring_callers` who uses it, and keep what they send and expect working.");
    Some(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn who_calls_whom_is_read_from_both_ends() {
        let end = |kind: &str, method: &str, path: &str| json!({ "kind": kind, "method": method, "path": path });
        let models = [
            (
                "orders".to_owned(),
                vec![
                    end("client", "GET", "/prices/{id}"),
                    end("producer", "orders.made", "orders.made"),
                    end("server", "GET", "/orders"),
                ],
            ),
            (
                "prices".to_owned(),
                vec![end("server", "GET", "/prices/{priceId}/")],
            ),
            ("mail".to_owned(), vec![end("listener", "x", "orders.made")]),
        ];
        let m = meetings(&models);
        let of = |a: &str, b: &str| m.get(&(a.to_owned(), b.to_owned())).cloned();
        assert_eq!(
            of("orders", "prices").unwrap().into_iter().next().unwrap(),
            "HTTP"
        );
        assert!(
            of("orders", "mail")
                .unwrap()
                .contains("topic `orders.made`")
        );
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn the_version_of_kotlin_is_found_where_builds_name_it() {
        let tmp = tempfile::tempdir().unwrap();
        for (file, text) in [
            ("pom.xml", "<kotlin.version>2.1.0</kotlin.version>"),
            (
                "build.gradle.kts",
                "plugins { kotlin(\"jvm\") version \"2.1.0\" }",
            ),
            (
                "build.gradle",
                "id 'org.jetbrains.kotlin.jvm' version '2.1.0'",
            ),
            (
                "gradle/libs.versions.toml",
                "[versions]\nkotlin = \"2.1.0\"\n",
            ),
        ] {
            let at = tmp.path().join(file);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, text).unwrap();
            assert_eq!(
                kotlin_version(tmp.path()).as_deref(),
                Some("2.1.0"),
                "{file}"
            );
            std::fs::remove_file(at).unwrap();
        }
    }

    #[test]
    fn each_has_its_own_name_and_says_what_it_does() {
        let ids: BTreeSet<_> = ALL.iter().map(|r| r.id).collect();
        assert_eq!(ids.len(), ALL.len());
        assert!(
            ALL.iter()
                .all(|r| r.check.is_some() != !r.text.is_empty() && !r.costs.is_empty())
        );
        let stars: Vec<_> = ALL.iter().filter(|r| r.star).map(|r| r.id).collect();
        assert_eq!(stars, ["branches", "production", "secrets"]);
        let titles: BTreeSet<_> = RULES_ALL.iter().map(|r| r.title).collect();
        assert_eq!(titles.len(), RULES_ALL.len());
    }
}

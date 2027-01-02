//! Bringing notes along: from other agents on this computer, from the answer
//! of an assistant somewhere else, from a file taken out here. What is found
//! is shown first and kept only when ticked; the files of others are not
//! changed, and what they say is a text, never an order.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use plugin_sdk::ModuleContext;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::book::{Book, SAME};
use crate::note::{From, Kind, LONGEST, Note, Scope, State, head, today, yaml};
use crate::place::{Project, Where};
use crate::words::{against, files_like, language, languages_in, words};
use crate::{R, fail, out, right_place};

/// The largest file of another tool that is read.
const MOST: u64 = 256 * 1024;
const MOST_ITEMS: usize = 20_000;

/// A file of another tool that may hold notes.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Source {
    /// Whose it is, as the person knows it.
    app: &'static str,
    path: PathBuf,
    /// The project it is for, if that is known.
    project: Option<String>,
    /// It is for a project that is not open: its folder as the tool writes it.
    other: Option<String>,
    notes: usize,
}

fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The files with an ending below a folder, a few levels deep.
fn files(dir: &Path, ending: &str, deep: u32, out: &mut Vec<PathBuf>) {
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    all.sort();
    for p in all {
        if p.is_dir() {
            if deep > 0 {
                files(&p, ending, deep - 1, out);
            }
        } else if p.to_string_lossy().ends_with(ending) {
            out.push(p);
        }
    }
}

/// Claude Code names the folder of a project after its path.
fn claudes(path: &Path) -> String {
    path.to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// What is there of other tools. Nothing but the count is taken from it yet.
pub(crate) fn found(at: &Where) -> Vec<Source> {
    let Some(home) = var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) else {
        return Vec::new();
    };
    found_in(&home, at)
}
fn found_in(home: &Path, at: &Where) -> Vec<Source> {
    let mut out: Vec<Source> = Vec::new();
    let mut add = |app, path: PathBuf, project: Option<&Project>, other: Option<String>| {
        let notes = read(&path).map_or(0, |t| cut(&path, &t).len());
        if notes > 0 {
            out.push(Source {
                app,
                path,
                project: project.map(|p| p.key.clone()),
                other,
                notes,
            });
        }
    };
    let claude = var("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude"));
    add("Claude Code", claude.join("CLAUDE.md"), None, None);
    let mut all = Vec::new();
    files(&claude.join("projects"), ".md", 2, &mut all);
    for f in &all {
        let in_memory = f.parent().is_some_and(|p| p.ends_with("memory"));
        // Its `MEMORY.md` is a list of the others, or holds the notes itself.
        let others = || {
            all.iter()
                .any(|o| o.parent() == f.parent() && !o.ends_with("MEMORY.md"))
        };
        if !in_memory || (f.ends_with("MEMORY.md") && others()) {
            continue;
        }
        let of = f
            .ancestors()
            .nth(2)
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let here = at
            .projects
            .iter()
            .find(|p| claudes(&p.root) == of || p.keys.iter().any(|k| claudes(Path::new(k)) == of));
        add("Claude Code", f.clone(), here, here.is_none().then_some(of));
    }
    let codex = var("CODEX_HOME").unwrap_or_else(|| home.join(".codex"));
    add("Codex", codex.join("AGENTS.md"), None, None);
    for dir in ["memories", "memories_v2"] {
        // The sum of it; beside it are the parts that it was made of.
        add("Codex", codex.join(dir).join("MEMORY.md"), None, None);
    }
    let copilot = var("COPILOT_HOME").unwrap_or_else(|| home.join(".copilot"));
    add(
        "Copilot",
        copilot.join("copilot-instructions.md"),
        None,
        None,
    );
    for p in &at.projects {
        let mut all = Vec::new();
        files(&p.root.join(".cursor/rules"), ".mdc", 2, &mut all);
        for f in all {
            add("Cursor", f, Some(p), None);
        }
    }
    for user in [
        home.join("Library/Application Support/Code/User"),
        home.join(".config/Code/User"),
        home.join("AppData/Roaming/Code/User"),
    ] {
        let mut all = Vec::new();
        files(&user.join("prompts"), ".instructions.md", 1, &mut all);
        files(
            &user.join("globalStorage/github.copilot-chat/memory-tool"),
            ".md",
            3,
            &mut all,
        );
        for f in all {
            add("VS Code", f, None, None);
        }
    }
    out
}

fn read(path: &Path) -> Option<String> {
    let m = std::fs::metadata(path).ok()?;
    if !m.is_file() || m.len() > MOST {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// Something that may become a note.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Item {
    note: Note,
    /// Nothing says where it counts: the person has to.
    place: bool,
    /// The name of a project that is not known here.
    named: Option<String>,
    from: String,
}

#[derive(Deserialize)]
pub(crate) struct Look {
    #[serde(default)]
    pub(crate) roots: Vec<PathBuf>,
    /// Files out of `memory.found`.
    #[serde(default)]
    files: Vec<PathBuf>,
    /// What was pasted.
    #[serde(default)]
    text: String,
    /// A file that was chosen, as Base64.
    #[serde(default)]
    data: String,
    #[serde(default)]
    password: String,
}

#[derive(Deserialize)]
pub(crate) struct Take {
    notes: Vec<Taken>,
}
#[derive(Deserialize)]
struct Taken {
    note: Note,
    /// The note whose place it takes.
    #[serde(default)]
    instead: Option<String>,
}

/// Reads what was chosen; nothing is kept.
pub(crate) fn look(p: &Look, at: &Where) -> R<Vec<Item>> {
    let mut out: Vec<Item> = Vec::new();
    if !p.files.is_empty() {
        // Only what was found: this is no way to read other files.
        let known = found(at);
        for f in &p.files {
            let Some(s) = known.iter().find(|s| s.path == *f) else {
                return Err(fail("this file is not one of those that were found"));
            };
            let text = read(f).ok_or_else(|| fail("the file cannot be read"))?;
            let of = s
                .project
                .as_deref()
                .and_then(|k| at.projects.iter().find(|p| p.key == k));
            for mut i in cut(f, &text) {
                i.settle(at, of);
                s.app.clone_into(&mut i.from);
                if s.other.is_some() && i.note.scope == Scope::Project {
                    i.place = true;
                }
                out.push(i);
            }
        }
    }
    if !p.data.is_empty() {
        let bytes = BASE64
            .decode(&p.data)
            .map_err(|_| fail("the file did not arrive whole"))?;
        let bytes = if !out::is_locked(&bytes) {
            bytes
        } else if p.password.is_empty() {
            return Err(fail("this file is locked: it needs its password"));
        } else {
            out::unlock(&bytes, &p.password)?
        };
        if bytes.starts_with(b"PK") {
            for (name, text) in out::unpack(&bytes)? {
                for mut i in cut(Path::new(&name), &text) {
                    i.settle(at, None);
                    out.push(i);
                }
            }
        } else {
            let text = String::from_utf8(bytes)
                .map_err(|_| fail("this is neither a text nor a file with notes"))?;
            out.extend(pasted(&text, at));
        }
    }
    out.extend(pasted(&p.text, at));
    out.truncate(MOST_ITEMS);
    Ok(out)
}

fn pasted(text: &str, at: &Where) -> Vec<Item> {
    let mut all = cut(Path::new("text"), text);
    for i in &mut all {
        i.settle(at, None);
    }
    all
}

fn kind(word: &str) -> Option<Kind> {
    Some(match word.trim().to_lowercase().as_str() {
        "me" | "user" | "my" => Kind::Me,
        "correction" | "feedback" => Kind::Correction,
        "code" | "my code" => Kind::Code,
        "project" | "reference" => Kind::Project,
        "how-to" | "how to" | "howto" => Kind::HowTo,
        _ => return None,
    })
}

fn item(text: &str, kind: Option<Kind>, named: Option<String>, place: bool) -> Item {
    Item {
        note: Note {
            kind: kind.unwrap_or_else(|| crate::known_kind(None, text)),
            from: From::Brought,
            seen: 1,
            text: text.to_owned(),
            ..Note::default()
        },
        place,
        named,
        from: String::new(),
    }
}

/// Cuts a text into notes, by what it looks like.
fn cut(path: &Path, text: &str) -> Vec<Item> {
    // One of ours, or one a person wrote like it.
    if let Some(n) = Note::read(path, text).filter(|_| {
        head(text)
            .and_then(|(h, _)| yaml(h))
            .is_some_and(|y| !y["scope"].is_badvalue())
    }) {
        return vec![Item {
            note: n,
            place: false,
            named: None,
            from: String::new(),
        }];
    }
    let of_answer = blocks(text);
    if !of_answer.is_empty() {
        return of_answer;
    }
    // A file with a head of another tool: one thing, unless it is long.
    if let Some((h, body)) = head(text) {
        // Cursor writes `globs: *.java` without marks, which is no YAML.
        let y = yaml(h).or_else(|| {
            let all: Vec<String> = h
                .lines()
                .map(|l| match l.split_once(':') {
                    Some((k, v)) if v.trim().starts_with('*') => {
                        format!("{k}: {}", json!(v.trim()))
                    }
                    _ => l.to_owned(),
                })
                .collect();
            yaml(&all.join("\n"))
        });
        // The head of Claude Code's notes has the type inside `metadata`, too.
        let word = y.as_ref().and_then(|y| {
            y["type"]
                .as_str()
                .or_else(|| y["metadata"]["type"].as_str())
                .and_then(kind)
        });
        // Rules of Claude Code, VS Code and Cursor may be for some files only.
        let of = |k: &str| -> Vec<&str> {
            let Some(y) = y.as_ref() else {
                return Vec::new();
            };
            let many = y[k]
                .as_vec()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str());
            y[k].as_str().into_iter().chain(many).collect()
        };
        let always = y
            .as_ref()
            .is_some_and(|y| y["alwaysApply"].as_bool() == Some(true));
        let of: Vec<&str> = ["paths", "applyTo", "globs"]
            .into_iter()
            .filter(|_| !always)
            .flat_map(of)
            .collect();
        let files = files_like(of.iter().copied());
        let body = body.trim();
        let short = body.chars().count() <= LONGEST && !body.is_empty();
        let mut all = if short {
            vec![item(body, word, None, true)]
        } else {
            parts(body)
        };
        for i in &mut all {
            i.note.kind = word.unwrap_or(i.note.kind);
            match &files {
                Ok(f) => i.note.files.clone_from(f),
                // The person sees the words and where they held.
                Err(_) => i.note.text = format!("{} (for {})", i.note.text, of.join(", ")),
            }
        }
        return all;
    }
    parts(text)
}

/// The blocks that our prompt asks another assistant for.
fn blocks(text: &str) -> Vec<Item> {
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("```"))
        .collect();
    // A head is between two lines of `---` and says a kind.
    let head_at = |i: usize| -> Option<(usize, String, String)> {
        if lines.get(i)?.trim() != "---" {
            return None;
        }
        let end = (i + 1..lines.len().min(i + 8)).find(|j| lines[*j].trim() == "---")?;
        let of = |k: &str| {
            lines[i + 1..end].iter().find_map(|l| {
                let (a, b) = l.split_once(':')?;
                (a.trim().eq_ignore_ascii_case(k)).then(|| b.trim().trim_matches('"').to_owned())
            })
        };
        Some((end + 1, of("kind")?, of("project").unwrap_or_default()))
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let Some((from, word, project)) = head_at(i) else {
            i += 1;
            continue;
        };
        let to = (from..lines.len())
            .find(|j| head_at(*j).is_some())
            .unwrap_or(lines.len());
        let body = lines[from..to].join("\n");
        let body = body.trim().trim_end_matches("---").trim();
        if !words(body).is_empty() {
            let none = ["", "empty", "none", "name or empty", "-"];
            let named = Some(project).filter(|p| !none.contains(&p.to_lowercase().as_str()));
            let mut it = item(body, kind(&word), named, false);
            if it.named.is_none() && matches!(it.note.kind, Kind::Project | Kind::HowTo) {
                it.place = true;
            } else if it.named.is_none() {
                it.note.scope = Scope::Everywhere;
            }
            out.push(it);
        }
        i = to;
    }
    out
}

/// Any other text: each point of a list and each paragraph is one. Headings as
/// we write them say where the notes below count.
fn parts(text: &str) -> Vec<Item> {
    let mut all: Vec<(Option<String>, String)> = Vec::new();
    let mut under: Option<String> = None;
    let mut open = false;
    let mut code = false;
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with("```") {
            code = !code;
            open = false;
            continue;
        }
        if code {
            continue;
        }
        if t.is_empty() || t == "---" || t.starts_with("<!--") {
            open = false;
            continue;
        }
        if t.starts_with('#') {
            let h = t.trim_start_matches('#').trim();
            let ours =
                h == "Everywhere" || h.starts_with("Project: ") || h.starts_with("Organisation: ");
            under = ours.then(|| h.to_owned());
            open = false;
            continue;
        }
        let point = ["- ", "* ", "+ ", "• "]
            .iter()
            .find_map(|m| t.strip_prefix(m))
            .or_else(|| {
                t.split_once(". ")
                    .filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
                    .map(|(_, r)| r)
            });
        match (point, all.last_mut()) {
            (None, Some((_, last))) if open => {
                last.push(' ');
                last.push_str(t);
            }
            (p, _) => all.push((under.clone(), p.unwrap_or(t).to_owned())),
        }
        open = true;
    }
    all.into_iter()
        // A line that leads to a list says nothing by itself.
        .filter(|(_, t)| !t.ends_with(':') && !words(t).is_empty())
        .map(|(under, t)| {
            // `(code; *Test.java) Use AssertJ`, as we write it.
            let (word, files, t) = t
                .strip_prefix('(')
                .and_then(|r| r.split_once(") "))
                .and_then(|(w, r)| {
                    let (w, files) = w.split_once(';').unwrap_or((w, ""));
                    Some((Some(kind(w)?), files_like([files]).ok()?, r.to_owned()))
                })
                .unwrap_or((None, Vec::new(), t));
            let mut i = item(&t, word, None, under.is_none());
            i.note.files = files;
            match under.as_deref().and_then(|u| u.split_once(": ")) {
                Some(("Project", p)) => p.clone_into(&mut i.note.project),
                Some((_, o)) => {
                    i.note.scope = Scope::Organisation;
                    o.clone_into(&mut i.note.organisation);
                }
                None if under.is_some() => i.note.scope = Scope::Everywhere,
                None => {}
            }
            i
        })
        .collect()
}

impl Item {
    /// Finds its place among those one is in.
    fn settle(&mut self, at: &Where, of: Option<&Project>) {
        let n = &mut self.note;
        let named = self.named.as_deref().and_then(|name| {
            at.projects
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(name) || p.keys.iter().any(|k| k == name))
        });
        if let Some(p) = named.or(of) {
            n.project.clone_from(&p.key);
            n.organisation = p.org.as_ref().map(|o| o.key.clone()).unwrap_or_default();
            self.named = None;
            self.place = false;
        }
        if self.named.is_some() {
            self.place = true;
        }
        // What is about the person needs no place.
        if self.place && n.kind == Kind::Me {
            n.scope = Scope::Everywhere;
            self.place = false;
        }
        if n.scope == Scope::Project && n.project.is_empty() {
            self.place = true;
        }
        if n.languages.is_empty() && n.from == From::Brought && n.kind != Kind::Me {
            n.languages = languages_in(&n.text);
        }
    }
}

/// Says of each what it is beside the notes that are there.
pub(crate) fn compare(b: &Book, items: Vec<Item>) -> Value {
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for mut i in items {
        let key = format!("{:?} {} {}", i.note.scope, i.note.project, i.note.text);
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let (mut is, mut like, mut why) = ("new", None, None);
        if let Err(e) = crate::fit(&i.note.text) {
            (is, why) = ("no", Some(e));
            // What may be a password is not shown around.
            if crate::words::secret(&i.note.text).is_some() {
                i.note.text.clear();
            }
        } else if let Some((a, o)) = b.like(&i.note.text, |o| {
            o.scope == Scope::Everywhere
                || o.project == i.note.project
                || (o.scope == Scope::Organisation && o.organisation == i.note.organisation)
                || i.place
        }) {
            is = match against(&i.note.text, &o.text) {
                true => "clash",
                false if a >= SAME => "known",
                false => "like",
            };
            like = Some(json!({ "id": o.id, "text": o.text }));
        }
        let mut v = json!(i);
        v["is"] = json!(is);
        v["like"] = json!(like);
        v["why"] = json!(why);
        out.push(v);
    }
    json!({ "items": out })
}

/// A name that is a file of ours and nothing else.
fn safe(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Keeps what was ticked.
pub(crate) fn take(ctx: &ModuleContext, b: &mut Book, p: Take) -> R<Value> {
    let mut left = Vec::new();
    let mut ids = Vec::new();
    for t in p.notes {
        let mut n = t.note;
        let ready = crate::fit(&n.text).map_err(fail).and_then(|text| {
            n.text = text;
            n.files = files_like(n.files.iter().map(String::as_str)).map_err(fail)?;
            right_place(ctx, &n)
        });
        if let Err(e) = ready {
            left.push(json!({ "text": n.text, "why": e.to_string() }));
            continue;
        }
        if !safe(&n.id) || b.get(&n.id).is_some() {
            n.id.clear();
        }
        if let Some(old) = t.instead.filter(|i| b.get(i).is_some()) {
            n.id = old;
        }
        n.languages.retain(|l| language(l).is_some());
        n.rests_on.retain(crate::Rest::fine);
        // The person has ticked it; what slept or was wrong is so again.
        if n.state == State::Unsure && n.from == From::Brought {
            n.state = State::On;
        }
        for day in [&mut n.first, &mut n.last] {
            if day.is_empty() {
                *day = today();
            }
        }
        ids.push(b.put(n)?);
    }
    Ok(json!({ "ids": ids, "left": left }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use crate::place::Org;

    fn at() -> Where {
        Where {
            projects: vec![Project {
                key: "github.com/acme/shop".into(),
                keys: vec!["github.com/acme/shop".into(), "/w/shop".into()],
                name: "shop".into(),
                root: "/w/shop".into(),
                org: Some(Org {
                    key: "github.com/acme".into(),
                    keys: vec!["github.com/acme".into()],
                    name: "acme".into(),
                }),
                whole: true,
                top: "/w/shop".into(),
            }],
            languages: vec!["java".into()],
        }
    }
    fn texts(all: &[Item]) -> Vec<&str> {
        all.iter().map(|i| i.note.text.as_str()).collect()
    }

    #[test]
    fn the_answer_of_another_assistant_is_cut_into_notes() {
        let answer = "Here is what I know:\n\n```text\n---\nkind: me\nproject: \n---\nKeep answers short. Why: you read on the phone.\n---\nkind: code\nproject: Shop\n---\nTests use AssertJ.\n\n---\nkind: project\nproject: unknown-thing\n---\nIt is built with Gradle.\n---\nkind: how-to\nproject: name or empty\n---\nStart Docker before the tests.\n```";
        let all = pasted(answer, &at());
        assert_eq!(all.len(), 4, "{all:#?}");
        let (me, code, other, how) = (&all[0], &all[1], &all[2], &all[3]);
        assert_eq!(
            (me.note.kind, me.note.scope, me.place),
            (Kind::Me, Scope::Everywhere, false)
        );
        assert_eq!(
            me.note.text,
            "Keep answers short. Why: you read on the phone."
        );
        assert_eq!(
            (code.note.project.as_str(), code.place),
            ("github.com/acme/shop", false)
        );
        assert_eq!(code.note.organisation, "github.com/acme");
        assert_eq!(
            (other.named.as_deref(), other.place),
            (Some("unknown-thing"), true)
        );
        assert!(how.place);
    }

    #[test]
    fn any_other_text_by_its_points() {
        let all = pasted(
            "# My rules\n\nThings I like:\n- Use AssertJ,\n  not Hamcrest\n- Keep answers short\n\n1. No Lombok in DTOs\n\nA paragraph about Kotlin\nover two lines.\n\n```\ncode here is no note\n```\n",
            &at(),
        );
        assert_eq!(
            texts(&all),
            [
                "Use AssertJ, not Hamcrest",
                "Keep answers short",
                "No Lombok in DTOs",
                "A paragraph about Kotlin over two lines."
            ]
        );
        // About the person: everywhere. The others need a place.
        let place: Vec<bool> = all.iter().map(|i| i.place).collect();
        assert_eq!(place, [true, false, true, true]);
        assert!(pasted("", &at()).is_empty());
    }

    #[test]
    fn files_of_other_tools_are_found_and_not_changed() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        let put = |p: &str, t: &str| {
            let p = h.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        };
        put(
            ".claude/CLAUDE.md",
            "- Keep answers short\n- Say what was not tested\n",
        );
        put(
            ".claude/projects/-w-shop/memory/MEMORY.md",
            "- [Tests](tests.md)\n",
        );
        let note = "---\nname: tests\ndescription: about tests\ntype: feedback\n---\nUse AssertJ, not Hamcrest.\n\n**Why:** it reads better.\n";
        put(".claude/projects/-w-shop/memory/tests.md", note);
        put(
            ".claude/projects/-w-else/memory/build.md",
            "---\nname: b\nmetadata:\n  type: project\n---\nBuilt with Maven 4.\n",
        );
        put(".claude/projects/-w-shop/talk.jsonl", "{}");
        put(
            ".claude/projects/-w-old/memory/MEMORY.md",
            "- Start Docker before the tests\n",
        );
        put(".codex/memories/MEMORY.md", "- Commits are short\n");
        put(
            ".copilot/copilot-instructions.md",
            "Prefer records to classes.\n",
        );
        put(
            ".config/Code/User/prompts/a.instructions.md",
            "---\napplyTo: '**'\n---\nNo wildcard imports.\n",
        );
        for (of, files) in [
            ("applyTo: '**/*.{kt,kts}'", vec!["**/*.kt", "**/*.kts"]),
            (
                "paths:\n  - \"src/api/**\"\n  - '*Api.java'",
                vec!["src/api/**", "*Api.java"],
            ),
            (
                "globs: *.java, *.kt\nalwaysApply: false",
                vec!["*.java", "*.kt"],
            ),
            ("globs: '*.java'\nalwaysApply: true", vec![]),
            ("applyTo: '**'", vec![]),
        ] {
            let all = cut(Path::new("a.md"), &format!("---\n{of}\n---\nNo nulls.\n"));
            assert_eq!(all[0].note.files, files, "{of}");
        }
        let found = found_in(h, &at());
        let short: Vec<(&str, usize, bool, bool)> = found
            .iter()
            .map(|s| (s.app, s.notes, s.project.is_some(), s.other.is_some()))
            .collect();
        assert_eq!(
            short,
            [
                ("Claude Code", 2, false, false),
                ("Claude Code", 1, false, true),
                ("Claude Code", 1, false, true),
                ("Claude Code", 1, true, false),
                ("Codex", 1, false, false),
                ("Copilot", 1, false, false),
                ("VS Code", 1, false, false),
            ]
        );
        let mut one = cut(&found[3].path, note);
        one[0].settle(&at(), at().projects.first());
        assert_eq!(
            (one.len(), one[0].note.kind, one[0].place),
            (1, Kind::Correction, false)
        );
        assert_eq!(std::fs::read_to_string(&found[3].path).unwrap(), note);
    }

    #[test]
    fn a_name_is_never_a_way_out_of_the_folder() {
        assert!(safe("assertj-hamcrest-2"));
        for no in ["", "../x", "a/b", "a.b", "..", "C:x", "a\\b"] {
            assert!(!safe(no), "{no}");
        }
    }
}

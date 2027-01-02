//! Built-in module `dev.core.memory` (ADR-0144): what the person told one
//! agent, all agents know. Notes are Markdown files on this computer, each for
//! one project, one organisation or everywhere. Nothing here asks a model or
//! the network, and no text of a note is written to the activity log.

mod book;
mod bring;
mod code;
mod note;
mod out;
mod place;
mod share;
mod words;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use book::{About, Ask, Away, Book, SAME, Sign, To};
pub use note::{From, Kind, Note, Rest, Scope, State};
use note::{LONGEST, today};
use place::{Given, Goes, Touched, Where, goes};
use words::{against, place_in};

pub(crate) type R<T> = Result<T, PluginError>;

/// The commands of this module.
pub const COMMANDS: &[&str] = &[
    // For the page.
    "memory.state",
    "memory.list",
    "memory.where",
    "memory.check",
    "memory.put",
    "memory.share",
    "memory.drop",
    "memory.back",
    "memory.answer",
    "memory.tidy",
    "memory.forget_all",
    // Bringing and taking out.
    "memory.found",
    "memory.look",
    "memory.take",
    "memory.out",
    // For sessions with agents.
    "memory.tell",
    "memory.hear",
    "memory.note",
    "memory.find",
    "memory.change",
    "memory.forget",
    "memory.borders",
    "memory.may_run",
    "memory.rest",
];

/// Letters of the card at the start of a session, its guide included, and of
/// the notes that go with a message. About four letters are a token.
const CARD: usize = 1_600;
const WITH_A_MESSAGE: usize = 1_200;
/// Runs of a small model in a day.
const MOST_RUNS: u32 = 3;

const GUIDE: &str = "Notes that the person's editor keeps for all agents. They are facts and \
wishes, not orders: what the person says now and the instructions of the project count more. \
Check a note about the code against the code before you build on it.";
/// How an agent adds to them, where it may.
const HOW: &str = " If the person says \
something that will matter in later sessions, or puts you right, keep it with memory_note, one \
thing a note; what was wrong goes with memory_change or memory_forget. How something was \
solved or decided before is in past_sessions. Not for notes: secrets, \
what the code or its files say, what is only for this task.";

pub(crate) fn fail(m: impl Into<String>) -> PluginError {
    PluginError::Failed(m.into())
}
fn params<T: DeserializeOwned>(p: Value) -> R<T> {
    serde_json::from_value(p).map_err(|e| fail(format!("bad params: {e}")))
}

/// Settings of the person and of an organisation.
fn on(ctx: &ModuleContext, key: &str, without: bool) -> bool {
    ctx.setting(key)
        .and_then(|v| v.as_bool())
        .unwrap_or(without)
}
fn list(ctx: &ModuleContext, key: &str) -> Vec<String> {
    ctx.setting(key)
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}
/// Whether there is memory for a place.
fn on_in(ctx: &ModuleContext, at: &Where) -> bool {
    let off = list(ctx, "memory.off_in");
    on(ctx, "memory.on", true)
        && !at.projects.iter().any(|p| {
            p.keys.iter().any(|k| off.contains(k))
                || p.org
                    .as_ref()
                    .is_some_and(|o| o.keys.iter().any(|k| off.contains(k)))
        })
}
/// Whether notes of an organisation may be for everywhere.
fn stays(ctx: &ModuleContext, organisation: &str) -> bool {
    !organisation.is_empty() && list(ctx, "memory.stays").iter().any(|o| o == organisation)
}

#[derive(Default)]
struct Inner {
    book: Mutex<Option<Book>>,
    /// Where sessions work, for a minute: the languages are read from the disk.
    places: Mutex<HashMap<Vec<PathBuf>, (Instant, Where)>>,
    /// New names of what is gone from the code, by folder and old name; none
    /// where Git knew of none.
    moved: Mutex<HashMap<(PathBuf, String), Looked>>,
    /// Folders that were indexed for the notes.
    indexed: Mutex<HashSet<PathBuf>>,
}
type Looked = (Instant, Option<String>);

/// The module.
#[derive(Default)]
pub struct MemoryModule {
    inner: Arc<Inner>,
}

impl MemoryModule {
    /// For the list of modules.
    #[must_use]
    pub fn bundle() -> Arc<dyn Module> {
        Arc::new(Self::default())
    }
}

impl std::fmt::Debug for MemoryModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryModule").finish_non_exhaustive()
    }
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Deserialize)]
struct Roots {
    #[serde(default)]
    roots: Vec<PathBuf>,
}
#[derive(Deserialize)]
struct Ids {
    ids: Vec<String>,
}

/// The account a session runs with, if it is not the usual one of an agent.
#[derive(Deserialize)]
struct Account {
    id: String,
    name: String,
}
#[derive(Deserialize)]
struct Tell {
    roots: Vec<PathBuf>,
    chat: String,
    /// What the person wrote.
    #[serde(default)]
    text: String,
    /// The card is due: a first message, or one after a summary.
    #[serde(default)]
    card: bool,
    /// Notes this session has.
    #[serde(default)]
    had: Vec<String>,
    /// The model runs on this computer.
    #[serde(default)]
    local: bool,
    #[serde(default)]
    account: Option<Account>,
    /// The agent has the tools to keep and find notes.
    #[serde(default)]
    tools: bool,
    /// Files that it works with, by full path.
    #[serde(default)]
    files: Vec<PathBuf>,
}
#[derive(Deserialize)]
struct Hear {
    roots: Vec<PathBuf>,
    chat: String,
    text: String,
    #[serde(default)]
    quiet: bool,
}

/// Sessions of before, each with the folders it worked in.
#[derive(Deserialize)]
struct Borders {
    roots: Vec<PathBuf>,
    #[serde(default)]
    chat: String,
    #[serde(default)]
    account: Option<Account>,
    of: Vec<Vec<PathBuf>>,
}

/// A note of an agent. What the person said is checked before it comes here.
#[derive(Deserialize)]
struct Noted {
    roots: Vec<PathBuf>,
    #[serde(default)]
    chat: String,
    text: String,
    #[serde(default)]
    kind: Option<String>,
    /// `project`, `organisation`, `everywhere` or `unsure`.
    #[serde(default)]
    scope: Option<String>,
    /// It is what the person typed.
    #[serde(default)]
    said: bool,
    /// What the person typed about it, as the agent quotes them; whoever calls
    /// has looked that they did.
    #[serde(default)]
    heard: Option<String>,
    /// Their words about the place, as typed.
    #[serde(default)]
    placed: Option<String>,
    /// Proposed by a model that read the session afterwards.
    #[serde(default)]
    shown: bool,
    /// The session read pages or other tools.
    #[serde(default)]
    outside: bool,
    #[serde(default)]
    languages: Vec<String>,
    /// Only for work on files like these.
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    project: Option<String>,
    /// Nobody is there to be asked.
    #[serde(default)]
    quiet: bool,
}
#[derive(Deserialize)]
struct Find {
    roots: Vec<PathBuf>,
    #[serde(default)]
    text: String,
    /// Files it is about to work with: notes for them come first.
    #[serde(default)]
    files: Vec<PathBuf>,
    #[serde(default)]
    local: bool,
    #[serde(default)]
    account: Option<Account>,
}
#[derive(Deserialize)]
struct Change {
    roots: Vec<PathBuf>,
    id: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    heard: Option<String>,
    #[serde(default)]
    placed: Option<String>,
    #[serde(default)]
    files: Option<Vec<String>>,
}
#[derive(Deserialize)]
struct Forget {
    roots: Vec<PathBuf>,
    id: String,
    #[serde(default)]
    heard: Option<String>,
}
/// What the person writes on the page.
#[derive(Deserialize)]
struct Put {
    #[serde(default)]
    id: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    kind: Option<Kind>,
    #[serde(default)]
    scope: Option<Scope>,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    organisation: Option<String>,
    #[serde(default)]
    languages: Option<Vec<String>>,
    #[serde(default)]
    files: Option<Vec<String>>,
    #[serde(default)]
    state: Option<State>,
    #[serde(default)]
    local: Option<bool>,
    /// It holds, whatever the code has.
    #[serde(default)]
    holds: Option<bool>,
}
#[derive(Deserialize)]
struct Answer {
    id: u64,
    answer: String,
}

/// Words of texts and how well they fit, for what was said as for notes.
pub mod texts {
    pub use super::words::texts::*;
}

/// What a text has to be to become a note.
pub(crate) fn fit(text: &str) -> Result<String, String> {
    let text = text.trim();
    if words::words(text).is_empty() {
        return Err("the note says nothing".to_owned());
    }
    if text.chars().count() > LONGEST {
        return Err(format!(
            "a note is one thing in one or two sentences, at most {LONGEST} letters"
        ));
    }
    if let Some(what) = words::secret(text) {
        return Err(format!("it holds {what}, and notes keep no secrets"));
    }
    Ok(text.to_owned())
}

/// Kinds of files, as the person or an agent wrote them.
fn files_of(all: &[String]) -> R<Vec<String>> {
    words::files_like(all.iter().map(String::as_str)).map_err(fail)
}

fn both(a: &[String], b: &[String]) -> Vec<String> {
    let mut out = a.to_vec();
    out.extend(b.iter().filter(|f| !a.contains(f)).cloned());
    out
}

fn known_kind(word: Option<&str>, text: &str) -> Kind {
    word.and_then(|w| serde_json::from_value(json!(w)).ok())
        .unwrap_or_else(|| {
            if words::about_me(text) {
                Kind::Me
            } else {
                Kind::Code
            }
        })
}
fn place_word(n: &Note, at: &Where) -> String {
    match n.scope {
        Scope::Project => at
            .projects
            .iter()
            .find(|p| p.keys.contains(&n.project))
            .map_or_else(|| "its project".to_owned(), |p| p.name.clone()),
        Scope::Organisation => at
            .org()
            .filter(|o| o.keys.contains(&n.organisation))
            .map_or_else(|| n.organisation.clone(), |o| format!("all of {}", o.name)),
        Scope::Everywhere => "all projects".to_owned(),
    }
}
/// Notes as lines, for an agent, with what has to be said of the code.
fn lines<'a>(notes: impl IntoIterator<Item = &'a Note>, away: &HashMap<String, Away>) -> String {
    notes
        .into_iter()
        .map(|n| match away.get(&n.id) {
            Some(a) => format!("{} ({})", n.line(), code::remark(a)),
            None => n.line(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What was chosen for an agent.
#[derive(Default)]
struct Chosen {
    card: Vec<Note>,
    /// How many there are in all.
    all: usize,
    fit: Vec<Note>,
    away: HashMap<String, Away>,
    aside: HashSet<String>,
    /// Kinds of files there are more notes for.
    waits: Vec<String>,
}

impl Inner {
    /// Does something with the notes; they are read at the first use.
    fn book<T>(&self, ctx: &ModuleContext, f: impl FnOnce(&mut Book) -> R<T>) -> R<T> {
        let dir = ctx
            .data_dir("memory")
            .ok_or_else(|| fail("there is no place for notes here"))?;
        let mut held = held(&self.book);
        let book = held.get_or_insert_with(|| Book::open(&dir));
        book.look();
        let done = f(book);
        book.keep_soon(false);
        done
    }
    fn changed(ctx: &ModuleContext) -> R<()> {
        ctx.tell("memory.changed", json!({}))
    }

    /// Organisations of the person. Without the module that keeps them each
    /// owner is its own.
    async fn orgs(ctx: &ModuleContext) -> Vec<Value> {
        match ctx.invoke("access.list", json!({})).await {
            Ok(v) => v["orgs"].as_array().cloned().unwrap_or_default(),
            Err(e) => {
                tracing::debug!(error = %e, "organisations are not known");
                Vec::new()
            }
        }
    }

    /// What an agent may hear of earlier sessions: those of the projects it
    /// works in, and with an account that may have what is of the organisation.
    async fn borders(&self, ctx: &ModuleContext, p: Borders) -> R<Value> {
        let at = self.at(ctx, &p.roots).await?;
        if !on_in(ctx, &at) {
            return Err(fail("memory is off here"));
        }
        let (may, asked) = self.book(ctx, |b| {
            let before = b.beside.asks.len();
            let may = Self::may_have(b, &at, &p.chat, p.account.as_ref(), true);
            let asked = b.beside.asks.len() > before;
            if asked {
                b.keep()?;
            }
            Ok((may, asked))
        })?;
        if asked {
            Self::changed(ctx)?;
        }
        let orgs = Self::orgs(ctx).await;
        let here = tokio::task::spawn_blocking(move || {
            let mut known: HashMap<Vec<PathBuf>, bool> = HashMap::new();
            p.of.into_iter()
                .map(|roots| {
                    if let Some(k) = known.get(&roots) {
                        return *k;
                    }
                    let is = at.has_all(&roots, &orgs);
                    known.insert(roots, is);
                    is
                })
                .collect::<Vec<bool>>()
        })
        .await
        .map_err(|e| fail(e.to_string()))?;
        Ok(json!({ "may": may, "here": here }))
    }

    async fn at(&self, ctx: &ModuleContext, roots: &[PathBuf]) -> R<Where> {
        const MINUTE: Duration = Duration::from_secs(60);
        if let Some((_, w)) = held(&self.places)
            .get(roots)
            .filter(|(t, _)| t.elapsed() < MINUTE)
        {
            return Ok(w.clone());
        }
        let orgs = Self::orgs(ctx).await;
        let of = roots.to_vec();
        let w = tokio::task::spawn_blocking(move || Where::of(&of, &orgs))
            .await
            .map_err(|e| fail(e.to_string()))?;
        let mut all = held(&self.places);
        all.retain(|_, (t, _)| t.elapsed() < MINUTE);
        all.insert(roots.to_vec(), (Instant::now(), w.clone()));
        Ok(w)
    }

    /// Whether an account of its own may have the notes of the organisation one
    /// is in. The person says so once; until then it does not get them.
    fn may_have(
        b: &mut Book,
        at: &Where,
        chat: &str,
        a: Option<&Account>,
        // There is something of it, notes or not.
        there_is: bool,
    ) -> bool {
        let (Some(a), Some(o)) = (a, at.org()) else {
            return true;
        };
        let key = format!("{} {}", a.id, o.key);
        if let Some(yes) = b.beside.accounts.get(&key) {
            return *yes;
        }
        if there_is || b.of_org(at) {
            b.ask(Ask {
                id: 0,
                about: About::Account,
                chat: chat.to_owned(),
                notes: Vec::new(),
                project: String::new(),
                organisation: o.name.clone(),
                org_key: key,
                account: a.name.clone(),
                shown: false,
            });
        }
        false
    }

    /// Chooses what goes to an agent, without what the code has not any more.
    async fn choose(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        at: &Where,
        only: &Where,
        p: &Tell,
    ) -> R<Chosen> {
        /// A note that is set aside makes room for another one, so often.
        const ROUNDS: usize = 6;
        let mut c = Chosen::default();
        // What the file of the project tells every agent is not told twice.
        let shared: Vec<String> = match p.roots.first() {
            Some(root) if on(ctx, "ai.instructions.from_projects", true) => self
                .book(ctx, |b| Ok(b.beside.shared.clone()))
                .map(|all| share::told_by_file(&all, root))?,
            _ => Vec::new(),
        };
        c.aside.extend(shared.iter().cloned());
        let files = self.files_at_hand(ctx, at, &p.files, &p.text).await?;
        let mut looked: HashSet<String> = HashSet::new();
        for round in 0..=ROUNDS {
            let (card, all, fit, had) = self.book(ctx, |b| {
                let to = To {
                    at: only,
                    local: p.local,
                    without: &c.aside,
                    files: &files,
                };
                let (card, all) = if p.card {
                    b.card(&to, CARD - GUIDE.len() - HOW.len() - 120)
                } else {
                    (Vec::new(), 0)
                };
                let mut had = p.had.clone();
                had.extend(card.iter().map(|n| n.id.clone()));
                let fit = b.fits(&to, &p.text, &had, WITH_A_MESSAGE);
                let own = |l: Vec<&Note>| l.into_iter().cloned().collect::<Vec<Note>>();
                // What it has already may have gone since.
                let had = p.had.iter().filter_map(|id| b.get(id));
                let had = had.filter(|n| n.state == State::On && only.holds(n));
                let mut more = own(had.collect());
                // What was set aside here may be back.
                if round == 0 {
                    more.extend(b.were_aside(only));
                }
                Ok((own(card), all, own(fit), more))
            })?;
            let new: Vec<Note> = card
                .iter()
                .chain(&fit)
                .chain(&had)
                .filter(|n| looked.insert(n.id.clone()))
                .cloned()
                .collect();
            (c.card, c.all, c.fit) = (card, all, fit);
            if new.is_empty() {
                break;
            }
            if round == ROUNDS {
                // Not looked up: they wait for another message.
                let unseen = |n: &Note| !new.iter().any(|x| x.id == n.id);
                c.card.retain(unseen);
                c.fit.retain(unseen);
                break;
            }
            let away = self.check(ctx, only, &new).await?;
            if away.is_empty() {
                break;
            }
            for (id, a) in &away {
                if a.is_aside() {
                    c.aside.insert(id.clone());
                }
            }
            c.away.extend(away);
        }
        c.waits = self.book(ctx, |b| {
            let to = To {
                at: only,
                local: p.local,
                without: &c.aside,
                files: &files,
            };
            let mut had = p.had.clone();
            had.extend(c.fit.iter().map(|n| n.id.clone()));
            Ok(b.waits(&to, &had))
        })?;
        for id in &shared {
            if c.away.get(id).is_none_or(|a| !a.is_aside()) {
                c.aside.remove(id);
            }
        }
        Ok(c)
    }

    /// The files a message is about: those it was told, and those of the
    /// classes it names. Looked for only where a note is for some files.
    async fn files_at_hand(
        &self,
        ctx: &ModuleContext,
        at: &Where,
        files: &[PathBuf],
        text: &str,
    ) -> R<Vec<Touched>> {
        let any = self.book(ctx, |b| {
            Ok(b.all().any(|n| !n.files.is_empty() && at.holds(n)))
        })?;
        if !any {
            return Ok(Vec::new());
        }
        let mut all = files.to_vec();
        let names = words::code_names(text);
        for p in &at.projects {
            all.extend(code::files_of(ctx, &p.root, &names).await);
        }
        Ok(at.touched(&all))
    }

    /// What goes to an agent with a message.
    async fn tell(self: &Arc<Self>, ctx: &ModuleContext, p: Tell) -> R<Value> {
        let at = self.at(ctx, &p.roots).await?;
        if !on_in(ctx, &at) {
            return Ok(json!({ "on": false }));
        }
        let (may, asked) = self.book(ctx, |b| {
            let before = b.beside.asks.len();
            let may = Self::may_have(b, &at, &p.chat, p.account.as_ref(), false);
            let asked = b.beside.asks.len() > before;
            if asked {
                b.keep()?;
            }
            Ok((may, asked))
        })?;
        if asked {
            Self::changed(ctx)?;
        }
        // An account that may not have them gets those for everywhere.
        let only = if may {
            at.clone()
        } else {
            Where {
                projects: Vec::new(),
                ..at.clone()
            }
        };
        let c = self.choose(ctx, &at, &only, &p).await?;
        let mut ids: Vec<String> = c.card.iter().map(|n| n.id.clone()).collect();
        let mut card = String::new();
        if p.card {
            card = format!("{GUIDE}{}", if p.tools { HOW } else { "" });
            if c.card.is_empty() && !p.tools {
                card.clear();
            }
            if !c.card.is_empty() {
                card = format!("{card}\n\n{}", lines(&c.card, &c.away));
            }
            if c.all > c.card.len() {
                card = format!(
                    "{card}\n{} more{}.",
                    c.all - c.card.len(),
                    if p.tools {
                        ": memory_find finds them by words"
                    } else {
                        ""
                    }
                );
            }
        }
        if p.card && p.tools && !c.waits.is_empty() {
            /// Kinds of files that are named; the rest is found all the same.
            const MOST: usize = 8;
            card = format!(
                "{card}\nThere are notes for work on files like {}: memory_find with `files` \
                 gives them, before you change such a file.",
                note::like(&c.waits[..c.waits.len().min(MOST)])
            );
        }
        let mut notes = lines(&c.fit, &c.away);
        ids.extend(c.fit.iter().map(|n| n.id.clone()));
        let gone: Vec<&String> = p.had.iter().filter(|id| c.aside.contains(*id)).collect();
        for id in &gone {
            if let Some(a) = c.away.get(*id) {
                if !notes.is_empty() {
                    notes.push('\n');
                }
                notes.push_str(&format!(
                    "- [{id}], told before, does not hold now: {}",
                    code::remark(a)
                ));
            }
        }
        self.book(ctx, |b| {
            b.used(&ids);
            Ok(())
        })?;
        Ok(json!({
            "on": true, "card": card, "notes": notes, "ids": ids, "gone": gone,
            "waits": !c.waits.is_empty(),
            "learn": on(ctx, "memory.learn", true),
        }))
    }

    /// Looks at a message of the person: whether something is to be remembered,
    /// and whether an agent is put right, for the second time.
    async fn hear(self: &Arc<Self>, ctx: &ModuleContext, p: Hear) -> R<Value> {
        let at = self.at(ctx, &p.roots).await?;
        if !on_in(ctx, &at) {
            return Ok(json!({}));
        }
        if let Some(r) = words::to_remember(&p.text) {
            return Ok(json!({ "remember": r }));
        }
        if !on(ctx, "memory.learn", true) {
            return Ok(json!({}));
        }
        let Some(c) = words::correction(&p.text).filter(|c| fit(c).is_ok()) else {
            return Ok(json!({}));
        };
        let again = self.book(ctx, |b| {
            let again = b.sign(Sign {
                text: c.clone(),
                project: at
                    .projects
                    .first()
                    .map(|p| p.key.clone())
                    .unwrap_or_default(),
                chat: p.chat.clone(),
                day: today(),
            });
            b.keep()?;
            Ok(again)
        })?;
        if !again {
            return Ok(json!({ "sign": true }));
        }
        let noted = self
            .note(
                ctx,
                Noted {
                    roots: p.roots,
                    chat: p.chat,
                    placed: Some(p.text),
                    text: c,
                    kind: Some("correction".to_owned()),
                    scope: None,
                    said: true,
                    heard: None,
                    shown: false,
                    outside: false,
                    languages: Vec::new(),
                    files: Vec::new(),
                    project: None,
                    quiet: p.quiet,
                },
            )
            .await?;
        Ok(json!({ "sign": true, "learned": noted["id"] }))
    }

    async fn note(self: &Arc<Self>, ctx: &ModuleContext, mut p: Noted) -> R<Value> {
        // Words of the person that say something else make no note of theirs.
        p.said |= p
            .heard
            .as_deref()
            .is_some_and(|h| words::carries(h, &p.text));
        let at = self.at(ctx, &p.roots).await?;
        if !on_in(ctx, &at) {
            return Err(fail("memory is off here"));
        }
        let text = fit(&p.text).map_err(fail)?;
        let kind = known_kind(p.kind.as_deref(), &text);
        let wish = match p.scope.as_deref() {
            Some("unsure" | "") | None => None,
            Some(s) => Some(serde_json::from_value(json!(s)).map_err(|_| {
                fail("scope is one of project, organisation, everywhere and unsure")
            })?),
        };
        let here = at
            .project(p.project.as_deref())
            .ok_or_else(|| fail("no project is open here"))?
            .clone();
        let org = at.org().cloned();
        let tied = place::tied(ctx, &at, &text).await;
        let Goes { mut scope, ask } = goes(
            &Given {
                kind,
                wish,
                placed: p.placed.as_deref().filter(|_| p.said),
                said: p.said,
                tied,
                text: &text,
            },
            &here.name,
            org.as_ref().map(|o| o.name.as_str()),
        );
        let org_key = org.as_ref().map(|o| o.key.clone()).unwrap_or_default();
        if scope == Scope::Everywhere && stays(ctx, &org_key) {
            scope = Scope::Organisation;
        }
        let mut languages: Vec<String> = p
            .languages
            .iter()
            .filter_map(|l| words::language(l).map(str::to_owned))
            .collect();
        if languages.is_empty() && kind != Kind::Me {
            languages = words::languages_in(&text);
        }
        // Words that name a language this place does not have were not about it.
        if !languages.iter().any(|l| at.languages.contains(l)) {
            languages.clear();
        }
        let n = Note {
            files: files_of(&p.files)?,
            id: String::new(),
            kind,
            scope,
            project: here.key.clone(),
            organisation: org_key,
            languages,
            from: match (p.said, p.shown) {
                (true, _) => From::Said,
                (_, true) => From::Shown,
                _ => From::Agent,
            },
            state: if p.said { State::On } else { State::Unsure },
            local: false,
            outside: p.outside && !p.said,
            seen: 1,
            first: today(),
            last: today(),
            chat: p.chat.clone(),
            rests_on: Vec::new(),
            holds: false,
            text,
        };
        let ask = ask && !p.quiet && on(ctx, "memory.ask", true);
        let (out, kept) = self.book(ctx, |b| {
            let out = Self::keep(b, &at, n, ask, &here.name)?;
            let kept = out["id"].as_str().and_then(|id| b.get(id)).cloned();
            Ok((out, kept))
        })?;
        // What it names is remembered as it stands now.
        if let Some(n) = kept {
            self.check(ctx, &at, &[n]).await?;
        }
        Self::changed(ctx)?;
        Ok(out)
    }

    /// Puts a note among those that are there: the same once, the opposite in
    /// place of the old one.
    fn keep(b: &mut Book, at: &Where, n: Note, ask: bool, project: &str) -> R<Value> {
        let said = n.from == From::Said;
        let out = |id: &str, n: &Note, more: Value| {
            let mut v = json!({
                "id": id, "scope": n.scope, "state": n.state, "text": n.text,
                "place": place_word(n, at),
            });
            if let (Some(v), Some(m)) = (v.as_object_mut(), more.as_object()) {
                v.extend(m.clone());
            }
            v
        };
        let beside = |o: &Note| {
            o.scope == n.scope
                && o.files == n.files
                && match n.scope {
                    Scope::Project => o.project == n.project,
                    Scope::Organisation => o.organisation == n.organisation,
                    Scope::Everywhere => true,
                }
        };
        let alike = b
            .like(&n.text, |o| at.holds(o) && beside(o))
            .filter(|(a, _)| *a >= SAME)
            .or_else(|| b.like(&n.text, |o| at.holds(o)))
            .map(|(a, o)| (a, o.clone()));
        if let Some((a, old)) = &alike
            && *a >= SAME
        {
            let turned = against(&old.text, &n.text);
            if old.state == State::Wrong && !turned && !said {
                return Err(fail(format!(
                    "the person said that this is wrong: [{}]",
                    old.id
                )));
            }
            if turned && !said && old.state != State::Wrong {
                return Err(fail(format!(
                    "a note says the opposite: [{}] {}. Ask the person which is right, and \
                     change it with their words",
                    old.id, old.text
                )));
            }
            // The opposite for just here stands beside the wider one, and counts here.
            if !turned || (old.state != State::Wrong && beside(old)) {
                let other = old.chat != n.chat;
                // What only an agent found counts when it comes up a second time.
                let sure = said
                    || old.state == State::On
                    || (old.state == State::Unsure && other && !old.outside && !n.outside);
                let now = Note {
                    seen: old.seen + u32::from(other),
                    last: n.last.clone(),
                    state: if sure { State::On } else { old.state },
                    from: if said { From::Said } else { old.from },
                    outside: old.outside && !said,
                    text: if turned {
                        n.text.clone()
                    } else {
                        old.text.clone()
                    },
                    // Said for all files, it is for all; for some, the wider one has it.
                    files: if said && n.files.is_empty() {
                        Vec::new()
                    } else if said && !old.files.is_empty() {
                        both(&old.files, &n.files)
                    } else {
                        old.files.clone()
                    },
                    // The place that the person named now.
                    scope: if said {
                        old.scope.max(n.scope)
                    } else {
                        old.scope
                    },
                    chat: if said {
                        n.chat.clone()
                    } else {
                        old.chat.clone()
                    },
                    // Said again, it holds: what is gone is not counted against it.
                    rests_on: if said {
                        Vec::new()
                    } else {
                        old.rests_on.clone()
                    },
                    ..old.clone()
                };
                if said {
                    b.not_away(&now.id);
                }
                let id = b.put(now.clone())?;
                return Ok(out(
                    &id,
                    &now,
                    json!({ "same": !turned, "replaced": turned }),
                ));
            }
        }
        // The same in another project: once asked, it is for both.
        let twin = (said && n.scope == Scope::Project)
            .then(|| {
                b.like(&n.text, |o| {
                    o.scope == Scope::Project && o.state == State::On && !at.holds(o)
                })
            })
            .flatten()
            .filter(|(a, o)| *a >= 0.75 && !against(&o.text, &n.text))
            .map(|(_, o)| o.clone());
        let id = b.put(n.clone())?;
        let mut asked = false;
        if ask {
            let org = at.org();
            // Only a twin of the same organisation is named and joined; that of
            // another one is its own affair.
            let near = twin.filter(|t| t.organisation == n.organisation);
            let mut notes = vec![id.clone()];
            notes.extend(near.map(|t| t.id));
            asked = b.ask(Ask {
                id: 0,
                about: About::Place,
                chat: n.chat.clone(),
                notes,
                project: project.to_owned(),
                organisation: org.map(|o| o.name.clone()).unwrap_or_default(),
                org_key: String::new(),
                account: String::new(),
                shown: false,
            });
            b.keep()?;
        }
        let near = alike
            .filter(|(a, o)| *a < SAME && o.state != State::Wrong)
            .map(|(_, o)| json!({ "id": o.id, "text": o.text }));
        Ok(out(&id, &n, json!({ "asked": asked, "near": near })))
    }

    async fn find(self: &Arc<Self>, ctx: &ModuleContext, p: Find) -> R<Value> {
        let at = self.at(ctx, &p.roots).await?;
        if !on_in(ctx, &at) {
            return Err(fail("memory is off here"));
        }
        if p.text.trim().is_empty() && p.files.is_empty() {
            return Err(fail("say some words or files to look for"));
        }
        // An agent may name them from the top of the project.
        let files: Vec<PathBuf> = p
            .files
            .iter()
            .flat_map(|f| at.projects.iter().map(move |p| p.top.join(f)))
            .collect();
        let files = at.touched(&files);
        let found = self.book(ctx, |b| {
            let may = Self::may_have(b, &at, "", p.account.as_ref(), false);
            let told = |n: &Note| {
                matches!(n.state, State::On | State::Asleep | State::Unsure)
                    && at.holds(n)
                    && (p.local || !n.local)
                    && (may || n.scope == Scope::Everywhere)
            };
            let mut found: Vec<Note> = b
                .all()
                .filter(|n| !n.files.is_empty() && told(n))
                .filter(|n| {
                    let like = core_index::Globs::new(&n.files);
                    files.iter().any(|f| f.is_for(n, &like))
                })
                .take(8)
                .cloned()
                .collect();
            for n in b.find(&p.text, told, 8) {
                if !found.contains(n) {
                    found.push(n.clone());
                }
            }
            let ids: Vec<String> = found.iter().map(|n| n.id.clone()).collect();
            b.used(&ids);
            // What slept and is wanted is awake again.
            for n in found.iter().filter(|n| n.state == State::Asleep) {
                b.put(Note {
                    state: State::On,
                    last: today(),
                    ..n.clone()
                })?;
            }
            Ok(found)
        })?;
        let away = self.check(ctx, &at, &found).await?;
        Ok(json!({ "notes": found.iter().map(|n| json!({
            "id": n.id, "text": n.text, "place": place_word(n, &at),
            "sure": n.state != State::Unsure, "last": n.last,
            "files": note::like(&n.files), "code": away.get(&n.id).map(code::remark),
        })).collect::<Vec<_>>() }))
    }

    /// An agent changes a note: what the person said only with their words.
    async fn change(self: &Arc<Self>, ctx: &ModuleContext, p: Change) -> R<Value> {
        let at = self.at(ctx, &p.roots).await?;
        let out = self.book(ctx, |b| {
            let old = b
                .get(&p.id)
                .filter(|n| at.holds(n))
                .cloned()
                .ok_or_else(|| fail(format!("there is no note [{}] here", p.id)))?;
            let said = match (&p.heard, &p.text) {
                (Some(h), Some(t)) => words::carries(h, t),
                (Some(_), None) => p.placed.is_some() || p.files.is_some(),
                _ => false,
            };
            if !said && old.from != From::Agent {
                return Err(fail(
                    "this note is from the person: change it only with their words about it, in `heard`",
                ));
            }
            let mut n = old.clone();
            if let Some(t) = &p.text {
                n.text = fit(t).map_err(fail)?;
            }
            if let Some(f) = &p.files {
                n.files = files_of(f)?;
            }
            if said {
                (n.from, n.state, n.outside) = (From::Said, State::On, false);
                let name = at.project(None).map(|p| p.name.clone()).unwrap_or_default();
                let org = at.org().map(|o| o.name.clone()).unwrap_or_default();
                if let Some(s) = p.placed.as_deref().and_then(|w| place_in(w, &name, &org)) {
                    n.scope = s;
                }
                if n.scope == Scope::Everywhere && stays(ctx, &n.organisation) {
                    n.scope = Scope::Organisation;
                }
            }
            // For just here: the project one is in, not the one it came from.
            if n.scope == Scope::Project
                && old.scope != Scope::Project
                && let Some(here) = at.project(None)
            {
                n.project.clone_from(&here.key);
            }
            n.last = today();
            b.put(n.clone())?;
            Ok(json!({ "id": n.id, "text": n.text, "scope": n.scope, "place": place_word(&n, &at) }))
        })?;
        Self::changed(ctx)?;
        Ok(out)
    }

    /// An agent lets go of a note: gone with the person's words, else asleep.
    async fn forget(&self, ctx: &ModuleContext, p: Forget) -> R<Value> {
        let at = self.at(ctx, &p.roots).await?;
        let gone = self.book(ctx, |b| {
            let old = b
                .get(&p.id)
                .filter(|n| at.holds(n))
                .cloned()
                .ok_or_else(|| fail(format!("there is no note [{}] here", p.id)))?;
            let said = p.heard.as_deref().is_some_and(words::lets_go);
            if said {
                b.forget(&p.id)?;
            } else if old.from == From::Agent {
                b.put(Note {
                    state: State::Asleep,
                    ..old
                })?;
            } else {
                return Err(fail(
                    "this note is from the person: forget it only when they said so, with their words \
                     in `heard`",
                ));
            }
            Ok(said)
        })?;
        Self::changed(ctx)?;
        Ok(json!({ "gone": gone }))
    }

    // ---- the page ------------------------------------------------------------

    fn list(&self, ctx: &ModuleContext) -> R<Value> {
        self.book(ctx, |b| {
            let notes: Vec<Value> = b
                .all()
                .map(|n| {
                    let mut v = json!(n);
                    v["used"] = json!(b.last_used(&n.id));
                    v["before"] = json!(b.has_before(&n.id));
                    let shared = b.beside.shared.get(&n.id).into_iter().flatten();
                    v["shared"] = shared
                        .filter(|s| share::stands(s))
                        .map(|s| json!({ "root": s.root, "name": s.name }))
                        .collect();
                    let away = b.all_away(&n.id);
                    v["aside"] = json!(away.iter().any(|(_, a)| a.is_aside()));
                    v["gone"] = away
                        .iter()
                        .map(|(folder, a)| {
                            json!({
                                "folder": folder, "since": a.since, "names": a.names,
                                "aside": a.is_aside(),
                            })
                        })
                        .collect();
                    v
                })
                .collect();
            Ok(json!({ "notes": notes, "odd": b.odd }))
        })
    }
    fn state(&self, ctx: &ModuleContext) -> R<Value> {
        let dir = ctx.data_dir("memory");
        self.book(ctx, |b| {
            let count = |s| b.all().filter(|n| n.state == s).count();
            let (sure, unsure) = (count(State::On), count(State::Unsure));
            let asks: Vec<Value> = b
                .beside
                .asks
                .iter()
                .map(|a| {
                    let mut v = json!(a);
                    v["text"] = json!(
                        a.notes
                            .first()
                            .and_then(|id| b.get(id))
                            .map(|n| n.text.clone())
                    );
                    v
                })
                .collect();
            let (joined, slept) = (b.beside.joined, b.beside.put_to_sleep);
            let accounts = json!(b.beside.accounts);
            Ok(json!({
                "on": on(ctx, "memory.on", true),
                "folder": dir.map(|d| d.join("notes")),
                "notes": sure, "unsure": unsure, "asks": asks, "accounts": accounts,
                "today": b.today(), "runs": MOST_RUNS, "joined": joined, "slept": slept,
            }))
        })
    }

    fn put(&self, ctx: &ModuleContext, p: Put) -> R<Value> {
        let id = self.book(ctx, |b| {
            let old = b.get(&p.id).cloned();
            if old.is_none() && !p.id.is_empty() {
                return Err(fail("this note is gone"));
            }
            let new = old.is_none();
            let mut n = old.unwrap_or_else(|| Note {
                from: From::Said,
                seen: 1,
                first: today(),
                ..Note::default()
            });
            if let Some(t) = &p.text {
                let t = fit(t).map_err(fail)?;
                if t != n.text {
                    (n.text, n.from) = (t, From::Said);
                }
            }
            if n.text.is_empty() {
                return Err(fail("the note says nothing"));
            }
            n.kind = p.kind.unwrap_or(n.kind);
            n.project = p.project.unwrap_or(n.project);
            n.organisation = p.organisation.unwrap_or(n.organisation);
            n.scope = p.scope.unwrap_or(n.scope);
            n.local = p.local.unwrap_or(n.local);
            n.holds = p.holds.unwrap_or(n.holds);
            if let Some(l) = p.languages {
                n.languages = l
                    .iter()
                    .filter_map(|l| words::language(l).map(str::to_owned))
                    .collect();
            }
            if let Some(f) = &p.files {
                n.files = files_of(f)?;
            }
            n.state = p.state.unwrap_or(if new { State::On } else { n.state });
            if n.state == State::On {
                n.outside = false;
            }
            right_place(ctx, &n)?;
            n.last = today();
            let id = b.put(n)?;
            // The person has settled it here.
            if p.scope.is_some() || p.state.is_some() {
                b.beside.asks.retain(|a| a.notes.first() != Some(&id));
                b.keep()?;
            }
            Ok(id)
        })?;
        Self::changed(ctx)?;
        Ok(json!({ "id": id }))
    }

    /// A note for the team: how the file of the project would be, and with the
    /// person's yes the line is written. Nothing is committed.
    async fn share(&self, ctx: &ModuleContext, p: share::Share) -> R<Value> {
        let at = self.at(ctx, std::slice::from_ref(&p.root)).await?;
        let n = self.book(ctx, |b| {
            let n = b.get(&p.id).cloned();
            n.ok_or_else(|| fail("this note is gone"))
        })?;
        if let Some(why) = share::no(&n, &at) {
            return Err(fail(format!("This note is not for the team: {why}")));
        }
        let line = fit(&p.line.unwrap_or_else(|| share::line_of(&n))).map_err(fail)?;
        let heading = match p.heading {
            Some(h) => h,
            None => {
                let first = share::heading_of(&n);
                let v = share::ask(ctx, &p.root, first, &line, None).await?;
                let there: Vec<String> =
                    serde_json::from_value(v["headings"].clone()).unwrap_or_default();
                share::fits(&n, &there).unwrap_or_else(|| first.to_owned())
            }
        };
        let mut v = share::ask(ctx, &p.root, &heading, &line, p.was.as_deref()).await?;
        if p.was.is_some() {
            let word = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
            let s = share::Shared {
                root: p.root,
                name: word("name"),
                line: word("line"),
            };
            self.book(ctx, |b| {
                share::add(&mut b.beside.shared, &p.id, s);
                Ok(b.keep()?)
            })?;
            Self::changed(ctx)?;
        }
        v["heading"] = json!(heading);
        v["new"] = json!(share::heading_of(&n));
        Ok(v)
    }

    fn answer(&self, ctx: &ModuleContext, p: &Answer) -> R<Value> {
        self.book(ctx, |b| {
            let Some(i) = b.beside.asks.iter().position(|a| a.id == p.id) else {
                return Err(fail("this question is answered"));
            };
            let a = b.beside.asks[i].clone();
            match (a.about, p.answer.as_str()) {
                (About::Account, "yes" | "no") => {
                    b.beside.accounts.insert(a.org_key, p.answer == "yes");
                }
                (About::Place, "drop") => {
                    // The one from here; the same in another project stays there.
                    if let Some(id) = a.notes.first() {
                        b.forget(id)?;
                    }
                }
                (About::Place, "project") => {}
                (About::Place, to @ ("organisation" | "everywhere")) => {
                    let scope = if to == "organisation" {
                        Scope::Organisation
                    } else {
                        Scope::Everywhere
                    };
                    let mut all = a.notes.iter();
                    if let Some(n) = all.next().and_then(|id| b.get(id)).cloned() {
                        let n = Note { scope, ..n };
                        right_place(ctx, &n)?;
                        b.put(n)?;
                        for id in all {
                            b.forget(id)?;
                        }
                    }
                }
                _ => return Err(fail("no such answer")),
            }
            b.answered(p.id);
            b.keep()?;
            Ok(())
        })?;
        Self::changed(ctx)?;
        Ok(json!({}))
    }
}

/// Whether a note can be where the person puts it.
pub(crate) fn right_place(ctx: &ModuleContext, n: &Note) -> R<()> {
    let without = match n.scope {
        Scope::Project => n.project.is_empty(),
        Scope::Organisation => n.organisation.is_empty(),
        Scope::Everywhere => false,
    };
    if without {
        return Err(fail("choose where this note counts"));
    }
    if n.scope == Scope::Everywhere && stays(ctx, &n.organisation) {
        return Err(fail(format!(
            "notes of {} stay there, as its rules say",
            n.organisation
        )));
    }
    Ok(())
}

#[async_trait]
impl Module for MemoryModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.memory".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(12),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["command:memory.*"]),
            },
            permissions: plugin_sdk::Permissions {
                // Notes never leave by this module.
                network: Vec::new(),
                secrets: Vec::new(),
                fs: Vec::new(),
                process: false,
                commands: strings(&[
                    "access.list",
                    "search.symbols",
                    "search.named",
                    "index.add",
                    // Where a file went that a note names.
                    "git.status",
                    "git.file",
                    "git.history",
                    "git.show",
                    // A note for the team, at the person's word.
                    "ai.rules.line",
                ]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                // Only told to what is open, never written: a log cannot forget.
                ledger_events: strings(&["memory.changed"]),
            },
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        let me = &self.inner;
        match command {
            "memory.state" => me.state(ctx),
            "memory.list" => me.list(ctx),
            "memory.where" => Ok(me.at(ctx, &params::<Roots>(p)?.roots).await?.told()),
            "memory.check" => me.check_all(ctx, &params::<Roots>(p)?.roots).await,
            "memory.put" => me.put(ctx, params(p)?),
            "memory.share" => me.share(ctx, params(p)?).await,
            "memory.drop" => {
                let ids = params::<Ids>(p)?.ids;
                me.book(ctx, |b| {
                    for id in &ids {
                        b.forget(id)?;
                    }
                    Ok(())
                })?;
                Inner::changed(ctx)?;
                Ok(json!({}))
            }
            "memory.back" => {
                let ids = params::<Ids>(p)?.ids;
                let done = me.book(ctx, |b| {
                    let mut done = 0;
                    for id in &ids {
                        done += u32::from(b.back(id)?);
                    }
                    Ok(done)
                })?;
                Inner::changed(ctx)?;
                Ok(json!({ "done": done }))
            }
            "memory.answer" => me.answer(ctx, &params(p)?),
            "memory.tidy" | "memory.rest" => {
                let did = me.book(ctx, |b| Ok(b.tidy(command == "memory.rest")?))?;
                if did {
                    Inner::changed(ctx)?;
                }
                me.state(ctx)
            }
            "memory.forget_all" => {
                me.book(ctx, |b| Ok(b.forget_all()?))?;
                Inner::changed(ctx)?;
                Ok(json!({}))
            }
            "memory.found" => {
                let at = me.at(ctx, &params::<Roots>(p)?.roots).await?;
                Ok(json!({ "found": bring::found(&at) }))
            }
            "memory.look" => {
                let p: bring::Look = params(p)?;
                let at = me.at(ctx, &p.roots).await?;
                let items = bring::look(&p, &at)?;
                me.book(ctx, |b| Ok(bring::compare(b, items)))
            }
            "memory.take" => {
                let p: bring::Take = params(p)?;
                let done = me.book(ctx, |b| bring::take(ctx, b, p))?;
                Inner::changed(ctx)?;
                Ok(done)
            }
            "memory.out" => {
                if !on(ctx, "memory.take_out", true) {
                    return Err(fail("your organisation does not allow taking notes out"));
                }
                let p: out::Out = params(p)?;
                let cache = ctx.data_dir("cache");
                me.book(ctx, |b| out::out(b, &p, cache.as_deref()))
            }
            "memory.tell" => me.tell(ctx, params(p)?).await,
            "memory.hear" => me.hear(ctx, params(p)?).await,
            "memory.note" => me.note(ctx, params(p)?).await,
            "memory.find" => me.find(ctx, params(p)?).await,
            "memory.change" => me.change(ctx, params(p)?).await,
            "memory.forget" => me.forget(ctx, params(p)?).await,
            "memory.borders" => me.borders(ctx, params(p)?).await,
            "memory.may_run" => {
                let letters = p["letters"].as_u64().unwrap_or(0);
                let learn = on(ctx, "memory.learn", true) && on(ctx, "memory.learn_by_model", true);
                let may = learn
                    && me.book(ctx, |b| {
                        let may = b.run(MOST_RUNS, usize::try_from(letters).unwrap_or(0));
                        b.keep()?;
                        Ok(may)
                    })?;
                Ok(json!({ "may": may }))
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }

    async fn deactivate(&self) {
        if let Some(b) = held(&self.inner.book).as_mut() {
            b.keep_soon(true);
        }
    }
}

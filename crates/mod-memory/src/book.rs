//! The notes on the disk, one file each, and what is made of them: an index in
//! memory, made at the first use. The files are the truth; a person may change
//! them by hand.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use core_index::Globs;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::note::{Note, Scope, State, days_ago, today};
use crate::place::{Touched, Where};
use crate::words::{against, alike, marks, names_in, whole_words};

/// As alike as this, two texts are one note.
pub(crate) const SAME: f64 = 0.8;
/// As alike as this, the person said it again.
const AGAIN: f64 = 0.6;
/// As alike as this, they are about the same thing.
pub(crate) const NEAR: f64 = 0.5;
/// Days until a note that nobody used sleeps.
const SLEEPS: i64 = 90;
const BESIDE: &str = "beside.json";
/// A large folder is looked at again for changes by hand after so long.
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_secs(4);
/// Questions in a day.
pub(crate) const MOST_ASKED: u32 = 3;
/// Signs that are kept, and for how many days.
const MOST_SIGNS: usize = 300;
const SIGN_DAYS: i64 = 60;

/// Something could not be written or read.
#[derive(Debug)]
pub(crate) struct Lost(String);
impl std::convert::From<std::io::Error> for Lost {
    fn from(e: std::io::Error) -> Self {
        Self(format!("the notes could not be written: {e}"))
    }
}
impl std::convert::From<Lost> for plugin_sdk::PluginError {
    fn from(e: Lost) -> Self {
        Self::Failed(e.0)
    }
}
type Io<T> = Result<T, Lost>;

/// Opens it for its owner only.
pub(crate) fn own_dir(dir: &Path) -> Io<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
pub(crate) fn put_own(path: &Path, bytes: &[u8]) -> Io<()> {
    let tmp = path.with_extension("new");
    let mut o = std::fs::OpenOptions::new();
    o.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(&tmp)?.write_all(bytes)?;
    Ok(std::fs::rename(&tmp, path)?)
}

/// What a question is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum About {
    /// Where a note counts.
    Place,
    /// Whether an account may get the notes of an organisation.
    Account,
}

/// A question that waits. Nobody waits for its answer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Ask {
    pub(crate) id: u64,
    pub(crate) about: About,
    /// The session it came up in.
    pub(crate) chat: String,
    /// The notes it is about: the one here first, then the same in other projects.
    #[serde(default)]
    pub(crate) notes: Vec<String>,
    /// Names for the answers.
    #[serde(default)]
    pub(crate) project: String,
    #[serde(default)]
    pub(crate) organisation: String,
    #[serde(default)]
    pub(crate) org_key: String,
    #[serde(default)]
    pub(crate) account: String,
    /// It is shown in its session; the others wait on the page.
    pub(crate) shown: bool,
}

/// Something the person said that may become a note when it comes again.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Sign {
    pub(crate) text: String,
    pub(crate) project: String,
    pub(crate) chat: String,
    pub(crate) day: String,
}

/// A name of the code that a note has and the code has not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Missing {
    pub(crate) name: String,
    /// What it is called now, as Git knows it.
    pub(crate) now: Option<String>,
}
/// What is gone for a note in one folder: another branch may still have it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Away {
    pub(crate) since: String,
    pub(crate) names: Vec<Missing>,
    /// All that the note is about is gone.
    pub(crate) aside: bool,
}
impl Away {
    /// No agent is told it: what was only renamed is still there.
    pub(crate) fn is_aside(&self) -> bool {
        self.aside && self.names.iter().all(|m| m.now.is_none())
    }
    /// Takes in new names; whether that was news.
    pub(crate) fn learn(&mut self, names: &HashMap<String, String>) -> bool {
        let mut news = false;
        for m in self.names.iter_mut().filter(|m| m.now.is_none()) {
            m.now = names.get(&m.name).cloned();
            news |= m.now.is_some();
        }
        news
    }
}

/// What is kept beside the notes; without it they still hold.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Beside {
    /// The day that the numbers below are of.
    day: String,
    asked: u32,
    /// Short runs of a model today, and the letters they took.
    pub(crate) runs: u32,
    pub(crate) letters: u64,
    next: u64,
    pub(crate) asks: Vec<Ask>,
    /// Notes the person was asked about once.
    was_asked: Vec<String>,
    /// Account and organisation: may it have the notes.
    pub(crate) accounts: BTreeMap<String, bool>,
    pub(crate) signs: Vec<Sign>,
    /// When a note was sent or found last.
    used: BTreeMap<String, String>,
    /// What the code has not any more, by note and folder.
    gone: BTreeMap<String, BTreeMap<String, Away>>,
    /// The day it was tidied last, and what came of it.
    tidied: String,
    pub(crate) joined: u32,
    pub(crate) put_to_sleep: u32,
}

#[derive(Debug)]
struct Kept {
    note: Note,
    words: Vec<u64>,
    stamp: Option<(SystemTime, u64)>,
}

/// For whom notes are chosen.
#[derive(Debug, Clone, Copy)]
pub(crate) struct To<'a> {
    pub(crate) at: &'a Where,
    /// The model runs on this computer.
    pub(crate) local: bool,
    /// Notes that are set aside here.
    pub(crate) without: &'a HashSet<String>,
    /// Files that the session works with.
    pub(crate) files: &'a [Touched],
}
impl To<'_> {
    /// Whether it works with files that a note is for.
    fn works_with(&self, n: &Note) -> bool {
        let like = Globs::new(&n.files);
        self.files.iter().any(|f| f.is_for(n, &like))
    }
}

/// All notes.
#[derive(Debug)]
pub(crate) struct Book {
    dir: PathBuf,
    notes: BTreeMap<String, Kept>,
    looked: Option<Instant>,
    pub(crate) beside: Beside,
    unsaved: bool,
    saved: Instant,
    /// Files that are no notes, by name.
    pub(crate) odd: Vec<String>,
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

impl Book {
    pub(crate) fn open(dir: &Path) -> Self {
        let beside = std::fs::read(dir.join(BESIDE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let mut b = Self {
            dir: dir.to_owned(),
            notes: BTreeMap::new(),
            looked: None,
            beside,
            unsaved: false,
            saved: Instant::now(),
            odd: Vec::new(),
        };
        b.look();
        b
    }

    fn at(&self, id: &str) -> PathBuf {
        self.dir.join("notes").join(format!("{id}.md"))
    }
    fn before(&self, id: &str) -> PathBuf {
        self.dir.join("before").join(format!("{id}.md"))
    }

    /// Takes in what was changed by hand.
    pub(crate) fn look(&mut self) {
        if self.looked.is_some_and(|t| t.elapsed() < LOOK_AGAIN) {
            return;
        }
        self.looked = Some(Instant::now());
        let mut there = BTreeMap::new();
        self.odd.clear();
        for e in std::fs::read_dir(self.dir.join("notes"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "md") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned) else {
                continue;
            };
            let now = stamp(&path);
            if let Some(k) = self.notes.remove(&id).filter(|k| k.stamp == now) {
                there.insert(id, k);
                continue;
            }
            let read = std::fs::read_to_string(&path).ok();
            match read.and_then(|t| Note::read(&path, &t)) {
                Some(note) => {
                    let words = marks(&note.text);
                    there.insert(
                        id,
                        Kept {
                            note,
                            words,
                            stamp: now,
                        },
                    );
                }
                None => self.odd.push(format!("{id}.md")),
            }
        }
        self.notes = there;
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = &Note> {
        self.notes.values().map(|k| &k.note)
    }
    pub(crate) fn get(&self, id: &str) -> Option<&Note> {
        self.notes.get(id).map(|k| &k.note)
    }

    /// A name for a file, from the first words of its text.
    fn name(&self, text: &str) -> String {
        let mut s = String::new();
        for w in whole_words(text)
            .into_iter()
            .filter(|w| w.is_ascii())
            .take(4)
        {
            if s.len() + w.len() > 40 {
                break;
            }
            if !s.is_empty() {
                s.push('-');
            }
            s.extend(w.chars().filter(char::is_ascii_alphanumeric));
        }
        // Names that Windows keeps for devices, whatever the ending.
        let device = |s: &str| {
            matches!(s, "con" | "prn" | "aux" | "nul")
                || (s.len() == 4 && (s.starts_with("com") || s.starts_with("lpt")))
        };
        if s.is_empty() || device(&s) {
            s.insert_str(0, if s.is_empty() { "note" } else { "note-" });
        }
        let free = |id: &str| !self.notes.contains_key(id) && !self.at(id).exists();
        if free(&s) {
            return s;
        }
        (2..)
            .map(|n| format!("{s}-{n}"))
            .find(|id| free(id))
            .unwrap_or(s)
    }

    /// Writes a note; a new one gets a name. What it was before is kept once.
    pub(crate) fn put(&mut self, mut n: Note) -> Io<String> {
        if n.id.is_empty() {
            n.id = self.name(&n.text);
        }
        own_dir(&self.dir)?;
        own_dir(&self.dir.join("notes"))?;
        let text = &n.text;
        n.rests_on.retain(|r| text.contains(&r.name));
        let old = self.notes.get(&n.id);
        // Other words are looked up anew, and what holds anyway is not.
        if n.holds || old.is_some_and(|o| o.note.text != n.text) {
            self.unsaved |= self.beside.gone.remove(&n.id).is_some();
        }
        if let Some(old) = old
            && old.note.text != n.text
        {
            own_dir(&self.dir.join("before"))?;
            put_own(&self.before(&n.id), old.note.whole().as_bytes())?;
        }
        let at = self.at(&n.id);
        put_own(&at, n.whole().as_bytes())?;
        let id = n.id.clone();
        self.notes.insert(
            id.clone(),
            Kept {
                words: marks(&n.text),
                stamp: stamp(&at),
                note: n,
            },
        );
        Ok(id)
    }

    /// Whether there is a version before this one.
    pub(crate) fn has_before(&self, id: &str) -> bool {
        self.before(id).is_file()
    }
    /// Brings the words back that it had before.
    pub(crate) fn back(&mut self, id: &str) -> Io<bool> {
        let at = self.before(id);
        let old = std::fs::read_to_string(&at)
            .ok()
            .and_then(|t| Note::read(&at, &t));
        let (Some(old), Some(now)) = (old, self.get(id).cloned()) else {
            return Ok(false);
        };
        self.put(Note {
            text: old.text,
            kind: old.kind,
            ..now
        })?;
        Ok(true)
    }

    /// Takes a note away for good, with what it was before and what was asked.
    pub(crate) fn forget(&mut self, id: &str) -> Io<Option<Note>> {
        let Some(k) = self.notes.remove(id) else {
            return Ok(None);
        };
        for at in [self.at(id), self.before(id)] {
            match std::fs::remove_file(&at) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        let b = &mut self.beside;
        b.used.remove(id);
        b.gone.remove(id);
        b.was_asked.retain(|x| x != id);
        for a in &mut b.asks {
            a.notes.retain(|x| x != id);
        }
        b.asks
            .retain(|a| a.about == About::Account || !a.notes.is_empty());
        // What led to it is forgotten with it, or it would come again by itself.
        b.signs.retain(|s| alike(&marks(&s.text), &k.words) < NEAR);
        self.keep()?;
        Ok(Some(k.note))
    }

    /// Everything: notes, what they were, and what is kept beside them.
    pub(crate) fn forget_all(&mut self) -> Io<()> {
        for part in ["notes", "before"] {
            match std::fs::remove_dir_all(self.dir.join(part)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        match std::fs::remove_file(self.dir.join(BESIDE)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        self.notes.clear();
        self.odd.clear();
        self.beside = Beside::default();
        self.unsaved = false;
        Ok(())
    }

    pub(crate) fn keep(&mut self) -> Io<()> {
        own_dir(&self.dir)?;
        let all = serde_json::to_vec(&self.beside).map_err(std::io::Error::other)?;
        put_own(&self.dir.join(BESIDE), &all)?;
        self.unsaved = false;
        self.saved = Instant::now();
        Ok(())
    }
    /// What only counts uses is written now and then.
    pub(crate) fn keep_soon(&mut self, now: bool) {
        if self.unsaved
            && (now || self.saved.elapsed().as_secs() > 30)
            && let Err(e) = self.keep()
        {
            tracing::warn!(error = %e.0, "what is kept beside the notes was not written");
        }
    }

    /// Notes were sent or found today. One that slept is awake again.
    pub(crate) fn used(&mut self, ids: &[String]) {
        let day = today();
        for id in ids {
            if self.beside.used.get(id) != Some(&day) {
                self.beside.used.insert(id.clone(), day.clone());
                self.unsaved = true;
            }
        }
    }
    pub(crate) fn last_used(&self, id: &str) -> Option<&str> {
        self.beside.used.get(id).map(String::as_str)
    }

    // ---- the code -----------------------------------------------------------

    /// What is gone for a note in a folder.
    pub(crate) fn away(&self, id: &str, folder: &str) -> Option<&Away> {
        self.beside.gone.get(id)?.get(folder)
    }
    /// Notes that were set aside at the last look where one is.
    pub(crate) fn were_aside(&self, at: &Where) -> Vec<Note> {
        const MOST: usize = 200;
        let folders: Vec<String> = at
            .projects
            .iter()
            .map(|p| p.root.to_string_lossy().into_owned())
            .collect();
        self.beside
            .gone
            .iter()
            .filter(|(_, of)| {
                folders
                    .iter()
                    .any(|f| of.get(f).is_some_and(Away::is_aside))
            })
            .filter_map(|(id, _)| self.get(id))
            .filter(|n| n.state == State::On && at.holds(n))
            .take(MOST)
            .cloned()
            .collect()
    }
    /// In all folders that are still there.
    pub(crate) fn all_away(&self, id: &str) -> Vec<(&str, &Away)> {
        self.beside
            .gone
            .get(id)
            .into_iter()
            .flatten()
            .filter(|(f, _)| Path::new(f).exists())
            .map(|(f, a)| (f.as_str(), a))
            .collect()
    }
    /// Keeps what a look in a folder came to; whether it is news.
    pub(crate) fn set_away(&mut self, id: &str, folder: &str, a: Option<Away>) -> bool {
        if self.away(id, folder) == a.as_ref() {
            return false;
        }
        let of = self.beside.gone.entry(id.to_owned()).or_default();
        match a {
            Some(a) => of.insert(folder.to_owned(), a),
            None => of.remove(folder),
        };
        if of.is_empty() {
            self.beside.gone.remove(id);
        }
        self.unsaved = true;
        true
    }
    /// The person said it again, or that it holds.
    pub(crate) fn not_away(&mut self, id: &str) {
        self.unsaved |= self.beside.gone.remove(id).is_some();
    }
    /// New names that were found in a folder; whether any is news.
    pub(crate) fn learn_names(&mut self, folder: &str, names: &HashMap<String, String>) -> bool {
        let mut news = false;
        for a in self
            .beside
            .gone
            .values_mut()
            .filter_map(|f| f.get_mut(folder))
        {
            news |= a.learn(names);
        }
        self.unsaved |= news;
        news
    }

    /// The note most like a text, among those that `of` lets through.
    pub(crate) fn like(&self, text: &str, of: impl Fn(&Note) -> bool) -> Option<(f64, &Note)> {
        let w = marks(text);
        self.notes
            .values()
            .filter(|k| of(&k.note))
            .map(|k| (alike(&w, &k.words), &k.note))
            .filter(|(a, _)| *a >= NEAR)
            .max_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Notes that have the words of a text, the best first: a rare word says
    /// more than one that many notes have.
    pub(crate) fn find(&self, text: &str, of: impl Fn(&Note) -> bool, most: usize) -> Vec<&Note> {
        let among = self.notes.values().filter(|k| of(&k.note)).collect();
        let mut all = Self::rank(text, among);
        all.truncate(most);
        all.into_iter().map(|(_, k)| &k.note).collect()
    }

    /// With how many of the words each has.
    fn rank<'a>(text: &str, among: Vec<&'a Kept>) -> Vec<(usize, &'a Kept)> {
        let asked = marks(text);
        let mut has: HashMap<u64, u32> = asked.iter().map(|w| (*w, 0)).collect();
        for w in among.iter().flat_map(|k| &k.words) {
            if let Some(n) = has.get_mut(w) {
                *n += 1;
            }
        }
        let all = f64::from(u32::try_from(among.len()).unwrap_or(u32::MAX));
        let weights: HashMap<u64, f64> = has
            .into_iter()
            .filter(|(_, n)| *n > 0)
            .map(|(w, n)| (w, (1.0 + all / (1.0 + f64::from(n))).ln() + 0.2))
            .collect();
        let mut out: Vec<(f64, usize, &Kept)> = among
            .into_iter()
            .filter_map(|k| {
                let (sum, n) = k
                    .words
                    .iter()
                    .filter_map(|w| weights.get(w))
                    .fold((0.0, 0), |(s, n), w| (s + w, n + 1));
                (n > 0).then_some((sum, n, k))
            })
            .collect();
        out.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then_with(|| b.2.note.last.cmp(&a.2.note.last))
        });
        out.into_iter().map(|(_, n, k)| (n, k)).collect()
    }

    // ---- questions ----------------------------------------------------------

    fn day(&mut self) {
        let d = today();
        if self.beside.day != d {
            let b = &mut self.beside;
            (b.day, b.asked, b.runs, b.letters) = (d, 0, 0, 0);
        }
    }

    /// Puts a question, once for each note. Beyond a few a day it waits on the page.
    pub(crate) fn ask(&mut self, mut a: Ask) -> bool {
        self.day();
        let b = &mut self.beside;
        let known = match a.about {
            About::Place => a.notes.iter().any(|n| b.was_asked.contains(n)),
            About::Account => b.asks.iter().any(|x| {
                x.about == About::Account && x.account == a.account && x.org_key == a.org_key
            }),
        };
        if known {
            return false;
        }
        b.next += 1;
        a.id = b.next;
        a.shown = b.asked < MOST_ASKED;
        b.asked += u32::from(a.shown);
        b.was_asked.extend(a.notes.iter().cloned());
        b.asks.push(a);
        true
    }
    pub(crate) fn answered(&mut self, id: u64) -> Option<Ask> {
        let i = self.beside.asks.iter().position(|a| a.id == id)?;
        Some(self.beside.asks.remove(i))
    }

    /// Whether a short run of a model may be made today; it is counted.
    pub(crate) fn run(&mut self, most: u32, letters: usize) -> bool {
        self.day();
        let b = &mut self.beside;
        if b.runs >= most {
            return false;
        }
        b.runs += 1;
        b.letters += letters as u64;
        true
    }
    pub(crate) fn today(&mut self) -> Value {
        self.day();
        let b = &self.beside;
        serde_json::json!({ "asked": b.asked, "runs": b.runs, "letters": b.letters })
    }

    // ---- signs --------------------------------------------------------------

    /// Keeps a sign; true when the same was said before, which is then used up.
    pub(crate) fn sign(&mut self, s: Sign) -> bool {
        let old = days_ago(SIGN_DAYS);
        let w = marks(&s.text);
        let b = &mut self.beside;
        b.signs.retain(|x| x.day >= old);
        let before = b.signs.len();
        b.signs
            .retain(|x| alike(&marks(&x.text), &w) < AGAIN || against(&x.text, &s.text));
        let again = b.signs.len() < before;
        if !again {
            b.signs.push(s);
            let over = b.signs.len().saturating_sub(MOST_SIGNS);
            b.signs.drain(..over);
        }
        again
    }

    // ---- tidying ------------------------------------------------------------

    /// Once a week: two that say the same in one place become one, the newer
    /// words win; what nobody used for long sleeps. The words a note had before
    /// can be brought back.
    pub(crate) fn tidy(&mut self, week: bool) -> Io<bool> {
        if week && self.beside.tidied > days_ago(7) {
            return Ok(false);
        }
        let old = days_ago(SLEEPS);
        let ids: Vec<String> = self.notes.keys().cloned().collect();
        let (mut joined, mut slept) = (0, 0);
        for id in &ids {
            let Some(k) = self.notes.get(id) else {
                continue;
            };
            let n = k.note.clone();
            if n.state != State::On {
                continue;
            }
            // As alike as two that are one; a little in one word may be all that matters.
            let twin = self
                .notes
                .values()
                .filter(|o| {
                    let o = &o.note;
                    o.id > n.id
                        && o.state == State::On
                        && (o.scope, &o.project, &o.organisation, o.local)
                            == (n.scope, &n.project, &n.organisation, n.local)
                        && o.languages == n.languages
                        && o.files == n.files
                })
                .find(|o| alike(&o.words, &k.words) >= 0.9 && !against(&o.note.text, &n.text))
                .map(|o| o.note.clone());
            if let Some(o) = twin {
                let (new, gone) = if (&o.last, o.seen) > (&n.last, n.seen) {
                    (o, n)
                } else {
                    (n, o)
                };
                let whole = Note {
                    seen: new.seen + gone.seen,
                    first: new.first.clone().min(gone.first.clone()),
                    ..new
                };
                // The words of the one that goes stay for a way back.
                own_dir(&self.dir.join("before"))?;
                put_own(&self.before(&whole.id), gone.whole().as_bytes())?;
                self.put(whole)?;
                self.forget(&gone.id)?;
                joined += 1;
                continue;
            }
            let last = self.last_used(id).unwrap_or(&n.last).to_owned();
            if !last.is_empty() && last.max(n.last.clone()) < old {
                self.put(Note {
                    state: State::Asleep,
                    ..n
                })?;
                slept += 1;
            }
        }
        let b = &mut self.beside;
        b.tidied = today();
        (b.joined, b.put_to_sleep) = (joined, slept);
        self.keep()?;
        Ok(joined + slept > 0)
    }

    // ---- what an agent is told ----------------------------------------------

    /// Notes of a place that count.
    fn told(&self, to: &To<'_>, near: bool) -> Vec<&Kept> {
        let (at, local) = (to.at, to.local);
        let mut out: Vec<&Kept> = self
            .notes
            .values()
            .filter(|k| {
                let n = &k.note;
                n.state == State::On
                    && at.holds(n)
                    && at.speaks(n)
                    && (local || !n.local)
                    && !to.without.contains(&n.id)
                    && (n.files.is_empty() || to.works_with(n))
            })
            .filter(|k| !near || k.note.scope != Scope::Everywhere)
            .collect();
        out.sort_by_key(|k| k.note.scope);
        out
    }
    /// Of some, as many as there is room for, without those that a nearer note
    /// about the same thing speaks for.
    fn room<'a>(
        some: impl IntoIterator<Item = &'a Kept>,
        told: &[&Kept],
        letters: usize,
        most: usize,
    ) -> Vec<&'a Note> {
        let mut left = letters;
        let mut out: Vec<&Note> = Vec::new();
        for k in some {
            if out.len() == most {
                break;
            }
            let long = k.note.line().len() + 1;
            let nearer = || {
                told.iter()
                    .take_while(|o| o.note.scope < k.note.scope)
                    .any(|o| alike(&o.words, &k.words) >= NEAR)
            };
            if long > left || nearer() {
                continue;
            }
            left -= long;
            out.push(&k.note);
        }
        out
    }

    /// For the start of a session: those that always count first, with how many
    /// there are in all.
    pub(crate) fn card(&self, to: &To<'_>, letters: usize) -> (Vec<&Note>, usize) {
        let told = self.told(to, false);
        // Those for some files go with the work on them.
        let mut some = told.clone();
        some.retain(|k| k.note.files.is_empty());
        let all = some.len();
        some.sort_by(|a, b| {
            let (a, b) = (&a.note, &b.note);
            (a.kind, a.scope)
                .cmp(&(b.kind, b.scope))
                .then_with(|| b.seen.cmp(&a.seen))
                .then_with(|| b.last.cmp(&a.last))
        });
        (Self::room(some, &told, letters, usize::MAX), all)
    }

    /// Notes that fit a message, each once a session. One word in common is no
    /// reason, unless it is the name of something.
    pub(crate) fn fits(
        &self,
        to: &To<'_>,
        text: &str,
        had: &[String],
        letters: usize,
    ) -> Vec<&Note> {
        let told = self.told(to, false);
        let names = names_in(text);
        let named = |n: &Note| names.iter().any(|x| n.text.contains(x.as_str()));
        let (of_files, among): (Vec<&Kept>, Vec<&Kept>) = told
            .iter()
            .copied()
            .filter(|k| !had.contains(&k.note.id))
            .partition(|k| !k.note.files.is_empty());
        // Those for the files at hand first, whatever the words.
        let some = of_files.into_iter().chain(
            Self::rank(text, among)
                .into_iter()
                .filter(|(n, k)| *n > 1 || named(&k.note))
                .map(|(_, k)| k),
        );
        Self::room(some, &told, letters, 3)
    }
    /// Kinds of files there are notes for that this session has not got.
    pub(crate) fn waits(&self, to: &To<'_>, had: &[String]) -> Vec<String> {
        let (at, local) = (to.at, to.local);
        let mut out: Vec<String> = Vec::new();
        for k in self.notes.values() {
            let n = &k.note;
            if n.files.is_empty()
                || n.state != State::On
                || !at.holds(n)
                || !at.speaks(n)
                || (n.local && !local)
                || to.without.contains(&n.id)
                || had.contains(&n.id)
            {
                continue;
            }
            for f in &n.files {
                if !out.contains(f) {
                    out.push(f.clone());
                }
            }
        }
        out
    }
    /// Whether there is a note that an account of another place should not see.
    pub(crate) fn of_org(&self, at: &Where) -> bool {
        let to = To {
            at,
            local: false,
            without: &HashSet::new(),
            files: &[],
        };
        !self.told(&to, true).is_empty()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use crate::note::{From, Kind};

    fn note(text: &str) -> Note {
        Note {
            text: text.into(),
            project: "github.com/acme/shop".into(),
            from: From::Said,
            seen: 1,
            first: today(),
            last: today(),
            ..Note::default()
        }
    }

    #[test]
    fn notes_are_files_and_changes_by_hand_count() {
        let tmp = tempfile::tempdir().unwrap();
        let mut b = Book::open(tmp.path());
        let id = b.put(note("Use AssertJ, not Hamcrest")).unwrap();
        assert_eq!(id, "assertj-hamcrest");
        let second = b.put(note("AssertJ and Hamcrest")).unwrap();
        assert_eq!(second, "assertj-hamcrest-2");
        let device = b.put(note("Aux")).unwrap();
        assert_eq!(device, "note-aux");
        b.forget(&device).unwrap();
        // Changed by hand, one added, one that is none.
        let at = tmp.path().join("notes");
        let mut n = b.get(&id).unwrap().clone();
        n.text = "Use AssertJ 4".into();
        std::fs::write(at.join("assertj-hamcrest.md"), n.whole()).unwrap();
        std::fs::write(
            at.join("mine.md"),
            "---\nkind: me\nscope: everywhere\n---\nShort.\n",
        )
        .unwrap();
        std::fs::write(at.join("odd.md"), "nothing").unwrap();
        b.looked = None;
        b.look();
        assert_eq!(b.get(&id).unwrap().text, "Use AssertJ 4");
        assert_eq!(b.get("mine").unwrap().scope, Scope::Everywhere);
        assert_eq!(b.odd, ["odd.md"]);
        // Back to the words before, and gone for good.
        b.put(Note {
            text: "Use AssertJ 5".into(),
            ..b.get(&id).unwrap().clone()
        })
        .unwrap();
        assert!(b.back(&id).unwrap());
        assert_eq!(b.get(&id).unwrap().text, "Use AssertJ 4");
        b.forget(&id).unwrap();
        let mut left = Vec::new();
        for d in ["notes", "before"] {
            for e in std::fs::read_dir(tmp.path().join(d)).unwrap() {
                left.push(std::fs::read_to_string(e.unwrap().path()).unwrap());
            }
        }
        assert!(!left.join("\n").contains("AssertJ 4") && !left.join("\n").contains("AssertJ 5"));
        b.forget_all().unwrap();
        assert!(Book::open(tmp.path()).notes.is_empty());
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_reads_them() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let mut b = Book::open(tmp.path());
        b.put(note("Use AssertJ")).unwrap();
        let mode = |p: &str| {
            std::fs::metadata(tmp.path().join(p))
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!((mode("notes"), mode("notes/assertj.md")), (0o700, 0o600));
    }

    #[test]
    fn a_question_comes_once_and_few_a_day() {
        let tmp = tempfile::tempdir().unwrap();
        let mut b = Book::open(tmp.path());
        let ask = |n: &str| Ask {
            id: 0,
            about: About::Place,
            chat: "c".into(),
            notes: vec![n.into()],
            project: String::new(),
            organisation: String::new(),
            org_key: String::new(),
            account: String::new(),
            shown: false,
        };
        assert!(b.ask(ask("a")) && !b.ask(ask("a")));
        let first = b.beside.asks[0].id;
        assert!(b.answered(first).is_some() && !b.ask(ask("a")));
        for n in ["b", "c", "d"] {
            assert!(b.ask(ask(n)));
        }
        let shown: Vec<bool> = b.beside.asks.iter().map(|a| a.shown).collect();
        assert_eq!(shown, [true, true, false]);
        // Another day.
        b.beside.day = "2020-01-01".into();
        assert!(b.ask(ask("e")) && b.beside.asks.last().unwrap().shown);
    }

    #[test]
    fn the_nearer_note_speaks_for_the_wider() {
        let tmp = tempfile::tempdir().unwrap();
        let mut b = Book::open(tmp.path());
        b.put(Note {
            scope: Scope::Everywhere,
            ..note("Use AssertJ in tests, not Hamcrest")
        })
        .unwrap();
        b.put(Note {
            scope: Scope::Everywhere,
            kind: Kind::Me,
            ..note("Keep answers short")
        })
        .unwrap();
        b.put(note("Use Hamcrest in tests, not AssertJ")).unwrap();
        b.put(Note {
            project: "github.com/acme/other".into(),
            ..note("Nothing for here")
        })
        .unwrap();
        b.put(Note {
            state: State::Unsure,
            ..note("Perhaps the port is taken")
        })
        .unwrap();
        b.put(Note {
            local: true,
            ..note("The margin is a matter of the house")
        })
        .unwrap();
        let at = Where {
            projects: vec![crate::place::Project {
                key: "github.com/acme/shop".into(),
                keys: vec!["github.com/acme/shop".into()],
                name: "shop".into(),
                root: "/w/shop".into(),
                org: None,
                whole: true,
                top: "/w/shop".into(),
            }],
            languages: vec!["java".into()],
        };
        let without = HashSet::new();
        let to = |local: bool| To {
            at: &at,
            local,
            without: &without,
            files: &[],
        };
        let texts = |l: bool, most| -> Vec<String> {
            b.card(&to(l), most)
                .0
                .iter()
                .map(|n| n.text.clone())
                .collect()
        };
        assert_eq!(
            texts(false, 1000),
            ["Keep answers short", "Use Hamcrest in tests, not AssertJ"]
        );
        assert_eq!(texts(true, 1000).len(), 3);
        assert_eq!(texts(false, 50), ["Keep answers short"]);
        // With a message: what shares words with it, once.
        let fits = |t: &str, had: &[String]| -> Vec<String> {
            b.fits(&to(false), t, had, 1200)
                .iter()
                .map(|n| n.id.clone())
                .collect()
        };
        assert_eq!(
            fits("write a test with AssertJ", &[]),
            ["hamcrest-test-assertj"]
        );
        assert!(
            fits(
                "write a test with AssertJ",
                &["hamcrest-test-assertj".to_owned()]
            )
            .is_empty()
        );
        assert!(fits("what is this class for?", &[]).is_empty());
    }

    #[test]
    fn tidying_joins_what_says_the_same_and_lets_the_unused_sleep() {
        let tmp = tempfile::tempdir().unwrap();
        let mut b = Book::open(tmp.path());
        let old = days_ago(10);
        b.put(Note {
            last: old.clone(),
            first: old.clone(),
            seen: 2,
            ..note("Use AssertJ, not Hamcrest")
        })
        .unwrap();
        b.put(note("No Hamcrest, use AssertJ!")).unwrap();
        b.put(Note {
            last: days_ago(120),
            ..note("The old port is 8085")
        })
        .unwrap();
        let used = b
            .put(Note {
                last: days_ago(120),
                ..note("The broker needs a warm start")
            })
            .unwrap();
        b.used(&[used]);
        assert!(b.tidy(false).unwrap());
        assert_eq!((b.beside.joined, b.beside.put_to_sleep), (1, 1));
        let one: Vec<&Note> = b.all().filter(|n| n.text.contains("AssertJ")).collect();
        assert_eq!(
            (one.len(), one[0].seen, one[0].first.as_str()),
            (1, 3, old.as_str())
        );
        assert_eq!(one[0].text, "No Hamcrest, use AssertJ!");
        assert!(b.has_before(&one[0].id));
        assert!(
            b.all()
                .any(|n| n.text.contains("8085") && n.state == State::Asleep)
        );
        assert!(
            b.all()
                .any(|n| n.text.contains("warm") && n.state == State::On)
        );
        // Not again in the same week.
        assert!(!b.tidy(true).unwrap());
    }
}

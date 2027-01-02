//! What was used of each connection of one's own, by day (ADR-0148): tokens as
//! the provider tells them. Where it tells none, such as in an answer that was
//! stopped, they are guessed from the size, so that a limit holds.
//!
//! Only numbers are kept, for the days that the window shows.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::peer::lock;
use crate::session::{now, own_dir, put_own};

/// The file beside the sessions.
const FILE: &str = "own-use.json";
const DAYS: usize = 62;
const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 24 * 60 * MINUTE_MS;
/// Bytes of a token, where nobody counted them.
const BYTES: u64 = 4;

/// Tokens of one or more answers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Spent {
    /// What was read, with what the provider had kept from before.
    pub(crate) input: u64,
    /// Of it, what the provider had kept from before; most charge less for it.
    pub(crate) kept: u64,
    pub(crate) output: u64,
    /// Answers.
    pub(crate) asked: u64,
    /// Of them, those that were guessed.
    pub(crate) guessed: u64,
}

impl Spent {
    pub(crate) fn all(&self) -> u64 {
        self.input.saturating_add(self.output)
    }

    pub(crate) fn add(&mut self, o: Self) {
        self.input = self.input.saturating_add(o.input);
        self.kept = self.kept.saturating_add(o.kept);
        self.output = self.output.saturating_add(o.output);
        self.asked = self.asked.saturating_add(o.asked);
        self.guessed = self.guessed.saturating_add(o.guessed);
    }

    /// One answer that the provider did not count.
    pub(crate) fn guess(sent: usize, got: usize) -> Self {
        let tokens = |b: usize| u64::try_from(b).unwrap_or(u64::MAX).div_ceil(BYTES);
        Self {
            input: tokens(sent),
            output: tokens(got),
            asked: 1,
            guessed: 1,
            kept: 0,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// Minutes that the clock of the person is before UTC.
    offset: i32,
    /// By day since 1970, then by connection.
    days: BTreeMap<i64, BTreeMap<String, Spent>>,
}

/// The book of it.
#[derive(Debug, Default)]
pub(crate) struct Uses {
    at: Mutex<Option<PathBuf>>,
    kept: Mutex<Kept>,
}

fn day(offset: i32, at: u64) -> i64 {
    let at = i64::try_from(at).unwrap_or(i64::MAX);
    at.saturating_add(i64::from(offset) * MINUTE_MS)
        .div_euclid(DAY_MS)
}

impl Uses {
    /// Reads what was kept.
    pub(crate) fn begin(&self, dir: PathBuf) {
        let mut at = lock(&self.at);
        if at.is_some() {
            return;
        }
        if let Some(k) = std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
        {
            *lock(&self.kept) = k;
        }
        *at = Some(dir);
    }

    fn save(&self) {
        let Some(dir) = lock(&self.at).clone() else {
            return;
        };
        // Held while it is written: two that write at once would lose one.
        let kept = lock(&self.kept);
        let bytes = serde_json::to_vec(&*kept).unwrap_or_default();
        if let Err(e) = own_dir(&dir).and_then(|()| put_own(&dir.join(FILE), &bytes)) {
            tracing::warn!(error = %e, "what was used of a connection was not kept");
        }
    }

    /// Where the person's day begins, as the window tells it.
    pub(crate) fn clock(&self, offset: i32) {
        lock(&self.kept).offset = offset.clamp(-14 * 60, 14 * 60);
    }

    pub(crate) fn add(&self, connection: &str, spent: Spent) {
        {
            let mut k = lock(&self.kept);
            let today = day(k.offset, now());
            k.days
                .entry(today)
                .or_default()
                .entry(connection.to_owned())
                .or_default()
                .add(spent);
            while k.days.len() > DAYS {
                k.days.pop_first();
            }
        }
        self.save();
    }

    pub(crate) fn today(&self, connection: &str) -> Spent {
        let k = lock(&self.kept);
        let today = day(k.offset, now());
        k.days
            .get(&today)
            .and_then(|d| d.get(connection))
            .copied()
            .unwrap_or_default()
    }

    /// Of all connections today, but for some.
    pub(crate) fn today_but(&self, some: &[String]) -> u64 {
        let k = lock(&self.kept);
        let today = day(k.offset, now());
        let all = k.days.get(&today).into_iter().flatten();
        all.filter(|(id, _)| !some.contains(id))
            .fold(0, |n, (_, s)| n.saturating_add(s.all()))
    }

    /// When the next day of the person begins, in milliseconds since 1970.
    pub(crate) fn tomorrow(&self) -> i64 {
        let offset = lock(&self.kept).offset;
        (day(offset, now()) + 1) * DAY_MS - i64::from(offset) * MINUTE_MS
    }

    /// The last days of a connection, the newest first: `{ago, …}`.
    pub(crate) fn days(&self, connection: &str, most: usize) -> Vec<Value> {
        let k = lock(&self.kept);
        let today = day(k.offset, now());
        k.days
            .iter()
            .rev()
            .filter_map(|(d, all)| {
                let mut v = json!(all.get(connection)?);
                v["ago"] = json!(today - d);
                Some(v)
            })
            .take(most)
            .collect()
    }

    /// What was used today stays: a limit does not begin anew with a connection
    /// that was taken out and added again.
    pub(crate) fn forget(&self, connection: &str) {
        {
            let mut k = lock(&self.kept);
            let today = day(k.offset, now());
            for (_, d) in k.days.iter_mut().filter(|(d, _)| **d != today) {
                d.remove(connection);
            }
        }
        self.save();
    }
}

/// Listens to an answer as it goes by, for what the provider counted and for
/// an error that comes in the middle. Keeps no words.
#[derive(Debug)]
pub(crate) struct Meter {
    /// It comes in pieces; else it is one JSON.
    stream: bool,
    line: Vec<u8>,
    /// The line is too long to be one that counts.
    skip: bool,
    told: Option<Spent>,
    got: usize,
    pub(crate) error: Option<Value>,
}

/// A line of a stream beyond this is not looked at; one that counts is short,
/// but the last of `responses` holds the whole answer.
const LINE: usize = 8 * 1024 * 1024;

impl Meter {
    pub(crate) fn new(stream: bool) -> Self {
        Self {
            stream,
            line: Vec::new(),
            skip: false,
            told: None,
            got: 0,
            error: None,
        }
    }

    pub(crate) fn feed(&mut self, bytes: &[u8]) {
        self.got = self.got.saturating_add(bytes.len());
        if !self.stream {
            if self.line.len() + bytes.len() <= LINE {
                self.line.extend_from_slice(bytes);
            } else {
                self.skip = true;
            }
            return;
        }
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            if self.line.len() + part.len() > LINE {
                self.skip = true;
                self.line.clear();
            }
            if !self.skip {
                self.line.extend_from_slice(part);
            }
            if part.ends_with(b"\n") {
                let line = std::mem::take(&mut self.line);
                if !std::mem::take(&mut self.skip) {
                    self.event(&line);
                }
            }
        }
    }

    fn event(&mut self, line: &[u8]) {
        let Some(data) = line.strip_prefix(b"data:") else {
            return;
        };
        // Most lines are words of the answer; only few are worth reading.
        let has = |w: &[u8]| data.windows(w.len()).any(|x| x == w);
        if has(b"\"usage\"") || has(b"\"error\"") {
            self.read(data);
        }
    }

    fn read(&mut self, data: &[u8]) {
        let Ok(v) = serde_json::from_slice::<Value>(data) else {
            return;
        };
        let inside = if v["response"].is_object() {
            &v["response"]
        } else {
            &v
        };
        if inside["error"].is_object() || inside["error"].is_string() {
            self.error = Some(inside["error"].clone());
        }
        let begin = &v["message"]["usage"];
        let u = if begin.is_object() {
            begin
        } else {
            &inside["usage"]
        };
        if !u.is_object() {
            return;
        }
        let n = |p: &str| u.pointer(p).and_then(Value::as_u64);
        let was = self.told.unwrap_or_default();
        // Anthropic counts what it kept beside what it read.
        let beside = n("/cache_read_input_tokens").unwrap_or(0);
        let made = n("/cache_creation_input_tokens").unwrap_or(0);
        let input = n("/prompt_tokens")
            .or_else(|| n("/input_tokens"))
            .map(|i| i.saturating_add(beside).saturating_add(made));
        let kept = n("/prompt_tokens_details/cached_tokens")
            .or_else(|| n("/input_tokens_details/cached_tokens"))
            .unwrap_or(beside);
        let output = n("/completion_tokens").or_else(|| n("/output_tokens"));
        // Each of them is the whole so far, not what came since.
        self.told = Some(Spent {
            input: input.unwrap_or(0).max(was.input),
            kept: kept.max(was.kept),
            output: output.unwrap_or(0).max(was.output),
            asked: 1,
            guessed: 0,
        });
    }

    /// What it came to. `sent` bytes went out; `whole` when it came to its end.
    pub(crate) fn done(mut self, sent: usize, whole: bool) -> (Spent, Option<Value>) {
        if !self.line.is_empty() && !self.skip {
            let rest = std::mem::take(&mut self.line);
            if self.stream {
                self.event(&rest);
            } else {
                self.read(&rest);
            }
        }
        let guess = Spent::guess(sent, self.got);
        let spent = match self.told {
            Some(t) if t.all() > 0 && whole => t,
            // Stopped in the middle: the beginning may have told the input.
            Some(t) if t.input > 0 => Spent {
                output: t.output.max(guess.output),
                guessed: 1,
                ..t
            },
            _ => guess,
        };
        (spent, self.error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(stream: bool, text: &str, whole: bool) -> Spent {
        let mut m = Meter::new(stream);
        // In pieces that end anywhere.
        for c in text.as_bytes().chunks(7) {
            m.feed(c);
        }
        m.done(4000, whole).0
    }

    #[test]
    fn what_each_maker_counts() {
        let chat = "data: {\"choices\":[{\"delta\":{\"content\":\"the \\\"usage\\\"\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":3,\"prompt_tokens_details\":{\"cached_tokens\":4}}}\n\ndata: [DONE]\n\n";
        let s = of(true, chat, true);
        assert_eq!(
            (s.input, s.kept, s.output, s.asked, s.guessed),
            (10, 4, 3, 1, 0)
        );
        let responses = "event: response.completed\r\ndata: {\"type\":\"response.completed\",\"response\":{\"error\":null,\"usage\":{\"input_tokens\":20,\"output_tokens\":5,\"input_tokens_details\":{\"cached_tokens\":6}}}}\r\n\r\n";
        let s = of(true, responses, true);
        assert_eq!((s.input, s.kept, s.output), (20, 6, 5));
        let claude = "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":7,\"cache_read_input_tokens\":100,\"cache_creation_input_tokens\":3,\"output_tokens\":1}}}\n\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":9}}\n\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":12}}\n\n";
        let s = of(true, claude, true);
        assert_eq!((s.input, s.kept, s.output), (110, 100, 12));
        let one = of(
            false,
            "{\"usage\":{\"prompt_tokens\":1,\"completion_tokens\":2}}",
            true,
        );
        assert_eq!(one.all(), 3);
    }

    #[test]
    fn what_nobody_counted_is_guessed() {
        let s = of(
            true,
            "data: {\"choices\":[{\"delta\":{\"content\":\"abc\"}}]}\n\n",
            true,
        );
        assert_eq!((s.input, s.guessed), (1000, 1));
        assert!(s.output > 0);
        // Stopped after the beginning.
        let s = of(
            true,
            "data: {\"message\":{\"usage\":{\"input_tokens\":70,\"output_tokens\":1}}}\n\n",
            false,
        );
        assert_eq!((s.input, s.guessed), (70, 1));
        assert!(s.output > 1);
    }

    #[test]
    fn an_endless_line_is_not_kept() {
        let mut m = Meter::new(true);
        let much = vec![b'x'; 1024 * 1024];
        for _ in 0..12 {
            m.feed(&much);
        }
        assert!(m.line.len() <= LINE);
        m.feed(b"\ndata: {\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":5}}\n");
        assert_eq!(m.done(1, true).0.all(), 10);
    }

    #[test]
    fn an_error_in_the_middle_is_seen() {
        let mut m = Meter::new(true);
        m.feed(b"data: {\"error\":{\"code\":502,\"message\":\"gone\"},\"choices\":[]}\n");
        assert_eq!(m.done(1, true).1.unwrap()["message"], "gone");
    }

    #[test]
    fn days_are_those_of_the_person() {
        // 2027-01-02T20:00:00Z is the 3rd in India.
        let at = 1_798_920_000_000;
        assert_eq!(day(330, at), day(0, at) + 1);
        assert_eq!(day(-600, 1000), -1);
        let dir = tempfile::tempdir().unwrap();
        let u = Uses::default();
        u.begin(dir.path().join("a"));
        for _ in 0..3 {
            u.add(
                "x",
                Spent {
                    input: 10,
                    output: 1,
                    asked: 1,
                    ..Spent::default()
                },
            );
        }
        assert_eq!((u.today("x").all(), u.today("y").all()), (33, 0));
        let again = Uses::default();
        again.begin(dir.path().join("a"));
        assert_eq!(again.today("x").asked, 3);
        assert_eq!(again.days("x", 5)[0]["ago"], 0);
        assert!(again.tomorrow() > i64::try_from(now()).unwrap());
        for d in 0..100 {
            lock(&again.kept).days.entry(d).or_default();
        }
        again.add("x", Spent::default());
        assert!(lock(&again.kept).days.len() <= DAYS);
        assert_eq!(again.today("x").asked, 3);
        // What was used today is not undone by taking it out.
        let before = day(0, now()) - 1;
        lock(&again.kept)
            .days
            .entry(before)
            .or_default()
            .insert("x".to_owned(), Spent::default());
        again.forget("x");
        assert_eq!((again.today("x").asked, again.days("x", 5).len()), (3, 1));
        assert_eq!(again.today_but(&[]), 33);
        assert_eq!(again.today_but(&["x".to_owned()]), 0);
    }
}

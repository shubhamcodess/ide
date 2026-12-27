//! What was asked in terminals, for the list of what agents did (ADR-0110).
//! Kept beside the sessions, as long as they are, and not at all when they
//! are not: the ledger, which is for ever, only gets that there was a question.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

const FILE: &str = "terminal.json";
const MOST: usize = 500;
const DAY: u64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Asked {
    pub ask: String,
    pub at: u64,
    pub ms: u64,
    pub agent: String,
    /// As the account names it; empty for its usual one.
    pub model: String,
    pub root: String,
    pub say: String,
    /// The last output went along.
    pub output: bool,
    pub command: String,
    pub about: String,
    /// It answered with words, or could not.
    pub says: String,
    pub failed: bool,
    pub stopped: bool,
    /// The line that the person ran in the end.
    pub ran: Option<String>,
}

#[derive(Debug, Default)]
struct Kept {
    /// `None`: only while this program runs.
    dir: Option<PathBuf>,
    list: Vec<Asked>,
}

#[derive(Debug, Default)]
pub(crate) struct Past(Mutex<Kept>);

impl Past {
    /// Reads what was kept; older than `days` goes.
    pub(crate) fn begin(&self, dir: PathBuf, days: u64, now: u64) {
        let mut k = crate::peer::lock(&self.0);
        if k.dir.is_some() {
            return;
        }
        let mut list: Vec<Asked> = std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        list.retain(|a| now.saturating_sub(a.at) < days.saturating_mul(DAY));
        list.append(&mut k.list);
        k.list = list;
        k.dir = Some(dir);
    }

    pub(crate) fn add(&self, a: Asked) {
        self.change(|list| {
            list.push(a);
            let over = list.len().saturating_sub(MOST);
            list.drain(..over);
            true
        });
    }

    /// The person ran it, perhaps changed.
    pub(crate) fn ran(&self, ask: &str, line: &str) -> bool {
        self.change(|list| {
            list.iter_mut()
                .find(|a| a.ask == ask)
                .map(|a| a.ran = Some(line.to_owned()))
                .is_some()
        })
    }

    pub(crate) fn list(&self) -> Vec<Asked> {
        crate::peer::lock(&self.0).list.clone()
    }

    fn change(&self, f: impl FnOnce(&mut Vec<Asked>) -> bool) -> bool {
        let mut k = crate::peer::lock(&self.0);
        let done = f(&mut k.list);
        if done
            && let Some(dir) = &k.dir
            && let Err(e) = save(dir, &k.list)
        {
            tracing::warn!("what was asked in terminals is not kept: {e}");
        }
        done
    }
}

fn save(dir: &std::path::Path, list: &[Asked]) -> std::io::Result<()> {
    use std::io::Write as _;
    std::fs::create_dir_all(dir)?;
    let part = dir.join(format!("{FILE}.part"));
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    open.open(&part)?
        .write_all(&serde_json::to_vec(list).map_err(std::io::Error::other)?)?;
    std::fs::rename(part, dir.join(FILE))
}

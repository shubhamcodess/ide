//! What was sent before. It is no work worth a line in the ledger, and it must
//! be possible to forget it: a file of its own, without secrets.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{Request, Secrets};

const AT_MOST: usize = 200;
/// A longer body is not kept.
const BODY_AT_MOST: usize = 64 * 1024;

/// One request that was sent, and how it went.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sent {
    pub id: String,
    pub at_ms: u64,
    pub request: Request,
    /// Where it went, without the query.
    pub to: String,
    #[serde(default)]
    pub status: Option<u16>,
    #[serde(default)]
    pub ms: u64,
    /// The body was too long to keep.
    #[serde(default)]
    pub short: bool,
}

/// The list, newest first, with the secrets of this session beside it.
#[derive(Debug, Default)]
pub struct Before {
    list: Option<Vec<Sent>>,
    secrets: HashMap<String, Secrets>,
}

fn file(cache: &Path) -> PathBuf {
    cache.join("requests").join("sent.json")
}

fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let new = path.with_extension("new");
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    std::io::Write::write_all(&mut o.open(&new)?, text.as_bytes())?;
    std::fs::rename(&new, path)
}

impl Before {
    /// The list, read once.
    pub fn list(&mut self, cache: Option<&Path>) -> &mut Vec<Sent> {
        self.list.get_or_insert_with(|| {
            cache
                .and_then(|c| std::fs::read_to_string(file(c)).ok())
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default()
        })
    }

    fn keep(&mut self, cache: Option<&Path>) {
        let ids: Vec<String> = self.list(cache).iter().map(|s| s.id.clone()).collect();
        self.secrets.retain(|k, _| ids.contains(k));
        let Some(c) = cache else { return };
        let text = serde_json::to_string(self.list(cache)).unwrap_or_default();
        if let Err(e) = write(&file(c), &text) {
            tracing::warn!("what was sent is not kept: {e}");
        }
    }

    pub fn add(&mut self, cache: Option<&Path>, mut s: Sent, secrets: Secrets) {
        if s.request.body.text.len() > BODY_AT_MOST {
            s.request.body.text.clear();
            s.short = true;
        }
        let list = self.list(cache);
        // The same again takes the place of the one before.
        if list.first().is_some_and(|l| l.request == s.request) {
            list.remove(0);
        }
        self.secrets.insert(s.id.clone(), secrets);
        self.list(cache).insert(0, s);
        self.list(cache).truncate(AT_MOST);
        self.keep(cache);
    }

    /// Forgets one, or all of a place.
    pub fn forget(&mut self, cache: Option<&Path>, id: Option<&str>, place: &str) {
        self.list(cache).retain(|s| match id {
            Some(id) => s.id != id,
            None => s.request.place != place,
        });
        self.keep(cache);
    }

    #[must_use]
    pub fn secrets(&self, id: &str) -> Option<Secrets> {
        self.secrets.get(id).cloned()
    }
}

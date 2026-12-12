//! PID files: what this daemon started, so a later daemon can clean up after
//! a crash (northstar §7.1: "PID files reconciled on start").

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::SupervisorError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PidRecord {
    pub id: String,
    pub kind: String,
    pub pid: u32,
    /// Process group (equals `pid` on Unix; informational on Windows).
    pub pgid: u32,
    /// Pid of the daemon that owns the process.
    pub owner_pid: u32,
    /// Leader start marker for pid-reuse detection (Linux).
    pub start_marker: Option<u64>,
}

#[derive(Debug)]
pub(crate) struct PidRegistry {
    dir: PathBuf,
}

impl PidRegistry {
    pub(crate) fn open(dir: PathBuf) -> Result<Self, SupervisorError> {
        fs::create_dir_all(&dir).map_err(|source| SupervisorError::Io {
            path: dir.clone(),
            source,
        })?;
        Ok(Self { dir })
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    pub(crate) fn write(&self, record: &PidRecord) -> Result<(), SupervisorError> {
        let path = self.path(&record.id);
        let tmp = self.dir.join(format!(".{}.tmp", record.id));
        let body = serde_json::to_vec(record).map_err(|e| SupervisorError::Io {
            path: path.clone(),
            source: std::io::Error::other(e),
        })?;
        fs::write(&tmp, body)
            .and_then(|()| fs::rename(&tmp, &path))
            .map_err(|source| SupervisorError::Io { path, source })
    }

    pub(crate) fn remove(&self, id: &str) {
        let path = self.path(id);
        if let Err(e) = fs::remove_file(&path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(path = %path.display(), error = %e, "could not remove pid file");
        }
    }

    pub(crate) fn list(&self) -> Vec<PidRecord> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
            .filter_map(|p| read_record(&p))
            .collect()
    }
}

fn read_record(path: &Path) -> Option<PidRecord> {
    let raw = fs::read(path).ok()?;
    match serde_json::from_slice(&raw) {
        Ok(r) => Some(r),
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "ignoring unreadable pid file");
            let _ = fs::remove_file(path);
            None
        }
    }
}

//! Derived state (northstar §6.1): SQLite projections of the ledger.
//!
//! * `state.db` is **derived**. It can be deleted at any time and is rebuilt
//!   from the newest intact ledger snapshot plus the events after it, or
//!   from the whole ledger (§6.4, exit criterion of Phase 0).
//! * Every projector owns a namespace. Its tables must be named
//!   `<namespace>_*` and are created by its own ordered migrations (rule M5).
//!   The store checks this after every migration.
//! * A projector bumps [`Projector::version`] when its projection logic
//!   changes; the store then discards `state.db` and replays (rule C5: data
//!   is migrated forward, derived data is simply re-derived).

mod core_projection;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use core_ledger::{Ledger, LedgerError, LedgerEvent};
pub use core_projection::CoreProjector;
pub use rusqlite;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::json;

/// File name of the payload inside ledger snapshots.
pub const SNAPSHOT_PAYLOAD: &str = "state.db";
const APPLY_BATCH: usize = 1_000;

/// Errors raised by the state store.
#[derive(Debug, thiserror::Error)]
pub enum StateError {
    /// SQLite failure.
    #[error("state database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// Ledger failure while replaying.
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    /// File-system failure.
    #[error("state I/O error at {path}: {source}")]
    Io {
        /// Path involved.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// A projector broke the namespace rule or registered twice.
    #[error("projector `{namespace}`: {reason}")]
    Projector {
        /// Offending namespace.
        namespace: String,
        /// What went wrong.
        reason: String,
    },
    /// A projector failed to apply an event.
    #[error("projector `{namespace}` failed on event {seq}: {reason}")]
    Apply {
        /// Projector namespace.
        namespace: String,
        /// Event seq.
        seq: u64,
        /// Reason.
        reason: String,
    },
}

/// A projection of ledger events into namespaced tables.
pub trait Projector: Send + Sync {
    /// Namespace (lower-case `[a-z0-9_]`); all tables are `<namespace>_*`.
    fn namespace(&self) -> &str;
    /// Projection logic version. Changing it triggers a full rebuild.
    fn version(&self) -> u32;
    /// Ordered SQL migrations. Never edit a released entry; append new ones.
    fn migrations(&self) -> &[&str];
    /// Applies one event. Must be deterministic and only touch own tables.
    ///
    /// # Errors
    /// Any error aborts the batch; nothing from it is committed.
    fn apply(&self, tx: &Transaction<'_>, event: &LedgerEvent) -> Result<(), StateError>;
}

/// How the store reached a state consistent with the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebuildSource {
    /// The existing `state.db` was valid and caught up incrementally.
    Existing,
    /// Restored from the ledger snapshot taken at this seq.
    Snapshot(u64),
    /// Rebuilt by replaying the whole ledger.
    FullReplay,
}

/// Outcome of [`StateStore::open_synced`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncReport {
    /// Starting point used.
    pub source: RebuildSource,
    /// Events applied during this open.
    pub replayed: u64,
    /// Cursor after the sync (equals the ledger head).
    pub cursor: u64,
}

/// The open state database.
pub struct StateStore {
    conn: Connection,
    path: PathBuf,
    projectors: Vec<Box<dyn Projector>>,
}

impl std::fmt::Debug for StateStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StateStore")
            .field("path", &self.path)
            .field("projectors", &self.projector_versions())
            .finish_non_exhaustive()
    }
}

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> StateError + '_ {
    move |source| StateError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Removes a database file and its WAL side files.
fn remove_db_files(path: &Path) -> Result<(), StateError> {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut p = path.as_os_str().to_owned();
        p.push(suffix);
        let p = PathBuf::from(p);
        match fs::remove_file(&p) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_err(&p)(e)),
        }
    }
    Ok(())
}

impl StateStore {
    /// Opens `path` and brings it in line with `ledger`, choosing the
    /// cheapest correct route: existing db → snapshot → full replay.
    ///
    /// # Errors
    /// SQLite, ledger or projector failures.
    pub fn open_synced(
        path: impl Into<PathBuf>,
        ledger: &Ledger,
        projectors: Vec<Box<dyn Projector>>,
    ) -> Result<(Self, SyncReport), StateError> {
        let path = path.into();
        check_unique(&projectors)?;
        let wanted = versions_of(&projectors);

        let mut source = RebuildSource::FullReplay;
        if path.exists() {
            match Self::try_existing(&path, ledger, &wanted) {
                Ok(true) => source = RebuildSource::Existing,
                Ok(false) => {
                    tracing::info!(
                        "state.db is stale or from other projector versions; rebuilding"
                    );
                    remove_db_files(&path)?;
                }
                Err(e) => {
                    tracing::warn!(error = %e, "state.db unreadable; rebuilding from ledger");
                    remove_db_files(&path)?;
                }
            }
        }
        if source == RebuildSource::FullReplay
            && let Some(snap) = ledger.latest_snapshot()?
        {
            if snap.manifest.meta.get("projectors") == Some(&json!(wanted)) {
                fs::copy(snap.payload_path(), &path).map_err(io_err(&path))?;
                source = RebuildSource::Snapshot(snap.manifest.seq);
            } else {
                tracing::info!(
                    seq = snap.manifest.seq,
                    "snapshot built by other projector versions; ignoring"
                );
            }
        }

        let mut store = Self::open_raw(&path, projectors)?;
        let start = store.cursor()?;
        let replayed = store.catch_up(ledger)?;
        let cursor = store.cursor()?;
        tracing::info!(?source, start, replayed, cursor, "state synced with ledger");
        Ok((
            store,
            SyncReport {
                source,
                replayed,
                cursor,
            },
        ))
    }

    /// Returns `Ok(true)` if the existing db can be caught up incrementally.
    fn try_existing(
        path: &Path,
        ledger: &Ledger,
        wanted: &BTreeMap<String, u32>,
    ) -> Result<bool, StateError> {
        let conn = Connection::open(path)?;
        let has_meta: bool = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='_state_meta'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n > 0)?;
        if !has_meta {
            return Ok(false);
        }
        let versions: Option<String> = conn
            .query_row(
                "SELECT value FROM _state_meta WHERE key='projectors'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let cursor: Option<String> = conn
            .query_row(
                "SELECT value FROM _state_meta WHERE key='cursor'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let versions_ok = versions
            .as_deref()
            .and_then(|v| serde_json::from_str::<BTreeMap<String, u32>>(v).ok())
            == Some(wanted.clone());
        let cursor_ok = cursor
            .and_then(|c| c.parse::<u64>().ok())
            .is_some_and(|c| c <= ledger.head());
        let integrity: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        Ok(versions_ok && cursor_ok && integrity == "ok")
    }

    fn open_raw(path: &Path, projectors: Vec<Box<dyn Projector>>) -> Result<Self, StateError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io_err(parent))?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS _state_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS _state_migrations (
                namespace TEXT NOT NULL, version INTEGER NOT NULL, applied_at TEXT NOT NULL DEFAULT (datetime('now')),
                PRIMARY KEY (namespace, version));
             INSERT OR IGNORE INTO _state_meta (key, value) VALUES ('cursor', '0');",
        )?;
        let mut store = Self {
            conn,
            path: path.to_path_buf(),
            projectors,
        };
        store.migrate()?;
        let versions = serde_json::to_string(&store.projector_versions()).map_err(|e| {
            StateError::Projector {
                namespace: "_state".to_owned(),
                reason: e.to_string(),
            }
        })?;
        store.conn.execute(
            "INSERT INTO _state_meta (key, value) VALUES ('projectors', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![versions],
        )?;
        Ok(store)
    }

    fn migrate(&mut self) -> Result<(), StateError> {
        for projector in &self.projectors {
            let ns = projector.namespace().to_owned();
            let done: i64 = self.conn.query_row(
                "SELECT coalesce(max(version), 0) FROM _state_migrations WHERE namespace = ?1",
                params![ns],
                |r| r.get(0),
            )?;
            for (idx, sql) in projector.migrations().iter().enumerate() {
                let version = i64::try_from(idx + 1).unwrap_or(i64::MAX);
                if version <= done {
                    continue;
                }
                let tx = self.conn.transaction()?;
                let before = table_names(&tx)?;
                tx.execute_batch(sql)?;
                for table in table_names(&tx)?.difference(&before) {
                    if !table.starts_with(&format!("{ns}_")) {
                        return Err(StateError::Projector {
                            namespace: ns,
                            reason: format!(
                                "migration {version} created table `{table}` outside its namespace"
                            ),
                        });
                    }
                }
                tx.execute(
                    "INSERT INTO _state_migrations (namespace, version) VALUES (?1, ?2)",
                    params![ns, version],
                )?;
                tx.commit()?;
                tracing::debug!(namespace = %ns, version, "state migration applied");
            }
        }
        Ok(())
    }

    /// Seq of the last applied ledger event.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn cursor(&self) -> Result<u64, StateError> {
        let raw: String = self.conn.query_row(
            "SELECT value FROM _state_meta WHERE key='cursor'",
            [],
            |r| r.get(0),
        )?;
        Ok(raw.parse().unwrap_or(0))
    }

    /// Applies every ledger event after the cursor. Returns how many.
    ///
    /// # Errors
    /// Ledger or projector errors; the batch in progress is rolled back.
    pub fn catch_up(&mut self, ledger: &Ledger) -> Result<u64, StateError> {
        let from = self.cursor()? + 1;
        let mut batch = Vec::with_capacity(APPLY_BATCH);
        let mut applied = 0;
        for event in ledger.replay_from(from) {
            batch.push(event?);
            if batch.len() == APPLY_BATCH {
                applied += self.apply(&batch)?;
                batch.clear();
            }
        }
        applied += self.apply(&batch)?;
        Ok(applied)
    }

    /// Applies events in one transaction. Events at or below the cursor are
    /// skipped, so re-delivery is harmless; a gap is an error.
    ///
    /// # Errors
    /// Projector failures or a sequence gap; nothing is committed then.
    pub fn apply(&mut self, events: &[LedgerEvent]) -> Result<u64, StateError> {
        if events.is_empty() {
            return Ok(0);
        }
        let mut cursor = self.cursor()?;
        let tx = self.conn.transaction()?;
        let mut applied = 0;
        for event in events {
            if event.seq <= cursor {
                continue;
            }
            if event.seq != cursor + 1 {
                return Err(StateError::Ledger(LedgerError::SeqGap {
                    expected: cursor + 1,
                    found: event.seq,
                }));
            }
            for projector in &self.projectors {
                projector.apply(&tx, event).map_err(|e| StateError::Apply {
                    namespace: projector.namespace().to_owned(),
                    seq: event.seq,
                    reason: e.to_string(),
                })?;
            }
            cursor = event.seq;
            applied += 1;
        }
        tx.execute(
            "UPDATE _state_meta SET value = ?1 WHERE key = 'cursor'",
            params![cursor.to_string()],
        )?;
        tx.commit()?;
        Ok(applied)
    }

    /// Writes a consistent copy of the database to `dest` (`VACUUM INTO`).
    ///
    /// # Errors
    /// SQLite errors.
    pub fn backup_to(&self, dest: &Path) -> Result<(), StateError> {
        let dest_str = dest.to_string_lossy().into_owned();
        self.conn.execute("VACUUM INTO ?1", params![dest_str])?;
        Ok(())
    }

    /// Takes a ledger snapshot of the current state.
    ///
    /// # Errors
    /// SQLite or ledger errors.
    pub fn snapshot(&self, ledger: &Ledger) -> Result<u64, StateError> {
        let seq = self.cursor()?;
        let meta = json!({ "projectors": self.projector_versions() });
        ledger.write_snapshot(seq, SNAPSHOT_PAYLOAD, meta, |p| self.backup_to(p))?;
        Ok(seq)
    }

    /// Read access for queries.
    #[must_use]
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Path of the database file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn projector_versions(&self) -> BTreeMap<String, u32> {
        versions_of(&self.projectors)
    }
}

fn versions_of(projectors: &[Box<dyn Projector>]) -> BTreeMap<String, u32> {
    projectors
        .iter()
        .map(|p| (p.namespace().to_owned(), p.version()))
        .collect()
}

fn check_unique(projectors: &[Box<dyn Projector>]) -> Result<(), StateError> {
    let mut seen = std::collections::BTreeSet::new();
    for p in projectors {
        let ns = p.namespace();
        let valid = !ns.is_empty()
            && ns
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !valid || ns.starts_with('_') {
            return Err(StateError::Projector {
                namespace: ns.to_owned(),
                reason: "invalid namespace".to_owned(),
            });
        }
        if !seen.insert(ns.to_owned()) {
            return Err(StateError::Projector {
                namespace: ns.to_owned(),
                reason: "registered twice".to_owned(),
            });
        }
    }
    Ok(())
}

fn table_names(conn: &Connection) -> Result<std::collections::BTreeSet<String>, StateError> {
    let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let names = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<_, _>>()?;
    Ok(names)
}

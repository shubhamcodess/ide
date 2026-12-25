//! The versions, in one database of their own: a row for each version, and
//! the content in pieces that are kept once, compressed (ADR-0086).

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::chunk::pieces;

pub(crate) type S<T> = Result<T, String>;

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// zstd: source code becomes a fifth of it, in well under a millisecond.
const LEVEL: i32 = 3;
/// How often a file may have changed its name and still be followed.
const NAMES: usize = 20;

fn e(e: rusqlite::Error) -> String {
    format!("local history: {e}")
}

/// What was seen of a file.
#[derive(Debug, Clone, Default)]
pub(crate) struct Seen {
    pub(crate) path: String,
    /// `None`: the file is gone.
    pub(crate) text: Option<Vec<u8>>,
    pub(crate) cause: String,
    /// Changes that belong together.
    pub(crate) action: Option<String>,
    /// What it was, in words: "Rename order".
    pub(crate) what: Option<String>,
}

/// A version as it is listed.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Version {
    pub(crate) id: i64,
    pub(crate) path: String,
    /// Milliseconds since 1970.
    pub(crate) at: i64,
    pub(crate) cause: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) action: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) what: Option<String>,
    /// The file was gone from then on.
    pub(crate) gone: bool,
    pub(crate) size: i64,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Label {
    pub(crate) id: i64,
    pub(crate) path: String,
    pub(crate) at: i64,
    pub(crate) name: String,
}

/// What would bring a file to another state.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Back {
    pub(crate) path: String,
    /// The version it had; none: it was not there.
    pub(crate) id: Option<i64>,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct Stats {
    pub(crate) bytes: i64,
    pub(crate) versions: i64,
    pub(crate) files: i64,
    pub(crate) oldest: Option<i64>,
}

/// How long and how much.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Keep {
    /// Days in which everything is kept.
    pub(crate) days: i64,
    pub(crate) bytes: i64,
}

#[derive(Debug)]
pub(crate) struct Store {
    db: Connection,
}

const COLUMNS: &str = "v.id, p.path, v.at, v.cause, v.action, v.what, v.content IS NULL, \
                       coalesce(c.size, 0)";
const FROM: &str = "FROM lh_versions v JOIN lh_paths p ON p.id = v.path \
                    LEFT JOIN lh_contents c ON c.id = v.content";

fn version(r: &Row<'_>) -> rusqlite::Result<Version> {
    Ok(Version {
        id: r.get(0)?,
        path: r.get(1)?,
        at: r.get(2)?,
        cause: r.get(3)?,
        action: r.get(4)?,
        what: r.get(5)?,
        gone: r.get(6)?,
        size: r.get(7)?,
    })
}

/// First text after all that start with `folder/`.
fn under(folder: &str) -> (String, String) {
    (format!("{folder}/"), format!("{folder}0"))
}

impl Store {
    pub(crate) fn open(file: &Path) -> S<Self> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|x| format!("{}: {x}", dir.display()))?;
        }
        let db = Connection::open(file).map_err(e)?;
        db.execute_batch(
            "PRAGMA auto_vacuum = INCREMENTAL;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA cache_size = -2000;
             CREATE TABLE IF NOT EXISTS lh_paths (id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE);
             CREATE TABLE IF NOT EXISTS lh_contents (id INTEGER PRIMARY KEY, hash BLOB NOT NULL UNIQUE,
                size INTEGER NOT NULL, pieces BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS lh_chunks (id INTEGER PRIMARY KEY, hash BLOB NOT NULL UNIQUE,
                uses INTEGER NOT NULL, size INTEGER NOT NULL, data BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS lh_versions (id INTEGER PRIMARY KEY, path INTEGER NOT NULL
                REFERENCES lh_paths(id), at INTEGER NOT NULL, cause TEXT NOT NULL, action TEXT, what TEXT,
                content INTEGER REFERENCES lh_contents(id));
             CREATE INDEX IF NOT EXISTS lh_versions_path ON lh_versions (path, at, id);
             CREATE INDEX IF NOT EXISTS lh_versions_at ON lh_versions (at);
             CREATE INDEX IF NOT EXISTS lh_versions_content ON lh_versions (content);
             CREATE INDEX IF NOT EXISTS lh_versions_action ON lh_versions (action) WHERE action IS NOT NULL;
             CREATE TABLE IF NOT EXISTS lh_moves (id INTEGER PRIMARY KEY, src TEXT NOT NULL,
                dst TEXT NOT NULL, at INTEGER NOT NULL, action TEXT);
             CREATE TABLE IF NOT EXISTS lh_labels (id INTEGER PRIMARY KEY, path TEXT NOT NULL,
                at INTEGER NOT NULL, name TEXT NOT NULL);",
        )
        .map_err(e)?;
        Ok(Self { db })
    }

    /// Runs all of it, or nothing.
    fn whole<T>(&mut self, f: impl FnOnce(&mut Self) -> S<T>) -> S<T> {
        self.db.execute_batch("BEGIN IMMEDIATE").map_err(e)?;
        let done = f(self);
        let end = if done.is_ok() { "COMMIT" } else { "ROLLBACK" };
        self.db.execute_batch(end).map_err(e)?;
        done
    }

    fn path_id(&self, path: &str) -> S<i64> {
        self.db
            .prepare_cached("INSERT OR IGNORE INTO lh_paths (path) VALUES (?1)")
            .and_then(|mut s| s.execute([path]))
            .map_err(e)?;
        self.db
            .prepare_cached("SELECT id FROM lh_paths WHERE path = ?1")
            .and_then(|mut s| s.query_row([path], |r| r.get(0)))
            .map_err(e)
    }

    /// Keeps content once; its id.
    fn content(&self, bytes: &[u8]) -> S<i64> {
        let hash = Sha256::digest(bytes);
        let known: Option<i64> = self
            .db
            .prepare_cached("SELECT id FROM lh_contents WHERE hash = ?1")
            .and_then(|mut s| s.query_row([hash.as_slice()], |r| r.get(0)).optional())
            .map_err(e)?;
        if let Some(id) = known {
            return Ok(id);
        }
        let mut list = Vec::new();
        for piece in pieces(bytes) {
            let key = Sha256::digest(piece);
            let used = self
                .db
                .prepare_cached("UPDATE lh_chunks SET uses = uses + 1 WHERE hash = ?1")
                .and_then(|mut s| s.execute([key.as_slice()]))
                .map_err(e)?;
            if used == 0 {
                let data = zstd::bulk::compress(piece, LEVEL).map_err(|x| x.to_string())?;
                self.db
                    .prepare_cached(
                        "INSERT INTO lh_chunks (hash, uses, size, data) VALUES (?1, 1, ?2, ?3)",
                    )
                    .and_then(|mut s| s.execute(params![key.as_slice(), piece.len(), data]))
                    .map_err(e)?;
            }
            list.extend_from_slice(&key);
        }
        self.db
            .prepare_cached("INSERT INTO lh_contents (hash, size, pieces) VALUES (?1, ?2, ?3)")
            .and_then(|mut s| s.execute(params![hash.as_slice(), bytes.len(), list]))
            .map_err(e)?;
        Ok(self.db.last_insert_rowid())
    }

    /// The bytes of a version, checked against what they were.
    pub(crate) fn bytes(&self, id: i64) -> S<Option<Vec<u8>>> {
        let row: Option<Option<(Vec<u8>, Vec<u8>)>> = self
            .db
            .query_row(
                "SELECT c.hash, c.pieces FROM lh_versions v LEFT JOIN lh_contents c ON c.id = v.content
                 WHERE v.id = ?1",
                [id],
                |r| {
                    Ok(match (r.get::<_, Option<Vec<u8>>>(0)?, r.get(1)?) {
                        (Some(h), Some(p)) => Some((h, p)),
                        _ => None,
                    })
                },
            )
            .optional()
            .map_err(e)?;
        let Some((hash, list)) = row.ok_or("this version is no longer kept")? else {
            return Ok(None);
        };
        let mut out = Vec::new();
        for key in list.chunks(32) {
            let (size, data): (usize, Vec<u8>) = self
                .db
                .prepare_cached("SELECT size, data FROM lh_chunks WHERE hash = ?1")
                .and_then(|mut s| s.query_row([key], |r| Ok((r.get(0)?, r.get(1)?))))
                .map_err(e)?;
            out.extend(zstd::bulk::decompress(&data, size).map_err(|x| x.to_string())?);
        }
        if Sha256::digest(&out).as_slice() != hash {
            return Err("this version is damaged on disk".to_owned());
        }
        Ok(Some(out))
    }

    fn insert(&self, seen: &Seen, at: i64) -> S<()> {
        let path = self.path_id(&seen.path)?;
        let content = seen.text.as_deref().map(|t| self.content(t)).transpose()?;
        self.db
            .prepare_cached(
                "INSERT INTO lh_versions (path, at, cause, action, what, content)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )
            .and_then(|mut s| {
                s.execute(params![
                    path,
                    at,
                    seen.cause,
                    seen.action,
                    seen.what,
                    content
                ])
            })
            .map_err(e)?;
        Ok(())
    }

    /// Keeps what was seen, where it says something new.
    pub(crate) fn keep(&mut self, seen: &[Seen], at: i64) -> S<usize> {
        self.whole(|s| {
            let mut kept = 0;
            for one in seen {
                kept += usize::from(s.keep_one(one, at)?);
            }
            Ok(kept)
        })
    }

    fn keep_one(&self, seen: &Seen, at: i64) -> S<bool> {
        let hash = seen.text.as_ref().map(|t| Sha256::digest(t).to_vec());
        type Last = (i64, String, Option<Vec<u8>>);
        let last: Vec<Last> = self
            .db
            .prepare_cached(
                "SELECT v.id, v.cause, c.hash FROM lh_versions v JOIN lh_paths p ON p.id = v.path
                 LEFT JOIN lh_contents c ON c.id = v.content
                 WHERE p.path = ?1 ORDER BY v.at DESC, v.id DESC LIMIT 2",
            )
            .and_then(|mut s| {
                s.query_map([&seen.path], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                    .collect()
            })
            .map_err(e)?;
        let Some((id, cause, content)) = last.first() else {
            // Nothing is known of a file that is gone.
            return match hash {
                Some(_) => self.insert(seen, at).map(|()| true),
                None => Ok(false),
            };
        };
        let on_disk = seen.cause == "opened" || seen.cause == "before";
        if *content == hash {
            // Text that was kept before it was saved is saved now.
            if cause == "unsaved" && seen.cause != "unsaved" && !on_disk {
                self.db
                    .execute(
                        "UPDATE lh_versions SET cause = ?2, action = ?3, what = ?4 WHERE id = ?1",
                        params![id, seen.cause, seen.action, seen.what],
                    )
                    .map_err(e)?;
            }
            return Ok(false);
        }
        // On disk is still what was there before the unsaved text.
        if on_disk && cause == "unsaved" && last.get(1).is_some_and(|(_, _, c)| *c == hash) {
            return Ok(false);
        }
        if on_disk {
            // Changed by someone while nobody looked.
            let outside = Seen {
                cause: "outside".to_owned(),
                ..seen.clone()
            };
            return self.insert(&outside, at).map(|()| true);
        }
        self.insert(seen, at).map(|()| true)
    }

    /// A file or folder has another name: its versions are found by the new one.
    pub(crate) fn moved(&mut self, from: &str, to: &str, about: &Seen, at: i64) -> S<()> {
        self.whole(|s| {
            let (a, b) = under(from);
            // What each known file under it says now.
            let known: Vec<(String, Option<i64>)> =
                s.db.prepare(
                    "SELECT p.path, (SELECT v.content FROM lh_versions v WHERE v.path = p.id
                        AND v.cause <> 'unsaved' ORDER BY v.at DESC, v.id DESC LIMIT 1)
                     FROM lh_paths p WHERE p.path = ?1 OR (p.path >= ?2 AND p.path < ?3)",
                )
                .and_then(|mut q| {
                    q.query_map([from, &a, &b], |r| Ok((r.get(0)?, r.get(1)?)))?
                        .collect()
                })
                .map_err(e)?;
            for (path, content) in known {
                let Some(content) = content else { continue };
                let now = format!("{to}{}", path.get(from.len()..).unwrap_or_default());
                for (path, content) in [(path, None), (now, Some(content))] {
                    let id = s.path_id(&path)?;
                    s.db.prepare_cached(
                        "INSERT INTO lh_versions (path, at, cause, action, what, content)
                         VALUES (?1, ?2, 'moved', ?3, ?4, ?5)",
                    )
                    .and_then(|mut q| q.execute(params![id, at, about.action, about.what, content]))
                    .map_err(e)?;
                }
            }
            s.db.execute(
                "INSERT INTO lh_moves (src, dst, at, action) VALUES (?1, ?2, ?3, ?4)",
                params![from, to, at, about.action],
            )
            .map_err(e)?;
            Ok(())
        })
    }

    /// All that is kept under a folder and not seen on disk any more is gone.
    pub(crate) fn gone_under(&mut self, folder: &str, about: &Seen, at: i64) -> S<()> {
        let (a, b) = under(folder);
        let known: Vec<String> = self
            .db
            .prepare("SELECT path FROM lh_paths WHERE path = ?1 OR (path >= ?2 AND path < ?3)")
            .and_then(|mut q| q.query_map([folder, &a, &b], |r| r.get(0))?.collect())
            .map_err(e)?;
        let seen: Vec<Seen> = known
            .into_iter()
            .map(|path| Seen {
                path,
                text: None,
                ..about.clone()
            })
            .collect();
        self.keep(&seen, at).map(|_| ())
    }

    /// The names a file had, newest first, with the time each held.
    fn names(&self, path: &str) -> S<Vec<(String, i64, i64)>> {
        let mut out = Vec::new();
        let (mut path, mut until) = (path.to_owned(), i64::MAX);
        for _ in 0..NAMES {
            let came: Option<(String, String, i64)> = self
                .db
                .prepare_cached(
                    "SELECT src, dst, at FROM lh_moves WHERE at < ?2
                     AND (dst = ?1 OR substr(?1, 1, length(dst) + 1) = dst || '/')
                     ORDER BY at DESC, id DESC LIMIT 1",
                )
                .and_then(|mut s| {
                    s.query_row(params![path, until], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })
                    .optional()
                })
                .map_err(e)?;
            let Some((src, dst, at)) = came else { break };
            let before = format!("{src}{}", path.get(dst.len()..).unwrap_or_default());
            out.push((std::mem::replace(&mut path, before), at, until));
            until = at;
        }
        out.push((path, i64::MIN, until));
        Ok(out)
    }

    /// The versions of a file, newest first, under all the names it had.
    pub(crate) fn of_file(&self, path: &str, before: i64, limit: usize) -> S<Vec<Version>> {
        let mut out: Vec<Version> = Vec::new();
        for (path, from, until) in self.names(path)? {
            let left = limit.saturating_sub(out.len());
            if left == 0 {
                break;
            }
            let sql = format!(
                "SELECT {COLUMNS} {FROM} WHERE p.path = ?1 AND v.at >= ?2 AND v.at < ?3
                 AND v.at < ?4 AND NOT (v.cause = 'moved' AND v.content IS NULL)
                 ORDER BY v.at DESC, v.id DESC LIMIT ?5"
            );
            let rows: Vec<Version> = self
                .db
                .prepare_cached(&sql)
                .and_then(|mut s| {
                    s.query_map(params![path, from, until, before, left], version)?
                        .collect()
                })
                .map_err(e)?;
            out.extend(rows);
        }
        Ok(out)
    }

    /// The version a file had before this one, under the name it had then.
    pub(crate) fn previous(&self, id: i64) -> S<Option<Version>> {
        let (path, at): (String, i64) = self
            .db
            .query_row(
                "SELECT p.path, v.at FROM lh_versions v JOIN lh_paths p ON p.id = v.path WHERE v.id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(e)?;
        let list = self.of_file(&path, at.saturating_add(1), 50)?;
        Ok(list.into_iter().skip_while(|v| v.id != id).nth(1))
    }

    /// What changed under a folder, newest first.
    pub(crate) fn of_folder(&self, folder: &str, before: i64, limit: usize) -> S<Vec<Version>> {
        let (a, b) = under(folder);
        let sql = format!(
            "SELECT {COLUMNS} {FROM} WHERE v.at < ?3 AND v.cause NOT IN ('opened', 'before')
             AND NOT (v.cause = 'moved' AND v.content IS NULL)
             AND p.path >= ?1 AND p.path < ?2 ORDER BY v.at DESC, v.id DESC LIMIT ?4"
        );
        self.db
            .prepare_cached(&sql)
            .and_then(|mut s| {
                s.query_map(params![a, b, before, limit], version)?
                    .collect()
            })
            .map_err(e)
    }

    /// Files that were under a folder and are gone, each with its last version.
    pub(crate) fn deleted(&self, folder: &str) -> S<Vec<Version>> {
        let (a, b) = under(folder);
        let sql = format!(
            "WITH last AS (SELECT p.id AS path, (SELECT v.id FROM lh_versions v WHERE v.path = p.id
                ORDER BY v.at DESC, v.id DESC LIMIT 1) AS id
                FROM lh_paths p WHERE p.path >= ?1 AND p.path < ?2)
             SELECT {COLUMNS} {FROM} WHERE v.id IN (
                SELECT (SELECT w.id FROM lh_versions w WHERE w.path = g.path AND w.content IS NOT NULL
                    ORDER BY w.at DESC, w.id DESC LIMIT 1)
                FROM last l JOIN lh_versions g ON g.id = l.id
                WHERE g.content IS NULL AND g.cause <> 'moved')
             ORDER BY v.at DESC LIMIT 1000"
        );
        self.db
            .prepare(&sql)
            .and_then(|mut s| s.query_map(params![a, b], version)?.collect())
            .map_err(e)
    }

    /// What brings a file, or all under a folder, to what it was at a time.
    /// A file whose first version is no beginning is left as it is.
    pub(crate) fn at(&self, path: &str, at: i64) -> S<Vec<Back>> {
        let (a, b) = under(path);
        self.db
            .prepare(
                "WITH f AS (SELECT id, path FROM lh_paths WHERE path = ?1 OR (path >= ?2 AND path < ?3)),
                 s AS (SELECT f.path,
                    (SELECT v.id FROM lh_versions v WHERE v.path = f.id AND v.at <= ?4
                        ORDER BY v.at DESC, v.id DESC LIMIT 1) AS was,
                    (SELECT v.id FROM lh_versions v WHERE v.path = f.id
                        ORDER BY v.at DESC, v.id DESC LIMIT 1) AS now,
                    (SELECT v.cause FROM lh_versions v WHERE v.path = f.id
                        ORDER BY v.at, v.id LIMIT 1) AS began FROM f)
                 SELECT s.path, CASE WHEN w.content IS NULL THEN NULL ELSE s.was END
                 FROM s LEFT JOIN lh_versions w ON w.id = s.was LEFT JOIN lh_versions n ON n.id = s.now
                 WHERE w.content IS NOT n.content AND (s.was IS NOT NULL OR s.began IN ('created', 'moved'))
                 ORDER BY s.path",
            )
            .and_then(|mut s| {
                s.query_map(params![path, a, b, at], |r| {
                    Ok(Back {
                        path: r.get(0)?,
                        id: r.get(1)?,
                    })
                })?
                .collect()
            })
            .map_err(e)
    }

    /// What takes back all changes of one action.
    pub(crate) fn before_action(&self, action: &str) -> S<Vec<Back>> {
        self.db
            .prepare(
                "WITH f AS (SELECT path, min(at) AS at, min(id) AS id FROM lh_versions
                    WHERE action = ?1 GROUP BY path)
                 SELECT p.path, (SELECT CASE WHEN w.content IS NULL THEN NULL ELSE w.id END
                    FROM lh_versions w WHERE w.path = f.path AND (w.at, w.id) < (f.at, f.id)
                    ORDER BY w.at DESC, w.id DESC LIMIT 1)
                 FROM f JOIN lh_paths p ON p.id = f.path ORDER BY p.path",
            )
            .and_then(|mut s| {
                s.query_map([action], |r| {
                    Ok(Back {
                        path: r.get(0)?,
                        id: r.get(1)?,
                    })
                })?
                .collect()
            })
            .map_err(e)
    }

    /// Labels that hold for a path: on itself, on a folder above, or under it.
    pub(crate) fn labels(&self, path: &str) -> S<Vec<Label>> {
        let (a, b) = under(path);
        self.db
            .prepare(
                "SELECT id, path, at, name FROM lh_labels WHERE path = ?1 OR (path >= ?2 AND path < ?3)
                 OR substr(?1, 1, length(path) + 1) = path || '/' ORDER BY at DESC LIMIT 500",
            )
            .and_then(|mut s| {
                s.query_map(params![path, a, b], |r| {
                    Ok(Label {
                        id: r.get(0)?,
                        path: r.get(1)?,
                        at: r.get(2)?,
                        name: r.get(3)?,
                    })
                })?
                .collect()
            })
            .map_err(e)
    }

    pub(crate) fn label(&self, path: &str, name: &str, at: i64) -> S<i64> {
        self.db
            .execute(
                "INSERT INTO lh_labels (path, at, name) VALUES (?1, ?2, ?3)",
                params![path, at, name],
            )
            .map_err(e)?;
        Ok(self.db.last_insert_rowid())
    }

    pub(crate) fn unlabel(&self, id: i64) -> S<bool> {
        self.db
            .execute("DELETE FROM lh_labels WHERE id = ?1", [id])
            .map(|n| n > 0)
            .map_err(e)
    }

    /// All versions under a path with their content, for an archive.
    pub(crate) fn all(&self, path: &str, since: i64) -> S<Vec<Version>> {
        let (a, b) = under(path);
        let sql = format!(
            "SELECT {COLUMNS} {FROM} WHERE (p.path = ?1 OR (p.path >= ?2 AND p.path < ?3))
             AND v.at >= ?4 ORDER BY v.at, v.id"
        );
        self.db
            .prepare(&sql)
            .and_then(|mut s| s.query_map(params![path, a, b, since], version)?.collect())
            .map_err(e)
    }

    /// Takes in versions of another time; one that is here already is left out.
    pub(crate) fn take_in(
        &mut self,
        seen: &[(Seen, i64)],
        labels: &[(String, i64, String)],
    ) -> S<usize> {
        self.whole(|s| {
            let mut taken = 0;
            for (one, at) in seen {
                let path = s.path_id(&one.path)?;
                let here: bool =
                    s.db.prepare_cached(
                        "SELECT EXISTS (SELECT 1 FROM lh_versions v LEFT JOIN lh_contents c
                         ON c.id = v.content WHERE v.path = ?1 AND v.at = ?2 AND c.hash IS ?3)",
                    )
                    .and_then(|mut q| {
                        let hash = one.text.as_ref().map(|t| Sha256::digest(t).to_vec());
                        q.query_row(params![path, at, hash], |r| r.get(0))
                    })
                    .map_err(e)?;
                if !here {
                    s.insert(one, *at)?;
                    taken += 1;
                }
            }
            for (path, at, name) in labels {
                s.db.execute(
                    "INSERT INTO lh_labels (path, at, name) SELECT ?1, ?2, ?3 WHERE NOT EXISTS
                     (SELECT 1 FROM lh_labels WHERE path = ?1 AND at = ?2 AND name = ?3)",
                    params![path, at, name],
                )
                .map_err(e)?;
            }
            Ok(taken)
        })
    }

    /// Forgets all that is kept of a path.
    pub(crate) fn forget(&mut self, path: &str) -> S<usize> {
        let (a, b) = under(path);
        let n = self.whole(|s| {
            let n =
                s.db.execute(
                    "DELETE FROM lh_versions WHERE path IN (SELECT id FROM lh_paths
                     WHERE path = ?1 OR (path >= ?2 AND path < ?3))",
                    [path, &a, &b],
                )
                .map_err(e)?;
            s.db.execute(
                "DELETE FROM lh_labels WHERE path = ?1 OR (path >= ?2 AND path < ?3)",
                [path, &a, &b],
            )
            .map_err(e)?;
            s.sweep()?;
            Ok(n)
        })?;
        self.give_back()?;
        Ok(n)
    }

    /// Drops content that no version has.
    fn sweep(&self) -> S<()> {
        let dead: Vec<(i64, Vec<u8>)> = self
            .db
            .prepare(
                "SELECT c.id, c.pieces FROM lh_contents c
                 WHERE NOT EXISTS (SELECT 1 FROM lh_versions v WHERE v.content = c.id)",
            )
            .and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
            .map_err(e)?;
        for (id, list) in dead {
            for key in list.chunks(32) {
                self.db
                    .prepare_cached("UPDATE lh_chunks SET uses = uses - 1 WHERE hash = ?1")
                    .and_then(|mut s| s.execute([key]))
                    .map_err(e)?;
            }
            self.db
                .prepare_cached("DELETE FROM lh_contents WHERE id = ?1")
                .and_then(|mut s| s.execute([id]))
                .map_err(e)?;
        }
        self.db
            .execute_batch(
                "DELETE FROM lh_chunks WHERE uses <= 0;
                 DELETE FROM lh_paths WHERE NOT EXISTS
                    (SELECT 1 FROM lh_versions v WHERE v.path = lh_paths.id);",
            )
            .map_err(e)
    }

    /// Returns free pages to the disk.
    fn give_back(&self) -> S<()> {
        self.db
            .execute_batch("PRAGMA incremental_vacuum; PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(e)
    }

    fn bytes_kept(&self) -> S<i64> {
        self.db
            .query_row(
                "SELECT coalesce(sum(length(data)), 0) FROM lh_chunks",
                [],
                |r| r.get(0),
            )
            .map_err(e)
    }

    /// Thins with age: all of the first days, then the last of each hour up to
    /// a month, then of each day up to half a year; what a label points at
    /// stays. Then the oldest go until it fits.
    pub(crate) fn thin(&mut self, now: i64, keep: Keep) -> S<()> {
        let all = now - keep.days.max(0) * DAY;
        let month = all.min(now - 30 * DAY);
        let half_year = month.min(now - 182 * DAY);
        let thinned = self.whole(|s| {
            s.db.execute_batch(
                "CREATE TEMP TABLE IF NOT EXISTS lh_held (id INTEGER PRIMARY KEY);
                 DELETE FROM lh_held;
                 INSERT OR IGNORE INTO lh_held SELECT (SELECT v.id FROM lh_versions v
                    WHERE v.path = p.id AND v.at <= l.at ORDER BY v.at DESC, v.id DESC LIMIT 1)
                 FROM lh_labels l JOIN lh_paths p ON p.path = l.path
                    OR (p.path >= l.path || '/' AND p.path < l.path || '0')
                 WHERE EXISTS (SELECT 1 FROM lh_versions v WHERE v.path = p.id AND v.at <= l.at);",
            )
            .map_err(e)?;
            let mut n = 0;
            for (from, until, span) in [(month, all, HOUR), (half_year, month, DAY)] {
                n += s
                    .db
                    .execute(
                        "DELETE FROM lh_versions WHERE id IN (SELECT id FROM (SELECT id, row_number()
                            OVER (PARTITION BY path, at / ?3 ORDER BY at DESC, id DESC) AS n
                            FROM lh_versions WHERE at >= ?1 AND at < ?2) WHERE n > 1)
                         AND id NOT IN (SELECT id FROM lh_held)",
                        [from, until, span],
                    )
                    .map_err(e)?;
            }
            n += s
                .db
                .execute(
                    "DELETE FROM lh_versions WHERE at < ?1 AND id NOT IN (SELECT id FROM lh_held)",
                    [half_year],
                )
                .map_err(e)?;
            s.db.execute("DELETE FROM lh_moves WHERE at < ?1", [half_year])
                .map_err(e)?;
            if n > 0 {
                s.sweep()?;
            }
            Ok(n)
        })?;
        let mut more = thinned > 0;
        while self.bytes_kept()? > keep.bytes {
            let n = self.whole(|s| {
                let n =
                    s.db.execute(
                        "DELETE FROM lh_versions WHERE id IN (SELECT id FROM lh_versions
                         WHERE id NOT IN (SELECT id FROM lh_held) ORDER BY at, id
                         LIMIT max(20, (SELECT count(*) / 20 FROM lh_versions)))",
                        [],
                    )
                    .map_err(e)?;
                s.sweep()?;
                Ok(n)
            })?;
            if n == 0 {
                break;
            }
            more = true;
        }
        if more { self.give_back() } else { Ok(()) }
    }

    pub(crate) fn stats(&self) -> S<Stats> {
        let mut s = self
            .db
            .query_row(
                "SELECT count(*), count(DISTINCT path), min(at) FROM lh_versions",
                [],
                |r| {
                    Ok(Stats {
                        bytes: 0,
                        versions: r.get(0)?,
                        files: r.get(1)?,
                        oldest: r.get(2)?,
                    })
                },
            )
            .map_err(e)?;
        s.bytes = self.bytes_kept()?;
        Ok(s)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const MANY: Keep = Keep {
        days: 7,
        bytes: i64::MAX,
    };

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("history/index.db")).unwrap();
        (dir, s)
    }
    fn seen(path: &str, text: Option<&str>, cause: &str) -> Seen {
        Seen {
            path: path.into(),
            text: text.map(|t| t.as_bytes().to_vec()),
            cause: cause.into(),
            ..Seen::default()
        }
    }
    fn texts(s: &Store, path: &str) -> Vec<String> {
        s.of_file(path, i64::MAX, 100)
            .unwrap()
            .iter()
            .map(|v| {
                s.bytes(v.id)
                    .unwrap()
                    .map_or("-".into(), |b| String::from_utf8(b).unwrap())
            })
            .collect()
    }

    #[test]
    fn keeps_what_is_new() {
        let (_d, mut s) = store();
        s.keep(&[seen("/w/a", Some("1"), "opened")], 1).unwrap();
        s.keep(&[seen("/w/a", Some("0"), "opened")], 2).unwrap();
        s.keep(&[seen("/w/a", Some("1"), "before")], 3).unwrap();
        s.keep(&[seen("/w/a", Some("2"), "unsaved")], 4).unwrap();
        s.keep(&[seen("/w/a", Some("1"), "before")], 5).unwrap();
        s.keep(&[seen("/w/a", Some("2"), "saved")], 5).unwrap();
        s.keep(&[seen("/w/b", None, "deleted")], 6).unwrap();
        assert_eq!(texts(&s, "/w/a"), ["2", "1", "0", "1"]);
        assert_eq!(s.of_file("/w/a", i64::MAX, 9).unwrap()[0].cause, "saved");
        assert_eq!(s.stats().unwrap().files, 1);
    }

    #[test]
    fn follows_names_and_finds_what_is_gone() {
        let (_d, mut s) = store();
        s.keep(&[seen("/w/src/a", Some("1"), "created")], 1)
            .unwrap();
        s.keep(&[seen("/w/src/b", Some("b"), "opened")], 1).unwrap();
        s.moved("/w/src", "/w/main", &Seen::default(), 5).unwrap();
        s.keep(&[seen("/w/main/a", Some("2"), "saved")], 6).unwrap();
        assert_eq!(texts(&s, "/w/main/a"), ["2", "1", "1"]);
        let first = s.of_file("/w/main/a", i64::MAX, 9).unwrap()[1].id;
        assert_eq!(s.previous(first).unwrap().unwrap().path, "/w/src/a");
        // A move is no delete.
        assert!(s.deleted("/w").unwrap().is_empty());
        let back = s.at("/w", 3).unwrap();
        let there: Vec<_> = back
            .iter()
            .map(|b| (b.path.as_str(), b.id.is_some()))
            .collect();
        assert_eq!(
            there,
            [
                ("/w/main/a", false),
                ("/w/main/b", false),
                ("/w/src/a", true),
                ("/w/src/b", true)
            ]
        );
        s.gone_under("/w/main", &seen("", None, "deleted"), 9)
            .unwrap();
        let gone = s.deleted("/w").unwrap();
        assert_eq!(gone.len(), 2);
        assert!(gone.iter().all(|v| !v.gone));
        // `/w/main2` is another folder.
        assert!(s.of_folder("/w/mai", i64::MAX, 9).unwrap().is_empty());
    }

    #[test]
    fn an_action_goes_back_as_one() {
        let (_d, mut s) = store();
        let act = |path: &str, text, cause: &str| Seen {
            action: Some("x1".into()),
            ..seen(path, text, cause)
        };
        s.keep(
            &[
                seen("/w/a", Some("1"), "before"),
                seen("/w/c", Some("c"), "before"),
            ],
            5,
        )
        .unwrap();
        s.keep(
            &[
                act("/w/a", Some("2"), "changed"),
                act("/w/new", Some("n"), "created"),
            ],
            5,
        )
        .unwrap();
        s.keep(&[act("/w/c", None, "deleted")], 5).unwrap();
        s.keep(&[seen("/w/a", Some("3"), "saved")], 9).unwrap();
        let back = s.before_action("x1").unwrap();
        let text = |b: &Back| b.id.map(|id| s.bytes(id).unwrap().unwrap());
        assert_eq!(
            back.iter()
                .map(|b| (b.path.as_str(), text(b)))
                .collect::<Vec<_>>(),
            [
                ("/w/a", Some(b"1".to_vec())),
                ("/w/c", Some(b"c".to_vec())),
                ("/w/new", None)
            ]
        );
    }

    #[test]
    fn thins_with_age_and_holds_labels() {
        let (_d, mut s) = store();
        let now = 400 * DAY;
        for (n, at) in [
            now - 300 * DAY,
            now - 100 * DAY,
            now - 100 * DAY + HOUR,
            now - 20 * DAY,
            now - 20 * DAY + 60_000,
            now - 20 * DAY + 2 * HOUR,
            now - DAY,
            now - DAY + 1,
        ]
        .into_iter()
        .enumerate()
        {
            s.keep(&[seen("/w/a", Some(&n.to_string()), "saved")], at)
                .unwrap();
        }
        s.thin(now, MANY).unwrap();
        assert_eq!(texts(&s, "/w/a"), ["7", "6", "5", "4", "2"]);
        s.label("/w", "before upgrade", now - 20 * DAY + 70_000)
            .unwrap();
        s.thin(now + 400 * DAY, MANY).unwrap();
        assert_eq!(texts(&s, "/w/a"), ["4"]);
        let n: i64 =
            s.db.query_row("SELECT count(*) FROM lh_chunks", [], |r| r.get(0))
                .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn stays_under_its_size_and_shares_pieces() {
        let (_d, mut s) = store();
        let big: String = (0..40_000)
            .map(|i| format!("{} {i}\n", i * 7919 % 100_003))
            .collect();
        s.keep(&[seen("/w/big", Some(&big), "saved")], 1).unwrap();
        let one = s.stats().unwrap().bytes;
        s.keep(&[seen("/w/big", Some(&format!("{big}more\n")), "saved")], 2)
            .unwrap();
        assert!(s.stats().unwrap().bytes < one + one / 5);
        assert_eq!(texts(&s, "/w/big")[1], big);
        s.thin(
            3,
            Keep {
                days: 7,
                bytes: one / 2,
            },
        )
        .unwrap();
        assert_eq!(s.stats().unwrap().versions, 0);
        assert_eq!(s.stats().unwrap().bytes, 0);
    }

    #[test]
    fn damage_is_told() {
        let (_d, mut s) = store();
        s.keep(&[seen("/w/a", Some("one"), "saved")], 1).unwrap();
        let other = zstd::bulk::compress(b"two", LEVEL).unwrap();
        s.db.execute("UPDATE lh_chunks SET data = ?1", [other])
            .unwrap();
        let id = s.of_file("/w/a", i64::MAX, 1).unwrap()[0].id;
        assert!(s.bytes(id).unwrap_err().contains("damaged"));
    }
}

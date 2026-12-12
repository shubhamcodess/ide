//! The ledger: an append-only, ordered, checksummed log of every meaningful
//! action (northstar §6.3). It is the source of truth from which all derived
//! state is rebuilt (§6.4).
//!
//! On disk:
//!
//! ```text
//! ledger/
//!   000001.jsonl        one event per line, each line carries a crc32c sum
//!   000002.jsonl        segments rotate by size
//!   snapshots/
//!     00000000000000018234/   snapshot taken after seq 18234
//!       manifest.json
//!       <payload file>
//! ```
//!
//! Guarantees:
//! * `seq` is global, starts at 1 and has no gaps.
//! * A torn final line (crash mid-write) is truncated on open; damage
//!   anywhere else is reported as [`LedgerError::Corrupt`] and never dropped
//!   silently (rule C5).
//! * Appends are durable when [`Durability::EveryAppend`] is used (default).

mod error;
mod event;
mod snapshot;

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use error::IoContext;
pub use error::LedgerError;
pub use event::{Actor, ENVELOPE_VERSION, EventDraft, LedgerEvent, MAX_DATA_BYTES};
use event::{decode_line, encode_line};
pub use snapshot::{SnapshotInfo, SnapshotManifest};

/// When appended events are flushed to stable storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Durability {
    /// `fdatasync` after every append. The ledger is sacred (principle 1).
    #[default]
    EveryAppend,
    /// Leave flushing to the OS. Only for tests and bulk imports.
    OsBuffered,
}

/// Ledger tuning.
#[derive(Debug, Clone)]
pub struct LedgerConfig {
    /// A segment is closed once it reaches this size.
    pub segment_max_bytes: u64,
    /// Flush policy.
    pub durability: Durability,
    /// Number of snapshots kept; older ones are pruned.
    pub snapshots_kept: usize,
}

impl Default for LedgerConfig {
    fn default() -> Self {
        Self {
            segment_max_bytes: 8 * 1024 * 1024,
            durability: Durability::EveryAppend,
            snapshots_kept: 2,
        }
    }
}

#[derive(Debug, Clone)]
struct Segment {
    number: u32,
    path: PathBuf,
    /// Seq of the first event, `None` while the segment is empty.
    first_seq: Option<u64>,
}

/// An open ledger. Not internally synchronised: wrap it in a mutex to share.
#[derive(Debug)]
pub struct Ledger {
    dir: PathBuf,
    config: LedgerConfig,
    segments: Vec<Segment>,
    writer: File,
    writer_len: u64,
    next_seq: u64,
}

const SEGMENT_EXT: &str = "jsonl";
const SNAPSHOT_DIR: &str = "snapshots";

fn segment_path(dir: &Path, number: u32) -> PathBuf {
    dir.join(format!("{number:06}.{SEGMENT_EXT}"))
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ`, always UTC.
pub(crate) fn now_rfc3339_millis() -> String {
    let now = time::OffsetDateTime::now_utc();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second(),
        now.millisecond()
    )
}

impl Ledger {
    /// Opens (or creates) the ledger in `dir`, repairing a torn tail.
    ///
    /// # Errors
    /// I/O failures, or [`LedgerError::Corrupt`] if a record other than the
    /// final one is damaged.
    pub fn open(dir: impl Into<PathBuf>, config: LedgerConfig) -> Result<Self, LedgerError> {
        let dir = dir.into();
        fs::create_dir_all(&dir).at(&dir)?;
        fs::create_dir_all(dir.join(SNAPSHOT_DIR)).at(&dir)?;

        let mut numbers: Vec<u32> = Vec::new();
        for entry in fs::read_dir(&dir).at(&dir)? {
            let path = entry.at(&dir)?.path();
            if path.extension().and_then(|e| e.to_str()) != Some(SEGMENT_EXT) {
                continue;
            }
            if let Some(n) = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse().ok())
            {
                numbers.push(n);
            }
        }
        numbers.sort_unstable();
        if numbers.is_empty() {
            numbers.push(1);
        }

        let mut segments = Vec::with_capacity(numbers.len());
        for number in numbers {
            let path = segment_path(&dir, number);
            if !path.exists() {
                File::create(&path).at(&path)?;
            }
            let first_seq = read_first_seq(&path)?;
            segments.push(Segment {
                number,
                path,
                first_seq,
            });
        }

        // Find the last seq: scan the newest non-empty segment fully,
        // repairing a torn tail.
        let mut last_seq = 0;
        for seg in segments.iter().rev() {
            if let Some(seq) = repair_and_find_last(&seg.path)? {
                last_seq = seq;
                break;
            }
        }
        // A segment that held only a torn line is now empty.
        for seg in &mut segments {
            seg.first_seq = read_first_seq(&seg.path)?;
        }

        let Some(active) = segments.last() else {
            return Err(LedgerError::InvalidEvent("no segment".to_owned()));
        };
        let writer = OpenOptions::new()
            .append(true)
            .open(&active.path)
            .at(&active.path)?;
        let writer_len = writer.metadata().at(&active.path)?.len();
        tracing::debug!(dir = %dir.display(), last_seq, segments = segments.len(), "ledger opened");
        Ok(Self {
            dir,
            config,
            segments,
            writer,
            writer_len,
            next_seq: last_seq + 1,
        })
    }

    /// Directory holding the ledger.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Seq of the newest event, or 0 if empty.
    #[must_use]
    pub fn head(&self) -> u64 {
        self.next_seq - 1
    }

    /// Validates, sequences, checksums and appends an event.
    ///
    /// # Errors
    /// Invalid drafts and I/O failures. On error nothing is committed.
    pub fn append(&mut self, draft: EventDraft) -> Result<LedgerEvent, LedgerError> {
        draft.validate()?;
        let event = LedgerEvent {
            v: ENVELOPE_VERSION,
            seq: self.next_seq,
            ts: now_rfc3339_millis(),
            ws: draft.ws,
            actor: draft.actor,
            module: draft.module,
            event_type: draft.event_type,
            data: draft.data,
            corr: draft.corr,
        };
        let mut line = encode_line(&event)?;
        line.push('\n');

        if self.writer_len > 0
            && self.writer_len + line.len() as u64 > self.config.segment_max_bytes
        {
            self.rotate()?;
        }
        let path = self.active_path();
        // One write call per line keeps a crash to at most one torn line.
        self.writer.write_all(line.as_bytes()).at(&path)?;
        if self.config.durability == Durability::EveryAppend {
            self.writer.sync_data().at(&path)?;
        }
        self.writer_len += line.len() as u64;
        if let Some(seg) = self.segments.last_mut() {
            seg.first_seq.get_or_insert(event.seq);
        }
        self.next_seq += 1;
        Ok(event)
    }

    fn active_path(&self) -> PathBuf {
        self.segments
            .last()
            .map(|s| s.path.clone())
            .unwrap_or_default()
    }

    fn rotate(&mut self) -> Result<(), LedgerError> {
        let number = self.segments.last().map_or(1, |s| s.number + 1);
        let path = segment_path(&self.dir, number);
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .at(&path)?;
        if self.config.durability == Durability::EveryAppend {
            sync_dir(&self.dir);
        }
        self.writer = file;
        self.writer_len = 0;
        self.segments.push(Segment {
            number,
            path,
            first_seq: None,
        });
        tracing::debug!(segment = number, "ledger segment rotated");
        Ok(())
    }

    /// Number of segment files.
    #[must_use]
    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }

    /// Iterates committed events with `seq >= from`, in order, up to the
    /// head at the time of the call.
    #[must_use]
    pub fn replay_from(&self, from: u64) -> Replay {
        let from = from.max(1);
        let start = self
            .segments
            .iter()
            .rposition(|s| s.first_seq.is_some_and(|f| f <= from))
            .unwrap_or(0);
        Replay {
            paths: self.segments[start..]
                .iter()
                .map(|s| s.path.clone())
                .collect(),
            current: None,
            from,
            until: self.head(),
            expected: None,
            done: false,
        }
    }

    /// Reads every segment and checks checksums and seq continuity.
    ///
    /// # Errors
    /// The first problem found.
    pub fn verify(&self) -> Result<u64, LedgerError> {
        let mut count = 0;
        for (expected, event) in (1..).zip(self.replay_from(1)) {
            let event = event?;
            if event.seq != expected {
                return Err(LedgerError::SeqGap {
                    expected,
                    found: event.seq,
                });
            }
            count = expected;
        }
        Ok(count)
    }

    /// Path of the snapshot directory.
    #[must_use]
    pub fn snapshot_dir(&self) -> PathBuf {
        self.dir.join(SNAPSHOT_DIR)
    }
}

fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

fn read_first_seq(path: &Path) -> Result<Option<u64>, LedgerError> {
    let file = File::open(path).at(path)?;
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    if reader.read_line(&mut line).at(path)? == 0 {
        return Ok(None);
    }
    Ok(decode_line(line.trim_end_matches('\n')).ok().map(|e| e.seq))
}

/// Scans a segment; truncates a damaged final line; returns its last seq.
fn repair_and_find_last(path: &Path) -> Result<Option<u64>, LedgerError> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .at(path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).at(path)?;

    let mut last = None;
    let mut good_end: usize = 0;
    let mut offset = 0;
    let mut line_no = 0;
    let mut fault: Option<(usize, String)> = None;
    while offset < bytes.len() {
        line_no += 1;
        let end = bytes[offset..]
            .iter()
            .position(|b| *b == b'\n')
            .map(|p| offset + p);
        let line_end = end.unwrap_or(bytes.len());
        let decoded = std::str::from_utf8(&bytes[offset..line_end])
            .map_err(|e| e.to_string())
            .and_then(|s| decode_line(s).map_err(|f| f.to_string()));
        match decoded {
            Ok(event) => {
                if let Some((bad_line, reason)) = fault.take() {
                    return Err(LedgerError::Corrupt {
                        segment: path.to_path_buf(),
                        line: bad_line,
                        reason,
                    });
                }
                last = Some(event.seq);
                good_end = end.map_or(bytes.len(), |e| e + 1);
            }
            Err(reason) => {
                if fault.is_none() {
                    fault = Some((line_no, reason));
                }
            }
        }
        offset = end.map_or(bytes.len(), |e| e + 1);
    }

    if let Some((line, reason)) = fault {
        tracing::warn!(segment = %path.display(), line, %reason, "truncating torn ledger tail");
        file.set_len(good_end as u64).at(path)?;
        file.sync_all().at(path)?;
    } else if !bytes.is_empty() && bytes.last() != Some(&b'\n') {
        // Final line is complete but lost its newline: restore it.
        file.seek(SeekFrom::End(0)).at(path)?;
        file.write_all(b"\n").at(path)?;
        file.sync_all().at(path)?;
    }
    Ok(last)
}

/// Iterator returned by [`Ledger::replay_from`].
#[derive(Debug)]
pub struct Replay {
    paths: Vec<PathBuf>,
    current: Option<(PathBuf, std::io::Lines<BufReader<File>>, usize)>,
    from: u64,
    until: u64,
    expected: Option<u64>,
    done: bool,
}

impl Iterator for Replay {
    type Item = Result<LedgerEvent, LedgerError>;

    fn next(&mut self) -> Option<Self::Item> {
        while !self.done {
            if self.current.is_none() {
                if self.paths.is_empty() {
                    self.done = true;
                    break;
                }
                let path = self.paths.remove(0);
                match File::open(&path) {
                    Ok(f) => self.current = Some((path, BufReader::new(f).lines(), 0)),
                    Err(source) => {
                        self.done = true;
                        return Some(Err(LedgerError::Io { path, source }));
                    }
                }
            }
            let (path, lines, line_no) = self.current.as_mut()?;
            match lines.next() {
                None => self.current = None,
                Some(Err(source)) => {
                    self.done = true;
                    return Some(Err(LedgerError::Io {
                        path: path.clone(),
                        source,
                    }));
                }
                Some(Ok(line)) => {
                    *line_no += 1;
                    let event = match decode_line(&line) {
                        Ok(e) => e,
                        Err(fault) => {
                            self.done = true;
                            return Some(Err(LedgerError::Corrupt {
                                segment: path.clone(),
                                line: *line_no,
                                reason: fault.to_string(),
                            }));
                        }
                    };
                    if event.seq > self.until {
                        self.done = true;
                        break;
                    }
                    if event.seq < self.from {
                        continue;
                    }
                    if let Some(expected) = self.expected
                        && event.seq != expected
                    {
                        self.done = true;
                        return Some(Err(LedgerError::SeqGap {
                            expected,
                            found: event.seq,
                        }));
                    }
                    self.expected = Some(event.seq + 1);
                    return Some(Ok(event));
                }
            }
        }
        None
    }
}

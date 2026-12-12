//! Snapshots: a copy of derived state taken after a given seq, so that a
//! rebuild only replays the events after it (northstar §6.3, §6.4).
//!
//! The ledger does not know what the payload is (in practice an SQLite file
//! produced by the state store); it stores it atomically with a checksummed
//! manifest and hands back the newest intact one.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::IoContext;
use crate::{Ledger, LedgerError, now_rfc3339_millis};

const MANIFEST: &str = "manifest.json";
const MANIFEST_VERSION: u32 = 1;

/// Metadata stored next to a snapshot payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotManifest {
    /// Manifest schema version.
    pub v: u32,
    /// Ledger seq the snapshot reflects (all events `<= seq` applied).
    pub seq: u64,
    /// Creation time.
    pub created: String,
    /// File name of the payload inside the snapshot directory.
    pub payload: String,
    /// crc32c of the payload, hex.
    pub payload_sum: String,
    /// Payload size in bytes.
    pub payload_bytes: u64,
    /// Opaque metadata from the producer (for example schema versions).
    #[serde(default)]
    pub meta: Value,
}

/// A snapshot found on disk.
#[derive(Debug, Clone)]
pub struct SnapshotInfo {
    /// Directory holding manifest and payload.
    pub dir: PathBuf,
    /// Parsed manifest.
    pub manifest: SnapshotManifest,
}

impl SnapshotInfo {
    /// Full path of the payload file.
    #[must_use]
    pub fn payload_path(&self) -> PathBuf {
        self.dir.join(&self.manifest.payload)
    }
}

/// Flushes a file to disk. Opened for writing because Windows refuses
/// `FlushFileBuffers` on a read-only handle.
fn sync_file(path: &Path) -> Result<(), LedgerError> {
    File::options()
        .write(true)
        .open(path)
        .and_then(|f| f.sync_all())
        .at(path)
}

fn file_crc(path: &Path) -> Result<(u32, u64), LedgerError> {
    let mut file = File::open(path).at(path)?;
    let mut buf = vec![0_u8; 64 * 1024];
    let mut crc = 0_u32;
    let mut total = 0_u64;
    loop {
        let n = file.read(&mut buf).at(path)?;
        if n == 0 {
            break;
        }
        crc = crc32c::crc32c_append(crc, &buf[..n]);
        total += n as u64;
    }
    Ok((crc, total))
}

fn is_safe_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != MANIFEST
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !name.starts_with('.')
}

impl Ledger {
    /// Writes a snapshot reflecting all events up to and including `seq`.
    /// `produce` writes the payload to the path it is given. The snapshot
    /// becomes visible atomically, only after the payload is complete.
    ///
    /// # Errors
    /// I/O errors, a `seq` beyond the head, or a failing `produce`.
    pub fn write_snapshot<E: std::fmt::Display>(
        &self,
        seq: u64,
        payload_name: &str,
        meta: Value,
        produce: impl FnOnce(&Path) -> Result<(), E>,
    ) -> Result<SnapshotInfo, LedgerError> {
        if seq > self.head() {
            return Err(LedgerError::Snapshot(format!(
                "snapshot seq {seq} is beyond ledger head {}",
                self.head()
            )));
        }
        if !is_safe_file_name(payload_name) {
            return Err(LedgerError::Snapshot(format!(
                "bad payload name `{payload_name}`"
            )));
        }
        let root = self.snapshot_dir();
        let final_dir = root.join(format!("{seq:020}"));
        let tmp_dir = root.join(format!(".tmp-{seq:020}-{}", std::process::id()));
        if tmp_dir.exists() {
            fs::remove_dir_all(&tmp_dir).at(&tmp_dir)?;
        }
        fs::create_dir_all(&tmp_dir).at(&tmp_dir)?;

        let payload_path = tmp_dir.join(payload_name);
        if let Err(e) = produce(&payload_path) {
            let _ = fs::remove_dir_all(&tmp_dir);
            return Err(LedgerError::Snapshot(format!(
                "producing payload failed: {e}"
            )));
        }
        let (crc, bytes) = file_crc(&payload_path)?;
        sync_file(&payload_path)?;

        let manifest = SnapshotManifest {
            v: MANIFEST_VERSION,
            seq,
            created: now_rfc3339_millis(),
            payload: payload_name.to_owned(),
            payload_sum: format!("{crc:08x}"),
            payload_bytes: bytes,
            meta,
        };
        let manifest_path = tmp_dir.join(MANIFEST);
        fs::write(&manifest_path, serde_json::to_vec_pretty(&manifest)?).at(&manifest_path)?;
        sync_file(&manifest_path)?;

        if final_dir.exists() {
            fs::remove_dir_all(&final_dir).at(&final_dir)?;
        }
        fs::rename(&tmp_dir, &final_dir).at(&final_dir)?;
        crate::sync_dir(&root);
        tracing::info!(seq, bytes, "ledger snapshot written");

        self.prune_snapshots()?;
        Ok(SnapshotInfo {
            dir: final_dir,
            manifest,
        })
    }

    /// All complete snapshots, oldest first. Damage is not checked here.
    ///
    /// # Errors
    /// I/O errors reading the directory.
    pub fn list_snapshots(&self) -> Result<Vec<SnapshotInfo>, LedgerError> {
        let root = self.snapshot_dir();
        let mut out = Vec::new();
        if !root.exists() {
            return Ok(out);
        }
        for entry in fs::read_dir(&root).at(&root)? {
            let dir = entry.at(&root)?.path();
            let is_final = dir
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.len() == 20 && n.bytes().all(|b| b.is_ascii_digit()));
            if !is_final {
                continue;
            }
            let manifest_path = dir.join(MANIFEST);
            let Ok(raw) = fs::read(&manifest_path) else {
                continue;
            };
            match serde_json::from_slice::<SnapshotManifest>(&raw) {
                Ok(manifest) if is_safe_file_name(&manifest.payload) => {
                    out.push(SnapshotInfo { dir, manifest })
                }
                Ok(_) | Err(_) => {
                    tracing::warn!(dir = %dir.display(), "ignoring snapshot with bad manifest")
                }
            }
        }
        out.sort_by_key(|s| s.manifest.seq);
        Ok(out)
    }

    /// The newest snapshot whose payload checksum is intact and whose seq is
    /// not beyond the ledger head. Damaged snapshots are skipped (they are
    /// derived data; the ledger can always replay from the start).
    ///
    /// # Errors
    /// I/O errors listing snapshots.
    pub fn latest_snapshot(&self) -> Result<Option<SnapshotInfo>, LedgerError> {
        for snap in self.list_snapshots()?.into_iter().rev() {
            if snap.manifest.seq > self.head() {
                tracing::warn!(
                    seq = snap.manifest.seq,
                    "ignoring snapshot newer than ledger head"
                );
                continue;
            }
            match file_crc(&snap.payload_path()) {
                Ok((crc, bytes))
                    if format!("{crc:08x}") == snap.manifest.payload_sum
                        && bytes == snap.manifest.payload_bytes =>
                {
                    return Ok(Some(snap));
                }
                _ => tracing::warn!(seq = snap.manifest.seq, "ignoring damaged snapshot"),
            }
        }
        Ok(None)
    }

    fn prune_snapshots(&self) -> Result<(), LedgerError> {
        let snaps = self.list_snapshots()?;
        let keep = self.config.snapshots_kept.max(1);
        if snaps.len() > keep {
            for old in &snaps[..snaps.len() - keep] {
                fs::remove_dir_all(&old.dir).at(&old.dir)?;
            }
        }
        Ok(())
    }
}

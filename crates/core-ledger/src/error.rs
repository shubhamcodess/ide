use std::path::PathBuf;

/// Errors raised by the ledger.
#[derive(Debug, thiserror::Error)]
pub enum LedgerError {
    /// File-system failure.
    #[error("ledger I/O error at {path}: {source}")]
    Io {
        /// Path involved.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// A segment contains a damaged record that is not a torn tail.
    #[error("ledger corrupt in {segment} at line {line}: {reason}")]
    Corrupt {
        /// Segment file.
        segment: PathBuf,
        /// 1-based line number.
        line: usize,
        /// What is wrong.
        reason: String,
    },
    /// Sequence numbers are not contiguous.
    #[error("ledger sequence gap: expected {expected}, found {found}")]
    SeqGap {
        /// Expected next seq.
        expected: u64,
        /// Seq actually found.
        found: u64,
    },
    /// Caller supplied an event that breaks ledger rules.
    #[error("invalid ledger event: {0}")]
    InvalidEvent(String),
    /// A snapshot is missing or damaged.
    #[error("snapshot error: {0}")]
    Snapshot(String),
    /// JSON (de)serialisation failure.
    #[error("ledger serialisation error: {0}")]
    Serde(#[from] serde_json::Error),
}

pub(crate) trait IoContext<T> {
    fn at(self, path: &std::path::Path) -> Result<T, LedgerError>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn at(self, path: &std::path::Path) -> Result<T, LedgerError> {
        self.map_err(|source| LedgerError::Io {
            path: path.to_path_buf(),
            source,
        })
    }
}

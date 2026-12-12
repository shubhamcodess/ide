//! Bounded in-memory log rings with an on-disk spill file (northstar §7.1).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

/// Longest line kept; longer lines are cut (bounded memory).
pub const MAX_LINE_BYTES: usize = 8 * 1024;

/// Which output stream a line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stream {
    /// Standard output.
    Stdout,
    /// Standard error.
    Stderr,
}

/// One captured line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    /// Monotonic line number for this process (survives ring eviction).
    pub n: u64,
    /// Source stream.
    pub stream: Stream,
    /// Text, without the newline.
    pub text: String,
}

/// A fixed-capacity ring of the latest lines.
#[derive(Debug)]
pub struct LogRing {
    inner: Mutex<(VecDeque<LogLine>, u64)>,
    capacity: usize,
}

impl LogRing {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            inner: Mutex::new((VecDeque::with_capacity(capacity.min(256)), 0)),
            capacity,
        }
    }

    pub(crate) fn push(&self, stream: Stream, mut text: String) -> LogLine {
        if text.len() > MAX_LINE_BYTES {
            let mut cut = MAX_LINE_BYTES;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
            text.push('…');
        }
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.1 += 1;
        let line = LogLine {
            n: guard.1,
            stream,
            text,
        };
        if guard.0.len() == self.capacity {
            guard.0.pop_front();
        }
        guard.0.push_back(line.clone());
        line
    }

    /// The newest `n` lines, oldest first.
    #[must_use]
    pub fn tail(&self, n: usize) -> Vec<LogLine> {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let skip = guard.0.len().saturating_sub(n);
        guard.0.iter().skip(skip).cloned().collect()
    }
}

/// Spawns the task that writes lines to the spill file, rotating it to
/// `<file>.1` when it exceeds `max_bytes`.
pub(crate) fn spawn_spill_writer(path: PathBuf, max_bytes: u64) -> mpsc::UnboundedSender<LogLine> {
    let (tx, mut rx) = mpsc::unbounded_channel::<LogLine>();
    tokio::spawn(async move {
        let (mut file, mut written) = match open_append(&path).await {
            Ok(f) => f,
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "log spill disabled");
                return;
            }
        };
        while let Some(line) = rx.recv().await {
            let tag = match line.stream {
                Stream::Stdout => "out",
                Stream::Stderr => "err",
            };
            let record = format!("{tag} {}\n", line.text);
            if written + record.len() as u64 > max_bytes && written > 0 {
                let _ = file.flush().await;
                let mut rotated = path.clone().into_os_string();
                rotated.push(".1");
                let _ = tokio::fs::rename(&path, &rotated).await;
                match open_append(&path).await {
                    Ok((f, _)) => file = f,
                    Err(_) => return,
                }
                written = 0;
            }
            if file.write_all(record.as_bytes()).await.is_err() {
                return;
            }
            written += record.len() as u64;
            if rx.is_empty() {
                let _ = file.flush().await;
            }
        }
        let _ = file.flush().await;
    });
    tx
}

async fn open_append(
    path: &std::path::Path,
) -> std::io::Result<(tokio::io::BufWriter<tokio::fs::File>, u64)> {
    let f = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .await?;
    let len = f.metadata().await.map(|m| m.len()).unwrap_or(0);
    Ok((tokio::io::BufWriter::new(f), len))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_keeps_latest_lines_and_cuts_long_ones() {
        let ring = LogRing::new(3);
        for i in 0..5 {
            ring.push(Stream::Stdout, format!("l{i}"));
        }
        let tail = ring.tail(10);
        assert_eq!(
            tail.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(),
            ["l2", "l3", "l4"]
        );
        assert_eq!(tail[2].n, 5);
        assert_eq!(ring.tail(1).len(), 1);
        let long = ring.push(Stream::Stderr, "é".repeat(MAX_LINE_BYTES));
        assert!(long.text.len() <= MAX_LINE_BYTES + '…'.len_utf8());
    }
}

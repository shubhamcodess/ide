//! Output buffer with absolute offsets: readers ask for everything since
//! an offset; old output beyond the cap is dropped and reported.

use std::collections::VecDeque;

#[derive(Debug)]
pub(crate) struct Output {
    data: VecDeque<u8>,
    /// Absolute offset of `data[0]`.
    start: u64,
    cap: usize,
}

/// A read result.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Chunk {
    pub(crate) text: String,
    /// Offset to pass next time.
    pub(crate) next: u64,
    /// Output before the buffer start was lost.
    pub(crate) dropped: bool,
}

impl Output {
    pub(crate) fn new(cap: usize) -> Self {
        Self {
            data: VecDeque::new(),
            start: 0,
            cap,
        }
    }

    pub(crate) fn end(&self) -> u64 {
        self.start + self.data.len() as u64
    }

    pub(crate) fn push(&mut self, bytes: &[u8]) {
        self.data.extend(bytes);
        let over = self.data.len().saturating_sub(self.cap);
        if over > 0 {
            self.data.drain(..over);
            self.start += over as u64;
        }
    }

    /// Text since `since`, at most `max` bytes, cut at a UTF-8 boundary so
    /// a character split across reads is never mangled.
    pub(crate) fn read(&self, since: u64, max: usize) -> Chunk {
        let dropped = since < self.start;
        let from = since.max(self.start).min(self.end());
        let skip = usize::try_from(from - self.start).unwrap_or(usize::MAX);
        let bytes: Vec<u8> = self.data.iter().skip(skip).take(max).copied().collect();
        // Skip continuation bytes at the front (after a drop).
        let lead = if dropped {
            bytes.iter().take_while(|b| (**b & 0xC0) == 0x80).count()
        } else {
            0
        };
        let body = bytes.get(lead..).unwrap_or_default();
        let valid = match std::str::from_utf8(body) {
            Ok(_) => body.len(),
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            // Invalid bytes in the middle: keep them, lossily.
            Err(_) => body.len(),
        };
        let text = String::from_utf8_lossy(body.get(..valid).unwrap_or_default()).into_owned();
        Chunk {
            text,
            next: from + (lead + valid) as u64,
            dropped,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_caps_and_utf8() {
        let mut o = Output::new(8);
        o.push(b"hello ");
        let c = o.read(0, 100);
        assert_eq!((c.text.as_str(), c.next, c.dropped), ("hello ", 6, false));
        o.push("w\u{e9}".as_bytes()); // 3 bytes: w, 0xC3, 0xA9
        o.push(b"!");
        // 10 bytes pushed, cap 8: the first two are gone.
        let c = o.read(0, 100);
        assert!(c.dropped);
        assert_eq!(c.text, "llo w\u{e9}!");
        // Half of a character waits for the rest.
        let mut o = Output::new(64);
        o.push(&[b'a', 0xC3]);
        let c = o.read(0, 100);
        assert_eq!((c.text.as_str(), c.next), ("a", 1));
        o.push(&[0xA9]);
        assert_eq!(o.read(c.next, 100).text, "\u{e9}");
    }
}

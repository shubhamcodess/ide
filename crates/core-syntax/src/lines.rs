//! Conversions between byte offsets and line / UTF-16 column positions.

use serde::{Deserialize, Serialize};

/// A position: 0-based line and column in UTF-16 code units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Pos {
    /// Line, from 0.
    pub line: u32,
    /// Column in UTF-16 code units, from 0.
    pub col: u32,
}

impl Pos {
    /// A position.
    #[must_use]
    pub const fn new(line: u32, col: u32) -> Self {
        Self { line, col }
    }
}

/// A half-open range of positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Range {
    /// Start (inclusive).
    pub start: Pos,
    /// End (exclusive).
    pub end: Pos,
}

/// Byte offsets of line starts for one text.
#[derive(Debug, Clone, Default)]
pub struct LineIndex {
    starts: Vec<usize>,
    len: usize,
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl LineIndex {
    /// Indexes `text`.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let mut starts = Vec::with_capacity(text.len() / 32 + 1);
        starts.push(0);
        starts.extend(
            text.bytes()
                .enumerate()
                .filter(|(_, b)| *b == b'\n')
                .map(|(i, _)| i + 1),
        );
        Self {
            starts,
            len: text.len(),
        }
    }

    /// Number of lines (a trailing newline starts an empty last line).
    #[must_use]
    pub fn line_count(&self) -> u32 {
        to_u32(self.starts.len())
    }

    /// Byte offset where `line` starts, if it exists.
    #[must_use]
    pub fn line_start(&self, line: u32) -> Option<usize> {
        self.starts.get(line as usize).copied()
    }

    /// Byte offset just past the content of `line` (before its newline).
    #[must_use]
    pub fn line_end(&self, text: &str, line: u32) -> Option<usize> {
        let start = self.line_start(line)?;
        let next = self.line_start(line + 1).unwrap_or(self.len);
        let bytes = text.as_bytes();
        let mut end = next.min(bytes.len());
        if end > start && bytes.get(end - 1) == Some(&b'\n') {
            end -= 1;
            if end > start && bytes.get(end - 1) == Some(&b'\r') {
                end -= 1;
            }
        }
        Some(end)
    }

    /// The line containing byte offset `byte`.
    #[must_use]
    pub fn line_of(&self, byte: usize) -> u32 {
        let i = match self.starts.binary_search(&byte) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        to_u32(i)
    }

    /// Position of byte offset `byte` (clamped to the text).
    #[must_use]
    pub fn pos(&self, text: &str, byte: usize) -> Pos {
        let byte = floor_char(text, byte.min(text.len()));
        let line = self.line_of(byte);
        let start = self.starts.get(line as usize).copied().unwrap_or(0);
        let col = text
            .get(start..byte)
            .map_or(0, |s| s.chars().map(char::len_utf16).sum::<usize>());
        Pos::new(line, to_u32(col))
    }

    /// Byte offset of `pos`. A column past the end of the line clamps to the
    /// line end.
    ///
    /// # Errors
    /// [`crate::SyntaxError::OutOfRange`] when the line does not exist.
    pub fn byte(&self, text: &str, pos: Pos) -> Result<usize, crate::SyntaxError> {
        let out = crate::SyntaxError::OutOfRange {
            line: pos.line,
            col: pos.col,
        };
        let start = self.line_start(pos.line).ok_or(out)?;
        let end = self.line_end(text, pos.line).unwrap_or(start);
        let mut col = 0usize;
        let mut at = start;
        for ch in text.get(start..end).unwrap_or_default().chars() {
            if col >= pos.col as usize {
                break;
            }
            col += ch.len_utf16();
            at += ch.len_utf8();
        }
        Ok(at)
    }

    /// tree-sitter point (row, byte column) of byte offset `byte`.
    #[must_use]
    pub fn point(&self, byte: usize) -> tree_sitter::Point {
        let line = self.line_of(byte);
        let start = self.starts.get(line as usize).copied().unwrap_or(0);
        tree_sitter::Point::new(line as usize, byte - start)
    }
}

/// Largest char boundary at or below `i`.
pub(crate) fn floor_char(text: &str, mut i: usize) -> usize {
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_columns_round_trip() {
        let text = "ab\nx😀y\r\nlast";
        let idx = LineIndex::new(text);
        assert_eq!(idx.line_count(), 3);
        let y = text.find('y').unwrap_or_default();
        let p = idx.pos(text, y);
        assert_eq!(p, Pos::new(1, 3));
        assert_eq!(idx.byte(text, p).ok(), Some(y));
        // Column past the end clamps before "\r\n".
        assert_eq!(idx.byte(text, Pos::new(1, 99)).ok(), text.find('\r'));
        assert!(idx.byte(text, Pos::new(7, 0)).is_err());
        assert_eq!(idx.pos(text, text.len()), Pos::new(2, 4));
    }
}

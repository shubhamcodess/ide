//! What the readers share: a place in the text, and saying what was found.

use core_syntax::{Note, Part, Reading, SymbolKind, TokenKind};

/// Longest outlines are cut: nobody scrolls through more.
const MAX_PARTS: usize = 5_000;

pub(crate) struct Scan<'t> {
    pub(crate) text: &'t str,
    pub(crate) at: usize,
    pub(crate) out: Reading,
}

impl<'t> Scan<'t> {
    pub(crate) fn new(text: &'t str) -> Self {
        Self {
            text,
            at: 0,
            out: Reading::default(),
        }
    }

    pub(crate) fn done(&self) -> bool {
        self.at >= self.text.len()
    }

    /// The byte at `i`, or 0 after the end.
    pub(crate) fn byte(&self, i: usize) -> u8 {
        self.text.as_bytes().get(i).copied().unwrap_or(0)
    }

    /// The byte here, or 0 at the end.
    pub(crate) fn here(&self) -> u8 {
        self.byte(self.at)
    }

    /// The byte before this place, or 0 at the start.
    pub(crate) fn before(&self) -> u8 {
        self.at.checked_sub(1).map_or(0, |i| self.byte(i))
    }

    pub(crate) fn rest(&self) -> &'t str {
        self.text.get(self.at..).unwrap_or_default()
    }

    pub(crate) fn slice(&self, from: usize, to: usize) -> &'t str {
        self.text.get(from..to).unwrap_or_default()
    }

    /// Goes on while `f` holds; returns where it began.
    pub(crate) fn while_(&mut self, f: impl Fn(u8) -> bool) -> usize {
        let from = self.at;
        while !self.done() && f(self.here()) {
            self.at += 1;
        }
        from
    }

    /// The end of the line `i` is in, without its line break.
    pub(crate) fn line_end(&self, i: usize) -> usize {
        self.text
            .get(i..)
            .and_then(|t| t.find('\n'))
            .map_or(self.text.len(), |n| i + n)
    }

    pub(crate) fn paint(&mut self, from: usize, to: usize, kind: TokenKind) {
        if from < to {
            self.out.tokens.push((from, to, kind));
        }
    }

    /// Colours the rest of the line as a comment and goes to its end.
    pub(crate) fn comment(&mut self) {
        let end = self.line_end(self.at);
        self.paint(self.at, end, TokenKind::Comment);
        self.at = end;
    }

    pub(crate) fn say(&mut self, start: usize, end: usize, message: impl Into<String>) {
        self.note(start, end, message.into(), false);
    }

    pub(crate) fn warn(&mut self, start: usize, end: usize, message: impl Into<String>) {
        self.note(start, end, message.into(), true);
    }

    fn note(&mut self, start: usize, end: usize, message: String, warning: bool) {
        // Never empty, never in the middle of a character.
        let mut end = end.max(start + 1).min(self.text.len());
        while !self.text.is_char_boundary(end) {
            end += 1;
        }
        let mut start = start.min(end);
        if start == end {
            start = self
                .text
                .get(..end)
                .map_or(0, |t| t.char_indices().next_back().map_or(0, |(i, _)| i));
        }
        self.out.notes.push(Note {
            start,
            end,
            message,
            warning,
        });
    }

    /// Adds an entry to the outline; its range can be ended later.
    pub(crate) fn part(
        &mut self,
        depth: usize,
        kind: SymbolKind,
        name: &str,
        selection: (usize, usize),
        end: usize,
    ) -> Option<usize> {
        if self.out.parts.len() >= MAX_PARTS {
            return None;
        }
        self.out.parts.push(Part {
            name: name.to_owned(),
            detail: String::new(),
            kind,
            depth,
            range: (selection.0, end.max(selection.1)),
            selection,
        });
        Some(self.out.parts.len() - 1)
    }

    pub(crate) fn end_part(&mut self, i: Option<usize>, end: usize) {
        if let Some(p) = i.and_then(|i| self.out.parts.get_mut(i)) {
            p.range.1 = end.max(p.selection.1);
        }
    }

    pub(crate) fn detail(&mut self, i: Option<usize>, text: &str) {
        if let Some(p) = i.and_then(|i| self.out.parts.get_mut(i)) {
            p.detail = short(text);
        }
    }

    /// `${...}` and `$name` between two places.
    pub(crate) fn variables(&mut self, from: usize, to: usize, bare: bool) {
        let mut i = from;
        while i < to {
            if self.byte(i) != b'$' || (i > from && self.byte(i - 1) == b'\\') {
                i += 1;
                continue;
            }
            let end = if self.byte(i + 1) == b'{' {
                match self.slice(i, to).find('}') {
                    Some(n) => i + n + 1,
                    None => break,
                }
            } else if bare {
                let mut e = i + 1;
                while e < to && (self.byte(e).is_ascii_alphanumeric() || self.byte(e) == b'_') {
                    e += 1;
                }
                e
            } else {
                i + 1
            };
            if end > i + 1 {
                self.paint(i, end, TokenKind::Constant);
            }
            i = end;
        }
    }
}

/// Puts what was found in a piece of a text where that piece stands.
pub(crate) fn within(out: &mut Reading, piece: Reading, from: usize) {
    out.tokens.extend(
        piece
            .tokens
            .iter()
            .map(|&(a, b, k)| (a + from, b + from, k)),
    );
    out.folds
        .extend(piece.folds.iter().map(|&(a, b, k)| (a + from, b + from, k)));
    out.notes.extend(piece.notes.into_iter().map(|n| Note {
        start: n.start + from,
        end: n.end + from,
        ..n
    }));
}

/// One line of at most 60 characters.
pub(crate) fn short(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    let mut out: String = line.chars().take(60).collect();
    if out.len() < line.len() {
        out.push('…');
    }
    out
}

/// The known word closest to a mistyped one, when it is close.
pub(crate) fn nearest<'a>(word: &str, known: &[&'a str]) -> Option<&'a str> {
    known
        .iter()
        .map(|k| (distance(word, k), *k))
        .filter(|(d, k)| *d <= 2 && *d <= k.len() / 2)
        .min_by_key(|(d, _)| *d)
        .map(|(_, k)| k)
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut left = i + 1;
        let mut corner = i;
        for (j, y) in b.iter().enumerate() {
            let up = row.get(j + 1).copied().unwrap_or(usize::MAX - 1);
            let new = (corner + usize::from(x != *y)).min(up + 1).min(left + 1);
            corner = up;
            if let Some(cell) = row.get_mut(j) {
                *cell = left;
            }
            left = new;
        }
        if let Some(cell) = row.get_mut(b.len()) {
            *cell = left;
        }
    }
    row.last().copied().unwrap_or(0)
}

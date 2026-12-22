//! Languages read by a small reader of their own instead of a grammar:
//! configuration files and scripts. One pass over the text gives colours,
//! outline, folds and what is wrong.

use crate::document::{SyntaxIssue, TextEdit};
use crate::folding::{FoldKind, FoldRange};
use crate::highlight::{Token, TokenKind};
use crate::lines::{LineIndex, Pos, Range};
use crate::symbols::{OutlineItem, SymbolDef, SymbolKind, flatten};
use crate::{MAX_SOURCE_BYTES, SyntaxError};

/// Most problems reported per document.
const MAX_ISSUES: usize = 50;

/// One entry of the outline, as byte ranges; `depth` nests it under the ones before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Name.
    pub name: String,
    /// Short detail.
    pub detail: String,
    /// Kind.
    pub kind: SymbolKind,
    /// 0 at the top.
    pub depth: usize,
    /// The whole entry.
    pub range: (usize, usize),
    /// Its name.
    pub selection: (usize, usize),
}

/// Something wrong, or doubtful.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// First byte.
    pub start: usize,
    /// End byte.
    pub end: usize,
    /// In words.
    pub message: String,
    /// Doubtful only: the file still works.
    pub warning: bool,
}

/// What a reader found in a text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reading {
    /// Coloured byte ranges; a later one wins over an earlier one it overlaps.
    pub tokens: Vec<(usize, usize, TokenKind)>,
    /// The outline, in order.
    pub parts: Vec<Part>,
    /// Byte ranges that fold.
    pub folds: Vec<(usize, usize, FoldKind)>,
    /// Problems.
    pub notes: Vec<Note>,
}

/// A language with a reader of its own.
#[derive(Debug, Clone, Copy)]
pub struct PlainLanguage {
    /// Stable id.
    pub id: &'static str,
    /// Whether a file of this name (lower case, without folders) is in it.
    pub takes: fn(&str) -> bool,
    /// The reader.
    pub read: fn(&str) -> Reading,
}

/// An open text of such a language.
#[derive(Debug)]
pub struct PlainDocument {
    lang: PlainLanguage,
    text: String,
    lines: LineIndex,
    reading: Reading,
    /// `reading.tokens` as runs that do not overlap or span lines.
    tokens: Vec<Token>,
}

fn check_size(len: usize) -> Result<(), SyntaxError> {
    if len > MAX_SOURCE_BYTES {
        return Err(SyntaxError::TooLarge {
            size: len,
            max: MAX_SOURCE_BYTES,
        });
    }
    Ok(())
}

impl PlainDocument {
    /// Reads `text`.
    ///
    /// # Errors
    /// Too large.
    pub fn new(lang: PlainLanguage, text: String) -> Result<Self, SyntaxError> {
        check_size(text.len())?;
        let reading = (lang.read)(&text);
        let lines = LineIndex::new(&text);
        let tokens = crate::highlight::plain(&text, &lines, &reading.tokens);
        Ok(Self {
            lang,
            text,
            lines,
            reading,
            tokens,
        })
    }

    /// The language's id.
    #[must_use]
    pub fn id(&self) -> &'static str {
        self.lang.id
    }

    /// Current text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Applies edits in order; all or none.
    ///
    /// # Errors
    /// A position outside the document, or too large.
    pub fn edit(&mut self, edits: &[TextEdit]) -> Result<(), SyntaxError> {
        let mut text = self.text.clone();
        for e in edits {
            let lines = LineIndex::new(&text);
            let start = lines.byte(&text, e.range.start)?;
            let end = lines.byte(&text, e.range.end)?.max(start);
            text.replace_range(start..end, &e.text);
        }
        *self = Self::new(self.lang, text)?;
        Ok(())
    }

    /// Colours of the whole text.
    #[must_use]
    pub fn tokens(&self) -> Vec<Token> {
        self.tokens.clone()
    }

    /// Colours of lines `first..=last`.
    #[must_use]
    pub fn tokens_in_lines(&self, first: u32, last: u32) -> Vec<Token> {
        let from = self.tokens.partition_point(|t| t.start.line < first);
        self.tokens
            .iter()
            .skip(from)
            .take_while(|t| t.start.line <= last)
            .copied()
            .collect()
    }

    fn range(&self, (start, end): (usize, usize)) -> Range {
        Range {
            start: self.pos(start),
            end: self.pos(end),
        }
    }

    fn pos(&self, byte: usize) -> Pos {
        self.lines.pos(&self.text, byte)
    }

    /// Nested outline.
    #[must_use]
    pub fn outline(&self) -> Vec<OutlineItem> {
        let mut top: Vec<OutlineItem> = Vec::new();
        // The open entries, outermost first.
        let mut open: Vec<(usize, OutlineItem)> = Vec::new();
        let close = |open: &mut Vec<(usize, OutlineItem)>, top: &mut Vec<OutlineItem>| {
            if let Some((_, item)) = open.pop() {
                match open.last_mut() {
                    Some((_, parent)) => parent.children.push(item),
                    None => top.push(item),
                }
            }
        };
        for p in &self.reading.parts {
            while open.last().is_some_and(|(d, _)| *d >= p.depth) {
                close(&mut open, &mut top);
            }
            open.push((
                p.depth,
                OutlineItem {
                    name: p.name.clone(),
                    kind: p.kind,
                    detail: p.detail.clone(),
                    range: self.range(p.range),
                    selection: self.range(p.selection),
                    children: Vec::new(),
                    generated: false,
                },
            ));
        }
        while !open.is_empty() {
            close(&mut open, &mut top);
        }
        top
    }

    /// Flat declarations with their containers.
    #[must_use]
    pub fn symbols(&self) -> Vec<SymbolDef> {
        flatten(&self.outline())
    }

    /// Folding ranges.
    #[must_use]
    pub fn folding(&self) -> Vec<FoldRange> {
        let mut out: Vec<FoldRange> = self
            .reading
            .folds
            .iter()
            .map(|&(s, e, kind)| FoldRange {
                start: self.pos(s),
                end: self.pos(e),
                kind,
            })
            .filter(|f| f.end.line > f.start.line)
            .collect();
        out.sort_by_key(|f| (f.start, f.end));
        out.dedup();
        out
    }

    /// Problems, in the order of the text (at most 50).
    #[must_use]
    pub fn issues(&self) -> Vec<SyntaxIssue> {
        let mut notes: Vec<&Note> = self.reading.notes.iter().collect();
        notes.sort_by_key(|n| (n.start, n.end));
        notes
            .into_iter()
            .take(MAX_ISSUES)
            .map(|n| SyntaxIssue {
                range: self.range((n.start, n.end)),
                message: n.message.clone(),
                severity: n.warning.then(|| "warning".to_owned()),
            })
            .collect()
    }
}

//! A parsed document that is kept up to date with incremental edits.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tree_sitter::{InputEdit, Parser, Tree};

use crate::folding::{self, FoldRange};
use crate::highlight::{self, Token};
use crate::imports::{self, FileInfo, Reference};
use crate::language::Language;
use crate::lines::{LineIndex, Pos, Range};
use crate::symbols::{self, OutlineItem, SymbolDef};
use crate::{MAX_SOURCE_BYTES, SyntaxError};

/// A text replacement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextEdit {
    /// Range to replace (in the document as it is when this edit applies).
    pub range: Range,
    /// Replacement text.
    pub text: String,
}

/// A syntax error found by the parser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyntaxIssue {
    /// Where.
    pub range: Range,
    /// What.
    pub message: String,
    /// `warning` when the file still works; an error when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
}

/// Most syntax issues reported per document.
const MAX_ISSUES: usize = 50;

/// Source text with its syntax tree.
pub struct Document {
    lang: Arc<Language>,
    parser: Parser,
    text: String,
    tree: Tree,
    lines: LineIndex,
    version: u64,
    /// The last parse saw a prepared copy of the text, so its tree cannot
    /// seed an incremental parse.
    prepared: bool,
}

/// Parses `text` (or the language's prepared copy of it). Returns the tree
/// and whether a prepared copy was used.
fn parse(
    parser: &mut Parser,
    lang: &Language,
    text: &str,
    old: Option<&Tree>,
) -> Result<(Tree, bool), SyntaxError> {
    let fail = || SyntaxError::Parse {
        language: lang.id().to_owned(),
    };
    match lang.prepared(text) {
        Some(t) => parser
            .parse(&t, None)
            .map(|tree| (tree, true))
            .ok_or_else(fail),
        None => parser
            .parse(text, old)
            .map(|tree| (tree, false))
            .ok_or_else(fail),
    }
}

impl std::fmt::Debug for Document {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Document")
            .field("lang", &self.lang.id())
            .field("bytes", &self.text.len())
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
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

impl Document {
    /// Parses `text`.
    ///
    /// # Errors
    /// Too large, or the parser failed.
    pub fn new(lang: Arc<Language>, text: String) -> Result<Self, SyntaxError> {
        check_size(text.len())?;
        let mut parser = lang.parser()?;
        let (tree, prepared) = parse(&mut parser, &lang, &text, None)?;
        let lines = LineIndex::new(&text);
        Ok(Self {
            lang,
            parser,
            text,
            tree,
            lines,
            version: 1,
            prepared,
        })
    }

    /// Language.
    #[must_use]
    pub fn language(&self) -> &Arc<Language> {
        &self.lang
    }

    /// Current text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Version, incremented by every edit.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Line index of the current text.
    #[must_use]
    pub fn lines(&self) -> &LineIndex {
        &self.lines
    }

    /// Applies edits in order and reparses incrementally. Either all edits
    /// apply or none does.
    ///
    /// # Errors
    /// A position outside the document, too large, or a parser failure.
    pub fn edit(&mut self, edits: &[TextEdit]) -> Result<(), SyntaxError> {
        let mut text = self.text.clone();
        let mut lines = self.lines.clone();
        let mut tree = self.tree.clone();
        for e in edits {
            let start = lines.byte(&text, e.range.start)?;
            let old_end = lines.byte(&text, e.range.end)?.max(start);
            let start_position = lines.point(start);
            let old_end_position = lines.point(old_end);
            text.replace_range(start..old_end, &e.text);
            check_size(text.len())?;
            lines = LineIndex::new(&text);
            let new_end = start + e.text.len();
            tree.edit(&InputEdit {
                start_byte: start,
                old_end_byte: old_end,
                new_end_byte: new_end,
                start_position,
                old_end_position,
                new_end_position: lines.point(new_end),
            });
        }
        let old = (!self.prepared).then_some(&tree);
        let (tree, prepared) = parse(&mut self.parser, &self.lang, &text, old)?;
        self.text = text;
        self.lines = lines;
        self.tree = tree;
        self.prepared = prepared;
        self.version += 1;
        Ok(())
    }

    /// Replaces the whole text (full reparse).
    ///
    /// # Errors
    /// Too large or a parser failure.
    pub fn replace(&mut self, text: String) -> Result<(), SyntaxError> {
        check_size(text.len())?;
        let (tree, prepared) = parse(&mut self.parser, &self.lang, &text, None)?;
        self.lines = LineIndex::new(&text);
        self.text = text;
        self.tree = tree;
        self.prepared = prepared;
        self.version += 1;
        Ok(())
    }

    /// Highlight tokens for the whole document.
    #[must_use]
    pub fn tokens(&self) -> Vec<Token> {
        highlight::tokens(
            &self.lang,
            &self.tree,
            &self.text,
            &self.lines,
            0,
            self.text.len(),
        )
    }

    /// Highlight tokens for lines `first..=last` (for the visible part of a
    /// large file).
    #[must_use]
    pub fn tokens_in_lines(&self, first: u32, last: u32) -> Vec<Token> {
        let Some(from) = self.lines.line_start(first) else {
            return Vec::new();
        };
        let to = self
            .lines
            .line_start(last.saturating_add(1))
            .unwrap_or(self.text.len());
        highlight::tokens(&self.lang, &self.tree, &self.text, &self.lines, from, to)
    }

    /// Nested outline.
    #[must_use]
    pub fn outline(&self) -> Vec<OutlineItem> {
        symbols::outline(&self.lang, &self.tree, &self.text, &self.lines)
    }

    /// Flat declarations with their containers.
    #[must_use]
    pub fn symbols(&self) -> Vec<SymbolDef> {
        symbols::flatten(&self.outline())
    }

    /// Folding ranges.
    #[must_use]
    pub fn folding(&self) -> Vec<FoldRange> {
        folding::folds(&self.lang, &self.tree, &self.text, &self.lines)
    }

    /// Syntax errors and missing tokens (at most 50).
    #[must_use]
    pub fn issues(&self) -> Vec<SyntaxIssue> {
        if let Some(check) = self.lang.check {
            return check(&self.text)
                .into_iter()
                .take(MAX_ISSUES)
                .map(|f| SyntaxIssue {
                    range: Range {
                        start: self.lines.pos(&self.text, f.start),
                        end: self.lines.pos(&self.text, f.end),
                    },
                    message: f.message,
                    severity: None,
                })
                .collect();
        }
        let mut out = Vec::new();
        if !self.tree.root_node().has_error() {
            return out;
        }
        let mut cursor = self.tree.walk();
        loop {
            let node = cursor.node();
            let descend = node.has_error() && !node.is_error();
            if node.is_error() || node.is_missing() {
                let message = if node.is_missing() {
                    format!("missing `{}`", node.kind())
                } else {
                    "syntax error".to_owned()
                };
                out.push(SyntaxIssue {
                    range: Range {
                        start: self.lines.pos(&self.text, node.start_byte()),
                        end: self.lines.pos(&self.text, node.end_byte()),
                    },
                    message,
                    severity: None,
                });
                if out.len() >= MAX_ISSUES {
                    break;
                }
            }
            if descend && cursor.goto_first_child() {
                continue;
            }
            if cursor.goto_next_sibling() {
                continue;
            }
            let mut done = true;
            while cursor.goto_parent() {
                if cursor.goto_next_sibling() {
                    done = false;
                    break;
                }
            }
            if done {
                break;
            }
        }
        out
    }

    /// Package and imports.
    #[must_use]
    pub fn file_info(&self) -> FileInfo {
        imports::file_info(&self.lang, &self.tree, &self.text)
    }

    /// The name at `pos` and its qualifier, if `pos` is on a name.
    #[must_use]
    pub fn reference_at(&self, pos: Pos) -> Option<Reference> {
        imports::reference_at(&self.lang, &self.tree, &self.text, &self.lines, pos)
    }

    /// The type of what is before the dot at `pos` (Java; `None` when the file
    /// alone does not tell).
    #[must_use]
    pub fn receiver_type(&self, pos: Pos) -> Option<String> {
        if self.lang.id() != "java" {
            return None;
        }
        let at = self.lines.byte(&self.text, pos).ok()?;
        crate::receiver::type_at(&self.tree, &self.text, at)
    }

    /// The class whose Lombok builder is being filled at `pos` (Java).
    #[must_use]
    pub fn builder_type(&self, pos: Pos) -> Option<String> {
        if self.lang.id() != "java" {
            return None;
        }
        let at = self.lines.byte(&self.text, pos).ok()?;
        crate::receiver::builder_at(&self.text, at)
    }

    /// The superclass of a class declared in this file (Java).
    #[must_use]
    pub fn superclass(&self, class: &str) -> Option<String> {
        crate::receiver::superclass(&self.tree, &self.text, class)
    }

    /// The ranges a selection grows through, the closest first.
    ///
    /// # Errors
    /// The position is outside the text.
    pub fn around(&self, range: Range) -> Result<Vec<Range>, SyntaxError> {
        let from = self.lines.byte(&self.text, range.start)?;
        let to = self.lines.byte(&self.text, range.end)?;
        Ok(crate::around::around(
            &self.tree,
            &self.text,
            &self.lines,
            from,
            to,
        ))
    }

    /// The values that end at `pos`, the shortest first.
    ///
    /// # Errors
    /// The position is outside the text.
    pub fn ending_at(&self, pos: Pos) -> Result<Vec<crate::Ending>, SyntaxError> {
        let at = self.lines.byte(&self.text, pos)?;
        Ok(crate::around::ending_at(
            &self.tree,
            &self.text,
            &self.lines,
            at,
        ))
    }

    /// Position of a byte offset.
    #[must_use]
    pub fn pos(&self, byte: usize) -> Pos {
        self.lines.pos(&self.text, byte)
    }
}

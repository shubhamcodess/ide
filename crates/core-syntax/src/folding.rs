//! Folding ranges.

use serde::{Deserialize, Serialize};
use tree_sitter::{QueryCursor, StreamingIterator, Tree};

use crate::language::Language;
use crate::lines::{LineIndex, Pos};

/// Kind of fold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FoldKind {
    /// A block, body or literal.
    Region,
    /// A block comment.
    Comment,
    /// A run of imports.
    Imports,
}

/// A foldable range spanning at least two lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoldRange {
    /// Start of the folded node.
    pub start: Pos,
    /// End of the folded node.
    pub end: Pos,
    /// Kind.
    pub kind: FoldKind,
}

pub(crate) fn folds(lang: &Language, tree: &Tree, text: &str, lines: &LineIndex) -> Vec<FoldRange> {
    let mut cursor = QueryCursor::new();
    let mut raw: Vec<(usize, usize, FoldKind)> = Vec::new();
    let mut matches = cursor.matches(&lang.folds, tree.root_node(), text.as_bytes());
    while let Some(m) = matches.next() {
        for cap in m.captures() {
            if let Some(Some(kind)) = lang.fold_kinds.get(cap.index as usize) {
                raw.push((cap.node.start_byte(), cap.node.end_byte(), *kind));
            }
        }
    }
    raw.sort_unstable();
    raw.dedup();

    let mut out: Vec<FoldRange> = Vec::new();
    let mut imports: Option<(usize, usize)> = None;
    let push = |s: usize, e: usize, kind: FoldKind, out: &mut Vec<FoldRange>| {
        let (start, end) = (lines.pos(text, s), lines.pos(text, e));
        if end.line > start.line {
            out.push(FoldRange { start, end, kind });
        }
    };
    for (s, e, kind) in raw {
        if kind == FoldKind::Imports {
            imports = match imports {
                // Merge when only blank lines or comments-free whitespace
                // separate two imports.
                Some((is, ie))
                    if text
                        .get(ie..s)
                        .is_some_and(|gap| gap.chars().all(char::is_whitespace)) =>
                {
                    Some((is, e))
                }
                Some((is, ie)) => {
                    push(is, ie, FoldKind::Imports, &mut out);
                    Some((s, e))
                }
                None => Some((s, e)),
            };
        } else {
            push(s, e, kind, &mut out);
        }
    }
    if let Some((is, ie)) = imports {
        push(is, ie, FoldKind::Imports, &mut out);
    }
    out.sort_by_key(|f| (f.start, f.end));
    out
}

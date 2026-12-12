//! Diffs for the editor gutter, the review view and the git panel.
//!
//! Line diffs use the patience algorithm with a deadline, so a huge file
//! degrades to a coarser diff instead of stalling. Changed line pairs carry
//! word-level ranges to emphasise.

use std::time::Duration;

use serde::Serialize;
use similar::{Algorithm, ChangeTag, TextDiff};

/// Inputs larger than this are compared as "binary or too large".
pub(crate) const MAX_DIFF_BYTES: usize = 8 * 1024 * 1024;

/// One line of a hunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct DiffLine {
    /// ` ` context, `-` removed, `+` added.
    pub(crate) kind: char,
    /// Line in the old text (0-based), when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) old: Option<u32>,
    /// Line in the new text (0-based), when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) new: Option<u32>,
    /// Text without the line ending.
    pub(crate) text: String,
    /// Changed character ranges within the line, `[start, end)` in UTF-16.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) emphasis: Vec<(u32, u32)>,
}

/// A group of changes with context.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Hunk {
    pub(crate) old_start: u32,
    pub(crate) old_lines: u32,
    pub(crate) new_start: u32,
    pub(crate) new_lines: u32,
    pub(crate) lines: Vec<DiffLine>,
}

/// Result of comparing two texts.
#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct TextDiffResult {
    pub(crate) hunks: Vec<Hunk>,
    pub(crate) added: u32,
    pub(crate) removed: u32,
    /// Either side is binary or too large; no hunks.
    pub(crate) binary: bool,
}

fn n(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

fn utf16(s: &str) -> u32 {
    n(s.chars().map(char::len_utf16).sum())
}

/// Compares two texts with `context` lines around each change.
pub(crate) fn texts(old: &str, new: &str, context: usize) -> TextDiffResult {
    if old.len() > MAX_DIFF_BYTES
        || new.len() > MAX_DIFF_BYTES
        || old.contains('\0')
        || new.contains('\0')
    {
        return TextDiffResult {
            binary: true,
            ..TextDiffResult::default()
        };
    }
    let diff = TextDiff::configure()
        .algorithm(Algorithm::Patience)
        .timeout(Duration::from_millis(500))
        .diff_lines(old, new);
    let mut out = TextDiffResult::default();
    for group in diff.grouped_ops(context) {
        let (Some(first), Some(last)) = (group.first(), group.last()) else {
            continue;
        };
        let old_r = first.old_range().start..last.old_range().end;
        let new_r = first.new_range().start..last.new_range().end;
        let mut lines = Vec::new();
        for op in &group {
            for change in diff.iter_inline_changes(op) {
                let kind = match change.tag() {
                    ChangeTag::Equal => ' ',
                    ChangeTag::Delete => '-',
                    ChangeTag::Insert => '+',
                };
                let mut text = String::new();
                let mut emphasis = Vec::new();
                for (emph, part) in change.iter_strings_lossy() {
                    let start = utf16(&text);
                    text.push_str(&part);
                    if emph {
                        let trimmed = part.trim_end_matches(['\n', '\r']);
                        if !trimmed.is_empty() {
                            emphasis.push((start, start + utf16(trimmed)));
                        }
                    }
                }
                let text = text.trim_end_matches(['\n', '\r']).to_owned();
                // A wholly changed line needs no emphasis.
                if emphasis.len() == 1 && emphasis.first() == Some(&(0, utf16(&text))) {
                    emphasis.clear();
                }
                match kind {
                    '+' => out.added += 1,
                    '-' => out.removed += 1,
                    _ => {}
                }
                lines.push(DiffLine {
                    kind,
                    old: change.old_index().map(n),
                    new: change.new_index().map(n),
                    text,
                    emphasis,
                });
            }
        }
        out.hunks.push(Hunk {
            old_start: n(old_r.start),
            old_lines: n(old_r.len()),
            new_start: n(new_r.start),
            new_lines: n(new_r.len()),
            lines,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunks_and_emphasis() {
        let old = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n";
        let new = "a\nb\nC!\nd\ne\nf\ng\nh\ni\nj\nk\n";
        let d = texts(old, new, 1);
        assert_eq!((d.added, d.removed), (2, 1));
        assert_eq!(d.hunks.len(), 2);
        let h = &d.hunks[0];
        assert_eq!(
            (h.old_start, h.old_lines, h.new_start, h.new_lines),
            (1, 3, 1, 3)
        );
        let kinds: String = h.lines.iter().map(|l| l.kind).collect();
        assert_eq!(kinds, " -+ ");
        assert_eq!(h.lines[2].text, "C!");
        assert_eq!(h.lines[2].new, Some(2));

        let d = texts(
            "let total = price * qty;\n",
            "let total = price * quantity;\n",
            3,
        );
        let added = d.hunks[0]
            .lines
            .iter()
            .find(|l| l.kind == '+')
            .unwrap_or_else(|| unreachable!());
        assert_eq!(
            added.emphasis,
            vec![(20, 29)],
            "`quantity;` replaces `qty;`"
        );

        assert!(texts("a\0b", "c", 3).binary);
        assert!(texts("same\n", "same\n", 3).hunks.is_empty());
    }
}

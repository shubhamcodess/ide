//! Highlight tokens.
//!
//! Captures are painted onto a per-byte map: larger ranges first, then
//! smaller ones, so nested captures win; for identical ranges the earlier
//! query pattern wins. The map is then cut into runs that never span a
//! line, which is the shape editors want.

use serde::{Deserialize, Serialize};
use tree_sitter::{QueryCursor, StreamingIterator, Tree};

use crate::language::Language;
use crate::lines::{LineIndex, Pos};

/// Token kinds. The numeric value is the wire value in encoded tokens and
/// is stable; new kinds are only appended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum TokenKind {
    /// Language keyword.
    Keyword = 0,
    /// Type name.
    Type = 1,
    /// Function or method name.
    Function = 2,
    /// Field or property.
    Property = 3,
    /// Parameter.
    Parameter = 4,
    /// String or character literal.
    String = 5,
    /// Escape sequence or interpolation delimiter.
    Escape = 6,
    /// Numeric literal.
    Number = 7,
    /// Comment.
    Comment = 8,
    /// Annotation.
    Annotation = 9,
    /// Constant, enum member, `true`, `false`, `null`.
    Constant = 10,
    /// Package or import path.
    Namespace = 11,
    /// Label.
    Label = 12,
}

impl TokenKind {
    /// Every kind, in wire order.
    pub const ALL: [Self; 13] = [
        Self::Keyword,
        Self::Type,
        Self::Function,
        Self::Property,
        Self::Parameter,
        Self::String,
        Self::Escape,
        Self::Number,
        Self::Comment,
        Self::Annotation,
        Self::Constant,
        Self::Namespace,
        Self::Label,
    ];

    /// Capture name used in queries.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Keyword => "keyword",
            Self::Type => "type",
            Self::Function => "function",
            Self::Property => "property",
            Self::Parameter => "parameter",
            Self::String => "string",
            Self::Escape => "escape",
            Self::Number => "number",
            Self::Comment => "comment",
            Self::Annotation => "annotation",
            Self::Constant => "constant",
            Self::Namespace => "namespace",
            Self::Label => "label",
        }
    }

    /// Kind for a capture name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.get(usize::from(v)).copied()
    }
}

/// What a highlight capture does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Paint {
    Kind(TokenKind),
    Clear,
}

/// One highlighted run, always within a single line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Token {
    /// Start.
    pub start: Pos,
    /// Length in UTF-16 code units.
    pub len: u32,
    /// Kind.
    pub kind: TokenKind,
}

const NONE: u8 = u8::MAX;

/// Tokens of `text` between byte offsets `from..to`.
pub(crate) fn tokens(
    lang: &Language,
    tree: &Tree,
    text: &str,
    lines: &LineIndex,
    from: usize,
    to: usize,
) -> Vec<Token> {
    if from >= to {
        return Vec::new();
    }
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(from..to);
    let mut spans: Vec<(usize, usize, usize, Paint)> = Vec::new();
    let mut matches = cursor.matches(&lang.highlights, tree.root_node(), text.as_bytes());
    while let Some(m) = matches.next() {
        for cap in m.captures() {
            let Some(Some(paint)) = lang.paints.get(cap.index as usize) else {
                continue;
            };
            let (s, e) = (cap.node.start_byte().max(from), cap.node.end_byte().min(to));
            if s < e {
                spans.push((s, e, m.pattern_index, *paint));
            }
        }
    }
    // Larger first; for equal size, later patterns first so earlier ones
    // paint last and win.
    spans.sort_by(|a, b| (b.1 - b.0).cmp(&(a.1 - a.0)).then(b.2.cmp(&a.2)));
    let mut map = vec![NONE; to - from];
    for (s, e, _, paint) in spans {
        let v = match paint {
            Paint::Kind(k) => k as u8,
            Paint::Clear => NONE,
        };
        if let Some(slot) = map.get_mut(s - from..e - from) {
            slot.fill(v);
        }
    }
    if let Some(extra) = lang.extra_tokens {
        let comment = TokenKind::Comment as u8;
        for (s, e, kind) in extra(text) {
            let (s, e) = (s.max(from), e.min(to));
            if s < e
                && let Some(slot) = map.get_mut(s - from..e - from)
                && slot.first() != Some(&comment)
            {
                slot.fill(kind as u8);
            }
        }
    }
    runs(text, lines, from, to, &map)
}

/// Runs of a reader's ranges; later ones win.
pub(crate) fn plain(
    text: &str,
    lines: &LineIndex,
    spans: &[(usize, usize, TokenKind)],
) -> Vec<Token> {
    let mut map = vec![NONE; text.len()];
    for &(s, e, kind) in spans {
        if let Some(slot) = map.get_mut(s..e) {
            slot.fill(kind as u8);
        }
    }
    runs(text, lines, 0, text.len(), &map)
}

fn runs(text: &str, lines: &LineIndex, from: usize, to: usize, map: &[u8]) -> Vec<Token> {
    let mut out = Vec::new();
    let start_pos = lines.pos(text, from);
    let (mut line, mut col) = (start_pos.line, start_pos.col);
    // Current run: (start pos, len16, kind).
    let mut cur: Option<(Pos, u32, u8)> = None;
    let flush = |cur: &mut Option<(Pos, u32, u8)>, out: &mut Vec<Token>| {
        if let Some((start, len, k)) = cur.take()
            && len > 0
            && let Some(kind) = TokenKind::from_u8(k)
        {
            out.push(Token { start, len, kind });
        }
    };
    for (off, ch) in text.get(from..to).unwrap_or_default().char_indices() {
        let k = map.get(off).copied().unwrap_or(NONE);
        if ch == '\n' || ch == '\r' {
            flush(&mut cur, &mut out);
            if ch == '\n' {
                line += 1;
                col = 0;
            }
            continue;
        }
        let w = u32::try_from(ch.len_utf16()).unwrap_or(1);
        match &mut cur {
            Some((_, len, ck)) if *ck == k => *len += w,
            _ => {
                flush(&mut cur, &mut out);
                if k != NONE {
                    cur = Some((Pos::new(line, col), w, k));
                }
            }
        }
        col += w;
    }
    flush(&mut cur, &mut out);
    out
}

/// Encodes tokens as `[delta_line, delta_col, len, kind]` quadruples, the
/// compact form also used by LSP semantic tokens: `delta_col` is relative
/// to the previous token when both are on the same line.
#[must_use]
pub fn encode(tokens: &[Token]) -> Vec<u32> {
    let mut out = Vec::with_capacity(tokens.len() * 4);
    let (mut pl, mut pc) = (0u32, 0u32);
    for t in tokens {
        let dl = t.start.line - pl;
        let dc = if dl == 0 {
            t.start.col - pc
        } else {
            t.start.col
        };
        out.extend_from_slice(&[dl, dc, t.len, t.kind as u32]);
        pl = t.start.line;
        pc = t.start.col;
    }
    out
}

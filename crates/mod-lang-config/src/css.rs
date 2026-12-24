//! CSS, SCSS and Less: selectors, names and values, and the brace that is missing.

use core_syntax::{FoldKind, Reading, SymbolKind, TokenKind};

use crate::scan::Scan;

pub(crate) fn css(text: &str) -> Reading {
    read(text, false)
}
pub(crate) fn nested(text: &str) -> Reading {
    read(text, true)
}

const fn name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b >= 0x80
}

/// `slashes`: `//` starts a comment, as in SCSS and Less.
fn read(text: &str, slashes: bool) -> Reading {
    let mut s = Scan::new(text);
    let mut open: Vec<(usize, Option<usize>)> = Vec::new();
    loop {
        s.while_(|b| b.is_ascii_whitespace() || b == b';');
        if s.done() {
            break;
        }
        let at = s.at;
        if comment(&mut s, slashes) {
            continue;
        }
        if s.here() == b'}' {
            if let Some((from, part)) = open.pop() {
                s.out.folds.push((from, at, FoldKind::Region));
                s.end_part(part, at + 1);
            } else {
                s.say(at, at + 1, "This } closes nothing");
            }
            s.at += 1;
            continue;
        }
        // Up to `{` it is a rule, up to `;` or `}` a declaration.
        let (end, block) = statement(&s, slashes);
        if block {
            let said = s
                .slice(at, end)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let part = s.part(
                open.len(),
                SymbolKind::Element,
                &crate::scan::short(&said),
                (at, at + s.slice(at, end).trim_end().len()),
                end,
            );
            if s.here() == b'@' {
                values(&mut s, end, slashes);
            } else {
                selector(&mut s, end, slashes);
            }
            open.push((end, part));
            s.at = end + 1;
        } else {
            let word = s.while_(|b| name(b) || matches!(b, b'$' | b'@' | b'*'));
            let to = s.at;
            if s.slice(to, end).trim_start().starts_with(':') {
                let own = s.slice(word, to).starts_with(['$', '@'])
                    || s.slice(word, to).starts_with("--");
                s.paint(
                    word,
                    to,
                    if own {
                        TokenKind::Constant
                    } else {
                        TokenKind::Property
                    },
                );
            } else {
                s.at = at;
            }
            values(&mut s, end, slashes);
            s.at = end.max(at + 1);
        }
    }
    for (from, part) in open.into_iter().rev() {
        s.end_part(part, text.len());
        s.say(from, from + 1, "This { is never closed");
    }
    s.out
}

fn comment(s: &mut Scan<'_>, slashes: bool) -> bool {
    let at = s.at;
    if s.rest().starts_with("/*") {
        let end = s.slice(at + 2, s.text.len()).find("*/");
        if end.is_none() {
            s.say(at, at + 2, "This comment is never closed");
        }
        s.at = end.map_or(s.text.len(), |n| at + n + 4);
        s.paint(at, s.at, TokenKind::Comment);
        s.out.folds.push((at, s.at, FoldKind::Comment));
        return true;
    }
    if slashes && s.rest().starts_with("//") {
        s.comment();
        return true;
    }
    false
}

/// Where the statement here ends, and whether a block follows.
fn statement(s: &Scan<'_>, slashes: bool) -> (usize, bool) {
    let mut i = s.at;
    let mut deep = 0_usize;
    while i < s.text.len() {
        match s.byte(i) {
            b'"' | b'\'' => i = text_end(s, i) - 1,
            b'/' if s.byte(i + 1) == b'*' => {
                i = s
                    .slice(i, s.text.len())
                    .find("*/")
                    .map_or(s.text.len(), |n| i + n + 1);
            }
            b'/' if slashes && s.byte(i + 1) == b'/' && s.byte(i.saturating_sub(1)) != b':' => {
                i = s.line_end(i);
            }
            b'(' => deep += 1,
            b')' => deep = deep.saturating_sub(1),
            // `#{$x}` in SCSS is part of a name.
            b'#' if s.byte(i + 1) == b'{' => {
                i = s
                    .slice(i, s.text.len())
                    .find('}')
                    .map_or(s.text.len(), |n| i + n);
            }
            b'{' if deep == 0 => return (i, true),
            b';' | b'}' if deep == 0 => return (i, false),
            _ => {}
        }
        i += 1;
    }
    (s.text.len(), false)
}

fn text_end(s: &Scan<'_>, from: usize) -> usize {
    let q = s.byte(from);
    let end = s.line_end(from);
    let mut i = from + 1;
    while i < end && s.byte(i) != q {
        i += if s.byte(i) == b'\\' { 2 } else { 1 };
    }
    (i + 1).min(end).max(from + 1)
}

fn selector(s: &mut Scan<'_>, end: usize, slashes: bool) {
    while s.at < end {
        let at = s.at;
        if comment(s, slashes) {
            continue;
        }
        let kind = match s.here() {
            b'.' | b'%' => TokenKind::Type,
            b'#' => TokenKind::Constant,
            b':' => {
                s.while_(|b| b == b':');
                s.while_(name);
                s.paint(at, s.at, TokenKind::Annotation);
                continue;
            }
            b'"' | b'\'' => {
                s.at = text_end(s, at);
                s.paint(at, s.at, TokenKind::String);
                continue;
            }
            b'[' => TokenKind::Property,
            b if name(b) => {
                s.while_(name);
                s.paint(at, s.at, TokenKind::Keyword);
                continue;
            }
            _ => {
                s.at += 1;
                continue;
            }
        };
        s.at += 1;
        s.while_(name);
        s.paint(at, s.at, kind);
    }
}

fn values(s: &mut Scan<'_>, end: usize, slashes: bool) {
    while s.at < end {
        let at = s.at;
        let b = s.here();
        if b == b'/' && s.byte(at.saturating_sub(1)) != b':' && comment(s, slashes) {
            continue;
        }
        if b == b'"' || b == b'\'' {
            s.at = text_end(s, at);
            s.paint(at, s.at, TokenKind::String);
        } else if b == b'#' && s.byte(at + 1).is_ascii_hexdigit() {
            s.at += 1;
            s.while_(name);
            s.paint(at, s.at, TokenKind::Number);
        } else if b.is_ascii_digit() || (b == b'.' && s.byte(at + 1).is_ascii_digit()) {
            s.while_(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'%');
            s.paint(at, s.at, TokenKind::Number);
        } else if matches!(b, b'$' | b'@' | b'!') || (b == b'-' && s.byte(at + 1) == b'-') {
            s.at += 1;
            s.while_(name);
            let kind = match b {
                b'$' | b'-' => TokenKind::Constant,
                _ => TokenKind::Keyword,
            };
            s.paint(at, s.at, kind);
        } else if name(b) {
            s.while_(name);
            if s.here() == b'(' {
                s.paint(at, s.at, TokenKind::Function);
                if s.slice(at, s.at).eq_ignore_ascii_case("url")
                    && !matches!(s.byte(s.at + 1), b'"' | b'\'')
                {
                    let from = s.at + 1;
                    s.at = s.slice(from, end).find(')').map_or(end, |n| from + n);
                    s.paint(from, s.at, TokenKind::String);
                }
            }
        } else {
            s.at += 1;
        }
    }
}

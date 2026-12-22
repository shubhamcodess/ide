//! TOML, checked by the parser we have, and INI files, which have no rules to check.

use core_syntax::{FoldKind, Reading, SymbolKind, TokenKind};

use crate::scan::Scan;

pub(crate) fn read(text: &str) -> Reading {
    let mut s = scan(text, true);
    if let Err(e) = text.parse::<::toml::Table>() {
        let span = e.span().unwrap_or(0..1);
        let first = e.message().lines().next().unwrap_or("not valid TOML");
        let mut said = first.to_owned();
        if let Some(c) = said.get(..1).map(str::to_uppercase) {
            said.replace_range(..1, &c);
        }
        let end = span.end.min(s.line_end(span.start.min(text.len())));
        s.say(span.start, end, said);
    }
    s.out
}

pub(crate) fn ini(text: &str) -> Reading {
    scan(text, false).out
}

fn scan(text: &str, toml: bool) -> Scan<'_> {
    let mut s = Scan::new(text);
    let mut section: Option<(Option<usize>, usize)> = None;
    let mut last = 0;
    while !s.done() {
        s.while_(|b| b.is_ascii_whitespace());
        if s.done() {
            break;
        }
        let at = s.at;
        let end = s.line_end(at);
        match s.here() {
            b'#' => s.comment(),
            b';' if !toml => s.comment(),
            b'[' => {
                if let Some((part, start)) = section.take() {
                    s.end_part(part, last);
                    s.out.folds.push((start, last, FoldKind::Region));
                }
                let close = s.slice(at, end).rfind(']').map_or(end, |n| at + n + 1);
                s.paint(at, close, TokenKind::Type);
                let name = s.slice(at, close).trim_matches(['[', ']', ' ']).to_owned();
                let part = s.part(0, SymbolKind::Object, &name, (at, close), end);
                section = Some((part, at));
                s.at = close;
                last = close;
            }
            _ => {
                key(&mut s, end, usize::from(section.is_some()), toml);
                last = s.at;
            }
        }
    }
    if let Some((part, start)) = section {
        s.end_part(part, last);
        s.out.folds.push((start, last, FoldKind::Region));
    }
    s
}

/// `name = value`; the value of a TOML list or text may go over several lines.
fn key(s: &mut Scan<'_>, end: usize, depth: usize, toml: bool) {
    let at = s.at;
    let mut quote = 0;
    while s.at < end {
        let b = s.here();
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if matches!(b, b'"' | b'\'') {
            quote = b;
        } else if b == b'=' || (!toml && b == b':') {
            break;
        }
        s.at += 1;
    }
    let name_end = at + s.slice(at, s.at).trim_end().len();
    s.paint(at, name_end, TokenKind::Property);
    let name = s.slice(at, name_end).to_owned();
    let part = s.part(depth, SymbolKind::Property, &name, (at, name_end), end);
    if s.at >= end {
        return;
    }
    s.at += 1;
    if !toml {
        let from = s.at;
        s.paint(from, end, TokenKind::String);
        s.variables(from, end, false);
        s.at = end;
        return;
    }
    let from = s.at;
    let mut deep = 0_usize;
    while !s.done() {
        let b = s.here();
        match b {
            b'\n' if deep == 0 => break,
            b'#' => {
                s.comment();
                continue;
            }
            b'[' | b'{' => deep += 1,
            b']' | b'}' => deep = deep.saturating_sub(1),
            b'"' | b'\'' => {
                text_at(s);
                continue;
            }
            _ if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'+') => {
                let w = s.while_(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'+' | b'_' | b'.' | b':')
                });
                let word = s.slice(w, s.at);
                let kind = if matches!(word, "true" | "false") {
                    TokenKind::Constant
                } else if word.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '+') {
                    TokenKind::Number
                } else {
                    TokenKind::Property
                };
                s.paint(w, s.at, kind);
                continue;
            }
            _ => {}
        }
        s.at += 1;
    }
    let stop = s.at.min(s.text.len());
    s.end_part(part, stop);
    s.out.folds.push((from, stop, FoldKind::Region));
}

fn text_at(s: &mut Scan<'_>) {
    let at = s.at;
    let q = s.here();
    let long = s.byte(at + 1) == q && s.byte(at + 2) == q;
    let mut i = at + if long { 3 } else { 1 };
    loop {
        let b = s.byte(i);
        if i >= s.text.len() || (!long && b == b'\n') {
            break;
        }
        if b == b'\\' && q == b'"' {
            i += 2;
        } else if b == q && !long {
            i += 1;
            break;
        } else if b == q && s.byte(i + 1) == q && s.byte(i + 2) == q {
            i += 3;
            break;
        } else {
            i += 1;
        }
    }
    let mut end = i.min(s.text.len());
    while !s.text.is_char_boundary(end) {
        end += 1;
    }
    s.paint(at, end, TokenKind::String);
    s.at = end;
}

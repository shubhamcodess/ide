//! Java properties, `.env` files and lists of patterns such as `.gitignore`.

use std::collections::HashSet;

use core_syntax::{FoldKind, Reading, SymbolKind, TokenKind};

use crate::scan::Scan;

fn value_kind(v: &str) -> TokenKind {
    if matches!(v, "true" | "false") {
        TokenKind::Constant
    } else if !v.is_empty() && v.parse::<f64>().is_ok() {
        TokenKind::Number
    } else {
        TokenKind::String
    }
}

pub(crate) fn read(text: &str) -> Reading {
    let mut s = Scan::new(text);
    let mut names = HashSet::new();
    let mut comment: Option<(usize, usize)> = None;
    while !s.done() {
        s.while_(|b| b.is_ascii_whitespace());
        if s.done() {
            break;
        }
        let at = s.at;
        if matches!(s.here(), b'#' | b'!') {
            s.comment();
            comment = Some((comment.map_or(at, |c| c.0), s.at));
            continue;
        }
        if let Some((a, b)) = comment.take() {
            s.out.folds.push((a, b, FoldKind::Comment));
        }
        // The name goes to the first `=`, `:` or space that is not escaped.
        while !s.done() && !matches!(s.here(), b'=' | b':' | b'\n' | b' ' | b'\t' | b'\x0c') {
            s.at += if s.here() == b'\\' && s.byte(s.at + 1) != b'\n' {
                2
            } else {
                1
            };
        }
        s.at = s.at.min(text.len());
        while !text.is_char_boundary(s.at) {
            s.at += 1;
        }
        let end = s.at;
        let name = s.slice(at, end).to_owned();
        s.paint(at, end, TokenKind::Property);
        s.while_(|b| matches!(b, b' ' | b'\t'));
        if matches!(s.here(), b'=' | b':') {
            s.at += 1;
            s.while_(|b| matches!(b, b' ' | b'\t'));
        }
        let from = s.at;
        // A line that ends with an odd number of backslashes goes on.
        let mut stop = s.line_end(from);
        loop {
            let line = s.slice(from, stop).trim_end_matches('\r');
            let slashes = line.len() - line.trim_end_matches('\\').len();
            if slashes.is_multiple_of(2) || stop >= text.len() {
                break;
            }
            stop = s.line_end(stop + 1);
        }
        let value = s.slice(from, stop).trim_end();
        s.paint(from, from + value.len(), value_kind(value));
        escapes(&mut s, from, stop);
        s.variables(from, stop, false);
        if !names.insert(name.clone()) {
            s.warn(
                at,
                end,
                format!("`{name}` is set above already; this one wins"),
            );
        }
        s.part(0, SymbolKind::Property, &name, (at, end), stop);
        s.out.folds.push((at, stop, FoldKind::Region));
        s.at = stop;
    }
    s.out
}

fn escapes(s: &mut Scan<'_>, from: usize, to: usize) {
    let mut i = from;
    while i < to {
        if s.byte(i) != b'\\' {
            i += 1;
            continue;
        }
        let n = if s.byte(i + 1) == b'u' {
            let good = (i + 2..i + 6).all(|k| s.byte(k).is_ascii_hexdigit());
            if !good {
                // The file cannot be read at all then.
                s.say(
                    i,
                    i + 2,
                    "`\\u` needs four hexadecimal digits; write `\\\\` for a backslash",
                );
                i += 2;
                continue;
            }
            6
        } else {
            2
        };
        let end = i + n;
        if s.text.is_char_boundary(end) {
            s.paint(i, end.min(to), TokenKind::Escape);
        }
        i = end;
    }
}

pub(crate) fn env(text: &str) -> Reading {
    let mut s = Scan::new(text);
    let mut names = HashSet::new();
    while !s.done() {
        s.while_(|b| b.is_ascii_whitespace());
        if s.done() {
            break;
        }
        if s.here() == b'#' {
            s.comment();
            continue;
        }
        if s.rest().starts_with("export ") {
            s.paint(s.at, s.at + 6, TokenKind::Keyword);
            s.at += 7;
            s.while_(|b| b == b' ');
        }
        let at = s.while_(|b| !matches!(b, b'=' | b'\n'));
        let end = at + s.slice(at, s.at).trim_end().len();
        let name = s.slice(at, end).to_owned();
        s.paint(at, end, TokenKind::Property);
        if s.here() != b'=' {
            s.at = s.line_end(s.at);
            continue;
        }
        s.at += 1;
        let from = s.at;
        let mut stop = s.line_end(from);
        let quote = s.byte(from);
        if matches!(quote, b'"' | b'\'') {
            // Quoted values may go over several lines.
            let q = char::from(quote);
            match s.text.get(from + 1..).and_then(|t| t.find(q)) {
                Some(n) => stop = from + 1 + n + 1,
                None => s.say(
                    from,
                    stop,
                    "This text is not closed: its last quote is missing",
                ),
            }
            s.paint(from, stop, TokenKind::String);
        } else {
            let line = s.slice(from, stop);
            let cut = line.find(" #").unwrap_or(line.len());
            let value = line.get(..cut).unwrap_or_default().trim_end();
            s.paint(from, from + value.len(), value_kind(value.trim()));
            s.paint(from + cut, stop, TokenKind::Comment);
        }
        if quote != b'\'' {
            s.variables(from, stop, true);
        }
        if !names.insert(name.clone()) {
            s.warn(
                at,
                end,
                format!("`{name}` is set above already; this one wins"),
            );
        }
        s.part(0, SymbolKind::Property, &name, (at, end), stop);
        s.at = s.line_end(stop);
    }
    s.out
}

pub(crate) fn ignore(text: &str) -> Reading {
    let mut s = Scan::new(text);
    while !s.done() {
        s.while_(|b| b.is_ascii_whitespace());
        if s.here() == b'#' {
            s.comment();
            continue;
        }
        if s.here() == b'!' {
            s.paint(s.at, s.at + 1, TokenKind::Keyword);
        }
        let end = s.line_end(s.at);
        while s.at < end {
            if matches!(s.here(), b'*' | b'?') {
                s.paint(s.at, s.at + 1, TokenKind::Constant);
            }
            s.at += 1;
        }
    }
    s.out
}

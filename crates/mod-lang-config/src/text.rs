//! Documents and lists: Markdown with the code inside it, plain text, tables,
//! requests, manifests and Windows scripts.

use core_syntax::{FoldKind, Reading, SymbolKind, TokenKind};

use crate::scan::{Scan, within};

/// The reader for the code of a fence, by the word behind it.
pub(crate) fn sample(word: &str) -> Option<fn(&str) -> Reading> {
    use crate::{code, css, docker, html, json, properties, shell, sql, toml, yaml};
    Some(match word {
        "java" => code::java,
        "kotlin" | "kt" | "kts" => code::kotlin,
        "groovy" | "gradle" => code::groovy,
        "scala" => code::scala,
        "js" | "javascript" | "jsx" | "ts" | "typescript" | "tsx" | "mjs" => code::script,
        "python" | "py" => code::python,
        "go" | "golang" => code::go,
        "proto" | "protobuf" => code::proto,
        "graphql" | "gql" => code::graphql,
        "hcl" | "terraform" | "tf" | "conf" | "hocon" | "nginx" => code::conf,
        "json" | "json5" | "jsonc" => json::with_comments,
        "yaml" | "yml" => yaml::read,
        "properties" | "env" | "dotenv" => properties::read,
        "toml" => toml::read,
        "ini" => toml::ini,
        "sql" => sql::read,
        "sh" | "bash" | "shell" | "zsh" | "console" | "shell-session" => shell::colours,
        "dockerfile" | "docker" => docker::read,
        "html" | "xml" | "svg" | "vue" => html::colours,
        "css" => css::css,
        "scss" | "less" => css::nested,
        "http" => http,
        "csv" => table,
        _ => return None,
    })
}

pub(crate) fn markdown(text: &str) -> Reading {
    let mut s = Scan::new(text);
    // Open sections: level, where they start, their entry.
    let mut open: Vec<(usize, usize, Option<usize>)> = Vec::new();
    let mut last = 0;
    // `---` first: settings of the page.
    if text.starts_with("---\n")
        && let Some(n) = s.slice(4, text.len()).find("\n---")
    {
        let head = crate::yaml::read(s.slice(4, 4 + n));
        within(&mut s.out, head, 4);
        s.out.notes.clear();
        s.paint(0, 3, TokenKind::Comment);
        s.paint(n + 5, n + 8, TokenKind::Comment);
        s.out.folds.push((0, n + 8, FoldKind::Region));
        s.at = s.line_end(n + 5);
    }
    while !s.done() {
        let start = s.at;
        let end = s.line_end(start);
        let line = s.slice(start, end);
        let bare = line.trim_start();
        let lead = line.len() - bare.len();
        let at = start + lead;
        let level = bare.bytes().take_while(|b| *b == b'#').count();
        if bare.starts_with("```") || bare.starts_with("~~~") {
            fence(&mut s, at, end);
            last = s.at;
        } else if (1..=6).contains(&level)
            && lead < 4
            && matches!(s.byte(at + level), b' ' | b'\t' | b'\n' | 0)
        {
            while open.last().is_some_and(|(l, ..)| *l >= level) {
                shut(&mut s, &mut open, last);
            }
            let name = s.slice(at + level, end).trim().trim_end_matches('#').trim();
            let name = plain(name);
            s.paint(at, end, TokenKind::Keyword);
            let part = s.part(open.len(), SymbolKind::Element, &name, (at, end), end);
            open.push((level, end, part));
            last = end;
        } else {
            if !bare.is_empty() {
                last = end;
            }
            marks(&mut s, at, end);
        }
        s.at = s.at.max(end) + 1;
    }
    while !open.is_empty() {
        shut(&mut s, &mut open, last);
    }
    s.out
}

fn shut(s: &mut Scan<'_>, open: &mut Vec<(usize, usize, Option<usize>)>, last: usize) {
    if let Some((_, from, part)) = open.pop() {
        s.end_part(part, last);
        s.out.folds.push((from, last, FoldKind::Region));
    }
}

/// A heading without what only shapes it.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("](") {
        let (before, after) = rest.split_at(i);
        out.push_str(before);
        rest = after
            .find(')')
            .and_then(|n| after.get(n + 1..))
            .unwrap_or("");
    }
    out.push_str(rest);
    out.replace(['`', '*', '['], "").trim().to_owned()
}

fn fence(s: &mut Scan<'_>, at: usize, end: usize) {
    let mark = s.byte(at);
    let n = s.slice(at, end).bytes().take_while(|b| *b == mark).count();
    let word = s.slice(at + n, end).trim().to_owned();
    s.paint(at, at + n, TokenKind::Comment);
    s.paint(at + n, end, TokenKind::Label);
    let from = (end + 1).min(s.text.len());
    let mut i = from;
    let mut close = None;
    while i < s.text.len() {
        let e = s.line_end(i);
        let l = s.slice(i, e).trim();
        if l.len() >= n && l.bytes().all(|b| b == mark) {
            close = Some((i, e));
            break;
        }
        i = e + 1;
    }
    let (stop, after) = close.unwrap_or((s.text.len(), s.text.len()));
    if close.is_some() {
        s.paint(stop, after, TokenKind::Comment);
    } else {
        s.warn(at, at + n, "This code block is never closed");
    }
    let word = word
        .split([' ', ',', '{', ':'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if let Some(read) = sample(&word) {
        let mut r = read(s.slice(from, stop));
        // A sample need not be whole.
        r.notes.clear();
        r.parts.clear();
        r.folds.clear();
        within(&mut s.out, r, from);
    }
    s.out.folds.push((end, after, FoldKind::Region));
    s.at = after;
}

/// What stands in a line: list marks, code, links, tags.
fn marks(s: &mut Scan<'_>, at: usize, end: usize) {
    s.at = at;
    if s.here() == b'>' {
        s.while_(|b| b == b'>' || b == b' ');
        s.paint(at, s.at, TokenKind::Comment);
    }
    let from = s.at;
    let digits = s
        .slice(from, end)
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    if matches!(s.here(), b'-' | b'*' | b'+') && s.byte(from + 1) == b' ' {
        s.at += 1;
        s.paint(from, s.at, TokenKind::Keyword);
    } else if digits > 0 && matches!(s.byte(from + digits), b'.' | b')') {
        s.at += digits + 1;
        s.paint(from, s.at, TokenKind::Keyword);
    }
    while s.at < end {
        let i = s.at;
        match s.here() {
            b'\\' => s.at += 2,
            b'`' => {
                let n = s.while_(|b| b == b'`');
                let ticks = s.slice(n, s.at).to_owned();
                s.at = s
                    .slice(s.at, end)
                    .find(&ticks)
                    .map_or(s.at, |k| s.at + k + ticks.len());
                s.paint(i, s.at, TokenKind::String);
            }
            b'*' | b'_' if s.byte(i + 1) == s.here() => {
                let mark = s.slice(i, i + 2);
                match s.slice(i + 2, end).find(mark) {
                    Some(k) if k > 0 => {
                        s.at = i + k + 4;
                        s.paint(i, s.at, TokenKind::Type);
                    }
                    _ => s.at += 2,
                }
            }
            b']' if s.byte(i + 1) == b'(' => {
                s.at = s.slice(i, end).find(')').map_or(end, |k| i + k + 1);
                s.paint(i + 1, s.at, TokenKind::Namespace);
            }
            b'<' if s.byte(i + 1).is_ascii_alphabetic() || s.byte(i + 1) == b'/' => {
                s.at = s.slice(i, end).find('>').map_or(end, |k| i + k + 1);
                s.paint(i, s.at, TokenKind::Property);
            }
            b'|' => {
                s.at += 1;
                s.paint(i, s.at, TokenKind::Comment);
            }
            b'h' if link(s, end) => {}
            _ => s.at += 1,
        }
    }
    s.at = s.at.min(end);
}

/// Colours an address that starts here.
fn link(s: &mut Scan<'_>, end: usize) -> bool {
    let at = s.at;
    if !["http://", "https://"]
        .iter()
        .any(|p| s.rest().starts_with(p))
        || s.before().is_ascii_alphanumeric()
    {
        return false;
    }
    s.while_(|b| {
        !b.is_ascii_whitespace() && !matches!(b, b'<' | b'>' | b')' | b'"' | b'\'' | b'|')
    });
    s.at = s.at.min(end);
    while matches!(s.before(), b'.' | b',' | b';' | b':') {
        s.at -= 1;
    }
    s.paint(at, s.at, TokenKind::Namespace);
    true
}

/// Plain text: its headings, list marks and addresses.
pub(crate) fn text(text: &str) -> Reading {
    lines(text, false)
}
/// Lists that take `#` for a comment, as `requirements.txt`.
pub(crate) fn list(text: &str) -> Reading {
    lines(text, true)
}

fn lines(text: &str, hash: bool) -> Reading {
    let mut s = Scan::new(text);
    while !s.done() {
        let start = s.at;
        let end = s.line_end(start);
        let line = s.slice(start, end);
        let bare = line.trim();
        let at = start + (line.len() - line.trim_start().len());
        let under = s
            .slice(end + 1, s.line_end((end + 1).min(text.len())))
            .trim();
        let rule = |t: &str| {
            t.len() > 2
                && ["=", "-", "*", "~", "_"]
                    .iter()
                    .any(|c| t.replace(*c, "").is_empty())
        };
        if rule(bare) || hash && bare.starts_with('#') {
            s.paint(at, end, TokenKind::Comment);
        } else if !bare.is_empty() && bare.len() < 100 && rule(under) {
            s.paint(at, end, TokenKind::Keyword);
            let name = bare.to_owned();
            s.part(0, SymbolKind::Element, &name, (at, end), end);
        } else {
            s.at = at;
            let digits = bare.bytes().take_while(u8::is_ascii_digit).count();
            if matches!(s.here(), b'-' | b'*' | b'+') && s.byte(at + 1) == b' ' {
                s.at += 1;
                s.paint(at, s.at, TokenKind::Keyword);
            } else if digits > 0
                && matches!(s.byte(at + digits), b'.' | b')')
                && s.byte(at + digits + 1) == b' '
            {
                s.at += digits + 1;
                s.paint(at, s.at, TokenKind::Keyword);
            }
            while s.at < end {
                if s.here() != b'h' || !link(&mut s, end) {
                    s.at += 1;
                }
            }
        }
        s.at = end + 1;
    }
    s.out
}

/// CSV and TSV: a colour for each column, and rows that have more or fewer.
pub(crate) fn table(text: &str) -> Reading {
    const COLOURS: [Option<TokenKind>; 6] = [
        None,
        Some(TokenKind::String),
        Some(TokenKind::Function),
        Some(TokenKind::Type),
        Some(TokenKind::Constant),
        Some(TokenKind::Annotation),
    ];
    let mut s = Scan::new(text);
    let first = s.slice(0, s.line_end(0));
    let by = b"\t;,"
        .iter()
        .copied()
        .max_by_key(|c| first.bytes().filter(|b| b == c).count())
        .unwrap_or(b',');
    let mut wanted = 0;
    while !s.done() {
        let row = s.at;
        let mut n = 0;
        loop {
            let from = s.at;
            if s.here() == b'"' {
                // A quoted cell may go over several lines; `""` is a quote in it.
                s.at += 1;
                while !s.done() {
                    if s.here() == b'"' {
                        s.at += 1;
                        if s.here() != b'"' {
                            break;
                        }
                    }
                    s.at += 1;
                }
            }
            s.while_(|b| b != by && b != b'\n');
            if let Some(kind) = COLOURS.get(n % COLOURS.len()).copied().flatten() {
                s.paint(from, s.at, kind);
            }
            n += 1;
            if s.done() || s.here() == b'\n' {
                break;
            }
            s.at += 1;
        }
        let end = s.at;
        if wanted == 0 {
            wanted = n;
        } else if n != wanted && !s.slice(row, end).trim().is_empty() {
            s.warn(
                row,
                s.line_end(row).min(end),
                format!("This row has {n} columns, the first one {wanted}"),
            );
        }
        s.at += 1;
    }
    s.out
}

/// `.http` files: requests one under the other.
pub(crate) fn http(text: &str) -> Reading {
    let mut s = Scan::new(text);
    let mut part = None;
    // What `###` or `@name` calls the next one.
    let mut called: Option<String> = None;
    let mut body = false;
    let mut script = false;
    while !s.done() {
        let at = s.at;
        let end = s.line_end(at);
        let line = s.slice(at, end);
        let bare = line.trim_end_matches('\r');
        let first = line.split_whitespace().next().unwrap_or_default();
        let verb = first.len() > 2 && first.bytes().all(|b| b.is_ascii_uppercase());
        let address = first.starts_with("http://")
            || first.starts_with("https://")
            || first.starts_with("{{");
        // Scripts of other tools: they are not run, and read as said aside.
        script |= line.starts_with(['>', '<']) && line.contains("{%");
        if script {
            script = !line.contains("%}");
            s.paint(at, end, TokenKind::Comment);
            s.at = end + 1;
            continue;
        }
        if line.starts_with("###") {
            s.end_part(part.take(), at);
            s.paint(at, end, TokenKind::Comment);
            body = false;
            let name = line.trim_start_matches('#').trim();
            called = (!name.is_empty()).then(|| name.to_owned());
        } else if !body && (line.starts_with('#') || line.starts_with("//")) {
            s.paint(at, end, TokenKind::Comment);
            let said = line.trim_start_matches(['#', '/']).trim_start();
            if let Some(name) = said.strip_prefix("@name") {
                let name = name.trim_start_matches(['=', ' ']).trim();
                called = Some(name.to_owned()).filter(|n| !n.is_empty());
            }
        } else if part.is_none() && line.starts_with('@') && line.contains('=') {
            let n = line.find('=').unwrap_or(0);
            s.paint(at, at + n, TokenKind::Property);
            s.paint(at + n + 1, end, TokenKind::String);
        } else if part.is_none() && (verb || address) {
            let cut = if verb { first.len() } else { 0 };
            s.paint(at, at + cut, TokenKind::Keyword);
            let long = bare.trim_end().len();
            let version = bare
                .trim_end()
                .rfind(" HTTP/")
                .filter(|n| *n > cut)
                .unwrap_or(long);
            s.paint(at + cut, at + version, TokenKind::String);
            s.paint(at + version, at + long, TokenKind::Comment);
            let name = called.take().unwrap_or_else(|| bare.trim().to_owned());
            part = s.part(0, SymbolKind::Method, &name, (at, end), end);
        } else if bare.trim().is_empty() {
            if part.is_some() && !body {
                body = true;
                json_body(&mut s, end + 1);
            }
        } else if part.is_some() && !body {
            if line.starts_with([' ', '\t']) {
                // The address goes on.
                s.paint(at, end, TokenKind::String);
            } else if let Some(n) = line.find(':') {
                s.paint(at, at + n, TokenKind::Property);
                s.paint(at + n + 1, end, TokenKind::String);
            }
        } else if body && (line.starts_with("< ") || line.starts_with("<@ ")) {
            s.paint(at, at + 1, TokenKind::Keyword);
            s.paint(at + 2, end, TokenKind::String);
        }
        let mut i = at;
        while let Some(n) = s.slice(i, end).find("{{") {
            let from = i + n;
            i = s.slice(from, end).find("}}").map_or(end, |k| from + k + 2);
            s.paint(from, i, TokenKind::Constant);
        }
        s.at = end + 1;
    }
    s.end_part(part, text.len());
    s.out
}

/// The colours and folds of a JSON body. What is wrong in it is not told:
/// variables stand in it.
fn json_body(s: &mut Scan<'_>, at: usize) {
    let mut end = at;
    while end < s.text.len() {
        let stop = s.line_end(end);
        let line = s.slice(end, stop);
        if line.starts_with("###") || line.starts_with("> ") || line.starts_with("< ") {
            break;
        }
        end = stop + 1;
    }
    let body = s.slice(at, end.min(s.text.len()));
    if !body.trim_start().starts_with(['{', '[']) || body.trim_start().starts_with("{{") {
        return;
    }
    let read = crate::json::with_comments(body);
    let on = |t: (usize, usize, TokenKind)| (t.0 + at, t.1 + at, t.2);
    s.out.tokens.extend(read.tokens.into_iter().map(on));
    let folds = read.folds.into_iter();
    s.out
        .folds
        .extend(folds.map(|(a, b, k)| (a + at, b + at, k)));
}

/// `MANIFEST.MF`: `Name: value`, longer values go on after a space.
pub(crate) fn manifest(text: &str) -> Reading {
    let mut s = Scan::new(text);
    while !s.done() {
        let at = s.at;
        let end = s.line_end(at);
        match s.slice(at, end).find(':').filter(|_| s.here() != b' ') {
            Some(n) => {
                let name = s.slice(at, at + n).to_owned();
                s.paint(at, at + n, TokenKind::Property);
                s.paint(at + n + 1, end, TokenKind::String);
                s.part(0, SymbolKind::Property, &name, (at, at + n), end);
            }
            None => s.paint(at, end, TokenKind::String),
        }
        s.at = end + 1;
    }
    s.out
}

/// Windows scripts.
pub(crate) fn batch(text: &str) -> Reading {
    const WORDS: &str = " call cd chcp cls copy defined del do echo else endlocal errorlevel equ exist exit for geq goto gtr if in leq lss mkdir move neq not pause popd pushd rmdir set setlocal shift start title xcopy ";
    let mut s = Scan::new(text);
    while !s.done() {
        let start = s.at;
        let end = s.line_end(start);
        s.while_(|b| matches!(b, b' ' | b'\t' | b'@'));
        let at = s.at;
        let line = s.slice(at, end).to_ascii_lowercase();
        if line.starts_with("::") || line == "rem" || line.starts_with("rem ") {
            s.paint(start, end, TokenKind::Comment);
        } else if line.starts_with(':') {
            s.paint(at, end, TokenKind::Label);
            let name = s.slice(at + 1, end).trim().to_owned();
            s.part(0, SymbolKind::Function, &name, (at, end), end);
        } else {
            while s.at < end {
                let i = s.at;
                let b = s.here();
                if b == b'"' {
                    s.at = s.slice(i + 1, end).find('"').map_or(end, |n| i + n + 2);
                    s.paint(i, s.at, TokenKind::String);
                } else if b.is_ascii_alphabetic() {
                    s.while_(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'));
                    let word = s.slice(i, s.at).to_ascii_lowercase();
                    if WORDS.contains(&format!(" {word} ")) {
                        s.paint(i, s.at, TokenKind::Keyword);
                    }
                } else {
                    s.at += 1;
                }
            }
            let mut i = at;
            while let Some(n) = s.slice(i, end).find('%') {
                let from = i + n;
                let next = s.byte(from + 1);
                let to = if next == b'%' || next == b'~' || next.is_ascii_digit() || next == b'*' {
                    from + 3
                } else {
                    s.slice(from + 1, end)
                        .find('%')
                        .map_or(from + 1, |k| from + k + 2)
                };
                let mut to = to.min(end);
                while !s.text.is_char_boundary(to) {
                    to += 1;
                }
                s.paint(from, to, TokenKind::Constant);
                i = to;
            }
        }
        s.at = end + 1;
    }
    s.out
}

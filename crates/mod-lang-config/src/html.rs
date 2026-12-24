//! HTML and the templates written in it (Thymeleaf, `FreeMarker`, Mustache, JSP):
//! tags, scripts and styles in their own colours, and the tag nothing closes.

use core_syntax::{FoldKind, Reading, SymbolKind, TokenKind};

use crate::scan::Scan;

/// Tags without content.
const VOID: &str = " area base br col embed hr img input link meta param source track wbr ";
/// Tags one may leave open.
const LOOSE: &str =
    " body colgroup dd dt head html li optgroup option p rp rt tbody td tfoot th thead tr ";

fn listed(list: &str, word: &str) -> bool {
    list.contains(&format!(" {word} "))
}

pub(crate) fn read(text: &str) -> Reading {
    let mut r = colours(text);
    // In a template a tag may be opened in one branch and closed in another.
    if ["<#", "{%", "{{#", "{{/", "<%", "${#"]
        .iter()
        .any(|t| text.contains(t))
    {
        r.notes.clear();
    }
    r
}

pub(crate) fn colours(text: &str) -> Reading {
    let mut s = Scan::new(text);
    let mut open: Vec<Open> = Vec::new();
    while !s.done() {
        let at = s.at;
        let rest = s.rest();
        if rest.starts_with("<!--") {
            let end = rest.find("-->");
            if end.is_none() {
                s.say(at, at + 4, "This comment is never closed");
            }
            s.at = end.map_or(text.len(), |n| at + n + 3);
            s.paint(at, s.at, TokenKind::Comment);
            s.out.folds.push((at, s.at, FoldKind::Comment));
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            s.at = rest.find('>').map_or(text.len(), |n| at + n + 1);
            s.paint(at, s.at, TokenKind::Annotation);
        } else if rest.starts_with("</") {
            close(&mut s, &mut open);
        } else if s.here() == b'<' && s.byte(at + 1).is_ascii_alphabetic() {
            tag(&mut s, &mut open);
        } else if s.here() == b'&' {
            let end = at
                + 1
                + s.slice(at + 1, (at + 12).min(text.len()))
                    .find(';')
                    .unwrap_or(0);
            if end > at + 1 {
                s.paint(at, end + 1, TokenKind::Escape);
                s.at = end + 1;
            } else {
                s.at += 1;
            }
        } else {
            let from = at;
            s.at += 1;
            s.while_(|b| b != b'<' && b != b'&');
            let to = s.at;
            placeholders(&mut s, from, to);
        }
    }
    while let Some(o) = open.pop() {
        s.end_part(o.part, text.len());
        unclosed(&mut s, &o);
    }
    s.out
}

struct Open {
    name: String,
    at: usize,
    end: usize,
    part: Option<usize>,
}

fn unclosed(s: &mut Scan<'_>, o: &Open) {
    if !listed(LOOSE, &o.name) {
        let said = format!("<{}> is never closed", o.name);
        s.warn(o.at, o.at + 1 + o.name.len(), said);
    }
}

fn close(s: &mut Scan<'_>, open: &mut Vec<Open>) {
    let at = s.at;
    let end = s.rest().find('>').map_or(s.line_end(at), |n| at + n + 1);
    let name = s
        .slice(at + 2, end)
        .trim_end_matches('>')
        .trim()
        .to_ascii_lowercase();
    s.paint(at + 2, at + 2 + name.len(), TokenKind::Keyword);
    s.at = end.max(at + 2);
    if let Some(i) = open.iter().rposition(|o| o.name == name) {
        while open.len() > i + 1 {
            if let Some(o) = open.pop() {
                s.end_part(o.part, at);
                unclosed(s, &o);
            }
        }
        if let Some(o) = open.pop() {
            s.out.folds.push((o.end, at, FoldKind::Region));
            s.end_part(o.part, end);
        }
    } else if listed(VOID, &name) {
        s.warn(at, end, format!("<{name}> has no closing tag"));
    } else if !matches!(name.as_str(), "p" | "body" | "html" | "head" | "") {
        // Those three end pages that other files begin.
        s.warn(at, end, format!("</{name}> closes nothing"));
    }
}

fn tag(s: &mut Scan<'_>, open: &mut Vec<Open>) {
    let at = s.at;
    s.at += 1;
    s.while_(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b':' | b'_' | b'.'));
    let name_end = s.at;
    let name = s.slice(at + 1, name_end).to_ascii_lowercase();
    s.paint(at + 1, name_end, TokenKind::Keyword);
    let mut said = name.clone();
    let mut kind = String::new();
    let mut alone = false;
    loop {
        s.while_(|b| b.is_ascii_whitespace());
        let from = s.at;
        match s.here() {
            _ if s.done() => {
                s.say(at, name_end, format!("The tag <{name} has no >"));
                return;
            }
            b'>' => {
                s.at += 1;
                break;
            }
            // Half typed: the next tag begins.
            b'<' => {
                s.say(at, name_end, format!("The tag <{name} has no >"));
                break;
            }
            b'/' => {
                alone = s.byte(from + 1) == b'>';
                s.at += 1;
                continue;
            }
            _ => {}
        }
        s.while_(|b| !b.is_ascii_whitespace() && !matches!(b, b'=' | b'>' | b'/' | b'<'));
        if s.at == from {
            s.at += 1;
            continue;
        }
        let attr = s.slice(from, s.at).to_ascii_lowercase();
        let clever = attr.contains([':', '@', '*', '[', '(', '#']);
        s.paint(
            from,
            s.at,
            if clever {
                TokenKind::Annotation
            } else {
                TokenKind::Property
            },
        );
        let after = s.at;
        s.while_(|b| b.is_ascii_whitespace());
        if s.here() != b'=' {
            s.at = after;
            continue;
        }
        s.at += 1;
        s.while_(|b| b.is_ascii_whitespace());
        let v = s.at;
        let q = s.here();
        if q == b'"' || q == b'\'' {
            let shut = s.slice(v + 1, s.text.len()).find(char::from(q));
            if shut.is_none() {
                s.say(v, v + 1, "This quote is never closed");
            }
            s.at = shut.map_or(s.line_end(v), |n| v + n + 2);
        } else {
            s.while_(|b| !b.is_ascii_whitespace() && b != b'>');
        }
        let value = s.slice(v, s.at).trim_matches(['"', '\'']).to_owned();
        s.paint(v, s.at, TokenKind::String);
        placeholders(s, v, s.at);
        match attr.as_str() {
            "id" if !value.is_empty() => said = format!("{name}#{value}"),
            "class" if !said.contains('#') => {
                if let Some(c) = value.split_whitespace().next().filter(|c| !c.contains('$')) {
                    said = format!("{name}.{c}");
                }
            }
            "type" => kind = value,
            _ => {}
        }
    }
    let part = s.part(open.len(), SymbolKind::Element, &said, (at, name_end), s.at);
    if alone || listed(VOID, &name) {
        return;
    }
    if matches!(name.as_str(), "script" | "style") {
        inner(s, &name, &kind);
    }
    open.push(Open {
        name,
        at,
        end: s.at,
        part,
    });
}

/// What stands in a script or a style, read as what it is.
fn inner(s: &mut Scan<'_>, name: &str, kind: &str) {
    let from = s.at;
    let shut = format!("</{name}");
    let Some(n) = s.rest().to_ascii_lowercase().find(&shut) else {
        return;
    };
    let text = s.slice(from, from + n);
    let read = if name == "style" {
        crate::css::css(text)
    } else if kind.contains("json") {
        crate::json::strict(text)
    } else if kind.is_empty() || kind.contains("script") || kind == "module" {
        crate::code::script(text)
    } else {
        Reading::default()
    };
    crate::scan::within(&mut s.out, read, from);
    s.at = from + n;
}

/// `${x}`, `#{x}`, `@{x}`, `*{x}`, `~{x}` and `{{ x }}`.
fn placeholders(s: &mut Scan<'_>, from: usize, to: usize) {
    let mut i = from;
    while let Some(n) = s.slice(i, to).find('{') {
        let b = i + n;
        let double = s.byte(b + 1) == b'{';
        let start = if !double && b > from && b"$#@*~".contains(&s.byte(b - 1)) {
            b - 1
        } else if double {
            b
        } else {
            i = b + 1;
            continue;
        };
        let shut = if double { "}}" } else { "}" };
        let Some(e) = s.slice(b, to).find(shut) else {
            break;
        };
        i = b + e + shut.len();
        s.paint(start, i, TokenKind::Constant);
    }
}

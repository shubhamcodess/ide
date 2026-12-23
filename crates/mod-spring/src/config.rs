//! `application.yml` and `application.properties` as a list of keys with their
//! places. A file that is being typed is read as far as it makes sense.

use crate::facts::Span;

/// One key with its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The whole key as written, `a.b[0].c`.
    pub key: String,
    /// The value, without quotes; empty for a key that only holds others.
    pub value: String,
    /// Where the last part of the key is.
    pub key_at: Span,
    /// Where the value is.
    pub value_at: Span,
    /// The document of the file it is in.
    pub doc: usize,
    /// Holds others (YAML).
    pub holds: bool,
    /// An element of a list.
    pub item: bool,
}

/// A read file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// Keys in order.
    pub entries: Vec<Entry>,
    /// The profiles of each document; none: always there.
    pub docs: Vec<Vec<String>>,
}

/// A key as Spring compares them: `maxPoolSize`, `max-pool-size` and
/// `MAX_POOL_SIZE` are one, and the number in `[0]` does not matter.
#[must_use]
pub fn canon(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut within = false;
    for c in key.chars() {
        match c {
            '[' => within = true,
            ']' => within = false,
            _ if within => {}
            '-' | '_' => {}
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// `maxPoolSize` as Spring writes it: `max-pool-size`.
#[must_use]
pub fn kebab(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 && !out.ends_with('-') {
                out.push('-');
            }
            out.extend(c.to_lowercase());
        } else if c == '_' {
            out.push('-');
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether a file name is one of Spring's, and the profile in it.
#[must_use]
pub fn is_config(name: &str) -> Option<Option<&str>> {
    let (stem, ext) = name.rsplit_once('.')?;
    if !matches!(ext, "yml" | "yaml" | "properties") {
        return None;
    }
    ["application", "bootstrap"].iter().find_map(|b| {
        let rest = stem.strip_prefix(b)?;
        if rest.is_empty() {
            Some(None)
        } else {
            rest.strip_prefix('-').filter(|p| !p.is_empty()).map(Some)
        }
    })
}

/// Reads a file; `yaml` or properties.
#[must_use]
pub fn read(text: &str, yaml: bool, profile: Option<&str>) -> Config {
    let mut c = if yaml {
        yaml_of(text)
    } else {
        properties(text)
    };
    for (i, p) in c.docs.iter_mut().enumerate() {
        p.extend(profile.map(str::to_owned));
        for e in c.entries.iter().filter(|e| e.doc == i) {
            if matches!(
                canon(&e.key).as_str(),
                "spring.config.activate.onprofile" | "spring.profiles"
            ) && !e.value.is_empty()
            {
                p.extend(e.value.split(',').map(|v| v.trim().to_owned()));
            }
        }
    }
    c
}

fn span(line_text: &str, line_start: usize, line: usize, from: usize, to: usize) -> Span {
    Span {
        from: line_start + from,
        to: line_start + to,
        line: u32::try_from(line).unwrap_or(0),
        col: u32::try_from(
            line_text
                .get(..from)
                .map_or(0, |t| t.encode_utf16().count()),
        )
        .unwrap_or(0),
    }
}

/// Every line with where it starts, without its end.
fn lines(text: &str) -> impl Iterator<Item = (usize, usize, &str)> {
    let mut at = 0;
    text.split_inclusive('\n').enumerate().map(move |(n, l)| {
        let start = at;
        at += l.len();
        (n, start, l.trim_end_matches(['\n', '\r']))
    })
}

fn properties(text: &str) -> Config {
    let mut c = Config {
        docs: vec![Vec::new()],
        ..Config::default()
    };
    let mut goes_on = false;
    for (n, start, l) in lines(text) {
        let was = std::mem::replace(&mut goes_on, false);
        let body = l.trim_start();
        let lead = l.len() - body.len();
        if was {
            if let Some(e) = c.entries.last_mut() {
                e.value.push_str(body.trim_end_matches('\\'));
                e.value_at.to = start + l.len();
            }
            goes_on = l.ends_with('\\');
            continue;
        }
        if body.starts_with("#---") || body.starts_with("!---") {
            c.docs.push(Vec::new());
            continue;
        }
        if body.is_empty() || body.starts_with(['#', '!']) {
            continue;
        }
        let cut = body.find(['=', ':', ' ', '\t']).unwrap_or(body.len());
        let key = body.get(..cut).unwrap_or_default();
        let rest = body.get(cut..).unwrap_or_default();
        let value = rest.trim_start_matches([' ', '\t']);
        let value = value.strip_prefix(['=', ':']).unwrap_or(value).trim_start();
        goes_on = value.ends_with('\\');
        let from = l.len() - value.len();
        c.entries.push(Entry {
            key: key.to_owned(),
            value: value.trim_end_matches('\\').trim_end().to_owned(),
            key_at: span(l, start, n, lead, lead + key.len()),
            value_at: span(l, start, n, from, from + value.trim_end().len()),
            doc: c.docs.len() - 1,
            holds: false,
            item: false,
        });
    }
    c
}

/// Where a YAML comment starts, outside quotes.
fn comment(l: &str) -> usize {
    let mut quote = None;
    let mut before = ' ';
    for (i, ch) in l.char_indices() {
        match (quote, ch) {
            (None, '#') if before.is_whitespace() => return i,
            (None, '"' | '\'') if before.is_whitespace() || matches!(before, ':' | '[' | ',') => {
                quote = Some(ch);
            }
            (Some(q), c) if c == q => quote = None,
            _ => {}
        }
        before = ch;
    }
    l.len()
}

/// Where the `:` after a key is, outside quotes.
fn colon(l: &str) -> Option<usize> {
    let mut quote = None;
    for (i, ch) in l.char_indices() {
        match (quote, ch) {
            (None, '"' | '\'') if i == 0 => quote = Some(ch),
            (Some(q), c) if c == q => quote = None,
            (None, ':')
                if l.get(i + 1..)
                    .is_some_and(|r| r.is_empty() || r.starts_with(char::is_whitespace)) =>
            {
                return Some(i);
            }
            _ => {}
        }
    }
    None
}

struct Level {
    indent: usize,
    key: String,
    /// Elements of the list right below it.
    items: usize,
    slot: usize,
}

fn yaml_of(text: &str) -> Config {
    let mut c = Config {
        docs: vec![Vec::new()],
        ..Config::default()
    };
    let mut stack: Vec<Level> = Vec::new();
    // A text of several lines ends where the indent does.
    let mut block: Option<usize> = None;
    for (n, start, full) in lines(text) {
        let l = full.get(..comment(full)).unwrap_or(full).trim_end();
        let indent = full.len() - full.trim_start().len();
        if l.trim().is_empty() {
            continue;
        }
        if let Some(b) = block {
            if indent > b {
                continue;
            }
            block = None;
        }
        if l.starts_with("---") {
            if c.entries.iter().any(|e| e.doc == c.docs.len() - 1) {
                c.docs.push(Vec::new());
            }
            stack.clear();
            continue;
        }
        let mut at = indent;
        let mut body = l.get(at..).unwrap_or_default();
        let mut item = false;
        while let Some(r) = body
            .strip_prefix('-')
            .filter(|r| r.is_empty() || r.starts_with(' '))
        {
            // An element belongs to the key above it, which may be as far in.
            while stack
                .last()
                .is_some_and(|s| s.indent > at || (s.indent == at && s.key.ends_with(']')))
            {
                stack.pop();
            }
            if let Some(top) = stack.last_mut() {
                let key = format!("[{}]", top.items);
                top.items += 1;
                let slot = top.slot;
                stack.push(Level {
                    indent: at,
                    key,
                    items: 0,
                    slot,
                });
            }
            item = true;
            let next = r.trim_start();
            at += body.len() - next.len();
            body = next;
        }
        if body.is_empty() {
            continue;
        }
        let path = |stack: &[Level], key: &str| {
            let mut out = String::new();
            for s in stack.iter().map(|s| s.key.as_str()).chain([key]) {
                if !out.is_empty() && !s.is_empty() && !s.starts_with('[') {
                    out.push('.');
                }
                out.push_str(s);
            }
            out
        };
        let doc = c.docs.len() - 1;
        let unquote = |v: &str| v.trim_matches(['"', '\'']).to_owned();
        let Some(cut) = colon(body) else {
            if item {
                for s in &stack {
                    if let Some(e) = c.entries.get_mut(s.slot) {
                        e.holds = true;
                    }
                }
                c.entries.push(Entry {
                    key: path(&stack, ""),
                    value: unquote(body),
                    key_at: span(l, start, n, at, at),
                    value_at: span(l, start, n, at, at + body.len()),
                    doc,
                    holds: false,
                    item: true,
                });
            }
            continue;
        };
        while stack
            .last()
            .is_some_and(|s| s.indent >= at && !(item && s.key.ends_with(']')))
        {
            stack.pop();
        }
        let key = unquote(body.get(..cut).unwrap_or_default());
        let after = body.get(cut + 1..).unwrap_or_default();
        let value = after.trim_start();
        let from = at + body.len() - value.len();
        if value.starts_with(['|', '>']) {
            block = Some(indent);
        }
        let slot = c.entries.len();
        c.entries.push(Entry {
            key: path(&stack, &key),
            value: unquote(value),
            key_at: span(l, start, n, at, at + cut),
            value_at: span(l, start, n, from, from + value.len()),
            doc,
            holds: false,
            item: false,
        });
        for s in &stack {
            if let Some(e) = c.entries.get_mut(s.slot) {
                e.holds = true;
            }
        }
        if value.is_empty() {
            stack.push(Level {
                indent: at,
                key,
                items: 0,
                slot,
            });
        }
    }
    c
}

/// The keys above a place in a YAML file, from the indent of its line; what is
/// typed there needs not be a key yet.
#[must_use]
pub fn above(text: &str, at: usize) -> (String, usize) {
    let start = text
        .get(..at)
        .and_then(|t| t.rfind('\n'))
        .map_or(0, |i| i + 1);
    let line = text.get(start..at).unwrap_or_default();
    let mut left = line.len() - line.trim_start_matches([' ', '-']).len();
    let own = left;
    let mut keys: Vec<String> = Vec::new();
    for l in text.get(..start).unwrap_or_default().lines().rev() {
        let l = l.get(..comment(l)).unwrap_or(l);
        if l.trim().is_empty() {
            continue;
        }
        if l.starts_with("---") {
            break;
        }
        let indent = l.len() - l.trim_start_matches([' ', '-']).len();
        if indent < left
            && let Some(body) = l.get(indent..)
            && let Some(cut) = colon(body.trim_end())
        {
            keys.push(
                body.get(..cut)
                    .unwrap_or_default()
                    .trim_matches(['"', '\''])
                    .to_owned(),
            );
            left = indent;
        }
        if left == 0 {
            break;
        }
    }
    keys.reverse();
    (keys.join("."), own)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn shown(c: &Config) -> Vec<String> {
        c.entries
            .iter()
            .filter(|e| !e.holds)
            .map(|e| format!("{}={}", e.key, e.value))
            .collect()
    }

    #[test]
    fn yaml_gives_whole_keys_with_their_places() {
        let t = "server:\n  port: 80 # web\nspring.jpa:\n  show-sql: true\n  list:\n    - a\n    - name: x\n      n: 2\n  same:\n  - q\n  text: |\n    k: v\n---\nspring:\n  config.activate.on-profile: \"dev\"\nurl: \"http://a#b\"\n";
        let c = read(t, true, None);
        assert_eq!(
            shown(&c),
            [
                "server.port=80",
                "spring.jpa.show-sql=true",
                "spring.jpa.list[0]=a",
                "spring.jpa.list[1].name=x",
                "spring.jpa.list[1].n=2",
                "spring.jpa.same[0]=q",
                "spring.jpa.text=|",
                "spring.config.activate.on-profile=dev",
                "url=http://a#b"
            ]
        );
        assert_eq!(c.docs, [vec![], vec!["dev".to_owned()]]);
        let port = c.entries.iter().find(|e| e.key == "server.port").unwrap();
        assert_eq!(&t[port.key_at.from..port.key_at.to], "port");
        assert_eq!(&t[port.value_at.from..port.value_at.to], "80");
        assert_eq!((port.key_at.line, port.key_at.col), (1, 2));
        let at = t.find("show-sql").unwrap() + 3;
        assert_eq!(above(t, at), ("spring.jpa".to_owned(), 2));
    }

    #[test]
    fn properties_go_over_lines() {
        let t =
            "# c\na.b=1\n c.d : x y \nlong=a,\\\n  b\n#---\nspring.config.activate.on-profile=p\n";
        let c = read(t, false, Some("dev"));
        assert_eq!(
            shown(&c),
            [
                "a.b=1",
                "c.d=x y",
                "long=a,b",
                "spring.config.activate.on-profile=p"
            ]
        );
        assert_eq!(c.docs[1], ["dev", "p"]);
        assert_eq!(canon("a.maxPool_size[2].x"), "a.maxpoolsize.x");
        assert_eq!(kebab("maxPoolSize"), "max-pool-size");
        assert_eq!(is_config("application-dev.yml"), Some(Some("dev")));
        assert_eq!(is_config("openapi.yml"), None);
    }
}

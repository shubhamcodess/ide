//! Between YAML, JSON and `.properties`, as Spring reads them: `a.b[0].c`
//! in properties is a tree in the others. Comments are not carried over.

use yaml_rust2::{Yaml, YamlLoader};

use crate::json::Json;

/// A format of configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// JSON.
    Json,
    /// YAML.
    Yaml,
    /// Java properties.
    Properties,
}

/// The same data in another format; several YAML documents are several
/// properties documents (`#---`).
///
/// # Errors
/// What cannot be read, or cannot be written in the other format.
pub fn convert(text: &str, from: Format, to: Format) -> Result<String, String> {
    let docs = match from {
        Format::Json => vec![crate::generate::read(text)?],
        Format::Yaml => yaml(text)?,
        Format::Properties => {
            let mut docs = vec![Vec::new()];
            for l in text.lines() {
                if matches!(l.trim_end(), "#---" | "!---") {
                    docs.push(Vec::new());
                } else if let Some(d) = docs.last_mut() {
                    d.push(l);
                }
            }
            docs.iter()
                .map(|d| tree(&properties(&d.join("\n"))))
                .filter(|d| *d != Json::Obj(Vec::new()))
                .collect()
        }
    };
    if docs.is_empty() {
        return Err("there is nothing in this file to convert".into());
    }
    match to {
        Format::Json => match docs.as_slice() {
            [one] => Ok(one.pretty() + "\n"),
            _ => Err("it holds several documents (---), and JSON can hold one".into()),
        },
        Format::Yaml => Ok(docs
            .iter()
            .map(|d| {
                let mut out = String::new();
                write_yaml(d, 0, &mut out);
                out
            })
            .collect::<Vec<_>>()
            .join("---\n")),
        Format::Properties => {
            let mut parts = Vec::new();
            for d in &docs {
                if !matches!(d, Json::Obj(_)) {
                    return Err("properties need keys, and this has none at the top".into());
                }
                let mut out = String::new();
                flat(d, "", &mut out);
                parts.push(out);
            }
            Ok(parts.join("#---\n"))
        }
    }
}

// ---- YAML in ----

fn yaml(text: &str) -> Result<Vec<Json>, String> {
    let docs = YamlLoader::load_from_str(text).map_err(|e| {
        format!(
            "this is not YAML: {} at line {} column {}",
            e.info(),
            e.marker().line(),
            e.marker().col() + 1
        )
    })?;
    Ok(docs
        .iter()
        .map(from_yaml)
        .filter(|d| *d != Json::Null)
        .collect())
}

fn from_yaml(y: &Yaml) -> Json {
    match y {
        Yaml::Real(s) => {
            // As written: `1.10` stays so. `.inf` is no JSON number.
            if serde_json::from_str::<serde_json::Number>(s).is_ok() {
                Json::Raw(s.clone())
            } else {
                Json::Str(s.clone())
            }
        }
        Yaml::Integer(n) => Json::Int((*n).into()),
        Yaml::String(s) => Json::Str(s.clone()),
        Yaml::Boolean(b) => Json::Bool(*b),
        Yaml::Array(a) => Json::List(a.iter().map(from_yaml).collect()),
        Yaml::Hash(h) => {
            let mut out: Vec<(String, Json)> = Vec::new();
            for (k, v) in h {
                // `<<` brings in the keys of another map that are not here.
                if k.as_str() == Some("<<") {
                    let parts = match from_yaml(v) {
                        Json::List(l) => l,
                        one => vec![one],
                    };
                    for p in parts {
                        if let Json::Obj(o) = p {
                            for (k, v) in o {
                                if !out.iter().any(|(x, _)| *x == k)
                                    && !h.contains_key(&Yaml::String(k.clone()))
                                {
                                    out.push((k, v));
                                }
                            }
                        }
                    }
                    continue;
                }
                let key = match from_yaml(k) {
                    Json::Str(s) | Json::Raw(s) => s,
                    other => other.pretty(),
                };
                out.push((key, from_yaml(v)));
            }
            Json::Obj(out)
        }
        Yaml::Alias(_) | Yaml::Null | Yaml::BadValue => Json::Null,
    }
}

// ---- YAML out ----

/// Whether a reader of YAML 1.1 or 1.2 takes these words as text.
fn is_plain(s: &str) -> bool {
    let first = s.chars().next();
    let odd = first.is_none_or(|c| "-?:,[]{}#&*!|>'\"%@` \t".contains(c))
        || s.ends_with([' ', '\t', ':'])
        || s.contains(": ")
        || s.contains(" #")
        || s.chars().any(char::is_control);
    let word = matches!(
        s.to_lowercase().as_str(),
        "null" | "~" | "true" | "false" | "yes" | "no" | "on" | "off" | "y" | "n"
    );
    // Numbers, dates and `10:30` (a number of seconds in YAML 1.1).
    let number = first.is_some_and(|c| c.is_ascii_digit() || matches!(c, '+' | '.' | '-'))
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.:_".contains(c))
        && !s
            .chars()
            .any(|c| c.is_ascii_alphabetic() && !"xXoOeEabcdfABCDFinaNtTzZ".contains(c));
    !odd && !word && !number
}

fn quote(s: &str) -> String {
    if is_plain(s) {
        s.to_owned()
    } else if s.chars().any(char::is_control) || s.contains('\'') {
        serde_json::Value::from(s).to_string()
    } else {
        format!("'{s}'")
    }
}

fn scalar(v: &Json) -> Option<String> {
    Some(match v {
        Json::Str(s) => quote(s),
        Json::List(l) if l.is_empty() => "[]".into(),
        Json::Obj(o) if o.is_empty() => "{}".into(),
        Json::List(_) | Json::Obj(_) => return None,
        other => other.pretty(),
    })
}

fn write_yaml(v: &Json, depth: usize, out: &mut String) {
    let pad = "  ".repeat(depth);
    match v {
        Json::Obj(o) if !o.is_empty() => {
            for (k, x) in o {
                out.push_str(&pad);
                out.push_str(&quote(k));
                out.push(':');
                match scalar(x) {
                    Some(s) => {
                        out.push(' ');
                        out.push_str(&s);
                        out.push('\n');
                    }
                    None => {
                        out.push('\n');
                        write_yaml(x, depth + 1, out);
                    }
                }
            }
        }
        Json::List(l) if !l.is_empty() => {
            for x in l {
                out.push_str(&pad);
                out.push_str("- ");
                if let Some(s) = scalar(x) {
                    out.push_str(&s);
                    out.push('\n');
                } else {
                    // The first key goes beside the dash.
                    let mut inner = String::new();
                    write_yaml(x, depth + 1, &mut inner);
                    out.push_str(inner.get(pad.len() + 2..).unwrap_or(&inner));
                }
            }
        }
        other => {
            out.push_str(&scalar(other).unwrap_or_default());
            out.push('\n');
        }
    }
}

// ---- properties ----

/// Keys and values as `java.util.Properties` reads them; a key given twice has its last value.
fn properties(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut lines = text.lines();
    while let Some(l) = lines.next() {
        let mut line = l.trim_start().to_owned();
        if line.is_empty() || line.starts_with(['#', '!']) {
            continue;
        }
        // An odd number of backslashes at the end goes on in the next line.
        while line.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1 {
            line.pop();
            match lines.next() {
                Some(n) => line.push_str(n.trim_start()),
                None => break,
            }
        }
        let mut end = line.len();
        let mut escaped = false;
        for (i, c) in line.char_indices() {
            if !escaped && (matches!(c, '=' | ':') || c.is_whitespace()) {
                end = i;
                break;
            }
            escaped = c == '\\' && !escaped;
        }
        let (key, rest) = line.split_at(end);
        let rest = rest.trim_start();
        let rest = rest.strip_prefix(['=', ':']).unwrap_or(rest).trim_start();
        let key = unescape(key);
        out.retain(|(k, _)| *k != key);
        out.push((key, unescape(rest)));
    }
    out
}

fn unescape(s: &str) -> String {
    let mut units: Vec<u16> = Vec::new();
    let mut c = s.chars();
    let mut buf = [0u16; 2];
    while let Some(x) = c.next() {
        let x = if x == '\\' {
            match c.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some('r') => '\r',
                Some('f') => '\u{c}',
                Some('u') => {
                    let hex: String = c.by_ref().take(4).collect();
                    if let Ok(u) = u16::from_str_radix(&hex, 16) {
                        units.push(u);
                    }
                    continue;
                }
                Some(o) => o,
                None => break,
            }
        } else {
            x
        };
        units.extend_from_slice(x.encode_utf16(&mut buf));
    }
    String::from_utf16_lossy(&units)
}

enum Step {
    Key(String),
    At(usize),
}

/// `a.b[0]` and `a[x.y]`: a number in brackets is a place in a list, anything else a key.
fn steps(key: &str) -> Vec<Step> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut rest = key;
    while let Some(c) = rest.chars().next() {
        if c == '['
            && let Some(end) = rest.find(']')
        {
            if !word.is_empty() {
                out.push(Step::Key(std::mem::take(&mut word)));
            }
            let inner = &rest[1..end];
            out.push(
                inner
                    .parse()
                    .map_or_else(|_| Step::Key(format!("[{inner}]")), Step::At),
            );
            rest = &rest[end + 1..];
            rest = rest.strip_prefix('.').unwrap_or(rest);
            continue;
        }
        if c == '.' {
            out.push(Step::Key(std::mem::take(&mut word)));
        } else {
            word.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    if !word.is_empty() || out.is_empty() {
        out.push(Step::Key(word));
    }
    out
}

/// More than any configuration has: `a[999999999]` must not fill the memory.
const LONGEST: usize = 10_000;

/// Puts a value in its place; false when something else is there.
fn put(at: &mut Json, path: &[Step], v: &str) -> bool {
    let Some((first, rest)) = path.split_first() else {
        if *at != Json::Null {
            return false;
        }
        *at = typed(v);
        return true;
    };
    match first {
        Step::Key(k) => {
            if *at == Json::Null {
                *at = Json::Obj(Vec::new());
            }
            let Json::Obj(o) = at else { return false };
            if let Some((_, x)) = o.iter_mut().find(|(n, _)| n == k) {
                return put(x, rest, v);
            }
            let mut x = Json::Null;
            put(&mut x, rest, v) && {
                o.push((k.clone(), x));
                true
            }
        }
        Step::At(i) => {
            if *at == Json::Null {
                *at = Json::List(Vec::new());
            }
            let Json::List(l) = at else { return false };
            if *i >= LONGEST {
                return false;
            }
            if l.len() <= *i {
                l.resize(i + 1, Json::Null);
            }
            put(&mut l[*i], rest, v)
        }
    }
}

/// `true` and whole numbers as such; `1.10` and `007` stay as they are written.
fn typed(v: &str) -> Json {
    match v {
        "true" => Json::Bool(true),
        "false" => Json::Bool(false),
        _ => match v.parse::<i128>() {
            Ok(n) if n.to_string() == v => Json::Int(n),
            _ => match v.parse::<f64>() {
                Ok(n) if n.is_finite() && format!("{n:?}") == v => Json::Raw(v.to_owned()),
                _ => Json::str(v),
            },
        },
    }
}

fn tree(list: &[(String, String)]) -> Json {
    let mut top = Json::Obj(Vec::new());
    for (k, v) in list {
        let kept = top.clone();
        // `a=1` beside `a.b=2` has no place in a tree: that key stays whole.
        if !put(&mut top, &steps(k), v) {
            top = kept;
            if let Json::Obj(o) = &mut top {
                o.push((k.clone(), typed(v)));
            }
        }
    }
    top
}

fn escape(s: &str, key: bool) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '=' | ':' | ' ' if key => {
                out.push('\\');
                out.push(c);
            }
            '#' | '!' if key && i == 0 => {
                out.push('\\');
                out.push(c);
            }
            ' ' if i == 0 => out.push_str("\\ "),
            c => out.push(c),
        }
    }
    out
}

fn flat(v: &Json, at: &str, out: &mut String) {
    match v {
        Json::Obj(o) if !o.is_empty() => {
            for (k, x) in o {
                // A key with dots in it is one key.
                let k = if k.starts_with('[') || !k.contains('.') {
                    k.clone()
                } else {
                    format!("[{k}]")
                };
                let path = match (at.is_empty(), k.starts_with('[')) {
                    (true, _) => k,
                    (_, true) => format!("{at}{k}"),
                    _ => format!("{at}.{k}"),
                };
                flat(x, &path, out);
            }
        }
        Json::List(l) if !l.is_empty() => {
            for (i, x) in l.iter().enumerate() {
                flat(x, &format!("{at}[{i}]"), out);
            }
        }
        other => {
            let value = match other {
                Json::Str(s) => escape(s, false),
                Json::Null | Json::List(_) | Json::Obj(_) => String::new(),
                x => x.pretty(),
            };
            out.push_str(&format!("{}={value}\n", escape(at, true)));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::Format::{Json as J, Properties as P, Yaml as Y};
    use super::*;

    #[test]
    fn spring_configuration_goes_both_ways() {
        let y = "server:\n  port: 8080\nspring:\n  datasource:\n    url: jdbc:h2:mem:a\n    password: '007'\n  profiles:\n    - dev\n    - 'yes'\nlist:\n  - name: a b\n    on: true\n  - name: c\nversion: 1.10\nempty: ''\n";
        let p = convert(y, Y, P).unwrap();
        assert_eq!(
            p,
            "server.port=8080\nspring.datasource.url=jdbc:h2:mem:a\nspring.datasource.password=007\nspring.profiles[0]=dev\nspring.profiles[1]=yes\nlist[0].name=a b\nlist[0].on=true\nlist[1].name=c\nversion=1.10\nempty=\n"
        );
        // `on` as a key and `1.10` are quoted, so that nothing reads them as something else.
        let back = convert(&p, P, Y).unwrap();
        assert_eq!(
            back,
            y.replace("    on: true", "    'on': true")
                .replace("1.10", "'1.10'")
        );
        assert_eq!(convert(&back, Y, P).unwrap(), p);
    }

    #[test]
    fn what_properties_files_do() {
        let p = "# note\na.b = 1\na.long=one,\\\n    two\nc\\:d: x\\u00e9\\ny\n! more\npath=C:\\\\dir\nk v\na.b=2\nx=1\nx.y=2\nm[p.q]=z\n";
        assert_eq!(
            convert(p, P, J).unwrap(),
            "{\n  \"a\": {\n    \"long\": \"one,two\",\n    \"b\": 2\n  },\n  \"c:d\": \"xé\\ny\",\n  \"path\": \"C:\\\\dir\",\n  \"k\": \"v\",\n  \"x\": 1,\n  \"x.y\": 2,\n  \"m\": {\n    \"[p.q]\": \"z\"\n  }\n}\n"
        );
        assert!(convert("a[999999999999]=1", P, J).unwrap().contains("999"));
        assert!(convert("a[99999999]=1", P, J).is_ok());
    }

    #[test]
    fn documents_merges_and_mistakes() {
        let y = "a: 1\n---\na: 2\n";
        assert_eq!(convert(y, Y, P).unwrap(), "a=1\n#---\na=2\n");
        assert_eq!(convert("a=1\n#---\na=2\n", P, Y).unwrap(), y);
        assert!(convert(y, Y, J).unwrap_err().contains("several"));
        let m = "base: &b\n  x: 1\n  y: 2\nuse:\n  <<: *b\n  y: 3\n";
        assert!(convert(m, Y, P).unwrap().ends_with("use.x=1\nuse.y=3\n"));
        assert!(convert("a: [1", Y, J).unwrap_err().contains("line"));
        assert!(convert("[1]", J, P).is_err());
        for s in [
            "1e3",
            "0x1F",
            "2026-01-01",
            "10:30",
            "null",
            "- a",
            "a: b",
            "",
            "#x",
            "a'b",
        ] {
            let y = convert(&Json::Obj(vec![("k".into(), Json::str(s))]).pretty(), J, Y).unwrap();
            assert_eq!(
                yaml(&y).unwrap(),
                [Json::Obj(vec![("k".into(), Json::str(s))])],
                "{y}"
            );
        }
    }
}

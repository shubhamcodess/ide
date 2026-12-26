//! A request as a person writes it: its parts, which of them are secrets, and
//! how variables and the names in its path are filled in.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Stands for a value that is kept apart and is not shown.
pub const KEPT: &str = "(kept)";

fn yes() -> bool {
    true
}

/// A name with its value: a header, a parameter, a field of a form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pair {
    pub name: String,
    #[serde(default)]
    pub value: String,
    /// Unticked ones stay in the list and are not sent.
    #[serde(default = "yes")]
    pub on: bool,
    /// The value is the path of a file (only in a form with files).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub file: bool,
    /// The type of a part in a form with files, when it has one of its own.
    #[serde(default, rename = "type", skip_serializing_if = "String::is_empty")]
    pub kind: String,
}

/// Who asks: `none`, `bearer`, `basic` or `key`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Auth {
    pub kind: String,
    pub user: String,
    /// The header or parameter a key goes into.
    pub name: String,
    pub secret: String,
    /// The key goes into the address instead of a header.
    pub query: bool,
}

/// What is sent along: `none`, `json`, `xml`, `text`, `form`, `files`, or
/// `file`, whose text is the path of one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Body {
    pub kind: String,
    pub text: String,
    pub fields: Vec<Pair>,
}

/// A request, as it is kept and as it is sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Request {
    /// Empty until it is saved.
    pub id: String,
    pub name: String,
    pub group: String,
    /// The organisation or project it belongs to: a folder.
    pub place: String,
    /// The application it goes to; the address is then a path.
    pub run: String,
    pub method: String,
    pub url: String,
    /// Parameters that are not sent now.
    pub off: Vec<Pair>,
    /// Values for `{names}` in the path.
    pub path: BTreeMap<String, String>,
    pub headers: Vec<Pair>,
    pub auth: Auth,
    pub body: Body,
    /// Goes on to where an answer points.
    pub follow: bool,
}

impl Default for Request {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            group: String::new(),
            place: String::new(),
            run: String::new(),
            method: "GET".to_owned(),
            url: String::new(),
            off: Vec::new(),
            path: BTreeMap::new(),
            headers: Vec::new(),
            auth: Auth::default(),
            body: Body::default(),
            follow: true,
        }
    }
}

/// Values that are kept apart, by where they belong.
pub type Secrets = BTreeMap<String, String>;

/// Whether a header, parameter or field of this name holds a secret.
#[must_use]
pub fn secret_name(name: &str) -> bool {
    let n: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    [
        "authorization",
        "cookie",
        "password",
        "passwd",
        "secret",
        "token",
        "apikey",
        "credential",
    ]
    .iter()
    .any(|w| n.contains(w))
}

/// Every place of a request that can hold a secret, with its name.
fn each(r: &mut Request, mut f: impl FnMut(String, &mut String)) {
    if !r.auth.secret.is_empty() {
        f("auth".to_owned(), &mut r.auth.secret);
    }
    let lists = [
        ("header", &mut r.headers),
        ("off", &mut r.off),
        ("field", &mut r.body.fields),
    ];
    for (what, list) in lists {
        for (n, p) in list.iter_mut().enumerate() {
            if !p.file && !p.value.is_empty() && secret_name(&p.name) {
                f(format!("{what}:{n}:{}", p.name), &mut p.value);
            }
        }
    }
    if let Some((path, query)) = r.url.split_once('?') {
        let (query, end) = query
            .split_once('#')
            .map_or((query, None), |(q, h)| (q, Some(h)));
        let parts: Vec<String> = query
            .split('&')
            .enumerate()
            .map(|(n, part)| match part.split_once('=') {
                Some((name, value)) if !value.is_empty() && secret_name(name) => {
                    let mut value = value.to_owned();
                    f(format!("query:{n}:{name}"), &mut value);
                    format!("{name}={value}")
                }
                _ => part.to_owned(),
            })
            .collect();
        let end = end.map(|h| format!("#{h}")).unwrap_or_default();
        r.url = format!("{path}?{}{end}", parts.join("&"));
    }
}

/// Takes the secrets out; a value that only names a variable is none.
#[must_use]
pub fn hide(mut r: Request) -> (Request, Secrets) {
    let mut out = Secrets::new();
    each(&mut r, |key, value| {
        if !value.contains("{{") {
            out.insert(key, std::mem::replace(value, KEPT.to_owned()));
        }
    });
    (r, out)
}

/// The value of a place that is asked for by name: rows may have moved since.
fn find<'a>(known: &'a Secrets, key: &str) -> Option<&'a String> {
    known.get(key).or_else(|| {
        let mut p = key.splitn(3, ':');
        let (what, name) = (p.next()?, p.nth(1)?);
        known.iter().find_map(|(k, v)| {
            let mut q = k.splitn(3, ':');
            let same =
                |a: &str| a == what || matches!((a, what), ("off", "query") | ("query", "off"));
            (same(q.next()?) && q.nth(1)? == name).then_some(v)
        })
    })
}

/// Puts the secrets back. Gives the names of those that are not known.
#[must_use]
pub fn fill(mut r: Request, known: &Secrets) -> (Request, Vec<String>) {
    let mut missing = Vec::new();
    each(&mut r, |key, value| {
        if value != KEPT {
            return;
        }
        match find(known, &key) {
            Some(v) => value.clone_from(v),
            None => missing.push(match key.rsplit(':').next() {
                Some("auth") | None => "the authorization".to_owned(),
                Some(n) => n.to_owned(),
            }),
        }
    });
    (r, missing)
}

/// `{{name}}` with its value. Names without one are told.
#[must_use]
pub fn with_vars(text: &str, vars: &BTreeMap<String, String>, missing: &mut Vec<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("{{") {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let inside = &from[2..];
        let name = inside.find("}}").map(|e| (&inside[..e], &inside[e + 2..]));
        match name {
            Some((n, after)) if named(n.trim()) => {
                let n = n.trim();
                match vars.get(n).cloned().or_else(|| made(n)) {
                    Some(v) => out.push_str(&v),
                    None => {
                        missing.push(n.to_owned());
                        out.push_str(&from[..from.len() - after.len()]);
                    }
                }
                rest = after;
            }
            _ => {
                out.push_str("{{");
                rest = inside;
            }
        }
    }
    out.push_str(rest);
    out
}
/// A variable, a value that is made up (`$uuid`), or a place in an answer that
/// came before (`login.response.body.$.items[0].id`).
fn named(n: &str) -> bool {
    !n.is_empty()
        && n.chars().all(|c| {
            c.is_alphanumeric()
                || matches!(c, '_' | '-' | '.' | '$' | '[' | ']')
                || (n.starts_with('$') && matches!(c, '(' | ')' | ',' | ' '))
        })
}

/// What `{{$uuid}}` and the like stand for; new at each place.
fn made(name: &str) -> Option<String> {
    use time::format_description::well_known::Rfc3339;
    let rest = name.strip_prefix('$')?;
    let mut words = rest
        .split(['(', ')', ',', ' '])
        .map(str::trim)
        .filter(|w| !w.is_empty());
    let what = words.next()?;
    let numbers: Vec<i64> = words.filter_map(|w| w.parse().ok()).collect();
    let mut b = [0_u8; 16];
    getrandom::fill(&mut b).ok()?;
    let any = u128::from_le_bytes(b);
    let now = time::OffsetDateTime::now_utc();
    Some(match what {
        "uuid" | "guid" | "random.uuid" => {
            b[6] = (b[6] & 0x0f) | 0x40;
            b[8] = (b[8] & 0x3f) | 0x80;
            let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
            format!(
                "{}-{}-{}-{}-{}",
                &h[..8],
                &h[8..12],
                &h[12..16],
                &h[16..20],
                &h[20..]
            )
        }
        "timestamp" => now.unix_timestamp().to_string(),
        "isoTimestamp" => now.replace_nanosecond(0).ok()?.format(&Rfc3339).ok()?,
        "randomInt" | "random.integer" => {
            let (from, to) = match numbers[..] {
                [from, to, ..] => (from, to),
                [to] => (0, to),
                [] => (0, 1000),
            };
            let wide = u128::try_from(i128::from(to) - i128::from(from)).ok()?;
            let step = any.checked_rem(wide)?;
            (i128::from(from) + i128::try_from(step).ok()?).to_string()
        }
        "random.alphanumeric" => {
            let long = numbers.first().map_or(10, |n| *n).clamp(1, 1000);
            let mut b = vec![0_u8; usize::try_from(long).ok()?];
            getrandom::fill(&mut b).ok()?;
            let all = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
            b.iter()
                .map(|x| char::from(all[usize::from(*x) % all.len()]))
                .collect()
        }
        _ => return None,
    })
}

/// Percent-encodes what an address cannot hold; what is encoded already stays.
#[must_use]
pub fn encoded(text: &str, all: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        let free = b.is_ascii_alphanumeric() || b"-._~".contains(&b);
        let fits = !all && b.is_ascii_graphic() && !br#""<>\^`{|}"#.contains(&b);
        if free || fits {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The names in the path that need a value: `{id}`, and Spring's `{id:\\d+}`.
fn path_names(path: &str, values: &BTreeMap<String, String>, missing: &mut Vec<String>) -> String {
    let mut out = String::with_capacity(path.len());
    let mut rest = path;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        // A pattern may hold braces of its own.
        let mut depth = 0_usize;
        let end = rest[at..].char_indices().find_map(|(i, c)| {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            (depth == 0).then_some(at + i)
        });
        let Some(end) = end else { break };
        let name = rest[at + 1..end].split(':').next().unwrap_or_default();
        let name = name.trim_start_matches('*');
        match values.get(name).filter(|v| !v.is_empty()) {
            Some(v) => out.push_str(&encoded(v, true)),
            None => missing.push(name.to_owned()),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

fn local(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]") || host.ends_with(".localhost")
}

/// The variables of a file over those of the environment. They may be made of
/// each other.
///
/// # Errors
/// Variables that go round in circles.
pub fn layered(
    mut vars: BTreeMap<String, String>,
    over: &[(String, String)],
) -> Result<BTreeMap<String, String>, String> {
    for (n, v) in over {
        // `@host = {{host}}` means the one below.
        let own = format!("{{{{{n}}}}}");
        let v = match vars.get(n) {
            Some(below) => v.replace(&own, below),
            None => v.clone(),
        };
        vars.insert(n.clone(), v);
    }
    for _ in 0..10 {
        let mut same = true;
        for (n, _) in over {
            let was = vars.get(n).cloned().unwrap_or_default();
            let now = with_vars(&was, &vars, &mut Vec::new());
            if now.len() > 64 * 1024 && now.contains("{{") {
                return Err(format!("The variable {n} is made of itself."));
            }
            same &= now == was;
            vars.insert(n.clone(), now);
        }
        if same {
            break;
        }
    }
    Ok(vars)
}

/// The request with every variable and name filled in, ready to go.
///
/// # Errors
/// What has no value yet, in words.
pub fn ready(
    mut r: Request,
    base: &str,
    vars: &BTreeMap<String, String>,
) -> Result<Request, String> {
    let mut missing = Vec::new();
    let mut values = r.path.clone();
    for v in values.values_mut() {
        *v = with_vars(v, vars, &mut missing);
    }
    let url = with_vars(r.url.trim(), vars, &mut missing);
    let cut = url.find(['?', '#']).unwrap_or(url.len());
    let mut open = Vec::new();
    let path = path_names(&url[..cut], &values, &mut open);
    let mut url = encoded(&format!("{path}{}", &url[cut..]), false);
    for p in r.headers.iter_mut().chain(&mut r.body.fields) {
        if p.on {
            p.name = with_vars(p.name.trim(), vars, &mut missing);
            p.value = with_vars(&p.value, vars, &mut missing);
        }
    }
    for v in [&mut r.auth.user, &mut r.auth.name, &mut r.auth.secret] {
        *v = with_vars(v, vars, &mut missing);
    }
    if r.body.kind == "file" {
        r.body.text = with_vars(&r.body.text, vars, &mut missing);
    }
    // Braces in a body may be meant as they are.
    r.body.text = with_vars(&r.body.text, vars, &mut Vec::new());
    if !missing.is_empty() {
        missing.sort();
        missing.dedup();
        return Err(format!(
            "No value for {}. Set it in the environment.",
            missing.join(", ")
        ));
    }
    if !open.is_empty() {
        return Err(format!("Fill in {} first.", open.join(" and ")));
    }
    if url.starts_with('/') || url.is_empty() {
        if base.is_empty() {
            return Err("Choose an application, or write the whole address.".to_owned());
        }
        url = format!("{base}{}{url}", if url.is_empty() { "/" } else { "" });
    } else if !url.contains("://") {
        let host = url.split(['/', ':', '?']).next().unwrap_or_default();
        url = format!("{}://{url}", if local(host) { "http" } else { "https" });
    }
    r.url = url;
    Ok(r)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn pair(name: &str, value: &str) -> Pair {
        Pair {
            name: name.to_owned(),
            value: value.to_owned(),
            on: true,
            file: false,
            kind: String::new(),
        }
    }

    #[test]
    fn secrets_are_taken_out_and_put_back() {
        let r = Request {
            url: "/a?page=1&access_token=abc#x".to_owned(),
            headers: vec![
                pair("Accept", "*/*"),
                pair("X-Api-Key", "k1"),
                pair("Cookie", "{{c}}"),
            ],
            auth: Auth {
                kind: "bearer".to_owned(),
                secret: "t0p".to_owned(),
                ..Auth::default()
            },
            ..Request::default()
        };
        let (shown, kept) = hide(r.clone());
        let text = serde_json::to_string(&shown).unwrap();
        assert!(
            !text.contains("abc") && !text.contains("k1") && !text.contains("t0p"),
            "{text}"
        );
        assert_eq!(shown.url, "/a?page=1&access_token=(kept)#x");
        assert_eq!(shown.headers[2].value, "{{c}}");
        assert_eq!(fill(shown.clone(), &kept), (r, vec![]));

        // A row that moved is still known by its name; one that is new is not.
        let mut moved = shown;
        moved.headers.swap(0, 1);
        moved.headers.push(pair("Authorization", KEPT));
        let (back, missing) = fill(moved, &kept);
        assert_eq!(back.headers[0].value, "k1");
        assert_eq!(missing, ["Authorization"]);
    }

    #[test]
    fn values_that_are_made_up() {
        let say = |t: &str| with_vars(t, &BTreeMap::new(), &mut Vec::new());
        let id = say("{{$uuid}}");
        assert!(id.len() == 36 && id.as_bytes()[14] == b'4');
        assert_ne!(id, say("{{ $random.uuid }}"));
        assert!(say("{{$timestamp}}").parse::<u64>().unwrap() > 1_700_000_000);
        assert!(say("{{$isoTimestamp}}").ends_with('Z'));
        let n: i64 = say("{{$randomInt 5 7}}").parse().unwrap();
        assert!((5..7).contains(&n));
        assert_eq!(
            say("{{$random.integer(3, 3)}}{{$nope}}"),
            "{{$random.integer(3, 3)}}{{$nope}}"
        );
        assert_eq!(say("{{$random.alphanumeric(12)}}").len(), 12);
        let v = BTreeMap::from([("a.response.body.$.b[0]".to_owned(), "x".to_owned())]);
        assert_eq!(
            with_vars("{{a.response.body.$.b[0]}}", &v, &mut Vec::new()),
            "x"
        );
    }

    #[test]
    fn variables_of_a_file_are_made_of_each_other() {
        let two = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let env = BTreeMap::from([two("host", "h"), two("port", "1")]);
        let over = [
            two("base", "http://{{host}}:{{port}}"),
            two("host", "{{host}}.test"),
        ];
        let v = layered(env.clone(), &over).unwrap();
        assert_eq!(v["base"], "http://h.test:1");
        assert!(
            layered(
                env.clone(),
                &[two("a", "{{b}}{{b}}"), two("b", "{{a}}{{a}}")]
            )
            .is_err()
        );
        assert_eq!(layered(env, &[two("a", "{{a}}")]).unwrap()["a"], "{{a}}");
    }

    #[test]
    fn variables_and_names_in_the_path_are_filled_in() {
        let vars = BTreeMap::from([
            ("host".to_owned(), "api.example.com".to_owned()),
            ("t".to_owned(), "x y".to_owned()),
        ]);
        let mut r = Request {
            url: "{{host}}/o/{id}/{name:[a-z]{2}}?q={{t}}&f=[1]".to_owned(),
            path: BTreeMap::from([
                ("id".to_owned(), "a/b".to_owned()),
                ("name".to_owned(), "de".to_owned()),
            ]),
            ..Request::default()
        };
        r.body.text = r#"{"a":"{{t}}","b":"{{none}}"}"#.to_owned();
        let sent = ready(r.clone(), "", &vars).unwrap();
        assert_eq!(sent.url, "https://api.example.com/o/a%2Fb/de?q=x%20y&f=[1]");
        assert_eq!(sent.body.text, r#"{"a":"x y","b":"{{none}}"}"#);

        r.path.clear();
        assert_eq!(
            ready(r.clone(), "", &vars).unwrap_err(),
            "Fill in id and name first."
        );
        r.url = "/x/{{none}}".to_owned();
        assert!(
            ready(r.clone(), "http://localhost:1", &vars)
                .unwrap_err()
                .contains("none")
        );
        r.url = "/x".to_owned();
        assert!(
            ready(r.clone(), "", &vars)
                .unwrap_err()
                .contains("whole address")
        );
        r.url = "localhost:8080/x".to_owned();
        assert_eq!(ready(r, "", &vars).unwrap().url, "http://localhost:8080/x");
    }
}

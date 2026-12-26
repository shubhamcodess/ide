//! What is known of files with fixed keys: Compose, Kubernetes, GitHub
//! workflows and OpenAPI (`*.keys`), each read once when the first such file is
//! looked at.

use std::collections::HashMap;
use std::sync::LazyLock;

/// What may stand at a place, one of the alternatives of a [`Ty`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Text,
    /// A text that YAML must not take for a number or a yes.
    Strict,
    Bool,
    Num,
    Time,
    Size,
    /// `500m`, `128Mi`, `2`.
    Amount,
    Null,
    Any,
    /// Names with plain values, or a list of `NAME=value`.
    Pairs,
    /// One text or a list of them.
    Texts,
    /// One of these; `x*` is anything that begins so.
    OneOf(Vec<&'static str>),
    /// A text, mostly one of these.
    Mostly(Vec<&'static str>),
    /// `8080:80`.
    Port,
    /// `data:/var/lib/data`.
    Mount,
    /// `host`, `service:other`.
    NetMode,
    /// A name of a section of the file.
    Name(&'static str),
    List(Box<Ty>),
    /// A block with the keys of a group.
    Block(&'static str),
    /// A block with free names, or names of a section.
    Named(Option<&'static str>, Box<Ty>),
}
pub(crate) type Ty = Vec<Kind>;

#[derive(Debug)]
pub(crate) struct Key {
    pub(crate) name: &'static str,
    pub(crate) needed: bool,
    pub(crate) ty: Ty,
    pub(crate) about: &'static str,
}
#[derive(Debug, Default)]
pub(crate) struct Group {
    /// `a service`.
    pub(crate) what: &'static str,
    pub(crate) keys: Vec<Key>,
}

impl Group {
    pub(crate) fn key(&self, name: &str) -> Option<&Key> {
        self.keys.iter().find(|k| k.name == name)
    }
}

type Groups = LazyLock<HashMap<&'static str, Group>>;
static COMPOSE: Groups = LazyLock::new(|| read(include_str!("compose.keys")).0);
static KUBE: Groups = LazyLock::new(|| read(include_str!("kube.keys")).0);
static WORKFLOW: Groups = LazyLock::new(|| read(include_str!("workflow.keys")).0);
static OPENAPI: Groups = LazyLock::new(|| read(include_str!("openapi.keys")).0);

/// A group by its name; the letter before `/` says whose it is.
pub(crate) fn group(name: &str) -> Option<&'static Group> {
    match name.split_once('/').map(|(of, _)| of) {
        None => &COMPOSE,
        Some("k") => &KUBE,
        Some("w") => &WORKFLOW,
        Some(_) => &OPENAPI,
    }
    .get(name)
}

/// The name of a group as it is kept, for one put together.
pub(crate) fn name_of(name: &str) -> Option<&'static str> {
    KUBE.get_key_value(name).map(|(k, _)| *k)
}

/// The groups, and the lines that could not be read (none: a test looks).
fn read(text: &'static str) -> (HashMap<&'static str, Group>, Vec<&'static str>) {
    let mut all: HashMap<&'static str, Group> = HashMap::new();
    let mut bad = Vec::new();
    let mut now = "";
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((name, what)) = line.strip_prefix('[').and_then(|l| l.split_once("] ")) {
            now = name;
            all.entry(name).or_default().what = what;
            continue;
        }
        let key = line.split_once(" -- ").and_then(|(head, about)| {
            let (name, ty) = head.split_once(' ')?;
            let (ty, rest) = parse(ty)?;
            rest.is_empty().then_some(Key {
                name: name.trim_end_matches('!'),
                needed: name.ends_with('!'),
                ty,
                about,
            })
        });
        match key {
            Some(k) => all.entry(now).or_default().keys.push(k),
            None => bad.push(line),
        }
    }
    (all, bad)
}

fn parse(mut t: &'static str) -> Option<(Ty, &'static str)> {
    let mut out = Vec::new();
    loop {
        let (kind, rest) = one(t)?;
        out.push(kind);
        match rest.strip_prefix('|') {
            Some(r) => t = r,
            None => return Some((out, rest)),
        }
    }
}

fn one(t: &'static str) -> Option<(Kind, &'static str)> {
    if let Some(r) = t.strip_prefix('[') {
        let (ty, r) = parse(r)?;
        return Some((Kind::List(Box::new(ty)), r.strip_prefix(']')?));
    }
    if let Some(r) = t.strip_prefix('{') {
        let (name, r) = r.split_once('}')?;
        return Some((Kind::Block(name), r));
    }
    if let Some(r) = t.strip_prefix('<') {
        let (of, r) = match r.strip_prefix('&').and_then(|r| r.split_once(':')) {
            Some((of, r)) => (Some(of), r),
            None => (None, r),
        };
        let (ty, r) = parse(r)?;
        return Some((Kind::Named(of, Box::new(ty)), r.strip_prefix('>')?));
    }
    let end = t.find(['|', ']', '>']).unwrap_or(t.len());
    let (word, rest) = t.split_at_checked(end)?;
    let words = |w: &'static str| w.split(',').collect();
    let kind = match word {
        "text" => Kind::Text,
        "string" => Kind::Strict,
        "amount" => Kind::Amount,
        "bool" => Kind::Bool,
        "num" => Kind::Num,
        "time" => Kind::Time,
        "size" => Kind::Size,
        "null" => Kind::Null,
        "any" => Kind::Any,
        "pairs" => Kind::Pairs,
        "texts" => Kind::Texts,
        "port" => Kind::Port,
        "mount" => Kind::Mount,
        "netmode" => Kind::NetMode,
        w => match (
            w.strip_prefix('='),
            w.strip_prefix('~'),
            w.strip_prefix('&'),
        ) {
            (Some(w), _, _) => Kind::OneOf(words(w)),
            (_, Some(w), _) => Kind::Mostly(words(w)),
            (_, _, Some(w)) => Kind::Name(w),
            _ => return None,
        },
    };
    Some((kind, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_read_and_every_group_is_there() {
        fn blocks(ty: &Ty, out: &mut Vec<&'static str>) {
            for k in ty {
                match k {
                    Kind::Block(b) => out.push(b),
                    Kind::List(t) | Kind::Named(_, t) => blocks(t, out),
                    _ => {}
                }
            }
        }
        for text in [
            include_str!("compose.keys"),
            include_str!("kube.keys"),
            include_str!("workflow.keys"),
            include_str!("openapi.keys"),
        ] {
            complete(text);
        }
        fn complete(text: &'static str) {
            let (all, bad) = read(text);
            assert_eq!(bad, Vec::<&str>::new());
            // A whole file, and each kind of manifest.
            let mut used: Vec<&str> = all
                .keys()
                .filter(|n| {
                    n.ends_with("file")
                        || **n == "k/some"
                        || n.starts_with("k/") && n[2..].starts_with(char::is_uppercase)
                })
                .copied()
                .collect();
            for g in all.values() {
                assert!(!g.what.is_empty() && !g.keys.is_empty());
                for k in &g.keys {
                    blocks(&k.ty, &mut used);
                }
            }
            for name in &used {
                assert!(all.contains_key(name), "{name}");
            }
            for name in all.keys() {
                assert!(used.contains(name), "{name} is not used");
            }
        }
    }
}

//! Compose files: YAML whose keys, values and names are known (ADR-0073).
//! What the engine's own tool would refuse is said on its line.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use core_syntax::Reading;
use yaml_rust2::Event;
use yaml_rust2::parser::{MarkedEventReceiver, Parser};
use yaml_rust2::scanner::{Marker, TScalarStyle};

use crate::keys::{Kind, Ty, group};
use crate::scan::{Scan, nearest};

/// How far a merge or an alias is followed.
const DEEP: usize = 8;

/// What a service is made from.
const MADE_BY: [&str; 4] = ["image", "build", "extends", "provider"];

/// A file that stands for itself: what it names must be in it.
pub(crate) fn whole(text: &str) -> Reading {
    read(text, true)
}

/// One like `compose.dev.yaml`: it may be laid over another and name what is
/// only there. Where each service has its image it can stand for itself, and
/// what is missing is said as a doubt.
pub(crate) fn part(text: &str) -> Reading {
    read(text, false)
}

fn read(text: &str, whole: bool) -> Reading {
    let mut out = crate::yaml::read(text);
    if out.notes.iter().any(|n| !n.warning) || text.contains("{%") {
        return out;
    }
    // Of several documents the first is the one Compose reads.
    let Some(root) = trees(text).and_then(|t| t.into_iter().next()) else {
        return out;
    };
    let mut c = Check::new(text, "Compose");
    c.sure = whole;
    let own = |s: &Node| MADE_BY.iter().any(|k| s.get(k).is_some());
    let services = root.get("services").map_or_else(Vec::new, Node::entries);
    c.whole = root.get("include").is_none() && (whole || services.iter().all(|(_, s)| own(s)));
    c.file(&root);
    out.notes.append(&mut c.s.out.notes);
    out.notes.sort_by_key(|n| n.start);
    out
}

// ---------------------------------------------------------------------- tree

#[derive(Debug)]
pub(crate) enum Val {
    /// The text, and whether it stands without quotes.
    Scalar(String, bool),
    List(Vec<Rc<Node>>),
    Map(Vec<(Rc<Node>, Rc<Node>)>),
    Null,
}
#[derive(Debug)]
pub(crate) struct Node {
    pub(crate) at: usize,
    pub(crate) val: Val,
    /// Named with `*`: it was looked at where it stands.
    pub(crate) alias: bool,
    to: Option<Rc<Node>>,
}

impl Node {
    pub(crate) fn real(&self) -> &Node {
        self.to.as_deref().unwrap_or(self)
    }
    pub(crate) fn text(&self) -> Option<&str> {
        match &self.real().val {
            Val::Scalar(t, _) => Some(t),
            _ => None,
        }
    }
    /// The entries, with those that `<<` brings along after its own.
    pub(crate) fn entries(&self) -> Vec<(&Node, &Node)> {
        fn add<'n>(n: &'n Node, out: &mut Vec<(&'n Node, &'n Node)>, deep: usize) {
            let Val::Map(m) = &n.real().val else { return };
            for (k, v) in m {
                if k.text() != Some("<<") {
                    out.push((k, v));
                } else if deep > 0 {
                    match &v.real().val {
                        Val::List(l) => l.iter().for_each(|x| add(x, out, deep - 1)),
                        _ => add(v, out, deep - 1),
                    }
                }
            }
        }
        let mut out = Vec::new();
        add(self, &mut out, DEEP);
        out
    }
    pub(crate) fn get(&self, name: &str) -> Option<&Node> {
        self.entries()
            .into_iter()
            .find(|(k, _)| k.text() == Some(name))
            .map(|(_, v)| v)
    }
}

/// What is being put together: an anchor's number, where it began, what came.
enum Open {
    List(usize, usize, Vec<Rc<Node>>),
    Map(usize, usize, Vec<(Rc<Node>, Rc<Node>)>, Option<Rc<Node>>),
}
#[derive(Default)]
struct Build {
    /// Where each character begins: the parser counts characters, a text is
    /// cut by bytes. Empty when both are the same.
    bytes: Vec<usize>,
    open: Vec<Open>,
    anchors: HashMap<usize, Rc<Node>>,
    /// One for each document.
    docs: Vec<Rc<Node>>,
}

impl Build {
    fn put(&mut self, anchor: usize, at: usize, val: Val) {
        let n = Rc::new(Node {
            at,
            val,
            alias: false,
            to: None,
        });
        if anchor > 0 {
            self.anchors.insert(anchor, Rc::clone(&n));
        }
        self.add(n);
    }
    fn add(&mut self, n: Rc<Node>) {
        match self.open.last_mut() {
            Some(Open::List(_, _, l)) => l.push(n),
            Some(Open::Map(_, _, m, key)) => match key.take() {
                Some(k) => m.push((k, n)),
                None => *key = Some(n),
            },
            None => self.docs.push(n),
        }
    }
}

impl MarkedEventReceiver for Build {
    fn on_event(&mut self, ev: Event, mark: Marker) {
        let at = self
            .bytes
            .get(mark.index())
            .copied()
            .unwrap_or(mark.index());
        match ev {
            Event::Scalar(text, style, anchor, _) => {
                let plain = style == TScalarStyle::Plain;
                let null = plain && matches!(text.as_str(), "" | "~" | "null");
                let val = if null {
                    Val::Null
                } else {
                    Val::Scalar(text, plain)
                };
                self.put(anchor, at, val);
            }
            Event::Alias(id) => {
                let to = self.anchors.get(&id).cloned();
                self.add(Rc::new(Node {
                    at,
                    val: Val::Null,
                    alias: true,
                    to,
                }));
            }
            Event::SequenceStart(a, _) => self.open.push(Open::List(a, at, Vec::new())),
            Event::MappingStart(a, _) => self.open.push(Open::Map(a, at, Vec::new(), None)),
            Event::SequenceEnd | Event::MappingEnd => match self.open.pop() {
                Some(Open::List(a, at, l)) => self.put(a, at, Val::List(l)),
                Some(Open::Map(a, at, m, _)) => self.put(a, at, Val::Map(m)),
                None => {}
            },
            _ => {}
        }
    }
}

/// The documents of a file; `None` where it cannot be read.
pub(crate) fn trees(text: &str) -> Option<Vec<Rc<Node>>> {
    let bytes = if text.is_ascii() {
        Vec::new()
    } else {
        let ends = std::iter::once(text.len());
        text.char_indices().map(|(i, _)| i).chain(ends).collect()
    };
    let mut b = Build {
        bytes,
        ..Build::default()
    };
    Parser::new_from_str(text).load(&mut b, true).ok()?;
    Some(b.docs)
}

// -------------------------------------------------------------------- values

fn is_num(t: &str) -> bool {
    let t = t.trim();
    t.parse::<f64>().is_ok()
        || t.strip_prefix("0x")
            .is_some_and(|h| u64::from_str_radix(h, 16).is_ok())
}

/// `1m30s`, `1.5h`, `0`.
fn is_time(t: &str) -> bool {
    let mut rest = t.trim().trim_start_matches(['-', '+']);
    if rest == "0" {
        return true;
    }
    let mut any = false;
    while !rest.is_empty() {
        let n = rest
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(rest.len());
        let unit = rest.get(n..).unwrap_or_default();
        let known = ["ns", "us", "µs", "ms", "s", "m", "h", "d", "w"];
        let Some(u) = known.iter().find(|u| unit.starts_with(**u)) else {
            return false;
        };
        if n == 0 {
            return false;
        }
        rest = unit.get(u.len()..).unwrap_or_default();
        any = true;
    }
    any
}

/// `512m`, `1.5 GB`, `1073741824`.
fn is_size(t: &str) -> bool {
    let t = t.trim().to_ascii_lowercase();
    let n = t
        .find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | '-'))
        .unwrap_or(t.len());
    let (num, unit) = t.split_at(n);
    let unit = unit.trim();
    let unit = unit.strip_suffix('b').unwrap_or(unit);
    let unit = unit
        .strip_suffix('i')
        .filter(|u| !u.is_empty())
        .unwrap_or(unit);
    num.parse::<f64>().is_ok() && matches!(unit, "" | "k" | "m" | "g" | "t" | "p")
}

/// `500m`, `128Mi`, `1.5`, `1e3`.
fn is_amount(t: &str) -> bool {
    let n = t
        .find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | '-' | '+'))
        .unwrap_or(t.len());
    let (num, unit) = t.split_at(n);
    let power = |u: &str| u.starts_with(['e', 'E']) && u.len() > 1 && is_num(&format!("1{u}"));
    num.parse::<f64>().is_ok()
        && (matches!(
            unit,
            "" | "n"
                | "u"
                | "m"
                | "k"
                | "M"
                | "G"
                | "T"
                | "P"
                | "E"
                | "Ki"
                | "Mi"
                | "Gi"
                | "Ti"
                | "Pi"
                | "Ei"
        ) || power(unit))
}

/// Written plain, YAML takes it for a number or a yes or no.
fn reads_as_other(t: &str) -> bool {
    let number =
        t.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.')) && is_num(t);
    number
        || matches!(
            t.to_ascii_lowercase().as_str(),
            "true" | "false" | "yes" | "no" | "on" | "off"
        )
}

fn one_of(t: &str, words: &[&str]) -> bool {
    words
        .iter()
        .any(|w| w.strip_suffix('*').map_or(*w == t, |p| t.starts_with(p)))
}

/// What is wrong with `[address:][here:]inside[/protocol]`.
fn port_wrong(t: &str) -> Option<String> {
    let (ports, protocol) = t.split_once('/').map_or((t, None), |(a, b)| (a, Some(b)));
    if let Some(p) = protocol
        && !matches!(p.to_ascii_lowercase().as_str(), "tcp" | "udp" | "sctp")
    {
        return Some(format!("`{p}` is no protocol: `tcp` or `udp`"));
    }
    // An address of version 6 has colons of its own.
    let ports = ports.rsplit_once(']').map_or(ports, |(_, p)| p);
    let parts: Vec<&str> = ports.split(':').collect();
    let last = parts.len().checked_sub(1)?;
    let mut lengths = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let address = i + 2 < parts.len() || (p.contains('.') && i < last);
        if address || (p.is_empty() && i < last) {
            continue;
        }
        let ends: Vec<&str> = p.splitn(2, '-').collect();
        let mut numbers = Vec::new();
        for e in &ends {
            match e.parse::<u32>() {
                Ok(n) if n <= 65535 => numbers.push(n),
                Ok(_) => return Some(format!("`{e}` is no port: the highest is 65535")),
                Err(_) => {
                    return Some(format!(
                        "`{p}` is no port: a port is a number, as in `8080:80`"
                    ));
                }
            }
        }
        if let [a, b] = numbers[..] {
            if b < a {
                return Some(format!("The ports `{p}` run backwards"));
            }
            lengths.push(b - a);
        } else {
            lengths.push(0);
        }
    }
    match lengths[..] {
        // One place inside can have a choice of ports here.
        [a, b] if a != b && b != 0 => Some("Both ranges must have the same length".to_owned()),
        _ => None,
    }
}

/// The volume that `data:/var/lib/data` names; a path names none.
fn volume_of(t: &str) -> Option<&str> {
    let (from, _) = t.split_once(':')?;
    let named = from.len() > 1
        && !from.starts_with(['.', '/', '~', '\\'])
        && !from.contains(['/', '\\', '$']);
    named.then_some(from)
}

/// `a, b or c`, the words that may stand there.
fn listed(words: &[&str]) -> String {
    let shown: Vec<String> = words
        .iter()
        .filter(|w| !w.ends_with('*'))
        .map(|w| format!("`{w}`"))
        .collect();
    match shown.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// What may stand there, in words.
fn wanted(ty: &Ty) -> String {
    let mut out: Vec<String> = Vec::new();
    for k in ty {
        let w = match k {
            Kind::Strict => "a text: put it in quotes".to_owned(),
            Kind::Amount => "an amount, such as `500m` or `128Mi`".to_owned(),
            Kind::Text | Kind::NetMode | Kind::Mostly(_) | Kind::Name(_) => "a text".to_owned(),
            Kind::Bool => "`true` or `false`".to_owned(),
            Kind::Num => "a number".to_owned(),
            Kind::Time => "a time with its unit, such as `30s`".to_owned(),
            Kind::Size => "a size, such as `512m`".to_owned(),
            Kind::OneOf(w) => listed(w),
            Kind::Port => "a port, such as `\"8080:80\"`".to_owned(),
            Kind::Mount => "a mount, such as `data:/data`".to_owned(),
            Kind::Texts => "a text or a list (`- …`)".to_owned(),
            Kind::Pairs => "names with values (`NAME: value`)".to_owned(),
            Kind::List(_) => "a list (`- …`)".to_owned(),
            Kind::Block(_) | Kind::Named(..) => "a block of its own (`name: …`)".to_owned(),
            Kind::Any | Kind::Null => continue,
        };
        if !out.contains(&w) {
            out.push(w);
        }
    }
    out.join(", or ")
}

// -------------------------------------------------------------------- checks

/// Where a value is spoken of: its own text, or the name it belongs to.
pub(crate) type Span = (usize, usize);

pub(crate) struct Check<'t> {
    pub(crate) s: Scan<'t>,
    /// Whose keys these are.
    product: &'static str,
    /// The names of each section.
    pub(crate) names: HashMap<&'static str, Vec<String>>,
    /// What it names must be in it.
    pub(crate) whole: bool,
    /// Not laid over another, going by its name.
    sure: bool,
}

impl<'t> Check<'t> {
    pub(crate) fn new(text: &'t str, product: &'static str) -> Self {
        Self {
            s: Scan::new(text),
            product,
            names: HashMap::new(),
            whole: false,
            sure: true,
        }
    }

    fn file(&mut self, root: &Node) {
        if !matches!(root.real().val, Val::Map(_)) {
            if !matches!(root.real().val, Val::Null) {
                let end = self.s.line_end(root.at);
                self.s.say(
                    root.at,
                    end,
                    "A Compose file begins with names such as `services:`",
                );
            }
            return;
        }
        for of in [
            "services", "networks", "volumes", "secrets", "configs", "models",
        ] {
            let names = root.get(of).map_or_else(Vec::new, |n| {
                n.entries()
                    .iter()
                    .filter_map(|(k, _)| k.text().map(str::to_owned))
                    .collect()
            });
            self.names.insert(of, names);
        }
        self.block(root, "file", (root.at, root.at));
        if let Some(services) = root.get("services") {
            self.services(services);
        }
    }

    pub(crate) fn span(&self, n: &Node) -> Span {
        let line = self.s.line_end(n.at);
        let shown = self.s.slice(n.at, line);
        let len = match &n.val {
            Val::Scalar(t, true) if shown.starts_with(t.as_str()) => t.len(),
            Val::Scalar(_, false) => {
                let quote = shown.chars().next().unwrap_or('"');
                shown
                    .get(1..)
                    .and_then(|r| r.find(quote))
                    .map_or(shown.trim_end().len(), |n| n + 2)
            }
            _ => shown.split(" #").next().unwrap_or(shown).trim_end().len(),
        };
        (n.at, n.at + len.max(1))
    }

    pub(crate) fn say(&mut self, (a, b): Span, message: impl Into<String>) {
        self.s.say(a, b, message);
    }

    pub(crate) fn block(&mut self, n: &Node, of: &str, own: Span) {
        let Some(g) = group(of) else { return };
        let Val::Map(m) = &n.val else { return };
        for (k, v) in m {
            let Some(name) = k.text() else { continue };
            if name == "<<" || name.starts_with("x-") {
                continue;
            }
            let at = self.span(k);
            let Some(key) = g.key(name) else {
                let service = ["image", "build"].iter().any(|k| v.get(k).is_some());
                if of == "file" && service {
                    self.say(
                        at,
                        format!("The service `{name}` belongs under `services:`"),
                    );
                    continue;
                }
                let known: Vec<&str> = g.keys.iter().map(|k| k.name).collect();
                match nearest(name, &known) {
                    // Of the others a new version may know more than is known here.
                    Some(near) if self.product != "Compose" => self.s.warn(
                        at.0,
                        at.1,
                        format!("`{name}` is no key of {}; did you mean `{near}`?", g.what),
                    ),
                    Some(near) => self.say(
                        at,
                        format!("`{name}` is no key of {}; did you mean `{near}`?", g.what),
                    ),
                    // A newer Compose may know it.
                    None => self.s.warn(
                        at.0,
                        at.1,
                        format!("{} knows no `{name}` in {}", self.product, g.what),
                    ),
                }
                continue;
            };
            if of == "file" && name == "version" {
                self.s.warn(
                    at.0,
                    at.1,
                    "Compose does not use `version` any more: it can go",
                );
            }
            self.value(v, &key.ty, name, at);
        }
        let there = n.entries();
        for k in g.keys.iter().filter(|k| k.needed) {
            if !there.iter().any(|(x, _)| x.text() == Some(k.name)) {
                self.say(own, format!("`{}` is missing in {}", k.name, g.what));
            }
        }
    }

    fn value(&mut self, n: &Node, ty: &Ty, name: &str, own: Span) {
        if n.alias || ty.contains(&Kind::Any) {
            return;
        }
        match &n.val {
            // Still being written, or left empty on purpose.
            Val::Null => {}
            Val::Scalar(t, _) => self.scalar(n, t, ty, name),
            Val::List(items) => {
                let of = ty.iter().find_map(|k| match k {
                    Kind::List(t) => Some(Some(t)),
                    Kind::Texts | Kind::Pairs => Some(None),
                    _ => None,
                });
                match of {
                    None => self.say(own, format!("`{name}` needs {}, not a list", wanted(ty))),
                    Some(of) => {
                        let text = vec![Kind::Text];
                        for i in items {
                            let at = self.span(i);
                            self.value(i, of.map_or(&text, |t| t), name, at);
                        }
                    }
                }
            }
            Val::Map(entries) => {
                for k in ty {
                    match k {
                        Kind::Block(g) => return self.block(n, g, own),
                        Kind::Named(of, t) => {
                            for (k, v) in entries {
                                let Some(key) = k.text().filter(|k| *k != "<<") else {
                                    continue;
                                };
                                let at = self.span(k);
                                let missing_is_fine =
                                    v.get("required").and_then(Node::text) == Some("false");
                                if let Some(of) = of
                                    && !k.alias
                                    && !missing_is_fine
                                {
                                    self.known(of, key, at);
                                }
                                self.value(v, t, key, at);
                            }
                            return;
                        }
                        Kind::Pairs => {
                            for (k, v) in entries {
                                if matches!(v.val, Val::Map(_)) {
                                    let key = k.text().unwrap_or_default().to_owned();
                                    let at = self.span(k);
                                    self.say(at, format!("`{key}` needs a value, not a block"));
                                }
                            }
                            return;
                        }
                        _ => {}
                    }
                }
                self.say(own, format!("`{name}` needs {}, not a block", wanted(ty)));
            }
        }
    }

    fn scalar(&mut self, n: &Node, t: &str, ty: &Ty, name: &str) {
        // What a variable holds is not known here.
        if t.contains('$') {
            return;
        }
        let at = self.span(n);
        let mut wrong = None;
        for k in ty {
            let fits = match k {
                Kind::Text | Kind::Texts | Kind::Mostly(_) => true,
                Kind::Bool => matches!(
                    t.to_ascii_lowercase().as_str(),
                    "true" | "false" | "yes" | "no" | "on" | "off"
                ),
                Kind::Num => is_num(t),
                Kind::Time => is_time(t),
                Kind::Size => is_size(t),
                Kind::Amount => is_amount(t),
                Kind::Strict => !(matches!(n.val, Val::Scalar(_, true)) && reads_as_other(t)),
                Kind::OneOf(w) => one_of(t, w),
                Kind::Port => match port_wrong(t) {
                    None => true,
                    w => {
                        wrong = w;
                        false
                    }
                },
                Kind::Mount => {
                    if let Some(v) = volume_of(t) {
                        let v = v.to_owned();
                        self.known("volumes", &v, (at.0, at.1));
                    }
                    true
                }
                Kind::NetMode => {
                    if let Some(s) = t.strip_prefix("service:") {
                        self.known("services", s, at);
                    }
                    true
                }
                Kind::Name(of) => {
                    self.known(of, t, at);
                    true
                }
                _ => false,
            };
            if fits {
                return;
            }
        }
        let hint = ty.iter().find_map(|k| match k {
            Kind::OneOf(w) => nearest(t, w),
            _ => None,
        });
        let message = match (wrong, hint) {
            (Some(w), _) => w,
            (_, Some(h)) => format!("`{t}` is nothing `{name}` knows; did you mean `{h}`?"),
            _ => format!("`{name}` needs {}", wanted(ty)),
        };
        self.say(at, message);
    }

    /// A name that another part of the file must have.
    fn known(&mut self, of: &'static str, name: &str, at: Span) {
        if !self.whole || name.contains('$') || (of == "networks" && name == "default") {
            return;
        }
        let names = self.names.get(of).map_or(&[][..], Vec::as_slice);
        if names.iter().any(|n| n == name) {
            return;
        }
        let what = of.trim_end_matches('s');
        let near: Vec<&str> = names.iter().map(String::as_str).collect();
        let message = match (nearest(name, &near), of) {
            (Some(n), _) => format!("There is no {what} `{name}`; did you mean `{n}`?"),
            (None, "services") => format!("There is no service `{name}` in this file"),
            (None, _) => format!("The {what} `{name}` is missing under `{of}:`"),
        };
        if self.sure {
            self.say(at, message);
        } else {
            self.s.warn(at.0, at.1, message);
        }
    }

    /// What concerns a service as a whole, and services among each other.
    fn services(&mut self, all: &Node) {
        let entries = all.entries();
        let mut ports: BTreeMap<String, String> = BTreeMap::new();
        for (k, s) in &entries {
            let Some(name) = k.text() else { continue };
            let at = self.span(k);
            let Val::Map(_) = s.real().val else {
                if self.whole {
                    self.say(at, format!("`{name}` needs an `image` or a `build`"));
                }
                continue;
            };
            let has = |key: &str| s.get(key).is_some();
            if self.whole
                && !["image", "build", "extends", "provider"]
                    .iter()
                    .any(|x| has(x))
            {
                self.say(at, format!("`{name}` needs an `image` or a `build`"));
            }
            if has("network_mode") && has("networks") {
                self.say(
                    at,
                    format!("`{name}` cannot have both `network_mode` and `networks`"),
                );
            }
            // One profile may stand in for another: they do not run together.
            if has("profiles") || has("extends") {
                continue;
            }
            let Some(Val::List(list)) = s.get("ports").map(|p| &p.real().val) else {
                continue;
            };
            for p in list {
                let Some((here, _)) = p.text().and_then(|t| t.split_once(':')) else {
                    continue;
                };
                if here.is_empty() || !here.bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                let udp = p.text().is_some_and(|t| t.ends_with("/udp"));
                let key = format!("{here}{}", if udp { "/udp" } else { "" });
                match ports.get(&key) {
                    Some(other) if !p.alias => {
                        let m =
                            format!("Port {here} of this computer is used by `{other}` already");
                        let at = self.span(p);
                        self.say(at, m);
                    }
                    Some(_) => {}
                    None => {
                        ports.insert(key, name.to_owned());
                    }
                }
            }
        }
        self.circle(&entries);
    }

    /// Services that wait for each other would never start.
    fn circle(&mut self, all: &[(&Node, &Node)]) {
        let needs: HashMap<&str, Vec<&str>> = all
            .iter()
            .filter_map(|(k, s)| {
                let of = s.get("depends_on").map(|d| match &d.real().val {
                    Val::List(l) => l.iter().filter_map(|x| x.text()).collect(),
                    _ => d.entries().iter().filter_map(|(k, _)| k.text()).collect(),
                });
                Some((k.text()?, of.unwrap_or_default()))
            })
            .collect();
        for (k, _) in all {
            let Some(name) = k.text() else { continue };
            // The shortest way back to where it began.
            let mut from: HashMap<&str, &str> = HashMap::new();
            let mut line = std::collections::VecDeque::from([name]);
            while let Some(x) = line.pop_front() {
                for y in needs.get(x).into_iter().flatten() {
                    if !from.contains_key(y) {
                        from.insert(y, x);
                        line.push_back(y);
                    }
                }
            }
            if !from.contains_key(name) {
                continue;
            }
            if from.get(name) == Some(&name) {
                let own = all.iter().filter(|(k, _)| k.text() == Some(name));
                let at = own.filter_map(|(_, s)| s.get("depends_on")).find_map(|d| {
                    let there = match &d.real().val {
                        Val::List(l) => l.iter().map(|x| &**x).collect(),
                        _ => d.entries().iter().map(|(k, _)| *k).collect::<Vec<_>>(),
                    };
                    there.into_iter().find(|x| x.text() == Some(name))
                });
                let at = self.span(at.unwrap_or(k));
                self.say(at, "A service cannot wait for itself");
                continue;
            }
            let mut way = vec![name];
            let mut x = from.get(name).copied().unwrap_or(name);
            while x != name && way.len() <= all.len() {
                way.push(x);
                x = from.get(x).copied().unwrap_or(name);
            }
            way.push(name);
            way.reverse();
            let at = self.span(k);
            self.say(
                at,
                format!("These services wait for each other: {}", way.join(" → ")),
            );
            return;
        }
    }
}

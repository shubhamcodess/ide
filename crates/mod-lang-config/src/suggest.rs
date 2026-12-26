//! What may be typed at a place of a Compose file or a Dockerfile. The text is
//! half written there, so it is read by its lines and how far they are
//! indented, never by a parser that wants it whole.

use crate::docker;
use crate::keys::{Kind, Ty, group};

/// Something that can be typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// What the list shows.
    pub label: String,
    /// What is written; `|` is where the cursor goes.
    pub insert: String,
    /// Beside it: what follows, or where it is from.
    pub detail: String,
    /// `key`, `value`, `service`, `instruction`, `flag`, `stage`, `variable`…
    pub kind: &'static str,
    /// What it does.
    pub about: String,
}

/// The choices, best first, and the bytes they take the place of.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Suggestions {
    /// First byte.
    pub from: usize,
    /// End byte.
    pub to: usize,
    /// What fits what is typed.
    pub choices: Vec<Choice>,
}

/// What may be typed at byte `at`; `None` for files that nothing is known of.
#[must_use]
pub fn suggest(file: &str, text: &str, at: usize) -> Option<Suggestions> {
    let name = file.rsplit(['/', '\\']).next()?.to_lowercase();
    let language = crate::languages().into_iter().find(|l| (l.takes)(&name))?;
    let before = text.get(..at)?;
    let mut s = match language.id {
        "compose" => keyed(&COMPOSE, text, before),
        "yaml" => {
            // Each document of a file is one for itself.
            let doc = crate::known::document(text, at);
            let (from, own) = (doc.start, text.get(doc)?);
            let root = crate::known::root(file, own)?;
            let mut s = keyed(root, own, before.get(from..)?);
            s.from += from;
            s.to += from;
            s
        }
        "dockerfile" => docker::suggest(text, before),
        _ => return None,
    };
    let typed = text.get(s.from..at)?.to_lowercase();
    // What begins so comes first, then what has it in it.
    s.choices
        .retain(|c| c.label.to_lowercase().contains(&typed));
    s.choices
        .sort_by_key(|c| !c.label.to_lowercase().starts_with(&typed));
    s.to = s.to.max(at);
    Some(s)
}

/// What the key at byte `at` does, for files whose keys are known.
#[must_use]
pub fn about(file: &str, text: &str, at: usize) -> Option<String> {
    let name = file.rsplit(['/', '\\']).next()?.to_lowercase();
    let language = crate::languages().into_iter().find(|l| (l.takes)(&name))?;
    let doc = match language.id {
        "compose" => 0..text.len(),
        "yaml" => crate::known::document(text, at),
        _ => return None,
    };
    let (from, text) = (doc.start, text.get(doc)?);
    let root = match language.id {
        "compose" => &COMPOSE,
        _ => crate::known::root(file, text)?,
    };
    let at = at.checked_sub(from)?;
    let start = text.get(..at)?.rfind('\n').map_or(0, |i| i + 1);
    let own = text.get(start..)?.lines().next()?;
    let mut here = line(own)?;
    let (col, Part::Key(key)) = here.parts.pop()? else {
        return None;
    };
    // Only on the key itself; what it stands under decides what it means.
    if !(col..=col + key.len()).contains(&(at - start)) {
        return None;
    }
    if here.parts.is_empty() {
        here.col = col;
    }
    let way = way_to(text.get(..start)?, &here)?;
    types(root, &way)?.into_iter().find_map(|k| match k {
        Kind::Block(g) => group(g)?.key(&key).map(|k| k.about.to_owned()),
        _ => None,
    })
}

pub(crate) fn choice(
    label: &str,
    insert: String,
    detail: &str,
    kind: &'static str,
    about: &str,
) -> Choice {
    Choice {
        label: label.to_owned(),
        insert,
        detail: detail.to_owned(),
        kind,
        about: about.to_owned(),
    }
}

// ------------------------------------------------------------------- compose

/// One thing on a line that others can stand under.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Dash,
    Key(String),
}

/// What a line has: dashes and a name, each with its column; whether a text
/// of several lines begins there.
struct Line {
    parts: Vec<(usize, Part)>,
    block: bool,
    /// Column of the first thing that is not blank.
    col: usize,
}

fn line(l: &str) -> Option<Line> {
    let mut rest = l.trim_start_matches(' ');
    let col = l.len() - rest.len();
    if rest.trim().is_empty() || rest.starts_with('#') {
        return None;
    }
    let mut parts = Vec::new();
    while rest == "-" || rest.starts_with("- ") {
        parts.push((l.len() - rest.len(), Part::Dash));
        rest = rest.get(1..).unwrap_or_default().trim_start_matches(' ');
    }
    let mut block = false;
    if let Some((name, value)) = split(rest) {
        parts.push((l.len() - rest.len(), Part::Key(name.to_owned())));
        block = value.trim_start().starts_with(['|', '>']);
    }
    Some(Line { parts, block, col })
}

/// `name: value`, when a name begins the text.
fn split(t: &str) -> Option<(&str, &str)> {
    if t.starts_with(['{', '[', '#']) {
        return None;
    }
    let i = t
        .find(": ")
        .or_else(|| t.trim_end().strip_suffix(':').map(str::len))?;
    let (name, value) = t.split_at(i);
    let name = name.trim().trim_matches(['"', '\'']);
    (!name.is_empty() && !name.contains(' ')).then_some((name, value.get(1..).unwrap_or_default()))
}

/// What the cursor stands under, outermost first, and its column. `None`
/// inside a text of several lines or a comment.
fn way_to(above: &str, here: &Line) -> Option<Vec<Part>> {
    let mut way: Vec<Part> = Vec::new();
    let mut col = here.col;
    // The dashes before the cursor on its own line.
    let own: Vec<Part> = here.parts.iter().map(|(_, p)| p.clone()).collect();
    let mut dash = own.first() == Some(&Part::Dash);
    for l in above.lines().rev() {
        if col == 0 && !dash {
            break;
        }
        let Some(l) = line(l) else { continue };
        // Deeper lines belong to what stands beside.
        if l.block && l.col < col {
            return None;
        }
        for (c, p) in l.parts.iter().rev() {
            // A list may start right under its name.
            if *c < col || (*c == col && dash && matches!(p, Part::Key(_))) {
                col = *c;
                dash = *p == Part::Dash;
                way.push(p.clone());
            }
        }
    }
    way.reverse();
    way.extend(own);
    Some(way)
}

/// What is known of a place: the types it may have.
fn types(root: &'static Kind, way: &[Part]) -> Option<Vec<&'static Kind>> {
    static TEXT: Kind = Kind::Text;
    let mut now: Vec<&'static Kind> = vec![root];
    for p in way {
        let mut next: Vec<&'static Kind> = Vec::new();
        for k in now {
            match (p, k) {
                (Part::Key(name), Kind::Block(g)) => {
                    if let Some(key) = group(g).and_then(|g| g.key(name)) {
                        next.extend(&key.ty);
                    }
                }
                (Part::Key(_), Kind::Named(_, t)) | (Part::Dash, Kind::List(t)) => {
                    next.extend(t.iter())
                }
                (Part::Dash, Kind::Texts) => next.push(&TEXT),
                _ => {}
            }
        }
        now = next;
    }
    (!now.is_empty()).then_some(now)
}

/// The names under `of:` at the top of the file.
fn names(text: &str, of: &str) -> Vec<String> {
    let mut inside = false;
    let mut step = 0;
    let mut out: Vec<String> = Vec::new();
    for l in text.lines().filter_map(line) {
        let Some((col, Part::Key(name))) = l.parts.first() else {
            continue;
        };
        if *col == 0 {
            inside = name == of;
        } else if inside {
            if step == 0 {
                step = *col;
            }
            if *col == step && !out.contains(name) {
                out.push(name.clone());
            }
        }
    }
    out
}

/// The names beside the cursor in its block.
fn beside(above: &str, below: &str, col: usize) -> Vec<String> {
    let mut out = Vec::new();
    for l in above.lines().rev().filter_map(line) {
        if let Some((c, Part::Key(name))) = l.parts.last()
            && *c == col
        {
            out.push(name.clone());
        }
        // Also at the dash that begins this entry of a list.
        if l.col < col {
            break;
        }
    }
    for l in below.lines().filter_map(line) {
        if l.col < col {
            break;
        }
        if let Some((c, Part::Key(name))) = l.parts.last()
            && *c == col
        {
            out.push(name.clone());
        }
    }
    out
}

fn step_of(text: &str) -> usize {
    text.lines()
        .filter_map(line)
        .map(|l| l.col)
        .find(|c| *c > 0)
        .unwrap_or(2)
}

/// What follows a name, as one writes it.
fn after_key(ty: &Ty, inside: &str) -> String {
    match ty.first() {
        Some(Kind::List(_)) => format!(":\n{inside}- |"),
        Some(Kind::Block(_) | Kind::Named(..) | Kind::Pairs) => format!(":\n{inside}|"),
        _ => ": |".to_owned(),
    }
}

fn detail(ty: &Ty) -> &'static str {
    match ty.first() {
        Some(Kind::Bool) => "true or false",
        Some(Kind::Num) => "number",
        Some(Kind::Time) => "time",
        Some(Kind::Size) => "size",
        Some(Kind::Amount) => "amount",
        Some(Kind::List(_)) => "list",
        Some(Kind::Texts) => "text or list",
        Some(Kind::Block(_) | Kind::Named(..) | Kind::Pairs) => "block",
        _ => "",
    }
}

static COMPOSE: Kind = Kind::Block("file");

fn keyed(root: &'static Kind, text: &str, before: &str) -> Suggestions {
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    let (above, own) = before.split_at(start);
    let none = Suggestions::default();
    let line_end = text
        .get(before.len()..)
        .and_then(|t| t.find('\n'))
        .map_or(text.len(), |i| before.len() + i);
    let rest = text.get(before.len()..line_end).unwrap_or_default();
    let below = text.get(line_end..).unwrap_or_default();
    if own.trim_start().starts_with('#') || own.contains(" #") || own.contains('\t') {
        return none;
    }
    // The dashes and the name before the cursor, then the word that is typed.
    let mut here = line(own).unwrap_or(Line {
        parts: Vec::new(),
        block: false,
        col: own.len(),
    });
    let key = here
        .parts
        .last()
        .filter(|(_, p)| matches!(p, Part::Key(_)))
        .cloned();
    // Of the word that follows, what belongs to it is replaced as well.
    let tail = |stop: &[char]| {
        let n = rest.find(|c: char| c.is_whitespace() || stop.contains(&c));
        before.len() + n.unwrap_or(rest.len())
    };
    if let Some((_, Part::Key(name))) = &key {
        let typed = own.rsplit_once(&format!("{name}:")).map_or("", |(_, v)| v);
        let typed = own
            .find(&format!("{name}\":"))
            .map_or(typed, |i| own.get(i + name.len() + 2..).unwrap_or_default());
        if !typed.starts_with([' ', '\t']) {
            return none;
        }
        let value = typed.trim_start();
        let mut way = match way_to(above, &here) {
            Some(w) => w,
            None => return none,
        };
        let inline = value.strip_prefix('[');
        if inline.is_some() {
            way.push(Part::Dash);
        }
        let word = inline
            .map_or(value, |v| v.rsplit(',').next().unwrap_or(v))
            .trim_start()
            .trim_start_matches(['"', '\'']);
        let taken: Vec<String> = inline.map_or_else(Vec::new, |v| {
            let done = v.rsplit_once(',').map_or("", |(d, _)| d);
            done.split(',').map(bare).collect()
        });
        let Some(types) = types(root, &way) else {
            return none;
        };
        return Suggestions {
            from: before.len() - word.len(),
            to: tail(&[',', ']', '"', '\'']),
            choices: others(values(text, &types), &way, &taken),
        };
    }
    let word_at = here.parts.last().map_or(here.col, |(c, _)| c + 1);
    let word = own.get(word_at..).unwrap_or_default().trim_start();
    let quoted = word.starts_with(['"', '\'']);
    let word = word.trim_start_matches(['"', '\'']);
    if word.contains(' ') || word.starts_with(['{', '[']) {
        return none;
    }
    let col = own.len() - word.len() - usize::from(quoted);
    let in_list = here.parts.last().is_some_and(|(_, p)| *p == Part::Dash);
    if !in_list {
        here.col = col;
    }
    let Some(way) = way_to(above, &here) else {
        return none;
    };
    let Some(types) = types(root, &way) else {
        return none;
    };
    let has_colon = rest.trim_start().starts_with(':') || split(rest).is_some();
    let there = beside(above, below, col);
    let step = step_of(text);
    let inside = " ".repeat(col + step);
    // One's own names come before the keys of the long form.
    let mut choices = if in_list {
        values(text, &types)
    } else {
        Vec::new()
    };
    for k in &types {
        match k {
            Kind::Block(g) => {
                let Some(g) = group(g) else { continue };
                for key in &g.keys {
                    if there.iter().any(|n| n == key.name) || key.name == "version" {
                        continue;
                    }
                    let after = after_key(&key.ty, &inside);
                    let after = if has_colon { String::new() } else { after };
                    choices.push(choice(
                        key.name,
                        format!("{}{after}", key.name),
                        detail(&key.ty),
                        "key",
                        key.about,
                    ));
                }
            }
            Kind::Named(Some(of), t) => {
                for n in names(text, of) {
                    if !there.contains(&n) {
                        let after = after_key(t, &inside);
                        let after = if has_colon { String::new() } else { after };
                        choices.push(choice(&n, format!("{n}{after}"), "", kind_of(of), ""));
                    }
                }
            }
            // The first entry of a list, with its dash.
            Kind::List(t) if !in_list && !quoted => {
                let inner: Vec<&Kind> = t.iter().collect();
                for mut c in values(text, &inner) {
                    c.insert = format!("- {}", c.insert);
                    choices.push(c);
                }
            }
            _ => {}
        }
    }
    let taken = listed_beside(above, below, &here);
    let choices = others(choices, &way, &taken);
    Suggestions {
        from: before.len() - word.len(),
        to: tail(&[':', '"', '\'']),
        choices,
    }
}

/// A service does not wait for itself, and not twice for the same.
fn others(mut all: Vec<Choice>, way: &[Part], taken: &[String]) -> Vec<Choice> {
    let own = match way {
        [Part::Key(top), Part::Key(name), ..] if top == "services" => name.as_str(),
        _ => "",
    };
    all.retain(|c| {
        c.kind == "key" || !(c.kind == "service" && c.label == own) && !taken.contains(&c.label)
    });
    all
}

/// A text without its quotes.
fn bare(t: &str) -> String {
    t.trim().trim_matches(['"', '\'']).to_owned()
}

/// The texts of the list around the cursor.
fn listed_beside(above: &str, below: &str, here: &Line) -> Vec<String> {
    let Some((col, _)) = here.parts.iter().find(|(_, p)| *p == Part::Dash) else {
        return Vec::new();
    };
    let item = |l: &str| -> Option<String> {
        let t = l.get(*col..)?.strip_prefix("- ")?;
        l.get(..*col)?.trim().is_empty().then_some(())?;
        Some(bare(t))
    };
    above
        .lines()
        .rev()
        .map_while(item)
        .chain(below.lines().skip(1).map_while(item))
        .collect()
}

fn kind_of(section: &str) -> &'static str {
    match section {
        "services" => "service",
        "networks" => "network",
        "volumes" => "volume",
        "secrets" => "secret",
        "configs" => "config",
        _ => "name",
    }
}

/// The values that can be written at once.
fn values(text: &str, types: &[&Kind]) -> Vec<Choice> {
    let mut out = Vec::new();
    for k in types {
        match k {
            Kind::Bool => {
                for v in ["true", "false"] {
                    out.push(choice(v, format!("{v}|"), "", "value", ""));
                }
            }
            Kind::OneOf(w) | Kind::Mostly(w) => {
                for v in w {
                    let v = v.trim_end_matches('*');
                    let quoted = if v == "no" { "\"no\"" } else { v };
                    out.push(choice(v, format!("{quoted}|"), "", "value", ""));
                }
            }
            Kind::Name(of) => {
                for n in names(text, of) {
                    out.push(choice(&n, format!("{n}|"), "", kind_of(of), ""));
                }
            }
            Kind::Mount => {
                for n in names(text, "volumes") {
                    out.push(choice(&n, format!("{n}:|"), "", "volume", ""));
                }
            }
            Kind::NetMode => {
                for v in ["host", "none", "bridge"] {
                    out.push(choice(v, format!("{v}|"), "", "value", ""));
                }
                for n in names(text, "services") {
                    let v = format!("service:{n}");
                    out.push(choice(&v, format!("{v}|"), "", "service", ""));
                }
            }
            _ => {}
        }
    }
    out
}

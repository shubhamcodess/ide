//! What the editor asks about a place: what may be written there, what a key
//! means, where a bean comes from and goes to.

use std::collections::BTreeSet;

use serde::Serialize;

use crate::config::{Entry, above, canon};
use crate::facts::{Kind, Span, Ty};
use crate::meta::{Jars, Origin, Property};
use crate::model::{Bean, Endpoint, Model, same_path, short, shown};

/// Most choices given at once.
const MOST: usize = 80;

/// A change to the text; bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// First byte.
    pub from: usize,
    /// Byte after the last.
    pub to: usize,
    /// What goes there.
    pub insert: String,
}

/// Something that may be written; `|` in `insert` is where the cursor goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    /// What the list shows.
    pub label: String,
    /// What is written.
    pub insert: String,
    /// Type, or where it is from.
    pub detail: String,
    /// `property`, `value`, `bean`, `method`, `profile`.
    pub kind: &'static str,
    /// What it does.
    pub doc: String,
    /// Changes elsewhere in the file.
    pub edits: Vec<Edit>,
}

fn choice(label: &str, insert: String, detail: impl Into<String>, kind: &'static str) -> Choice {
    Choice {
        label: label.to_owned(),
        insert,
        detail: detail.into(),
        kind,
        ..Choice::default()
    }
}

/// A place in a file of the repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    /// Below the repository.
    pub path: String,
    /// 0-based.
    pub line: u32,
    /// UTF-16.
    pub col: u32,
    /// What is there.
    pub label: String,
    /// More about it.
    pub detail: String,
}

/// Something to show beside a line.
#[derive(Debug, Clone, Serialize)]
pub struct Mark {
    /// 0-based.
    pub line: u32,
    /// `bean`, `inject`, `endpoint`, `call`, `listener`, `producer`, `schedule`,
    /// `entity`, `query`.
    pub kind: &'static str,
    /// What it says.
    pub title: String,
    /// Where it leads.
    pub places: Vec<Place>,
    /// For what may be followed into other repositories.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<Endpoint>,
}

/// Which kinds of places belong to each other.
#[must_use]
pub fn answers(kind: &str) -> &'static [&'static str] {
    match kind {
        "server" => &["client", "call"],
        "client" | "call" => &["server"],
        "listener" | "event" => &["producer"],
        "producer" => &["listener", "event"],
        _ => &[],
    }
}

/// Whether two endpoints are the two sides of one thing.
#[must_use]
pub fn meet(a: &Endpoint, b: &Endpoint) -> bool {
    if !answers(a.kind).contains(&b.kind) {
        return false;
    }
    if matches!(a.kind, "server" | "client" | "call") {
        let verb = a.method == "ANY"
            || b.method == "ANY"
            || a.method
                .split(", ")
                .any(|m| b.method.split(", ").any(|n| m == n));
        return verb && same_path(&a.path, &b.path);
    }
    a.method == b.method && a.path == b.path
}

impl Model {
    /// A place in a source file.
    #[must_use]
    pub fn place(&self, source: usize, at: Span, label: &str, detail: &str) -> Place {
        Place {
            path: self
                .sources
                .get(source)
                .map(|s| s.path.clone())
                .unwrap_or_default(),
            line: at.line,
            col: at.col,
            label: label.to_owned(),
            detail: detail.to_owned(),
        }
    }

    fn bean_place(&self, b: &Bean) -> Place {
        let detail = match b.kind {
            "method" => {
                let c = self.class(b.class).map_or("", |c| c.simple());
                format!("{} in {c}", b.ty)
            }
            _ => b.ty.clone(),
        };
        self.place(b.source, b.at, &b.name, &detail)
    }

    /// The place of an endpoint.
    #[must_use]
    pub fn endpoint_place(&self, e: &Endpoint) -> Place {
        self.place(
            e.source,
            e.at,
            &format!("{} {}", e.method, e.path),
            &e.handler,
        )
    }

    /// The marks of a file.
    #[must_use]
    pub fn marks(&self, path: &str) -> Vec<Mark> {
        let Some(i) = self.sources.iter().position(|s| s.path == path) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for b in self.beans.iter().filter(|b| b.source == i) {
            let places: Vec<Place> = self
                .goes_to(b)
                .into_iter()
                .map(|n| {
                    let c = self.class(n.class).map_or("", |c| c.simple());
                    self.place(n.source, n.at, c, &n.name)
                })
                .collect();
            let mut title = format!("Bean `{}`", b.name);
            if !b.profiles.is_empty() {
                title = format!("{title}, only in {}", b.profiles.join(", "));
            } else if b.conditional {
                title = format!("{title}, on a condition");
            }
            title = match places.len() {
                0 => format!("{title}: used nowhere here"),
                1 => format!("{title}: goes to 1 place"),
                n => format!("{title}: goes to {n} places"),
            };
            out.push(Mark {
                line: b.at.line,
                kind: "bean",
                title,
                places,
                endpoint: None,
            });
        }
        for n in self.needs.iter().filter(|n| n.source == i) {
            let fits = self.fits(n);
            if fits.is_empty() {
                continue;
            }
            out.push(Mark {
                line: n.at.line,
                kind: "inject",
                title: match fits.as_slice() {
                    [b] => format!("`{}` comes from {}", n.name, b.ty),
                    more => format!("`{}`: {} beans fit", n.name, more.len()),
                },
                places: fits.iter().map(|b| self.bean_place(b)).collect(),
                endpoint: None,
            });
        }
        for e in self.endpoints.iter().filter(|e| e.source == i) {
            let places = self
                .endpoints
                .iter()
                .filter(|o| meet(e, o))
                .map(|o| self.endpoint_place(o))
                .collect();
            let part = self.sources.get(i).map_or(0, |s| s.part);
            let mut own = e.clone();
            if e.kind == "server" && e.path.starts_with('/') {
                own.path = crate::model::join(&self.base_path(part), &e.path);
            }
            out.push(Mark {
                line: e.at.line,
                kind: match e.kind {
                    "server" => "endpoint",
                    "client" | "call" => "call",
                    "event" => "listener",
                    k => k,
                },
                title: match e.kind {
                    "producer" => format!("Sends to {} {}", e.method, e.path),
                    "listener" | "event" => format!("Listens to {} {}", e.method, e.path),
                    "schedule" => format!("Runs by itself: {}", e.path),
                    _ => format!("{} {}", own.method, own.path),
                },
                places,
                endpoint: Some(own),
            });
        }
        let classes = self.sources.get(i).map(|s| &s.facts.classes);
        for (j, c) in classes.into_iter().flatten().enumerate() {
            let id = (i, j);
            let mut add = |line, kind, title| {
                out.push(Mark {
                    line,
                    kind,
                    title,
                    places: Vec::new(),
                    endpoint: None,
                });
            };
            if !c.mods.is_abstract && c.kind == "class" && self.is_entity(id) {
                let table = self
                    .entity(id)
                    .and_then(|e| e.tables.into_iter().next())
                    .map_or(String::new(), |t| t.text);
                add(
                    c.at.line,
                    "entity",
                    format!("Entity `{}`, table `{table}`", c.simple()),
                );
            } else if self.repository(id).is_some() {
                for m in &c.members {
                    if m.kind == Kind::Method && !m.body && !m.mods.fixed {
                        add(m.at.line, "query", format!("Query `{}`", m.name));
                    }
                }
            }
        }
        out.sort_by_key(|m| m.line);
        out
    }

    // ---- keys ----

    /// The key a place in a text is about: `${…}` around it.
    #[must_use]
    pub fn key_at(text: &str, at: usize) -> Option<(String, usize)> {
        let start = text.get(..at)?.rfind(['\n']).map_or(0, |i| i + 1);
        let end = text.get(at..)?.find('\n').map_or(text.len(), |i| at + i);
        let line = text.get(start..end)?;
        crate::checks::placeholders(line)
            .into_iter()
            .map(|(k, _, from)| (k, start + from))
            .find(|(k, from)| *from <= at && at <= from + k.len())
    }

    /// Where a key has its values.
    #[must_use]
    pub fn values_at(&self, key: &str) -> Vec<(Place, String)> {
        self.set_in(key, None)
            .filter(|(_, e)| !e.holds)
            .map(|(f, e)| {
                let profiles = f.config.docs.get(e.doc).cloned().unwrap_or_default();
                let value = hidden(e);
                (
                    Place {
                        path: f.path.clone(),
                        line: e.key_at.line,
                        col: e.key_at.col,
                        label: value.clone(),
                        detail: if profiles.is_empty() {
                            "always".to_owned()
                        } else {
                            profiles.join(", ")
                        },
                    },
                    value,
                )
            })
            .collect()
    }

    /// Where a key is declared or read in the code.
    #[must_use]
    pub fn key_places(&self, key: &str) -> Vec<Place> {
        let mut out = Vec::new();
        if let Some(Property {
            origin: Origin::Own(path, at),
            ty,
            ..
        }) = self.property(key)
        {
            out.push(Place {
                path: path.clone(),
                line: at.line,
                col: at.col,
                label: key.to_owned(),
                detail: ty.clone(),
            });
        }
        let want = canon(key);
        for (i, s) in self.sources.iter().enumerate() {
            for c in &s.facts.classes {
                let anns = c.anns.iter().chain(
                    c.members
                        .iter()
                        .flat_map(|m| m.anns.iter().chain(m.params.iter().flat_map(|p| &p.anns))),
                );
                for p in anns.flat_map(|a| &a.args).flat_map(|a| &a.items).flatten() {
                    if let crate::facts::Piece::Text(t, at) = p
                        && crate::checks::placeholders(t)
                            .iter()
                            .any(|(k, ..)| canon(k) == want)
                    {
                        out.push(self.place(i, *at, c.simple(), t));
                    }
                }
            }
        }
        out
    }

    /// What a key means, in Markdown.
    #[must_use]
    pub fn about(&self, key: &str) -> Option<String> {
        let p = self.property(key);
        let set = self.values_at(key);
        if p.is_none() && set.is_empty() {
            return None;
        }
        let mut out = format!("**`{}`**", p.map_or(key, |p| p.name.as_str()));
        if let Some(p) = p {
            if !p.ty.is_empty() {
                out.push_str(&format!(" `{}`", simple_type(&p.ty)));
            }
            if !p.doc.is_empty() {
                out.push_str(&format!("\n\n{}", p.doc));
            }
            if let Some(d) = &p.default {
                out.push_str(&format!("\n\nDefault: `{d}`"));
            }
            if let Some((why, instead)) = &p.gone {
                let instead = instead
                    .as_ref()
                    .map_or(String::new(), |i| format!(" Use `{i}`."));
                out.push_str(&format!("\n\nNot used any more. {why}{instead}"));
            }
        }
        for (p, v) in set.iter().take(12) {
            out.push_str(&format!("\n\n`{v}` · {} · {}", p.detail, p.path));
        }
        Some(out)
    }

    /// Where a click on a place leads.
    #[must_use]
    pub fn targets(&self, path: &str, text: &str, at: usize) -> Vec<Place> {
        if let Some((key, _)) = Self::key_at(text, at) {
            let set: Vec<Place> = self.values_at(&key).into_iter().map(|(p, _)| p).collect();
            if !set.is_empty() {
                return set;
            }
            return self.key_places(&key);
        }
        if let Some(c) = self.configs.iter().find(|c| c.path == path) {
            return c
                .config
                .entries
                .iter()
                .find(|e| e.key_at.holds(at))
                .map(|e| self.key_places(&e.key))
                .unwrap_or_default();
        }
        let Some(q) = quoted(text, at) else {
            return Vec::new();
        };
        if matches!(
            q.ann.as_str(),
            "Qualifier" | "Named" | "Resource" | "DependsOn"
        ) {
            let end = text.get(q.from..).and_then(|t| t.find('"')).unwrap_or(0);
            let name = text.get(q.from..q.from + end).unwrap_or_default();
            return self
                .beans
                .iter()
                .filter(|b| b.name == name || b.qualifiers.iter().any(|x| x == name))
                .map(|b| self.bean_place(b))
                .collect();
        }
        Vec::new()
    }

    // ---- completion in configuration files ----

    /// What may be written at a place of a configuration file.
    #[must_use]
    pub fn complete_config(
        &self,
        text: &str,
        at: usize,
        yaml: bool,
        jars: &Jars,
    ) -> (usize, Vec<Choice>) {
        let start = text
            .get(..at)
            .and_then(|t| t.rfind('\n'))
            .map_or(0, |i| i + 1);
        let line = text.get(start..at).unwrap_or_default();
        if line.trim_start().starts_with('#') {
            return (at, Vec::new());
        }
        // Inside `${`.
        if let Some(i) = line
            .rfind("${")
            .filter(|i| line.get(i + 2..).is_some_and(|r| !r.contains(['}', ':'])))
        {
            let from = start + i + 2;
            let typed = text.get(from..at).unwrap_or_default();
            return (from, self.keys_like(typed, closing(text, at)));
        }
        let (parent, indent) = if yaml {
            above(text, at)
        } else {
            (String::new(), 0)
        };
        let body = line.get(indent.min(line.len())..).unwrap_or_default();
        let dash = yaml && line.trim_start().starts_with('-');
        let cut = if yaml {
            body.find(": ")
                .or_else(|| body.strip_suffix(':').map(str::len))
        } else {
            body.find(['=', ':'])
        };
        if let Some(cut) = cut {
            let value = body.get(cut + 1..).unwrap_or_default();
            // The last of several.
            let typed = value
                .rsplit([',', ' ', '"', '\''])
                .next()
                .unwrap_or_default();
            let key = dotted(&parent, body.get(..cut).unwrap_or_default().trim());
            let pad = if yaml && value.is_empty() { " " } else { "" };
            return (at - typed.len(), self.values_like(&key, typed, pad, jars));
        }
        if !yaml && body.trim_start() != body {
            return (at, Vec::new());
        }
        let mut out = self.keys_below(&parent, body, text, at, yaml, indent);
        if dash && let Some(p) = self.property(&parent) {
            out.extend(
                self.values_of(p, jars)
                    .into_iter()
                    .map(|(v, d)| choice(&v, v.clone(), d, "value")),
            );
        }
        (at - body.len(), out)
    }

    fn values_like(&self, key: &str, typed: &str, pad: &str, jars: &Jars) -> Vec<Choice> {
        let mut out: Vec<Choice> = Vec::new();
        let c = canon(key);
        if matches!(
            c.as_str(),
            "spring.profiles.active"
                | "spring.profiles.include"
                | "spring.profiles.default"
                | "spring.config.activate.onprofile"
        ) {
            out.extend(
                self.profiles()
                    .into_keys()
                    .map(|p| choice(&p, format!("{pad}{p}"), "", "profile")),
            );
        }
        if let Some(p) = self
            .property(key)
            .filter(|p| canon(&p.name) == c || !p.open())
        {
            out.extend(self.values_of(p, jars).into_iter().map(|(v, d)| {
                let is = p.default.as_deref().is_some_and(|x| canon(x) == canon(&v));
                let detail = if is { "default" } else { "" };
                Choice {
                    doc: d,
                    ..choice(&v, format!("{pad}{v}"), detail, "value")
                }
            }));
            if out.is_empty()
                && let Some(d) = p.default.as_deref().filter(|d| !d.is_empty())
            {
                out.push(choice(d, format!("{pad}{d}"), "default", "value"));
            }
        }
        let t = typed.to_lowercase();
        out.retain(|c| c.label.to_lowercase().contains(&t));
        out
    }

    /// Keys that have or may have a value, for `${}`.
    fn keys_like(&self, typed: &str, close: &str) -> Vec<Choice> {
        let want = canon(typed);
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for e in self
            .configs
            .iter()
            .flat_map(|c| &c.config.entries)
            .filter(|e| !e.holds && !e.item && !e.key.contains('['))
        {
            if canon(&e.key).contains(&want) && seen.insert(canon(&e.key)) {
                out.push(choice(
                    &e.key,
                    format!("{}{close}|", e.key),
                    hidden(e),
                    "property",
                ));
            }
        }
        for p in self.keys.values() {
            if out.len() >= MOST {
                break;
            }
            if want.len() > 1
                && canon(&p.name).starts_with(&want)
                && !p.name.contains('*')
                && p.gone.is_none()
                && seen.insert(canon(&p.name))
            {
                out.push(Choice {
                    doc: p.doc.clone(),
                    ..choice(
                        &p.name,
                        format!("{}{close}|", p.name),
                        simple_type(&p.ty),
                        "property",
                    )
                });
            }
        }
        out.sort_by_key(|c| (!canon(&c.label).starts_with(&want), c.label.len()));
        out.truncate(MOST);
        out
    }

    fn keys_below(
        &self,
        parent: &str,
        typed: &str,
        text: &str,
        at: usize,
        yaml: bool,
        indent: usize,
    ) -> Vec<Choice> {
        let base = canon(parent);
        let base = if base.is_empty() {
            base
        } else {
            format!("{base}.")
        };
        let want = canon(typed);
        let depth = if parent.is_empty() {
            0
        } else {
            parent.split('.').count()
        };
        // What the document has already is not offered again.
        let now = crate::config::read(text, yaml, None);
        let doc = now
            .entries
            .iter()
            .rev()
            .find(|e| e.key_at.from <= at)
            .map_or(0, |e| e.doc);
        let there: BTreeSet<String> = now
            .entries
            .iter()
            .filter(|e| e.doc == doc && !e.key_at.holds(at))
            .map(|e| canon(&e.key))
            .collect();
        let mut found: Vec<(u8, usize, &Property, String)> = Vec::new();
        for (k, p) in &self.keys {
            let Some(rest) = k.strip_prefix(&base) else {
                continue;
            };
            if p.gone.is_some() || there.contains(k) {
                continue;
            }
            let rank = if rest.starts_with(&want) {
                0
            } else if rest.split('.').any(|s| s.starts_with(&want)) {
                1
            } else if rest.contains(&want) {
                2
            } else {
                continue;
            };
            let name: Vec<&str> = p.name.split('.').skip(depth).collect();
            let name = name.join(".");
            let name = name.split(".*").next().unwrap_or_default().to_owned();
            if name.is_empty() || name.starts_with('*') {
                continue;
            }
            // Our own keys before those of libraries.
            let own = matches!(p.origin, Origin::Own(..));
            found.push((rank * 2 + u8::from(!own), name.split('.').count(), p, name));
        }
        found.sort_by(|a, b| (a.0, a.1, &a.3).cmp(&(b.0, b.1, &b.3)));
        found.truncate(MOST);
        found
            .into_iter()
            .map(|(_, _, p, name)| {
                let insert = if yaml {
                    // Beside a section that is there the key stays on one line:
                    // the same section twice would not start.
                    let first = name.split('.').next().unwrap_or_default();
                    let twice = there.contains(&canon(&dotted(parent, first)));
                    let gap = if p.open() { "\n" } else { " " };
                    if twice {
                        format!("{name}:{gap}|")
                    } else {
                        let mut out = String::new();
                        for (i, s) in name.split('.').enumerate() {
                            if i > 0 {
                                out.push_str(&format!("\n{}", " ".repeat(indent + 2 * i)));
                            }
                            out.push_str(s);
                            out.push(':');
                        }
                        if p.open() {
                            let deep = indent + 2 * name.split('.').count();
                            format!("{out}\n{}|", " ".repeat(deep))
                        } else {
                            format!("{out} |")
                        }
                    }
                } else {
                    format!("{name}=|")
                };
                Choice {
                    doc: p.doc.clone(),
                    ..choice(
                        &dotted(parent, &name),
                        insert,
                        simple_type(&p.ty),
                        "property",
                    )
                }
            })
            .collect()
    }

    // ---- completion in code ----

    /// What Spring knows may be written at a place in a source file.
    #[must_use]
    pub fn complete_code(&self, path: &str, text: &str, at: usize) -> (usize, Vec<Choice>) {
        let Some(i) = self.sources.iter().position(|s| s.path == path) else {
            return (at, Vec::new());
        };
        if let Some(q) = quoted(text, at) {
            return self.complete_text(i, &q, text, at);
        }
        let from = text
            .get(..at)
            .unwrap_or_default()
            .rfind(|c: char| !c.is_alphanumeric() && c != '_')
            .map_or(0, |i| i + 1);
        let typed = text.get(from..at).unwrap_or_default();
        let before = text.get(..from).unwrap_or_default();
        if before.ends_with(['.', '@', '"', '/', '*']) || typed.len() < 2 {
            return (at, Vec::new());
        }
        let Some(s) = self.sources.get(i) else {
            return (at, Vec::new());
        };
        // The innermost class around the place.
        let Some(j) = s
            .facts
            .classes
            .iter()
            .rposition(|c| c.at.to <= at && within(text, c.at.to, at))
        else {
            return (at, Vec::new());
        };
        if let Some(e) = self.entity_of((i, j)) {
            return (from, self.query_names(e, typed));
        }
        let in_method = s.facts.classes.get(j).is_some_and(|c| {
            c.members
                .iter()
                .any(|m| m.kind == Kind::Method && m.whole.from < at && at <= m.whole.to)
        });
        if in_method {
            return (from, self.beans_like(i, j, text, typed));
        }
        (from, Vec::new())
    }

    fn complete_text(&self, i: usize, q: &Quoted, text: &str, at: usize) -> (usize, Vec<Choice>) {
        let kotlin = self.sources.get(i).is_some_and(|s| s.facts.kotlin);
        let typed = text.get(q.from..at).unwrap_or_default();
        if let Some(k) = typed
            .rfind("${")
            .filter(|k| typed.get(k + 2..).is_some_and(|r| !r.contains(['}', ':'])))
        {
            let from = q.from + k + 2;
            return (
                from,
                self.keys_like(text.get(from..at).unwrap_or_default(), closing(text, at)),
            );
        }
        let like = |v: &str| v.to_lowercase().contains(&typed.to_lowercase());
        let out = match (q.ann.as_str(), q.arg.as_str()) {
            ("Value", _) => {
                let open = if kotlin { "\\${" } else { "${" };
                let mut c = self.keys_like(typed.trim_start_matches(['$', '\\']), "}");
                for c in &mut c {
                    c.insert = format!("{open}{}", c.insert);
                }
                c
            }
            ("Qualifier" | "Named" | "DependsOn", _) | ("Resource", "name") => self
                .beans
                .iter()
                .filter(|b| like(&b.name))
                .map(|b| choice(&b.name, b.name.clone(), b.ty.clone(), "bean"))
                .collect(),
            ("Profile" | "ActiveProfiles", _) => self
                .profiles()
                .into_keys()
                .filter(|p| like(p))
                .map(|p| choice(&p, p.clone(), "", "profile"))
                .collect(),
            ("Scope", _) => [
                "singleton",
                "prototype",
                "request",
                "session",
                "application",
            ]
            .iter()
            .filter(|v| like(v))
            .map(|v| choice(v, (*v).to_owned(), "", "value"))
            .collect(),
            ("Scheduled", "cron") if typed.is_empty() => [
                ("0 * * * * *", "every minute"),
                ("0 */5 * * * *", "every 5 minutes"),
                ("0 0 * * * *", "every hour"),
                ("0 0 2 * * *", "every day at 2:00"),
                ("0 0 9 * * MON-FRI", "weekdays at 9:00"),
                ("0 0 0 1 * *", "on the first of the month"),
            ]
            .iter()
            .map(|(v, d)| choice(v, (*v).to_owned(), *d, "value"))
            .collect(),
            ("ConditionalOnProperty", "name" | "value" | "prefix")
            | ("ConfigurationProperties", "value" | "prefix") => self
                .keys_like(typed, "")
                .into_iter()
                .map(|mut c| {
                    c.insert = c.label.clone();
                    c
                })
                .collect(),
            _ => Vec::new(),
        };
        (q.from, out)
    }

    /// `findByCust` → `findByCustomerName`, and what may follow a property.
    fn query_names(&self, entity: (usize, usize), typed: &str) -> Vec<Choice> {
        const STARTS: &[&str] = &[
            "findBy",
            "findAllBy",
            "findFirstBy",
            "existsBy",
            "countBy",
            "deleteBy",
        ];
        const AFTER: &[&str] = &[
            "And",
            "Or",
            "In",
            "Containing",
            "StartingWith",
            "IgnoreCase",
            "IsNull",
            "IsNotNull",
            "GreaterThan",
            "LessThan",
            "Between",
            "Not",
            "OrderBy",
        ];
        let of = self.class(entity).map_or("", |c| c.simple());
        let (fields, _) = self.fields(entity);
        let mut seen = BTreeSet::new();
        let upper = |n: &str| {
            let mut c = n.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect::<String>())
                .unwrap_or_default()
        };
        let fields: Vec<(String, &Ty)> = fields
            .iter()
            .map(|(n, t, _)| (upper(n), t))
            .filter(|(n, _)| seen.insert(n.clone()))
            .collect();
        let Some(by) = typed.find("By").map(|i| i + 2) else {
            return STARTS
                .iter()
                .filter(|s| s.starts_with(typed) || typed == "fi")
                .map(|s| choice(s, format!("{s}|"), of, "method"))
                .collect();
        };
        let tail = typed.get(by..).unwrap_or_default();
        // The part being typed starts after the last joining word.
        let cut = ["And", "Or", "OrderBy"]
            .iter()
            .filter_map(|w| tail.rfind(w).map(|i| i + w.len()))
            .filter(|i| {
                // Not inside a property such as `Order`.
                let rest = tail.get(*i..).unwrap_or_default();
                rest.is_empty() || rest.starts_with(char::is_uppercase)
            })
            .max()
            .unwrap_or(0);
        let (head, part) = typed.split_at(by + cut);
        let mut out: Vec<Choice> = fields
            .iter()
            .filter(|(n, _)| n.to_lowercase().starts_with(&part.to_lowercase()) && n != part)
            .map(|(n, t)| {
                choice(
                    &format!("{head}{n}"),
                    format!("{head}{n}|"),
                    shown(t),
                    "method",
                )
            })
            .collect();
        if fields.iter().any(|(n, _)| n == part) {
            out.extend(
                AFTER
                    .iter()
                    .map(|a| choice(&format!("{typed}{a}"), format!("{typed}{a}|"), of, "method")),
            );
        }
        out
    }

    /// Beans that could be used here once they are asked for.
    fn beans_like(&self, i: usize, j: usize, text: &str, typed: &str) -> Vec<Choice> {
        if typed.len() < 3
            || !self
                .beans
                .iter()
                .any(|b| b.class == (i, j) && matches!(b.kind, "component" | "application"))
        {
            return Vec::new();
        }
        let Some((s, c)) = self.sources.get(i).zip(self.class((i, j))) else {
            return Vec::new();
        };
        let t = typed.to_lowercase();
        let has: BTreeSet<&str> = c
            .members
            .iter()
            .filter(|m| m.kind == Kind::Field)
            .map(|m| m.ty.name.as_str())
            .collect();
        let mut out = Vec::new();
        for b in &self.beans {
            let from = self.sources.get(b.source);
            if b.class == (i, j)
                || !matches!(
                    b.kind,
                    "component" | "repository" | "client" | "mapper" | "properties"
                )
                || !b.name.to_lowercase().starts_with(&t)
                || !from.is_some_and(|f| {
                    (!f.test || s.test)
                        && self
                            .parts
                            .get(s.part)
                            .is_some_and(|p| p.reach.contains(&f.part))
                })
            {
                continue;
            }
            // By the interface when it has just one of ours.
            let ups: Vec<(usize, usize)> = self
                .class(b.class)
                .into_iter()
                .flat_map(|k| &k.supers)
                .filter_map(|t| self.resolve(b.source, &t.full))
                .filter(|u| self.class(*u).is_some_and(|c| c.kind == "interface"))
                .collect();
            let ty = match ups.as_slice() {
                [one] if b.kind == "component" => *one,
                _ => b.class,
            };
            let Some(k) = self.class(ty) else { continue };
            if has.contains(k.simple()) {
                continue;
            }
            let name = short(k.simple());
            let Some(edits) = self.ask_for((i, j), text, &name, k.simple(), &self.full(ty)) else {
                continue;
            };
            out.push(Choice {
                edits,
                ..choice(
                    &name,
                    format!("{name}|"),
                    format!("inject {}", k.simple()),
                    "bean",
                )
            });
        }
        out.sort_by_key(|c| c.label.len());
        out.dedup_by(|a, b| a.label == b.label);
        out.truncate(20);
        out
    }

    /// The edits that make a class ask for a bean in its constructor.
    #[must_use]
    pub fn ask_for(
        &self,
        id: (usize, usize),
        text: &str,
        name: &str,
        ty: &str,
        full: &str,
    ) -> Option<Vec<Edit>> {
        let (s, c) = self.sources.get(id.0).zip(self.class(id))?;
        let put = |at: usize, insert: String| Edit {
            from: at,
            to: at,
            insert,
        };
        let mut out = Vec::new();
        let ctors: Vec<_> = c
            .members
            .iter()
            .filter(|m| m.kind == Kind::Constructor)
            .collect();
        // Before the closing bracket, after what is there.
        let into = |open: usize, close: usize, what: &str| {
            let inner = text.get(open + 1..close).unwrap_or_default();
            let end = open + 1 + inner.trim_end().len();
            if inner.trim().is_empty() {
                put(open + 1, what.to_owned())
            } else if let Some(nl) = inner.rfind('\n') {
                let line = inner.get(..inner.trim_end().len())?.rfind('\n');
                let pad = line.and_then(|l| inner.get(l + 1..)).map_or("    ", |l| {
                    l.get(..l.len() - l.trim_start().len()).unwrap_or("")
                });
                let _ = nl;
                let comma = if inner.trim_end().ends_with(',') {
                    ""
                } else {
                    ","
                };
                put(end, format!("{comma}\n{pad}{what}"))
            } else {
                put(end, format!(", {what}"))
            }
            .into()
        };
        if s.facts.kotlin {
            let what = format!("private val {name}: {ty}");
            let after = text.get(c.at.to..)?;
            let next = after.find(['(', '{', ':', '\n']).unwrap_or(0);
            if after.get(next..)?.starts_with('(') {
                let open = c.at.to + next;
                let e: Option<Edit> = into(open, closes(text, open)?, &what);
                out.push(e?);
            } else {
                out.push(put(c.at.to, format!("({what})")));
            }
        } else {
            let open = c.at.to + text.get(c.at.to..)?.find('{')?;
            let field = format!("private final {ty} {name};");
            let last = c
                .members
                .iter()
                .rfind(|m| m.kind == Kind::Field && !m.mods.fixed);
            match last {
                Some(f) => out.push(put(f.whole.to, format!("\n    {field}"))),
                None => out.push(put(open + 1, format!("\n    {field}"))),
            }
            let lombok = c
                .ann(&["RequiredArgsConstructor", "AllArgsConstructor", "Data"])
                .is_some();
            match ctors.as_slice() {
                [] if lombok => {}
                [] => {
                    let to = format!(
                        "\n\n    {}({ty} {name}) {{\n        this.{name} = {name};\n    }}",
                        c.simple()
                    );
                    out.first_mut()?.insert.push_str(&to);
                }
                [one] => {
                    let p = one.at.to + text.get(one.at.to..)?.find('(')?;
                    let close = closes(text, p)?;
                    let e: Option<Edit> = into(p, close, &format!("{ty} {name}"));
                    out.push(e?);
                    let end = one.whole.to.checked_sub(1)?;
                    let body = text.get(..end)?;
                    let end = body.trim_end().len();
                    out.push(put(end, format!("\n        this.{name} = {name};")));
                }
                _ => return None,
            }
        }
        let pack = full.rsplit_once('.').map_or("", |(p, _)| p);
        let known = s
            .facts
            .imports
            .iter()
            .any(|i| i == full || i.strip_suffix(".*") == Some(pack));
        if pack != s.facts.package && !known {
            let line = if s.facts.kotlin {
                format!("import {full}\n")
            } else {
                format!("import {full};\n")
            };
            let at = text
                .find("\nimport ")
                .map(|i| i + 1)
                .or_else(|| text.starts_with("import ").then_some(0));
            match at {
                Some(at) => out.push(put(at, line)),
                None => {
                    let end = text
                        .find("package ")
                        .and_then(|p| text.get(p..)?.find('\n').map(|i| p + i + 1))?;
                    out.push(put(end, format!("\n{line}")));
                }
            }
        }
        out.sort_by_key(|e| e.from);
        Some(out)
    }
}

/// `a` and `b` as one key.
fn dotted(a: &str, b: &str) -> String {
    if a.is_empty() {
        b.to_owned()
    } else {
        format!("{a}.{b}")
    }
}

fn simple_type(t: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    for c in t.chars().chain([' ']) {
        if c.is_alphanumeric() || matches!(c, '.' | '_' | '$') {
            word.push(c);
        } else {
            out.push_str(word.rsplit(['.', '$']).next().unwrap_or_default());
            word.clear();
            out.push(c);
        }
    }
    out.trim_end().to_owned()
}

/// A value to show; one that is likely a secret stays hidden.
fn hidden(e: &Entry) -> String {
    let k = canon(&e.key);
    let last = k.rsplit('.').next().unwrap_or(&k);
    let secret = [
        "password",
        "secret",
        "token",
        "credential",
        "apikey",
        "privatekey",
        "passphrase",
    ]
    .iter()
    .any(|w| last.contains(w));
    if secret && !e.value.is_empty() && !e.value.starts_with("${") {
        "hidden".to_owned()
    } else {
        e.value.clone()
    }
}

/// `}` when it is not there yet.
fn closing(text: &str, at: usize) -> &'static str {
    if text.get(at..).is_some_and(|t| t.starts_with('}')) {
        ""
    } else {
        "}"
    }
}

/// The bracket that closes the one at a place.
fn closes(text: &str, open: usize) -> Option<usize> {
    let mut deep = 0;
    let mut quote = false;
    let mut before = ' ';
    for (i, c) in text.get(open..)?.char_indices() {
        match c {
            '"' if before != '\\' => quote = !quote,
            '(' if !quote => deep += 1,
            ')' if !quote => {
                deep -= 1;
                if deep == 0 {
                    return Some(open + i);
                }
            }
            _ => {}
        }
        before = c;
    }
    None
}

/// Whether a place is inside the braces that open after another.
fn within(text: &str, from: usize, at: usize) -> bool {
    let mut deep = 0;
    let mut opened = false;
    for c in text.get(from..at).unwrap_or_default().chars() {
        match c {
            '{' => {
                deep += 1;
                opened = true;
            }
            '}' => {
                deep -= 1;
                if deep == 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    opened
}

/// A text in an annotation around a place.
struct Quoted {
    ann: String,
    arg: String,
    /// After the quote.
    from: usize,
}

fn quoted(text: &str, at: usize) -> Option<Quoted> {
    let before = text.get(..at)?;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    let mut open = None;
    let mut last = ' ';
    for (i, c) in before.get(start..)?.char_indices() {
        if c == '"' && last != '\\' {
            open = if open.is_some() {
                None
            } else {
                Some(start + i)
            };
        }
        last = c;
    }
    let q = open?;
    let head = before.get(..q)?;
    // Back to the bracket that is still open, over closed ones.
    let mut deep = 0;
    let mut quote = false;
    let mut bracket = None;
    for (i, c) in head.char_indices().rev().take(2000) {
        match c {
            '"' => quote = !quote,
            _ if quote => {}
            ')' => deep += 1,
            '(' if deep == 0 => {
                bracket = Some(i);
                break;
            }
            '(' => deep -= 1,
            _ => {}
        }
    }
    let b = bracket?;
    let name = head.get(..b)?;
    let from = name.rfind(|c: char| !c.is_alphanumeric() && c != '_' && c != '.')?;
    // `@Value`, and Kotlin's `@field:Value`.
    let line = name.get(..=from)?;
    if !(line.ends_with('@') || (line.ends_with(':') && line.contains('@'))) {
        return None;
    }
    let ann = name.get(from + 1..)?.rsplit('.').next()?.to_owned();
    let arg = head
        .get(b + 1..)?
        .trim_end_matches(|c: char| c != '=')
        .trim_end_matches('=')
        .trim_end();
    let arg = arg
        .rsplit(|c: char| !c.is_alphanumeric())
        .next()
        .filter(|a| !a.is_empty())
        .unwrap_or("value");
    Some(Quoted {
        ann,
        arg: arg.to_owned(),
        from: q + 1,
    })
}

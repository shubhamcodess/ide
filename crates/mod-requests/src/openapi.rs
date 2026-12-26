//! Requests from an OpenAPI or Swagger description: each operation as a
//! request that can be sent, with samples where the description has none.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde::Serialize;
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use yaml_rust2::yaml::Hash;
use yaml_rust2::{Yaml, YamlLoader};

use crate::model::{Auth, Body, Pair, Request};

/// A description longer than this is not read.
pub(crate) const MOST: u64 = 20 * 1024 * 1024;
const OPERATIONS: usize = 3000;
/// How deep a sample goes, and how many values it has at most.
const DEEP: usize = 8;
const VALUES: usize = 2000;
const METHODS: &[&str] = &[
    "get", "post", "put", "patch", "delete", "head", "options", "trace",
];

/// One operation.
#[derive(Debug, Serialize)]
pub struct Operation {
    /// Its path as the description writes it.
    pub path: String,
    /// The group it is listed in.
    pub tag: String,
    /// What it does, in the words of the description.
    pub summary: String,
    /// It should not be used any more.
    pub deprecated: bool,
    /// The address is a path; the server stands apart.
    pub request: Request,
}

/// What a description offers.
#[derive(Debug, Serialize)]
pub struct Description {
    /// Its name.
    pub title: String,
    /// Where it can be asked, as it says; empty when it does not.
    pub servers: Vec<String>,
    /// What stands before every path when it is asked elsewhere.
    pub prefix: String,
    /// In its order.
    pub operations: Vec<Operation>,
}

/// JSON in the order it is written, as the same tree as YAML.
struct Tree(Yaml);
impl<'de> Deserialize<'de> for Tree {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Yaml;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("JSON")
            }
            fn visit_unit<E>(self) -> Result<Yaml, E> {
                Ok(Yaml::Null)
            }
            fn visit_bool<E>(self, v: bool) -> Result<Yaml, E> {
                Ok(Yaml::Boolean(v))
            }
            fn visit_i64<E>(self, v: i64) -> Result<Yaml, E> {
                Ok(Yaml::Integer(v))
            }
            fn visit_u64<E>(self, v: u64) -> Result<Yaml, E> {
                Ok(i64::try_from(v).map_or_else(|_| Yaml::Real(v.to_string()), Yaml::Integer))
            }
            fn visit_f64<E>(self, v: f64) -> Result<Yaml, E> {
                Ok(Yaml::Real(v.to_string()))
            }
            fn visit_str<E>(self, v: &str) -> Result<Yaml, E> {
                Ok(Yaml::String(v.to_owned()))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Yaml, A::Error> {
                let mut out = Vec::new();
                while let Some(Tree(v)) = a.next_element()? {
                    out.push(v);
                }
                Ok(Yaml::Array(out))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Yaml, A::Error> {
                let mut out = Hash::new();
                while let Some((k, Tree(v))) = a.next_entry::<String, Tree>()? {
                    out.insert(Yaml::String(k), v);
                }
                Ok(Yaml::Hash(out))
            }
        }
        d.deserialize_any(V).map(Tree)
    }
}

fn parse(text: &str) -> Result<Yaml, String> {
    if text.trim_start().starts_with(['{', '[']) {
        return serde_json::from_str::<Tree>(text)
            .map(|t| t.0)
            .map_err(|e| format!("This is not JSON yet: {e}"));
    }
    YamlLoader::load_from_str(text)
        .map_err(|e| format!("This is not YAML yet: {e}"))?
        .into_iter()
        .next()
        .ok_or_else(|| "There is nothing in it.".to_owned())
}

fn get<'a>(y: &'a Yaml, key: &str) -> &'a Yaml {
    static NONE: Yaml = Yaml::BadValue;
    y.as_hash()
        .and_then(|h| h.get(&Yaml::String(key.to_owned())))
        .unwrap_or(&NONE)
}
fn has(y: &Yaml, key: &str) -> bool {
    !get(y, key).is_badvalue()
}
fn text(y: &Yaml) -> String {
    match y {
        Yaml::String(s) | Yaml::Real(s) => s.clone(),
        Yaml::Integer(n) => n.to_string(),
        Yaml::Boolean(b) => b.to_string(),
        _ => String::new(),
    }
}
fn entries(y: &Yaml) -> impl Iterator<Item = (String, &Yaml)> {
    y.as_hash().into_iter().flatten().map(|(k, v)| (text(k), v))
}
fn list(y: &Yaml) -> &[Yaml] {
    y.as_vec().map_or(&[], Vec::as_slice)
}

/// A piece of a description, and the file it stands in.
#[derive(Clone)]
struct Node {
    file: PathBuf,
    y: Yaml,
}
impl Node {
    fn get(&self, key: &str) -> Self {
        self.with(get(&self.y, key))
    }
    fn with(&self, y: &Yaml) -> Self {
        Self {
            file: self.file.clone(),
            y: y.clone(),
        }
    }
    fn is_none(&self) -> bool {
        matches!(self.y, Yaml::BadValue | Yaml::Null)
    }
}

struct Reader {
    files: HashMap<PathBuf, Rc<Yaml>>,
}

impl Reader {
    /// Another file that a description points at, beside it.
    fn file(&mut self, path: &Path) -> Option<Rc<Yaml>> {
        if let Some(y) = self.files.get(path) {
            return Some(y.clone());
        }
        let ok = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MOST);
        let y = ok
            .then(|| std::fs::read_to_string(path).ok())
            .flatten()
            .and_then(|t| parse(&t).ok())
            .map(Rc::new)?;
        self.files.insert(path.to_owned(), y.clone());
        Some(y)
    }

    /// Follows `$ref`; tells which ones it went through.
    fn at(&mut self, n: Node, seen: &mut Vec<String>) -> Option<Node> {
        let mut n = n;
        for _ in 0..16 {
            let Some(to) = get(&n.y, "$ref").as_str().map(str::to_owned) else {
                return Some(n);
            };
            let (file, inside) = to.split_once('#').unwrap_or((&to, ""));
            let path = if file.is_empty() {
                n.file.clone()
            } else if file.contains("://") || Path::new(file).is_absolute() {
                return None;
            } else {
                n.file.parent()?.join(file)
            };
            let key = format!("{}#{inside}", path.display());
            if seen.contains(&key) {
                return None;
            }
            seen.push(key);
            let doc = self.file(&path)?;
            let mut y: &Yaml = &doc;
            for step in inside.split('/').skip(1) {
                let step = percent(step).replace("~1", "/").replace("~0", "~");
                y = match y {
                    Yaml::Array(v) => v.get(step.parse::<usize>().ok()?)?,
                    _ => get(y, &step),
                };
            }
            n = Node {
                file: path,
                y: y.clone(),
            };
        }
        None
    }
    fn look(&mut self, n: Node) -> Node {
        let none = Node {
            file: PathBuf::new(),
            y: Yaml::BadValue,
        };
        self.at(n, &mut Vec::new()).unwrap_or(none)
    }

    /// A value a schema allows: what it names itself, else one made up.
    fn sample(&mut self, n: Node, seen: &[String], deep: usize, left: &mut usize) -> Option<Yaml> {
        let mut seen = seen.to_vec();
        let n = self.at(n, &mut seen)?;
        if n.is_none() || deep > DEEP || *left == 0 {
            return None;
        }
        *left -= 1;
        for key in ["example", "default", "const"] {
            if has(&n.y, key) {
                return Some(get(&n.y, key).clone());
            }
        }
        for key in ["examples", "enum"] {
            if let Some(first) = list(get(&n.y, key)).first() {
                return Some(first.clone());
            }
        }
        for key in ["oneOf", "anyOf"] {
            for one in list(get(&n.y, key)) {
                if get(one, "type").as_str() == Some("null") {
                    continue;
                }
                let own = self.sample(n.with(one), &seen, deep + 1, left);
                if own.is_some() && !has(&n.y, "properties") {
                    return own;
                }
            }
        }
        let kind = match get(&n.y, "type") {
            Yaml::Array(v) => v.iter().map(text).find(|t| t != "null").unwrap_or_default(),
            y => text(y),
        };
        let all = list(get(&n.y, "allOf"));
        let object = kind == "object" || has(&n.y, "properties") || !all.is_empty();
        if object {
            let mut out = Hash::new();
            for one in all {
                match self.sample(n.with(one), &seen, deep + 1, left) {
                    Some(Yaml::Hash(h)) => out.extend(h),
                    // A single thing that is only described further here.
                    Some(v) if all.len() == 1 => return Some(v),
                    _ => {}
                }
            }
            for (name, p) in entries(get(&n.y, "properties")) {
                let own = self.look(n.with(p));
                if get(&own.y, "readOnly").as_bool() == Some(true) {
                    continue;
                }
                if let Some(v) = self.sample(n.with(p), &seen, deep + 1, left) {
                    out.insert(Yaml::String(name), v);
                }
            }
            if out.is_empty() && matches!(get(&n.y, "additionalProperties"), Yaml::Hash(_)) {
                let more = n.get("additionalProperties");
                if let Some(v) = self.sample(more, &seen, deep + 1, left) {
                    out.insert(Yaml::String("name".to_owned()), v);
                }
            }
            return Some(Yaml::Hash(out));
        }
        let format = text(get(&n.y, "format"));
        Some(match kind.as_str() {
            "array" => Yaml::Array(
                self.sample(n.get("items"), &seen, deep + 1, left)
                    .into_iter()
                    .collect(),
            ),
            "integer" => match get(&n.y, "minimum") {
                Yaml::Integer(m) => Yaml::Integer(*m),
                _ => Yaml::Integer(1),
            },
            "number" => match get(&n.y, "minimum") {
                m @ (Yaml::Integer(_) | Yaml::Real(_)) => m.clone(),
                _ => Yaml::Integer(1),
            },
            "boolean" => Yaml::Boolean(true),
            "" if !has(&n.y, "format") => return None,
            _ => Yaml::String(
                match format.as_str() {
                    "uuid" => "3fa85f64-5717-4562-b3fc-2c963f66afa6",
                    "date" => "2026-01-31",
                    "date-time" => "2026-01-31T12:00:00Z",
                    "time" => "12:00:00",
                    "duration" => "PT1H",
                    "email" => "name@example.com",
                    "uri" | "url" => "https://example.com",
                    "ipv4" => "192.0.2.1",
                    "byte" => "dGV4dA==",
                    "binary" => "",
                    _ => "string",
                }
                .to_owned(),
            ),
        })
    }

    /// The sample of a parameter or a body: `example`, `examples`, its schema.
    fn shown(&mut self, n: &Node) -> Option<Yaml> {
        if has(&n.y, "example") {
            return Some(get(&n.y, "example").clone());
        }
        if let Some((_, first)) = entries(get(&n.y, "examples")).next() {
            let one = self.look(n.with(first));
            if has(&one.y, "value") {
                return Some(get(&one.y, "value").clone());
            }
        }
        let schema = n.get("schema");
        // Swagger 2 writes the type beside the name.
        let schema = if schema.is_none() { n.clone() } else { schema };
        self.sample(schema, &[], 0, &mut VALUES.clone())
    }
}

fn percent(t: &str) -> String {
    if !t.contains('%') {
        return t.to_owned();
    }
    let mut out = Vec::with_capacity(t.len());
    let b = t.as_bytes();
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        let hex = (c == b'%')
            .then(|| {
                t.get(i + 1..i + 3)
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
            })
            .flatten();
        out.push(hex.unwrap_or(c));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn json(y: &Yaml, deep: usize, out: &mut String) {
    let pad = |n: usize| format!("\n{}", "  ".repeat(n));
    let quoted = |s: &str| serde_json::Value::String(s.to_owned()).to_string();
    match y {
        Yaml::Integer(n) => _ = write!(out, "{n}"),
        Yaml::Boolean(b) => _ = write!(out, "{b}"),
        Yaml::Real(s) if serde_json::from_str::<serde_json::Number>(s).is_ok() => out.push_str(s),
        Yaml::Real(s) | Yaml::String(s) => out.push_str(&quoted(s)),
        Yaml::Array(v) if v.is_empty() => out.push_str("[]"),
        Yaml::Array(v) => {
            for (i, x) in v.iter().enumerate() {
                out.push_str(if i == 0 { "[" } else { "," });
                out.push_str(&pad(deep + 1));
                json(x, deep + 1, out);
            }
            out.push_str(&pad(deep));
            out.push(']');
        }
        Yaml::Hash(h) if h.is_empty() => out.push_str("{}"),
        Yaml::Hash(h) => {
            for (i, (k, x)) in h.iter().enumerate() {
                out.push_str(if i == 0 { "{" } else { "," });
                out.push_str(&pad(deep + 1));
                out.push_str(&quoted(&text(k)));
                out.push_str(": ");
                json(x, deep + 1, out);
            }
            out.push_str(&pad(deep));
            out.push('}');
        }
        Yaml::Null | Yaml::Alias(_) | Yaml::BadValue => out.push_str("null"),
    }
}

/// A value on one line, as a parameter has it.
fn plain(y: &Yaml) -> String {
    match y {
        Yaml::Array(v) => v.iter().map(plain).collect::<Vec<_>>().join(","),
        Yaml::Hash(_) => {
            let mut out = String::new();
            json(y, 0, &mut out);
            out.split('\n').map(str::trim).collect()
        }
        _ => text(y),
    }
}

fn pair(name: &str, value: String, on: bool) -> Pair {
    Pair {
        name: name.to_owned(),
        value,
        on,
        file: false,
        kind: String::new(),
    }
}

/// Who asks: the first way that is known, with variables in place of secrets.
fn auth(r: &mut Reader, root: &Node, op: &Node) -> Auth {
    let of = |y: &Yaml| -> Option<Vec<Yaml>> { y.as_vec().cloned() };
    let asked = of(get(&op.y, "security"))
        .or_else(|| of(get(&root.y, "security")))
        .unwrap_or_default();
    // An empty one says that nobody has to be known.
    if asked
        .iter()
        .any(|a| a.as_hash().is_some_and(Hash::is_empty))
    {
        return Auth::default();
    }
    let known = if has(&root.y, "securityDefinitions") {
        root.get("securityDefinitions")
    } else {
        root.get("components").get("securitySchemes")
    };
    for (name, _) in asked.iter().flat_map(entries) {
        let s = r.look(known.get(&name));
        let kind = text(get(&s.y, "type")).to_lowercase();
        let scheme = text(get(&s.y, "scheme")).to_lowercase();
        let var = |n: &str| format!("{{{{{n}}}}}");
        let found = match (kind.as_str(), scheme.as_str()) {
            ("basic", _) | ("http", "basic") => Auth {
                kind: "basic".to_owned(),
                user: var("user"),
                secret: var("password"),
                ..Auth::default()
            },
            ("apikey", _) if text(get(&s.y, "in")) != "cookie" => Auth {
                kind: "key".to_owned(),
                name: text(get(&s.y, "name")),
                secret: var("apiKey"),
                query: text(get(&s.y, "in")) == "query",
                ..Auth::default()
            },
            ("http", "bearer") | ("oauth2" | "openidconnect", _) => Auth {
                kind: "bearer".to_owned(),
                secret: var("token"),
                ..Auth::default()
            },
            _ => continue,
        };
        return found;
    }
    Auth::default()
}

fn fields(r: &mut Reader, schema: &Node) -> Vec<Pair> {
    let own = r.look(schema.clone());
    let must: Vec<String> = list(get(&own.y, "required")).iter().map(text).collect();
    entries(get(&own.y, "properties"))
        .map(|(name, p)| {
            let one = r.look(own.with(p));
            let items = r.look(one.get("items"));
            let file = [&one, &items].iter().any(|n| {
                text(get(&n.y, "format")) == "binary"
                    || (has(&n.y, "contentMediaType") && !has(&n.y, "contentEncoding"))
            });
            let v = r.sample(own.with(p), &[], 0, &mut VALUES.clone());
            let on = must.is_empty() || must.contains(&name);
            let object = matches!(v, Some(Yaml::Hash(_)));
            Pair {
                file,
                kind: if object { "application/json" } else { "" }.to_owned(),
                ..pair(
                    &name,
                    v.filter(|_| !file).map(|v| plain(&v)).unwrap_or_default(),
                    on,
                )
            }
        })
        .collect()
}

fn body(r: &mut Reader, op: &Node, headers: &mut Vec<Pair>) -> Body {
    let asked = r.look(op.get("requestBody"));
    let content = asked.get("content");
    let kinds: Vec<String> = entries(&content.y).map(|(k, _)| k).collect();
    let first = kinds
        .iter()
        .find(|k| k.contains("json"))
        .or_else(|| kinds.first());
    let Some(kind) = first else {
        return Body::default();
    };
    let media = content.get(kind);
    let of = |kind: &str| Body {
        kind: kind.to_owned(),
        ..Body::default()
    };
    if kind.contains("json") {
        let mut b = of("json");
        if let Some(v) = r.shown(&media) {
            json(&v, 0, &mut b.text);
        }
        if kind != "application/json" && !kind.contains('*') {
            headers.push(pair("Content-Type", kind.clone(), true));
        }
        return b;
    }
    if kind.contains("x-www-form-urlencoded") || kind.starts_with("multipart/") {
        let mut b = of(if kind.starts_with('m') {
            "files"
        } else {
            "form"
        });
        b.fields = fields(r, &media.get("schema"));
        return b;
    }
    let mut b = of(if kind.contains("xml") { "xml" } else { "text" });
    if let Some(Yaml::String(t)) = r.shown(&media).filter(|_| {
        // A made up word would be no XML.
        !kind.contains("xml") || has(&media.y, "example") || has(&media.y, "examples")
    }) {
        b.text = t;
    }
    if !kind.contains('*') {
        headers.push(pair("Content-Type", kind.clone(), true));
    }
    b
}

fn operation(
    r: &mut Reader,
    root: &Node,
    path: &str,
    method: &str,
    item: &Node,
    op: &Node,
) -> Operation {
    let mut q = Request {
        method: method.to_uppercase(),
        ..Request::default()
    };
    // Those of the operation win over those of its path.
    let mut all: Vec<Node> = Vec::new();
    for from in [op, item] {
        for p in list(get(&from.y, "parameters")) {
            let p = r.look(from.with(p));
            let key = |n: &Node| (text(get(&n.y, "in")), text(get(&n.y, "name")));
            if !all.iter().any(|o| key(o) == key(&p)) {
                all.push(p);
            }
        }
    }
    let mut query = Vec::new();
    for p in &all {
        let name = text(get(&p.y, "name"));
        let must = get(&p.y, "required").as_bool() == Some(true);
        let place = text(get(&p.y, "in"));
        if place == "body" {
            q.body.kind = "json".to_owned();
            if let Some(v) = r.shown(p) {
                q.body.text.clear();
                json(&v, 0, &mut q.body.text);
            }
            continue;
        }
        let file = text(get(&p.y, "type")) == "file";
        let v = r.shown(p).map(|v| plain(&v)).unwrap_or_default();
        match place.as_str() {
            "path" => {
                q.path.insert(name, v);
            }
            "query" if must => query.push(format!(
                "{}={}",
                crate::model::encoded(&name, true),
                crate::model::encoded(&v, true)
            )),
            "query" => q.off.push(pair(&name, v, true)),
            "header" => q.headers.push(pair(&name, v, must)),
            "cookie" => q.headers.push(pair("Cookie", format!("{name}={v}"), must)),
            "formData" => {
                if file || q.body.kind != "files" {
                    q.body.kind = if file { "files" } else { "form" }.to_owned();
                }
                q.body.fields.push(Pair {
                    file,
                    ..pair(&name, if file { String::new() } else { v }, must)
                });
            }
            _ => {}
        }
    }
    q.url = path.to_owned();
    if !query.is_empty() {
        q.url = format!("{path}?{}", query.join("&"));
    }
    if !op.get("requestBody").is_none() {
        q.body = body(r, op, &mut q.headers);
    }
    q.auth = auth(r, root, op);
    let summary = text(get(&op.y, "summary"));
    q.name = if summary.is_empty() {
        let id = text(get(&op.y, "operationId"));
        if id.is_empty() {
            format!("{} {path}", q.method)
        } else {
            id
        }
    } else {
        summary.clone()
    };
    Operation {
        path: path.to_owned(),
        tag: list(get(&op.y, "tags"))
            .first()
            .map(text)
            .unwrap_or_default(),
        summary,
        deprecated: get(&op.y, "deprecated").as_bool() == Some(true),
        request: q,
    }
}

fn servers(root: &Yaml) -> Vec<String> {
    if has(root, "swagger") {
        let host = text(get(root, "host"));
        let base = text(get(root, "basePath"));
        let base = base.trim_end_matches('/');
        if host.is_empty() {
            return Vec::new();
        }
        let how: Vec<String> = list(get(root, "schemes")).iter().map(text).collect();
        let how = if how.is_empty() {
            vec!["http".to_owned()]
        } else {
            how
        };
        return how.iter().map(|s| format!("{s}://{host}{base}")).collect();
    }
    list(get(root, "servers"))
        .iter()
        .map(|s| {
            let mut url = text(get(s, "url"));
            for (name, v) in entries(get(s, "variables")) {
                url = url.replace(&format!("{{{name}}}"), &text(get(v, "default")));
            }
            url.trim_end_matches('/').to_owned()
        })
        .collect()
}

/// Reads a description. `file` is where it stands: what it points at is
/// looked for beside it.
///
/// # Errors
/// Why it is none, in words.
pub fn read(source: &str, file: &Path) -> Result<Description, String> {
    let root = Rc::new(parse(source)?);
    let version = ["openapi", "swagger"].map(|k| text(get(&root, k)));
    if version.iter().all(String::is_empty) {
        return Err(
            "This is no OpenAPI description: it does not begin with `openapi` or `swagger`."
                .to_owned(),
        );
    }
    let mut r = Reader {
        files: HashMap::from([(file.to_owned(), root.clone())]),
    };
    let node = Node {
        file: file.to_owned(),
        y: (*root).clone(),
    };
    let mut operations = Vec::new();
    for (path, item) in entries(get(&root, "paths")) {
        let item = r.look(node.with(item));
        for (method, op) in entries(&item.y) {
            if METHODS.contains(&method.as_str()) && operations.len() < OPERATIONS {
                let op = item.with(op);
                operations.push(operation(&mut r, &node, &path, &method, &item, &op));
            }
        }
    }
    let servers = servers(&root);
    let prefix = if has(&root, "swagger") {
        text(get(&root, "basePath"))
    } else {
        // The part of the first server after its host.
        servers.first().map_or_else(String::new, |s| {
            let after = s.split_once("://").map_or(s.as_str(), |(_, a)| a);
            match (s.contains("://"), after.find('/')) {
                (true, Some(n)) => after[n..].to_owned(),
                (true, None) => String::new(),
                (false, _) => after.to_owned(),
            }
        })
    };
    Ok(Description {
        title: text(get(get(&root, "info"), "title")),
        servers: servers.into_iter().filter(|s| s.contains("://")).collect(),
        prefix: prefix.trim_end_matches('/').to_owned(),
        operations,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const PETS: &str = r##"
openapi: 3.0.3
info: { title: Pets, version: "1" }
servers:
  - url: https://{env}.example.com/api/v1/
    variables: { env: { default: test } }
security: [{ jwt: [] }]
paths:
  /pets/{id}:
    parameters:
      - { name: id, in: path, required: true, schema: { type: integer, format: int64 } }
    get:
      tags: [pets]
      summary: One pet
      security: []
      parameters:
        - { name: view, in: query, required: true, schema: { type: string, enum: [short, long] } }
        - { name: since, in: query, schema: { type: string, format: date } }
        - { name: X-Trace, in: header, schema: { type: string } }
    put:
      operationId: savePet
      requestBody:
        content:
          application/xml: {}
          application/json:
            schema: { $ref: "#/components/schemas/Pet" }
  /photo:
    post:
      requestBody:
        content:
          multipart/form-data:
            schema:
              type: object
              properties:
                photo: { type: string, format: binary }
                about: { type: object, properties: { a: { type: boolean } } }
components:
  securitySchemes:
    jwt: { type: http, scheme: bearer }
  schemas:
    Named: { type: object, properties: { name: { type: string, example: Rex } } }
    Pet:
      allOf:
        - $ref: "#/components/schemas/Named"
        - type: object
          properties:
            id: { type: integer, readOnly: true }
            price: { type: number, default: 12.50 }
            born: { type: string, format: date }
            friends: { type: array, items: { $ref: "#/components/schemas/Pet" } }
            tags: { type: array, items: { type: string } }
"##;

    #[test]
    fn operations_become_requests() {
        let d = read(PETS, Path::new("pets.yaml")).unwrap();
        assert_eq!(d.title, "Pets");
        assert_eq!(d.servers, ["https://test.example.com/api/v1"]);
        assert_eq!(d.prefix, "/api/v1");
        let [one, save, photo] = d.operations.as_slice() else {
            panic!("{d:?}")
        };
        let q = &one.request;
        assert_eq!(
            (q.method.as_str(), q.url.as_str()),
            ("GET", "/pets/{id}?view=short")
        );
        assert_eq!(q.path["id"], "1");
        assert_eq!(q.off[0].value, "2026-01-31");
        assert!(!q.headers[0].on && q.auth.kind.is_empty());
        assert_eq!((one.tag.as_str(), q.name.as_str()), ("pets", "One pet"));
        let q = &save.request;
        assert_eq!(q.name, "savePet");
        assert_eq!(
            (q.auth.kind.as_str(), q.auth.secret.as_str()),
            ("bearer", "{{token}}")
        );
        assert_eq!(
            q.body.text,
            "{\n  \"name\": \"Rex\",\n  \"price\": 12.50,\n  \"born\": \"2026-01-31\",\n  \"friends\": [],\n  \"tags\": [\n    \"string\"\n  ]\n}"
        );
        let b = &photo.request.body;
        assert_eq!(b.kind, "files");
        assert!(b.fields[0].file && b.fields[1].kind == "application/json");
        assert_eq!(b.fields[1].value, r#"{"a": true}"#);
    }

    #[test]
    fn swagger_and_json_and_files_beside_it() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(
            t.path().join("types.json"),
            r#"{"Order": {"type": "object", "properties": {"z": {"type": "integer"}, "a": {"type": "string"}}}}"#,
        )
        .unwrap();
        let text = r#"{
	"swagger": "2.0", "host": "localhost:8080", "basePath": "/v2", "info": {"title": "T"},
	"securityDefinitions": {"k": {"type": "apiKey", "in": "header", "name": "X-Key"}},
	"paths": {"/o": {"post": {"security": [{"k": []}], "parameters": [
		{"in": "body", "name": "b", "schema": {"$ref": "types.json#/Order"}}]}}}}"#;
        let d = read(text, &t.path().join("api.json")).unwrap();
        assert_eq!(d.servers, ["http://localhost:8080/v2"]);
        assert_eq!(d.prefix, "/v2");
        let q = &d.operations[0].request;
        // In the order it is written.
        assert_eq!(q.body.text, "{\n  \"z\": 1,\n  \"a\": \"string\"\n}");
        assert_eq!(
            (q.auth.name.as_str(), q.auth.secret.as_str()),
            ("X-Key", "{{apiKey}}")
        );
        assert!(
            read("a: 1", Path::new("a.yaml"))
                .unwrap_err()
                .contains("no OpenAPI")
        );
        assert!(read("{", Path::new("a.json")).is_err());
    }
}

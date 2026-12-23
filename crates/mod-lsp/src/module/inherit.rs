//! Inheritance of a file's types and methods: which of them are implemented or
//! overridden further down and which override something further up (the arrows
//! beside the line numbers), and where each arrow leads, by class name.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use core_lsp::uri_to_path;
use plugin_sdk::PluginError;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use super::across::class_of_jdt_uri;
use super::{Inner, REQUEST_TIMEOUT, Server, locations};
use crate::nav::kind_name;

/// Questions a file may put to the server at the same time, so that completion
/// and checks never wait behind them.
const AT_ONCE: usize = 4;
/// Files opened to name the classes of an answer; further ones go by file name.
const NAMED_FILES: usize = 200;
/// Targets listed when the caller names no limit.
const LIMIT: usize = 500;

#[derive(Debug, Deserialize)]
pub(super) struct FileParams {
    pub(super) path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Direction {
    /// What implements, extends or overrides it.
    Down,
    /// What it overrides or implements.
    Up,
}

#[derive(Debug, Deserialize)]
pub(super) struct RelativesParams {
    path: PathBuf,
    line: u32,
    character: u32,
    direction: Direction,
    limit: Option<usize>,
}

/// A type or method of a file, as `textDocument/documentSymbol` tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Symbol {
    /// The method's name without its parameters, or the type's.
    name: String,
    kind: &'static str,
    /// The types around it, outermost first (for a type, itself last).
    types: Vec<String>,
    /// Where its name is written.
    line: u64,
    character: u64,
    /// The lines of its whole text.
    first: u64,
    last: u64,
}

impl Symbol {
    fn is_type(&self) -> bool {
        self.kind != "method"
    }

    /// `new Greeter() { … }`: the server names it after what it extends.
    fn is_anonymous(&self) -> bool {
        self.is_type() && self.name.starts_with("new ")
    }

    /// The class as people say it: `Order.Line`, `Anonymous class in Orders`.
    fn class(&self) -> String {
        match self.types.split_last() {
            Some((last, outer)) if last.starts_with("new ") => {
                format!("Anonymous class in {}", outer.join("."))
            }
            _ => self.types.join("."),
        }
    }
}

fn is_type(kind: &str) -> bool {
    matches!(kind, "class" | "interface" | "enum" | "struct")
}

/// Every type and method of a `documentSymbol` answer, in the file's order.
/// Constructors and fields are left out: nothing overrides them.
fn symbols(v: &Value) -> Vec<Symbol> {
    fn walk(list: &Value, types: &[String], out: &mut Vec<Symbol>) {
        for s in list.as_array().into_iter().flatten() {
            let kind = kind_name(s.get("kind").and_then(Value::as_u64));
            let name = s.get("name").and_then(Value::as_str).unwrap_or_default();
            let bare = name.split(['(', '<']).next().unwrap_or(name).trim();
            let num = |p: &str| s.pointer(p).and_then(Value::as_u64);
            let mut inner = types.to_vec();
            if is_type(kind) {
                inner.push(bare.to_owned());
            }
            if (is_type(kind) || kind == "method")
                && let (Some(line), Some(character), Some(first), Some(last)) = (
                    num("/selectionRange/start/line"),
                    num("/selectionRange/start/character"),
                    num("/range/start/line"),
                    num("/range/end/line"),
                )
            {
                out.push(Symbol {
                    name: bare.to_owned(),
                    kind,
                    types: inner.clone(),
                    line,
                    character,
                    first,
                    last,
                });
            }
            if let Some(children) = s.get("children") {
                walk(children, &inner, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(v, &[], &mut out);
    out
}

/// The innermost type or method whose text holds `line`.
fn around(symbols: &[Symbol], line: u64) -> Option<&Symbol> {
    symbols
        .iter()
        .filter(|s| s.first <= line && line <= s.last)
        .min_by_key(|s| s.last - s.first)
}

/// Where a location starts: its file and line.
fn start_of(l: &Value) -> Option<(&str, u64)> {
    Some((
        l.get("uri")?.as_str()?,
        l.pointer("/range/start/line")?.as_u64()?,
    ))
}

/// The answer without the declaration that was asked about, each place once.
fn others(found: Vec<Value>, uri: &str, symbol: &Symbol) -> Vec<Value> {
    let mut seen = HashSet::new();
    found
        .into_iter()
        .filter(|l| {
            let Some((at, line)) = start_of(l) else {
                return false;
            };
            // Within its own text only a local or anonymous class counts.
            let own = same_uri(at, uri) && line >= symbol.first && line <= symbol.line;
            !own && seen.insert((
                at.to_owned(),
                line,
                l.pointer("/range/start/character").cloned(),
            ))
        })
        .collect()
}

/// Whether two URIs name one file (servers escape and resolve links their own way).
fn same_uri(a: &str, b: &str) -> bool {
    a == b
        || matches!((uri_to_path(a), uri_to_path(b)), (Some(x), Some(y))
            if x == y || x.canonicalize().ok().is_some_and(|x| y.canonicalize().ok() == Some(x)))
}

/// The package a file's path tells, after the source folder Maven and Gradle use.
fn package_of_path(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let (_, rest) = ["/java/", "/kotlin/", "/groovy/"]
        .iter()
        .filter_map(|d| path.rsplit_once(d))
        .min_by_key(|(_, rest)| rest.len())?;
    let (dirs, _) = rest.rsplit_once('/')?;
    Some(dirs.replace('/', "."))
}

/// What a class extends and implements, as locations. What every class, enum
/// or record extends says nothing and is left out.
fn supertypes(items: &Value) -> Vec<Value> {
    items
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let name = i.get("name")?.as_str()?;
            let bare = name.split('<').next().unwrap_or(name);
            let package = i.get("detail").and_then(Value::as_str).unwrap_or_default();
            if package == "java.lang" && matches!(bare, "Object" | "Enum" | "Record") {
                return None;
            }
            let uri = i.get("uri")?.as_str()?;
            Some(json!({
                "uri": uri,
                "path": uri_to_path(uri),
                "range": i.get("selectionRange").or_else(|| i.get("range"))?,
                "displayName": if package.is_empty() { bare.to_owned() } else { format!("{package}.{bare}") },
            }))
        })
        .collect()
}

/// The types right above a type.
async fn above(server: &Server, uri: &str, s: &Symbol) -> Vec<Value> {
    let ask = |method: &'static str, params: Value| async move {
        server
            .client
            .request(method, params, REQUEST_TIMEOUT)
            .await
            .unwrap_or(Value::Null)
    };
    let at = json!({
        "textDocument": { "uri": uri },
        "position": { "line": s.line, "character": s.character },
    });
    let item = ask("textDocument/prepareTypeHierarchy", at).await;
    match item.get(0) {
        Some(item) => {
            let r = ask("typeHierarchy/supertypes", json!({ "item": item })).await;
            supertypes(&r)
        }
        None => Vec::new(),
    }
}

/// One question about a position, on the server's own connection.
async fn ask(server: &Server, uri: &str, s: &Symbol, dir: Direction) -> Vec<Value> {
    if dir == Direction::Up && s.is_type() {
        return above(server, uri, s).await;
    }
    let position = json!({ "line": s.line, "character": s.character });
    let document = json!({ "uri": uri });
    let (method, params) = match dir {
        Direction::Down => (
            "textDocument/implementation",
            json!({ "textDocument": document, "position": position }),
        ),
        Direction::Up => (
            "java/findLinks",
            json!({
                "type": "superImplementation",
                "position": { "textDocument": document, "position": position },
            }),
        ),
    };
    let r = server
        .client
        .request(method, params, REQUEST_TIMEOUT)
        .await
        .unwrap_or(Value::Null);
    let mut found = server.in_sources(others(locations(&r), uri, s), Some(&s.name));
    // `findLinks` names what it found; keep the name with its place.
    if dir == Direction::Up {
        let names: HashMap<String, Value> = r
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|l| {
                Some((
                    l.get("uri")?.as_str()?.to_owned(),
                    l.get("displayName")?.clone(),
                ))
            })
            .collect();
        for l in &mut found {
            let name = l
                .get("uri")
                .and_then(Value::as_str)
                .and_then(|u| names.get(u))
                .cloned();
            if let Some(name) = name {
                l["displayName"] = name;
            }
        }
    }
    found
}

/// Asks about many symbols, a few at a time; answers by index.
async fn ask_all(
    server: &Arc<Server>,
    uri: &str,
    what: Vec<(usize, Symbol, Direction)>,
) -> HashMap<(usize, bool), Vec<Value>> {
    let gate = Arc::new(Semaphore::new(AT_ONCE));
    let mut running = JoinSet::new();
    for (i, s, dir) in what {
        let (server, uri, gate) = (Arc::clone(server), uri.to_owned(), Arc::clone(&gate));
        running.spawn(async move {
            let _turn = gate.acquire().await;
            (
                (i, dir == Direction::Down),
                ask(&server, &uri, &s, dir).await,
            )
        });
    }
    let mut out = HashMap::new();
    while let Some(done) = running.join_next().await {
        if let Ok((key, found)) = done {
            out.insert(key, found);
        }
    }
    out
}

impl Inner {
    async fn symbols_of(&self, server: &Server, uri: &str) -> Result<Vec<Symbol>, PluginError> {
        let r = self
            .request(
                server,
                "textDocument/documentSymbol",
                json!({ "textDocument": { "uri": uri } }),
            )
            .await?;
        Ok(symbols(&r))
    }

    /// The arrows of a file: each type and method that has something below it
    /// (`down`, how many) or above it (`up`, the types that declare it).
    pub(super) async fn inheritance(&self, q: FileParams) -> Result<Value, PluginError> {
        let (server, uri) = self.ensure_open(&q.path).await?;
        server.settled().await?;
        let all = self.symbols_of(&server, &uri).await?;
        // Types first: only the methods of a type with something below it can
        // be implemented or overridden, and most types have nothing below.
        let types = all
            .iter()
            .enumerate()
            .filter(|(_, s)| s.is_type() && !s.is_anonymous())
            .flat_map(|(i, s)| [Direction::Down, Direction::Up].map(|dir| (i, s.clone(), dir)))
            .collect();
        let mut found = ask_all(&server, &uri, types).await;
        let extended: HashSet<Vec<String>> = found
            .iter()
            .filter(|((_, down), f)| *down && !f.is_empty())
            .filter_map(|((i, _), _)| all.get(*i).map(|s| s.types.clone()))
            .collect();
        let mut methods = Vec::new();
        for (i, s) in all.iter().enumerate().filter(|(_, s)| !s.is_type()) {
            methods.push((i, s.clone(), Direction::Up));
            if extended.contains(&s.types) {
                methods.push((i, s.clone(), Direction::Down));
            }
        }
        found.extend(ask_all(&server, &uri, methods).await);
        server.touch();
        let marks: Vec<Value> = all
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let of = |down: bool| found.get(&(i, down)).map_or(&[][..], Vec::as_slice);
                let (down, up) = (of(true), of(false));
                if down.is_empty() && up.is_empty() {
                    return None;
                }
                let above: Vec<Value> = up
                    .iter()
                    .map(|l| l.get("displayName").cloned().unwrap_or(Value::Null))
                    .collect();
                Some(json!({
                    "name": s.name,
                    "kind": s.kind,
                    "line": s.line,
                    "character": s.character,
                    "down": down.len(),
                    "up": above,
                }))
            })
            .collect();
        Ok(json!({ "marks": marks }))
    }

    /// Where an arrow leads: each target with its class and package.
    pub(super) async fn relatives(&self, q: RelativesParams) -> Result<Value, PluginError> {
        let (server, uri) = self.ensure_open(&q.path).await?;
        server.settled().await?;
        let own = self.symbols_of(&server, &uri).await?;
        let (line, character) = (u64::from(q.line), u64::from(q.character));
        // On a declaration's own name that declaration is not an answer; on a
        // use of it elsewhere every place counts.
        let here = own
            .iter()
            .find(|s| {
                let end = s.character + s.name.encode_utf16().count() as u64;
                s.line == line && s.character <= character && character <= end
            })
            .cloned()
            .unwrap_or(Symbol {
                name: String::new(),
                kind: "method",
                types: Vec::new(),
                line,
                character,
                first: line + 1,
                last: line,
            });
        let mut found = ask(&server, &uri, &here, q.direction).await;
        let total = found.len();
        found.truncate(q.limit.unwrap_or(LIMIT));
        let named = self.names(&server, &found).await;
        server.touch();
        let mut items: Vec<Value> = found
            .iter()
            .filter_map(|l| {
                let (at, line) = start_of(l)?;
                Some(target(l, at, named.get(at).and_then(|s| around(s, line))))
            })
            .collect();
        items.sort_by_key(|i| {
            let text = |k: &str| {
                i.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_lowercase()
            };
            (text("name"), text("package"))
        });
        Ok(json!({ "name": here.name, "items": items, "total": total }))
    }

    /// The symbols of every file among the targets.
    async fn names(&self, server: &Arc<Server>, found: &[Value]) -> HashMap<String, Vec<Symbol>> {
        let files: HashSet<String> = found
            .iter()
            .filter_map(|l| start_of(l).map(|(u, _)| u.to_owned()))
            .take(NAMED_FILES)
            .collect();
        let gate = Arc::new(Semaphore::new(AT_ONCE));
        let mut running = JoinSet::new();
        for uri in files {
            let (server, gate) = (Arc::clone(server), Arc::clone(&gate));
            running.spawn(async move {
                let _turn = gate.acquire().await;
                let r = server
                    .client
                    .request(
                        "textDocument/documentSymbol",
                        json!({ "textDocument": { "uri": uri } }),
                        REQUEST_TIMEOUT,
                    )
                    .await
                    .unwrap_or(Value::Null);
                (uri, symbols(&r))
            });
        }
        let mut out = HashMap::new();
        while let Some(done) = running.join_next().await {
            if let Ok((uri, list)) = done {
                out.insert(uri, list);
            }
        }
        out
    }
}

/// A target as the list shows it. Without its symbol (a class file with no
/// source) the file's own name says the class.
fn target(l: &Value, uri: &str, at: Option<&Symbol>) -> Value {
    let library = class_of_jdt_uri(uri);
    let path = uri_to_path(uri);
    let file = library
        .as_deref()
        .and_then(|c| c.rsplit('.').next())
        .map(str::to_owned)
        .or_else(|| {
            path.as_deref()?
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    let name = at.map_or(file, Symbol::class);
    let package = match &library {
        Some(c) => c.rsplit_once('.').map(|(p, _)| p.to_owned()),
        None => path
            .as_deref()
            .and_then(|p| package_of_path(&p.to_string_lossy())),
    };
    json!({
        "name": name,
        "kind": at.map(|s| s.kind),
        "package": package,
        "library": library.is_some(),
        "uri": uri,
        "path": path,
        "range": l.get("range"),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn sym(name: &str, kind: u64, lines: (u64, u64, u64), children: Value) -> Value {
        json!({
            "name": name, "kind": kind, "children": children,
            "range": { "start": { "line": lines.0, "character": 0 }, "end": { "line": lines.2, "character": 1 } },
            "selectionRange": { "start": { "line": lines.1, "character": 7 }, "end": { "line": lines.1, "character": 9 } },
        })
    }

    #[test]
    fn symbols_know_the_types_around_them() {
        let doc = json!([sym(
            "Repo<T>",
            11,
            (0, 1, 20),
            json!([
                sym("save(T, List<String>)", 6, (2, 3, 4), json!([])),
                sym("Repo()", 9, (5, 5, 5), json!([])),
                sym(
                    "Row",
                    5,
                    (6, 6, 9),
                    json!([sym("id()", 6, (7, 7, 8), json!([]))])
                ),
            ]),
        )]);
        let s = symbols(&doc);
        let names: Vec<_> = s
            .iter()
            .map(|s| (s.name.as_str(), s.types.join(".")))
            .collect();
        assert_eq!(
            names,
            [
                ("Repo", "Repo".to_owned()),
                ("save", "Repo".to_owned()),
                ("Row", "Repo.Row".to_owned()),
                ("id", "Repo.Row".to_owned()),
            ]
        );
        assert_eq!(around(&s, 7).unwrap().name, "id");
        assert_eq!(around(&s, 9).unwrap().name, "Row");
        assert_eq!(around(&s, 30), None);
    }

    #[test]
    fn the_declaration_itself_and_repeats_are_left_out() {
        let s = symbols(&json!([sym("run()", 6, (2, 3, 9), json!([]))])).remove(0);
        let at = |file: &str, line: u64| json!({ "uri": format!("file:///p/{file}"), "range": { "start": { "line": line, "character": 7 } } });
        let left = others(
            vec![
                at("A.java", 3),
                at("A.java", 6),
                at("B.java", 3),
                at("B.java", 3),
            ],
            "file:///p/A.java",
            &s,
        );
        assert_eq!(left, [at("A.java", 6), at("B.java", 3)]);
    }

    #[test]
    fn supertypes_that_say_something() {
        let item = |name: &str, package: &str| json!({ "name": name, "detail": package, "uri": "file:///p/A.java", "selectionRange": { "start": { "line": 1 } } });
        let s = supertypes(&json!([
            item("Object", "java.lang"),
            item("Record", "java.lang"),
            item("Repo<T>", "a.b"),
            item("Bare", ""),
        ]));
        let names: Vec<_> = s
            .iter()
            .map(|x| x["displayName"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["a.b.Repo", "Bare"]);
    }

    #[test]
    fn packages_from_paths() {
        assert_eq!(
            package_of_path("/w/lib/src/main/java/com/acme/pay/A.java").as_deref(),
            Some("com.acme.pay")
        );
        assert_eq!(
            package_of_path("/w/java/src/main/java/a/A.java").as_deref(),
            Some("a")
        );
        assert_eq!(package_of_path("/w/A.java"), None);
    }
}

//! Sample JSON of a type: its fields and those of what it is made of,
//! found through the index in every repository of the workspace.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use plugin_sdk::{ModuleContext, PluginError};
use serde_json::{Value, json};

use crate::fail;
use crate::json::Json;
use crate::shape::{Field, Kind, Lang, Naming, Type, TypeRef, types};

/// Values in one sample: entities that point at each other everywhere are cut here.
const MOST: usize = 3000;
const DEEPEST: usize = 12;

/// A file with its types.
#[derive(Debug)]
struct File {
    root: PathBuf,
    path: String,
    text: String,
    types: Vec<Type>,
}

/// What a type parameter stands for: a type written in some file.
type Env = Arc<HashMap<String, Bound>>;
#[derive(Debug, Clone)]
struct Bound {
    ty: TypeRef,
    file: Arc<File>,
    env: Env,
}

type Later<'a, T> = Pin<Box<dyn Future<Output = Result<T, PluginError>> + Send + 'a>>;

/// Makes one sample.
#[derive(Debug)]
pub struct Sampler<'a> {
    ctx: &'a ModuleContext,
    files: BTreeMap<(PathBuf, String), Option<Arc<File>>>,
    /// Types being written, to stop at one inside itself.
    inside: Vec<(PathBuf, String, usize)>,
    made: usize,
    /// Names no repository declares.
    pub missing: Vec<String>,
    /// Whether it was cut short.
    pub cut: bool,
}

/// A place in a file, as clients count: from 0, columns in UTF-16.
fn place(text: &str, at: usize) -> (usize, usize) {
    let before = &text[..at];
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    (
        before.matches('\n').count(),
        before[start..].encode_utf16().count(),
    )
}

fn byte(text: &str, line: usize, col: usize) -> Option<usize> {
    let mut from = 0;
    for _ in 0..line {
        from += text.get(from..)?.find('\n')? + 1;
    }
    let mut left = col;
    for (i, c) in text.get(from..)?.char_indices() {
        if left == 0 || c == '\n' {
            return Some(from + i);
        }
        left = left.saturating_sub(c.len_utf16());
    }
    Some(text.len())
}

/// Core types: never looked up.
fn plain(name: &str) -> Option<Json> {
    Some(match name {
        "String" | "CharSequence" => Json::str("string"),
        "int" | "Integer" | "long" | "Long" | "short" | "Short" | "byte" | "Byte" | "Int"
        | "BigInteger" | "Number" | "UInt" | "ULong" | "AtomicInteger" | "AtomicLong" => {
            Json::Int(0)
        }
        "double" | "Double" | "float" | "Float" | "BigDecimal" => Json::Real(0.0),
        "boolean" | "Boolean" | "AtomicBoolean" => Json::Bool(false),
        "char" | "Character" | "Char" => Json::str("a"),
        "Object" | "Any" => Json::Obj(Vec::new()),
        "Void" | "Unit" | "Nothing" => Json::Null,
        _ => return None,
    })
}

/// Library types, unless the project has a type of that name.
fn library(name: &str) -> Option<Json> {
    Some(Json::str(match name {
        "Instant" | "Date" | "Timestamp" | "Calendar" => "2026-01-31T10:15:30Z",
        "OffsetDateTime" | "ZonedDateTime" => "2026-01-31T10:15:30+00:00",
        "LocalDateTime" => "2026-01-31T10:15:30",
        "LocalDate" => "2026-01-31",
        "LocalTime" => "10:15:30",
        "OffsetTime" => "10:15:30+00:00",
        "YearMonth" => "2026-01",
        "MonthDay" => "--01-31",
        "DayOfWeek" => "MONDAY",
        "Month" => "JANUARY",
        "Duration" => "PT1H",
        "Period" => "P1D",
        "UUID" => "3fa85f64-5717-4562-b3fc-2c963f66afa6",
        "URI" | "URL" => "https://example.com",
        "Locale" => "en",
        "Currency" => "EUR",
        "ZoneId" | "TimeZone" => "UTC",
        "ZoneOffset" => "+00:00",
        "Path" | "File" => "/path",
        "HttpStatus" => "OK",
        "Year" => return Some(Json::Int(2026)),
        "JsonNode" | "ObjectNode" | "JsonObject" | "JsonElement" | "JSONObject" => {
            return Some(Json::Obj(Vec::new()));
        }
        "ArrayNode" | "JsonArray" | "JSONArray" => return Some(Json::List(Vec::new())),
        _ => return None,
    }))
}

const LISTS: &[&str] = &[
    "List",
    "Set",
    "Collection",
    "Iterable",
    "ArrayList",
    "LinkedList",
    "HashSet",
    "LinkedHashSet",
    "TreeSet",
    "SortedSet",
    "NavigableSet",
    "Queue",
    "Deque",
    "ArrayDeque",
    "Vector",
    "Stream",
    "Sequence",
    "Iterator",
    "Array",
    "MutableList",
    "MutableSet",
    "MutableCollection",
    "ImmutableList",
    "ImmutableSet",
    "PersistentList",
    "PersistentSet",
    "Flux",
    "Flow",
    "CopyOnWriteArrayList",
    "EnumSet",
];
const MAPS: &[&str] = &[
    "Map",
    "HashMap",
    "LinkedHashMap",
    "TreeMap",
    "SortedMap",
    "NavigableMap",
    "ConcurrentMap",
    "ConcurrentHashMap",
    "MutableMap",
    "ImmutableMap",
    "PersistentMap",
    "EnumMap",
    "Hashtable",
];
/// Wrappers written as what is in them.
const WRAPPERS: &[&str] = &[
    "Optional",
    "AtomicReference",
    "Mono",
    "CompletableFuture",
    "Lazy",
    "JsonNullable",
    "ResponseEntity",
    "HttpEntity",
    "RequestEntity",
];
const NUMBER_ARRAYS: &[(&str, Json)] = &[
    ("IntArray", Json::Int(0)),
    ("LongArray", Json::Int(0)),
    ("ShortArray", Json::Int(0)),
    ("DoubleArray", Json::Real(0.0)),
    ("FloatArray", Json::Real(0.0)),
    ("BooleanArray", Json::Bool(false)),
];

impl<'a> Sampler<'a> {
    /// A new sampler.
    #[must_use]
    pub fn new(ctx: &'a ModuleContext) -> Self {
        Self {
            ctx,
            files: BTreeMap::new(),
            inside: Vec::new(),
            made: 0,
            missing: Vec::new(),
            cut: false,
        }
    }

    /// The type at a place (the one named there, else the one around it;
    /// without a place the file's first), and its sample.
    ///
    /// # Errors
    /// No such type, or one with nothing to write.
    pub async fn sample(
        &mut self,
        root: PathBuf,
        path: String,
        text: Option<String>,
        at: Option<(usize, usize)>,
    ) -> Result<(String, Json), PluginError> {
        let Some(lang) = Lang::of(&path) else {
            return Err(fail("only Java and Kotlin types have a JSON form"));
        };
        let file = match text {
            Some(text) => {
                let types = types(&text, lang).unwrap_or_default();
                let f = Arc::new(File {
                    root: root.clone(),
                    path: path.clone(),
                    text,
                    types,
                });
                self.files.insert((root, path), Some(Arc::clone(&f)));
                f
            }
            None => self
                .file(root, path)
                .await
                .ok_or_else(|| fail("the file cannot be read"))?,
        };
        let env = Env::default();
        let pos = at.and_then(|(l, c)| byte(&file.text, l, c));
        if let Some(pos) = pos
            && let Some(named) = named_at(&file.text, pos)
            && let Some((f, i)) = self.find(&file, named).await?
        {
            return self.whole(&f, i, &env).await;
        }
        let i = file
            .types
            .iter()
            .enumerate()
            .filter(|(_, t)| pos.is_some_and(|p| t.span.0 <= p && p <= t.span.1))
            .map(|(i, _)| i)
            .next_back()
            // A file's main type has its name.
            .or_else(|| {
                let stem = file.path.rsplit('/').next()?.split('.').next()?;
                file.types.iter().position(|t| t.name == stem)
            })
            .or((!file.types.is_empty()).then_some(0))
            .ok_or_else(|| fail("there is no class here"))?;
        self.whole(&file, i, &env).await
    }

    async fn whole(
        &mut self,
        f: &Arc<File>,
        i: usize,
        env: &Env,
    ) -> Result<(String, Json), PluginError> {
        let name = f.types[i].name.clone();
        let v = self.object(f, i, env, 0).await?;
        if matches!(&v, Json::Obj(o) if o.is_empty()) || v == Json::Null {
            return Err(fail(format!("{name} has no fields to write")));
        }
        Ok((name, v))
    }

    async fn file(&mut self, root: PathBuf, path: String) -> Option<Arc<File>> {
        let key = (root, path);
        if let Some(f) = self.files.get(&key) {
            return f.clone();
        }
        let lang = Lang::of(&key.1)?;
        let full = key.1.split('/').fold(key.0.clone(), |a, s| a.join(s));
        let f = match tokio::fs::read_to_string(&full).await {
            Ok(text) => {
                let types = types(&text, lang).unwrap_or_default();
                Some(Arc::new(File {
                    root: key.0.clone(),
                    path: key.1.clone(),
                    text,
                    types,
                }))
            }
            Err(_) => None,
        };
        self.files.insert(key, f.clone());
        f
    }

    /// The declaration of the name at a byte of a file.
    async fn find(
        &mut self,
        file: &Arc<File>,
        at: usize,
    ) -> Result<Option<(Arc<File>, usize)>, PluginError> {
        let (line, col) = place(&file.text, at);
        let r = self
            .ctx
            .invoke(
                "nav.resolve",
                json!({ "root": file.root, "path": file.path, "line": line, "col": col, "text": file.text }),
            )
            .await?;
        // A guess by name alone could be anything.
        if r["status"] == "approximate" {
            return Ok(None);
        }
        for l in r["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t["locations"].get(0))
        {
            let (Some(root), Some(path)) = (l["root"].as_str(), l["path"].as_str()) else {
                continue;
            };
            let n = |k: &str| l[k].as_u64().and_then(|v| usize::try_from(v).ok());
            let Some(f) = self.file(PathBuf::from(root), path.to_owned()).await else {
                continue;
            };
            let Some(at) = n("line")
                .zip(n("col"))
                .and_then(|(l, c)| byte(&f.text, l, c))
            else {
                continue;
            };
            let name = r["name"].as_str().unwrap_or_default();
            let i = f
                .types
                .iter()
                .rposition(|t| t.span.0 <= at && at < t.span.1 && t.name == name);
            if let Some(i) = i {
                return Ok(Some((f, i)));
            }
        }
        Ok(None)
    }

    fn value<'s>(
        &'s mut self,
        ty: &'s TypeRef,
        file: &'s Arc<File>,
        env: &'s Env,
        depth: usize,
    ) -> Later<'s, Json> {
        Box::pin(async move {
            self.made += 1;
            if self.made > MOST || depth > DEEPEST {
                self.cut = true;
                return Ok(Json::Null);
            }
            if ty.array > 0 {
                // Bytes are written as text.
                if ty.array == 1 && matches!(ty.name.as_str(), "byte" | "Byte") {
                    return Ok(Json::str(""));
                }
                let one = TypeRef {
                    array: ty.array - 1,
                    ..ty.clone()
                };
                return self.list(Some(&one), file, env, depth).await;
            }
            let name = ty.name.as_str();
            if ty.args.is_empty()
                && let Some(b) = env.get(name).cloned()
            {
                return self.value(&b.ty, &b.file, &b.env, depth + 1).await;
            }
            if let Some(v) = plain(name) {
                return Ok(v);
            }
            if name == "ByteArray" {
                return Ok(Json::str(""));
            }
            if let Some((_, v)) = NUMBER_ARRAYS.iter().find(|(n, _)| *n == name) {
                return Ok(Json::List(vec![v.clone()]));
            }
            if let Some(at) = ty.at
                && let Some((f, i)) = self.find(file, at).await?
            {
                let bound = bind(&f.types[i], ty, file, env);
                return self.object(&f, i, &bound, depth + 1).await;
            }
            if LISTS.contains(&name) {
                return self.list(ty.args.first(), file, env, depth).await;
            }
            if MAPS.contains(&name) {
                let key = match ty.args.first() {
                    Some(k) if k.name != "String" => {
                        match self.value(k, file, env, depth + 1).await? {
                            Json::Str(s) => s,
                            Json::Int(n) => n.to_string(),
                            _ => "key".into(),
                        }
                    }
                    _ => "key".into(),
                };
                let v = match ty.args.get(1) {
                    Some(v) => self.value(v, file, env, depth + 1).await?,
                    None => Json::Null,
                };
                return Ok(Json::Obj(vec![(key, v)]));
            }
            if WRAPPERS.contains(&name)
                && let Some(inner) = ty.args.first()
            {
                return self.value(inner, file, env, depth + 1).await;
            }
            if let Some(v) = library(name) {
                return Ok(v);
            }
            if !self.missing.iter().any(|m| m == name) {
                self.missing.push(name.to_owned());
            }
            Ok(Json::Null)
        })
    }

    async fn list(
        &mut self,
        of: Option<&TypeRef>,
        file: &Arc<File>,
        env: &Env,
        depth: usize,
    ) -> Result<Json, PluginError> {
        let one = match of {
            Some(t) => self.value(t, file, env, depth + 1).await?,
            None => Json::Null,
        };
        // Nothing to show of what is already around it.
        Ok(Json::List(if one == Json::Null {
            Vec::new()
        } else {
            vec![one]
        }))
    }

    fn object<'s>(
        &'s mut self,
        file: &'s Arc<File>,
        i: usize,
        env: &'s Env,
        depth: usize,
    ) -> Later<'s, Json> {
        Box::pin(async move {
            let t = &file.types[i];
            if t.kind == Kind::Enum {
                return Ok(t.constants.first().map_or(Json::Null, |c| Json::str(c)));
            }
            let me = (file.root.clone(), file.path.clone(), t.span.0);
            if self.inside.contains(&me) {
                return Ok(Json::Null);
            }
            self.inside.push(me);
            let r = self.fields(file, t, env, depth, None).await;
            self.inside.pop();
            let mut out = r?;
            out.retain(|(k, _)| !t.ignored.contains(k));
            Ok(Json::Obj(out))
        })
    }

    /// Inherited fields first, as they are written.
    fn fields<'s>(
        &'s mut self,
        file: &'s Arc<File>,
        t: &'s Type,
        env: &'s Env,
        depth: usize,
        naming: Option<Naming>,
    ) -> Later<'s, Vec<(String, Json)>> {
        Box::pin(async move {
            let mut out: Vec<(String, Json)> = Vec::new();
            // The class that is written names the keys, also inherited ones.
            let naming = naming.or(t.naming);
            if depth <= DEEPEST {
                for s in &t.supers {
                    let Some(at) = s.at else { continue };
                    let Some((f, i)) = self.find(file, at).await? else {
                        continue;
                    };
                    let up = &f.types[i];
                    // An interface's getters are the class's own fields.
                    if up.kind != t.kind || up.span == t.span && f.path == file.path {
                        continue;
                    }
                    let bound = bind(up, s, file, env);
                    out.extend(self.fields(&f, up, &bound, depth + 1, naming).await?);
                }
            }
            for f in &t.fields {
                let v = self.field(f, file, env, depth).await?;
                if f.unwrapped
                    && let Json::Obj(inner) = v
                {
                    out.extend(inner);
                    continue;
                }
                let key = f
                    .json
                    .clone()
                    .unwrap_or_else(|| naming.map_or_else(|| f.name.clone(), |n| n.key(&f.name)));
                out.retain(|(k, _)| *k != key);
                out.push((key, v));
            }
            Ok(out)
        })
    }

    async fn field(
        &mut self,
        f: &Field,
        file: &Arc<File>,
        env: &Env,
        depth: usize,
    ) -> Result<Json, PluginError> {
        match (&f.value, &f.ty) {
            (Some(v), _) => Ok(v.clone()),
            (None, Some(t)) => self.value(t, file, env, depth + 1).await,
            (None, None) => Ok(Json::Null),
        }
    }
}

/// The type's parameters as given where it is used.
fn bind(t: &Type, used: &TypeRef, file: &Arc<File>, env: &Env) -> Env {
    Arc::new(
        t.params
            .iter()
            .cloned()
            .zip(used.args.iter().map(|a| Bound {
                ty: a.clone(),
                file: Arc::clone(file),
                env: Arc::clone(env),
            }))
            .collect(),
    )
}

/// Where the capitalised word at a place starts: a type's name, most likely.
fn named_at(text: &str, pos: usize) -> Option<usize> {
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let start = text[..pos]
        .char_indices()
        .rev()
        .take_while(|(_, c)| word(*c))
        .last()
        .map_or(pos, |(i, _)| i);
    text[start..]
        .chars()
        .next()
        .filter(|c| c.is_uppercase())
        .map(|_| start)
}

/// The answer of `code.sample`.
pub(crate) async fn answer(
    ctx: &ModuleContext,
    root: PathBuf,
    path: String,
    text: Option<String>,
    at: Option<(usize, usize)>,
) -> Result<Value, PluginError> {
    let mut s = Sampler::new(ctx);
    let (name, v) = s.sample(root, path, text, at).await?;
    Ok(json!({ "name": name, "json": v.pretty(), "missing": s.missing, "cut": s.cut }))
}

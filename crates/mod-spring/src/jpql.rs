//! The queries of JPA as the SQL of a database: names of entities and
//! properties become tables and columns, a path through a relation a join.
//! What has no plain counterpart is refused with the reason; nothing is
//! guessed (ADR-0083).

use std::collections::BTreeMap;

use crate::entities::{Entity, Field, Join, Name};
use crate::model::{ClassId, Model};

type R<T> = Result<T, String>;

/// Words of a query that are never the name of a property.
const WORDS: &[&str] = &[
    "all",
    "and",
    "any",
    "as",
    "asc",
    "between",
    "both",
    "by",
    "case",
    "cross",
    "current_date",
    "current_time",
    "current_timestamp",
    "delete",
    "desc",
    "distinct",
    "else",
    "empty",
    "end",
    "escape",
    "except",
    "exists",
    "false",
    "fetch",
    "first",
    "from",
    "full",
    "group",
    "having",
    "ilike",
    "in",
    "inner",
    "intersect",
    "into",
    "is",
    "join",
    "last",
    "leading",
    "left",
    "like",
    "limit",
    "member",
    "new",
    "next",
    "not",
    "null",
    "nulls",
    "of",
    "offset",
    "on",
    "only",
    "or",
    "order",
    "outer",
    "right",
    "row",
    "rows",
    "select",
    "set",
    "some",
    "then",
    "trailing",
    "true",
    "union",
    "update",
    "when",
    "where",
    "with",
];
/// Names that a database does not take without quotes.
const RESERVED: &[&str] = &[
    "all",
    "and",
    "any",
    "as",
    "asc",
    "between",
    "by",
    "case",
    "check",
    "column",
    "constraint",
    "create",
    "cross",
    "current",
    "default",
    "delete",
    "desc",
    "distinct",
    "drop",
    "else",
    "end",
    "exists",
    "for",
    "foreign",
    "from",
    "full",
    "grant",
    "group",
    "having",
    "in",
    "index",
    "inner",
    "insert",
    "into",
    "is",
    "join",
    "key",
    "left",
    "like",
    "limit",
    "natural",
    "not",
    "null",
    "offset",
    "on",
    "or",
    "order",
    "outer",
    "primary",
    "references",
    "right",
    "row",
    "rows",
    "select",
    "set",
    "table",
    "then",
    "to",
    "union",
    "unique",
    "update",
    "user",
    "using",
    "values",
    "when",
    "where",
    "with",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum K {
    Word,
    Text,
    Number,
    Param,
    Sign,
}

#[derive(Debug, Clone)]
struct Token {
    k: K,
    text: String,
    /// White space before it.
    gap: String,
}

impl Token {
    fn is(&self, word: &str) -> bool {
        self.k == K::Word && self.text.eq_ignore_ascii_case(word)
    }
    fn sign(&self, s: &str) -> bool {
        self.k == K::Sign && self.text == s
    }
}

fn tokens(t: &str) -> R<Vec<Token>> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut gap = String::new();
    while let Some(c) = t.get(i..).and_then(|r| r.chars().next()) {
        let rest = t.get(i..).unwrap_or_default();
        if c.is_whitespace() {
            gap.push(c);
            i += c.len_utf8();
            continue;
        }
        let letters = |r: &str| {
            r.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
                .unwrap_or(r.len())
        };
        let (k, n) = if rest.starts_with("/*") {
            i += rest.find("*/").map_or(rest.len(), |n| n + 2);
            gap.push(' ');
            continue;
        } else if c == '\'' || c == '"' {
            let mut n = 1;
            loop {
                let Some(e) = rest.get(n..).and_then(|r| r.find(c)) else {
                    return Err("a text in the query has no end".to_owned());
                };
                n += e + 1;
                if !rest.get(n..).is_some_and(|r| r.starts_with(c)) {
                    break;
                }
                n += 1;
            }
            (K::Text, n)
        } else if c.is_alphabetic() || c == '_' {
            (K::Word, letters(rest))
        } else if c.is_ascii_digit() {
            let mut n = rest
                .find(|c: char| !c.is_ascii_digit() && c != '.')
                .unwrap_or(rest.len());
            // `10L` is Java's way to say how large it is.
            n += usize::from(
                rest.get(n..)
                    .is_some_and(|r| r.starts_with(['l', 'L', 'd', 'D', 'f', 'F']))
                    && letters(rest.get(n..).unwrap_or_default()) == 1,
            );
            (K::Number, n)
        } else if (c == ':' || c == '?')
            && rest
                .chars()
                .nth(1)
                .is_some_and(|n| n.is_alphanumeric() || n == '_')
        {
            (K::Param, 1 + letters(rest.get(1..).unwrap_or_default()))
        } else {
            let n = ["<>", "<=", ">=", "!=", "||", "::"]
                .iter()
                .find(|s| rest.starts_with(**s))
                .map_or(c.len_utf8(), |s| s.len());
            (K::Sign, n)
        };
        let mut text = rest.get(..n).unwrap_or_default().to_owned();
        if k == K::Text && c == '"' {
            text = format!(
                "'{}'",
                text.trim_matches('"')
                    .replace("\"\"", "\"")
                    .replace('\'', "''")
            );
        }
        if k == K::Number {
            text = text
                .trim_end_matches(['l', 'L', 'd', 'D', 'f', 'F'])
                .to_owned();
        }
        out.push(Token {
            k,
            text,
            gap: std::mem::take(&mut gap),
        });
        i += n;
    }
    Ok(out)
}

/// The place behind the bracket that closes the one at `at`.
fn closes(t: &[Token], at: usize) -> usize {
    let mut deep = 0_i32;
    for (i, x) in t.iter().enumerate().skip(at) {
        if x.sign("(") {
            deep += 1;
        } else if x.sign(")") {
            deep -= 1;
            if deep == 0 {
                return i + 1;
            }
        }
    }
    t.len()
}

/// Something a query is asked with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Used {
    /// The enum kept as number or name, of the column it is compared with.
    pub stored: &'static str,
    /// Its constants.
    pub constants: Vec<String>,
}

#[derive(Debug, Clone)]
enum What {
    Entity(Box<Entity>),
    /// The values of a collection: their column.
    Value(String),
}

#[derive(Debug, Clone)]
struct Alias {
    /// What the query calls it; empty for one that only a path needs.
    name: String,
    /// What the SQL calls it.
    sql: String,
    what: What,
    /// Which part of `from` it belongs to.
    root: usize,
    /// Tables of the classes above it that are joined already.
    parents: BTreeMap<usize, String>,
}

/// One `select` and what is around it.
#[derive(Debug, Default)]
struct Scope {
    all: Vec<Alias>,
    /// The parts of `from`, each with its joins.
    from: Vec<String>,
    /// By alias and path: the alias of a join that a path needed.
    paths: BTreeMap<(String, String), usize>,
    /// Conditions that Hibernate adds.
    only: Vec<String>,
    /// A change: no joins, and columns stand alone.
    change: bool,
    /// Names given in `select`.
    names: Vec<String>,
}

/// Turns one query into SQL.
#[derive(Debug)]
pub struct Translator<'a> {
    model: &'a Model,
    /// The file the query is in.
    source: usize,
    engine: &'a str,
    /// A path through a relation keeps rows that lead nowhere.
    pub keep_all: bool,
    scopes: Vec<Scope>,
    taken: Vec<String>,
    /// Parameters, by name, with the column they are compared with.
    pub used: Vec<(String, Used)>,
    last: Option<Used>,
    /// A query is in the query.
    nested: bool,
}

enum Found {
    Column(String),
    /// A whole entity: its alias in the scope.
    Whole(usize, usize),
    /// Several columns of an embedded class.
    Many(Vec<String>),
}

/// A name in the way a database takes it.
#[must_use]
pub fn named(n: &Name, engine: &str) -> String {
    let odd = !n.text.starts_with(|c: char| c.is_alphabetic() || c == '_')
        || n.text
            .contains(|c: char| !(c.is_alphanumeric() || c == '_'));
    let reserved = RESERVED.contains(&n.text.to_lowercase().as_str());
    if !n.exact && !odd && !reserved {
        return n.text.clone();
    }
    // Without quotes it would be folded; in quotes it has to be so already.
    let t = match engine {
        _ if n.exact => n.text.clone(),
        "oracle" | "h2" | "db2" | "hsqldb" => n.text.to_uppercase(),
        "postgresql" => n.text.to_lowercase(),
        _ => n.text.clone(),
    };
    match engine {
        "mysql" | "mariadb" => format!("`{}`", t.replace('`', "``")),
        "sqlserver" => format!("[{}]", t.replace(']', "]]")),
        _ => format!("\"{}\"", t.replace('"', "\"\"")),
    }
}

/// Only so many rows, as each database says it.
#[must_use]
pub fn limited(sql: &str, engine: &str, n: &str, from: Option<&str>) -> String {
    match engine {
        "oracle" | "db2" => {
            let o = from.map_or(String::new(), |o| format!("\noffset {o} rows"));
            format!("{sql}{o}\nfetch first {n} rows only")
        }
        "sqlserver" => {
            let order = if sql.to_lowercase().contains("order by") {
                ""
            } else {
                "\norder by (select null)"
            };
            format!(
                "{sql}{order}\noffset {} rows fetch next {n} rows only",
                from.unwrap_or("0")
            )
        }
        _ => format!(
            "{sql}\nlimit {n}{}",
            from.map_or(String::new(), |o| format!(" offset {o}"))
        ),
    }
}

impl<'a> Translator<'a> {
    /// For a query in a file of the model.
    #[must_use]
    pub fn new(model: &'a Model, source: usize, engine: &'a str) -> Self {
        Self {
            model,
            source,
            engine,
            keep_all: false,
            scopes: Vec::new(),
            taken: Vec::new(),
            used: Vec::new(),
            last: None,
            nested: false,
        }
    }

    fn name(&self, n: &Name) -> String {
        named(n, self.engine)
    }

    fn table(&self, e: &Entity, i: usize) -> String {
        let t = e.tables.get(i).map(|t| self.name(t)).unwrap_or_default();
        match &e.schema {
            Some(s) => format!("{}.{t}", self.name(s)),
            None => t,
        }
    }

    fn fresh(&mut self, like: &str) -> String {
        let base: String = like
            .chars()
            .next()
            .filter(char::is_ascii_alphabetic)
            .map_or_else(|| "t".to_owned(), |c| c.to_lowercase().collect());
        let mut n = 1;
        let mut name = base.clone();
        while self.taken.contains(&name) {
            n += 1;
            name = format!("{base}{n}");
        }
        self.taken.push(name.clone());
        name
    }

    fn own(&mut self, name: &str) -> String {
        let l = name.to_lowercase();
        let name = if RESERVED.contains(&l.as_str()) {
            format!("{name}_")
        } else {
            name.to_owned()
        };
        self.taken.push(name.clone());
        name
    }

    /// The SQL of a query.
    ///
    /// # Errors
    /// Why it has none.
    pub fn query(&mut self, text: &str) -> R<String> {
        let mut t = tokens(text)?;
        while t.last().is_some_and(|x| x.sign(";")) {
            t.pop();
        }
        // Aliases that are written are not given to others.
        for x in &t {
            if x.k == K::Word && x.text.len() <= 3 {
                self.taken.push(x.text.to_lowercase());
            }
        }
        self.nested = t.iter().skip(1).any(|x| x.is("select"));
        if t.first().is_some_and(|x| x.is("insert")) {
            return Err("an `insert` of entities is not translated".to_owned());
        }
        if t.first().is_some_and(|x| x.is("with")) {
            return Err("a query that begins with `with` is not translated".to_owned());
        }
        self.statement(&t).map(|s| s.trim().to_owned())
    }

    /// One statement, or the inside of brackets.
    fn statement(&mut self, t: &[Token]) -> R<String> {
        // `union` and the like stand between whole queries.
        let mut deep = 0_i32;
        for (i, x) in t.iter().enumerate() {
            if x.sign("(") {
                deep += 1;
            } else if x.sign(")") {
                deep -= 1;
            } else if deep == 0 && ["union", "intersect", "except"].iter().any(|w| x.is(w)) {
                let all = usize::from(t.get(i + 1).is_some_and(|n| n.is("all")));
                let (a, b) = t.split_at(i);
                let left = self.statement(a)?;
                let word: String = b
                    .iter()
                    .take(1 + all)
                    .map(|x| x.text.clone())
                    .collect::<Vec<_>>()
                    .join(" ");
                let right = self.statement(b.get(1 + all..).unwrap_or_default())?;
                return Ok(format!("{left}\n{word}\n{}", right.trim_start()));
            }
        }
        self.scopes.push(Scope::default());
        let r = self.one(t);
        self.scopes.pop();
        r
    }

    fn scope(&mut self) -> &mut Scope {
        if self.scopes.is_empty() {
            self.scopes.push(Scope::default());
        }
        let at = self.scopes.len() - 1;
        &mut self.scopes[at]
    }

    #[allow(clippy::too_many_lines)]
    fn one(&mut self, t: &[Token]) -> R<String> {
        let find = |from: usize, words: &[&str]| {
            let mut deep = 0_i32;
            for (i, x) in t.iter().enumerate().skip(from) {
                if x.sign("(") {
                    deep += 1;
                } else if x.sign(")") {
                    deep -= 1;
                } else if deep == 0 && words.iter().any(|w| x.is(w)) {
                    // `join fetch` is not the end of `from`.
                    let join = x.is("fetch") && i > 0 && t.get(i - 1).is_some_and(|b| b.is("join"));
                    // An entity may be called `Order`.
                    let name = (x.is("order") || x.is("group"))
                        && !t.get(i + 1).is_some_and(|n| n.is("by"));
                    if !join && !name {
                        return i;
                    }
                }
            }
            t.len()
        };
        let first = t.first().ok_or("there is no query")?;
        let (update, delete) = (first.is("update"), first.is("delete"));
        let list_at = if update {
            1
        } else {
            let f = find(0, &["from"]);
            if f == t.len() {
                if delete {
                    1
                } else {
                    return Err("the query has no `from`".to_owned());
                }
            } else {
                f + 1
            }
        };
        self.scope().change = update || delete;
        let ends = [
            "where", "group", "having", "order", "limit", "offset", "fetch", "set",
        ];
        let to = find(list_at, &ends);
        self.from(t.get(list_at..to).unwrap_or_default())?;
        self.names(t.get(..list_at.saturating_sub(1)).unwrap_or_default());

        let mut rest = String::new();
        let mut at = to;
        let mut condition: Option<String> = None;
        let mut rows: Option<String> = None;
        let mut skip: Option<String> = None;
        while let Some(word) = t.get(at) {
            let end = find(at + 1, &ends);
            let part = t.get(at + 1..end).unwrap_or_default();
            let gap = if word.gap.contains('\n') {
                word.gap.clone()
            } else {
                " ".to_owned()
            };
            if word.is("where") {
                condition = Some(self.expr(part, false)?.trim().to_owned());
            } else if word.is("limit") || word.is("offset") {
                let v = self.expr(
                    &part
                        .iter()
                        .filter(|x| !x.is("rows") && !x.is("row"))
                        .cloned()
                        .collect::<Vec<_>>(),
                    false,
                )?;
                let v = v.trim().to_owned();
                if word.is("limit") {
                    rows = Some(v);
                } else {
                    skip = Some(v);
                }
            } else if word.is("fetch") {
                rows = part
                    .iter()
                    .find(|x| matches!(x.k, K::Number | K::Param))
                    .map(|x| x.text.clone());
            } else if word.is("set") {
                let list = self.assign(part)?;
                rest.push_str(&format!("{gap}set {list}"));
            } else {
                rest.push_str(&gap);
                rest.push_str(&word.text);
                rest.push_str(&self.expr(part, false)?);
            }
            at = end;
        }
        let head = if update {
            "update".to_owned()
        } else if delete {
            "delete from".to_owned()
        } else {
            let list = t.get(..list_at.saturating_sub(1)).unwrap_or_default();
            let whole = if list.is_empty() {
                // `from Order` alone gives what it begins with.
                let s = self.scopes.len() - 1;
                format!("select {}", self.whole(s, 0)?)
            } else {
                self.expr(list, true)?.trim().to_owned()
            };
            let lead = t
                .get(list_at.saturating_sub(1))
                .map_or("", |f| f.gap.as_str());
            format!(
                "{whole}{}from",
                if lead.contains('\n') { lead } else { " " }
            )
        };
        let s = self.scope();
        let only = std::mem::take(&mut s.only);
        let from = s.from.join(", ");
        let all: Vec<String> = match (only.is_empty(), condition) {
            (true, c) => c.into_iter().collect(),
            (false, None) => only,
            (false, Some(c)) => only
                .into_iter()
                .chain(std::iter::once(format!("({c})")))
                .collect(),
        };
        let gap = t.iter().find(|x| x.is("where")).map_or(" ", |x| {
            if x.gap.contains('\n') {
                x.gap.as_str()
            } else {
                " "
            }
        });
        let test = if all.is_empty() {
            String::new()
        } else {
            format!("{gap}where {}", all.join(" and "))
        };
        // `set` comes before the condition, everything else after it.
        let sql = if update {
            format!("{head} {from}{rest}{test}")
        } else {
            format!("{head} {from}{test}{rest}")
        };
        Ok(match rows {
            Some(n) => limited(&sql, self.engine, &n, skip.as_deref()),
            None if skip.is_some() => {
                return Err("`offset` without `limit` is not translated".to_owned());
            }
            None => sql,
        })
    }

    /// Remembers what `select` calls its columns, for `order by`.
    fn names(&mut self, list: &[Token]) {
        let names: Vec<String> = list
            .windows(2)
            .filter_map(|w| match w {
                [a, n] if a.is("as") && n.k == K::Word => Some(n.text.clone()),
                _ => None,
            })
            .collect();
        self.scope().names = names;
    }

    /// The part between `from` and `where`.
    #[allow(clippy::too_many_lines)]
    fn from(&mut self, t: &[Token]) -> R<()> {
        let mut i = 0;
        let word = |i: usize| t.get(i).filter(|x| x.k == K::Word);
        let path = |mut i: usize| {
            let mut out = Vec::new();
            while let Some(w) = word(i) {
                out.push(w.text.clone());
                i += 1;
                if t.get(i).is_some_and(|x| x.sign(".")) {
                    i += 1;
                } else {
                    break;
                }
            }
            (out, i)
        };
        const JOINS: &[&str] = &["left", "right", "full", "inner", "cross", "join"];
        const STOP: &[&str] = &[
            "left", "right", "full", "inner", "cross", "join", "on", "with",
        ];
        let alias = |i: usize| {
            let i = i + usize::from(word(i).is_some_and(|x| x.is("as")));
            match word(i) {
                Some(w) if !STOP.iter().any(|s| w.is(s)) => (w.text.clone(), i + 1),
                _ => (String::new(), i),
            }
        };
        while i < t.len() {
            if t.get(i).is_some_and(|x| x.sign(",")) {
                i += 1;
                continue;
            }
            let start = i;
            let joined = word(i).is_some_and(|w| JOINS.iter().any(|j| w.is(j)));
            if !joined {
                if t.get(i).is_some_and(|x| x.sign("(")) {
                    return Err("a query in `from` is not translated".to_owned());
                }
                let (p, next) = path(i);
                let (name, next) = alias(next);
                i = next;
                let full = p.join(".");
                if full.is_empty() {
                    return Err(format!(
                        "`{}` in `from` is not understood",
                        t.get(start).map_or("", |x| &x.text)
                    ));
                }
                // `from Order o, o.items i`, and `in (o.items)` of old.
                if p.len() > 1 && self.alias(p.first().map_or("", String::as_str)).is_some() {
                    self.join(&p, &name, "join", None)?;
                    continue;
                }
                let id = self
                    .model
                    .entity_named(&full, self.source)
                    .ok_or_else(|| format!("there is no entity `{full}`"))?;
                self.root(id, &name)?;
                continue;
            }
            let mut kind = Vec::new();
            while let Some(w) = word(i) {
                i += 1;
                if w.is("join") {
                    break;
                }
                kind.push(w.text.to_lowercase());
            }
            kind.push("join".to_owned());
            let fetch = word(i).is_some_and(|w| w.is("fetch"));
            i += usize::from(fetch);
            let (p, next) = path(i);
            if p.is_empty() {
                return Err("a query in a `join` is not translated".to_owned());
            }
            let (name, next) = alias(next);
            i = next;
            let mut on = None;
            if word(i).is_some_and(|w| w.is("on") || w.is("with")) {
                let from = i + 1;
                let mut deep = 0_i32;
                i = from;
                while let Some(x) = t.get(i) {
                    if x.sign("(") {
                        deep += 1;
                    } else if x.sign(")") {
                        deep -= 1;
                    } else if deep == 0
                        && (x.sign(",") || x.k == K::Word && JOINS.iter().any(|j| x.is(j)))
                        && !t.get(i + 1).is_some_and(|n| n.sign("("))
                    {
                        break;
                    }
                    i += 1;
                }
                on = Some(t.get(from..i).unwrap_or_default());
            }
            self.join(&p, &name, &kind.join(" "), on)?;
        }
        Ok(())
    }

    fn entity(&self, id: ClassId) -> R<Entity> {
        self.model.entity(id).ok_or_else(|| {
            format!(
                "`{}` is no entity",
                self.model.class(id).map_or("", |c| c.simple())
            )
        })
    }

    /// Conditions that make rows of a table those of an entity.
    fn only(&self, e: &Entity, alias: &str) -> Option<String> {
        let (c, v) = e.only.as_ref()?;
        let c = self.name(c);
        let c = if alias.is_empty() {
            c
        } else {
            format!("{alias}.{c}")
        };
        Some(match v.as_slice() {
            [one] => format!("{c} = {one}"),
            more => format!("{c} in ({})", more.join(", ")),
        })
    }

    fn root(&mut self, id: ClassId, name: &str) -> R<()> {
        let e = self.entity(id)?;
        let change = self.scope().change;
        let nested = self.nested;
        if change && e.tables.len() > 1 {
            return Err(format!(
                "`{}` is in several tables; a change of all of them is not translated",
                e.name
            ));
        }
        let table = self.table(&e, 0);
        let sql = if change && !nested {
            String::new()
        } else if change {
            // Not every database knows another name for what is changed.
            e.tables.first().map(|t| self.name(t)).unwrap_or_default()
        } else if name.is_empty() {
            self.fresh(&e.name)
        } else {
            self.own(name)
        };
        let only = self.only(&e, &sql);
        let first = self.scopes.len() == 1 && self.scope().all.is_empty();
        let filter = e.filter.clone().filter(|_| first).map(|f| format!("({f})"));
        let s = self.scope();
        s.only.extend(only);
        s.only.extend(filter);
        let root = s.from.len();
        s.from.push(if change {
            table
        } else {
            format!("{table} {sql}")
        });
        s.all.push(Alias {
            name: if name.is_empty() {
                String::new()
            } else {
                name.to_owned()
            },
            sql,
            what: What::Entity(Box::new(e)),
            root,
            parents: BTreeMap::new(),
        });
        Ok(())
    }

    /// The scope and place of an alias, the nearest first.
    fn alias(&self, name: &str) -> Option<(usize, usize)> {
        (0..self.scopes.len()).rev().find_map(|s| {
            let all = &self.scopes.get(s)?.all;
            all.iter()
                .position(|a| !a.name.is_empty() && a.name == name)
                .or_else(|| {
                    all.iter()
                        .position(|a| !a.name.is_empty() && a.name.eq_ignore_ascii_case(name))
                })
                .map(|i| (s, i))
        })
    }

    fn at(&self, a: (usize, usize)) -> R<&Alias> {
        self.scopes
            .get(a.0)
            .and_then(|s| s.all.get(a.1))
            .ok_or_else(|| "a name of the query leads nowhere".to_owned())
    }

    fn entity_of(&self, a: (usize, usize)) -> R<Entity> {
        match &self.at(a)?.what {
            What::Entity(e) => Ok((**e).clone()),
            What::Value(_) => Err("a value of a collection has no properties".to_owned()),
        }
    }

    /// A join that the query writes.
    fn join(&mut self, path: &[String], name: &str, kind: &str, on: Option<&[Token]>) -> R<()> {
        let head = path.first().map_or("", String::as_str);
        let Some(a) = self.alias(head).filter(|_| path.len() > 1) else {
            // `join Customer c on …`
            let full = path.join(".");
            let id = self
                .model
                .entity_named(&full, self.source)
                .ok_or_else(|| format!("there is no entity `{full}`"))?;
            let e = self.entity(id)?;
            let sql = if name.is_empty() {
                self.fresh(&e.name)
            } else {
                self.own(name)
            };
            let table = self.table(&e, 0);
            let only = self.only(&e, &sql);
            let s = self.scope();
            let root = s.from.len().saturating_sub(1);
            s.all.push(Alias {
                name: name.to_owned(),
                sql: sql.clone(),
                what: What::Entity(Box::new(e)),
                root,
                parents: BTreeMap::new(),
            });
            let test = on.map(|t| self.condition(t, root)).transpose()?;
            let mut test: Vec<String> = test.map(|t| t.trim().to_owned()).into_iter().collect();
            test.extend(only);
            let on = if test.is_empty() {
                String::new()
            } else {
                format!(" on {}", test.join(" and "))
            };
            if let Some(f) = self.scope().from.get_mut(root) {
                f.push_str(&format!("\n{kind} {table} {sql}{on}"));
            }
            return Ok(());
        };
        let (a, field) = self.walk(a, path.get(1..).unwrap_or_default())?;
        let sql = if name.is_empty() {
            self.fresh(&field.name)
        } else {
            self.own(name)
        };
        let text = self.relation(a, &field, &sql, kind)?;
        let root = self.at(a)?.root;
        let what = self.end(&field)?;
        self.scope().all.push(Alias {
            name: name.to_owned(),
            sql,
            what,
            root,
            parents: BTreeMap::new(),
        });
        let more = match on {
            Some(t) => format!(" and ({})", self.condition(t, root)?.trim()),
            None => String::new(),
        };
        if let Some(f) = self.scope().from.get_mut(root) {
            f.push_str(&format!("\n{text}{more}"));
        }
        Ok(())
    }

    /// What a join is made on. It cannot need joins itself: they would come first.
    fn condition(&mut self, t: &[Token], root: usize) -> R<String> {
        let before = self.scope().from.get(root).map(String::len);
        let test = self.expr(t, false)?;
        if self.scope().from.get(root).map(String::len) == before {
            Ok(test)
        } else {
            Err("a `join` whose condition looks through a relation is not translated".to_owned())
        }
    }

    /// What is at the end of a relation.
    fn end(&self, f: &Field) -> R<What> {
        if f.kind == "values" {
            if f.to.is_some() {
                return Err(format!(
                    "`{}` holds embedded values; a way through them is not translated",
                    f.name
                ));
            }
            return Ok(What::Value(
                f.column.as_ref().map(|c| self.name(c)).unwrap_or_default(),
            ));
        }
        let id =
            f.to.ok_or_else(|| format!("where `{}` leads is not in this repository", f.name))?;
        Ok(What::Entity(Box::new(self.entity(id)?)))
    }

    /// Goes along a path to the property at its end; what is on the way is joined.
    fn walk(&mut self, from: (usize, usize), path: &[String]) -> R<((usize, usize), Field)> {
        let mut at = from;
        let mut rest = path;
        loop {
            let e = self.entity_of(at)?;
            let (f, used) = step(&e, rest)?;
            let next = rest.get(used..).unwrap_or_default();
            if next.is_empty() {
                return Ok((at, f));
            }
            match f.kind {
                "one" => {}
                "many" | "values" => {
                    return Err(format!(
                        "`{}` has many: a path cannot go on behind it, only a `join`",
                        f.name
                    ));
                }
                _ => return Err(format!("`{}` has no `{}`", f.name, next.join("."))),
            }
            // The key of the other side is here already.
            if let (Join::Here(on), Some(to)) = (&f.join, f.to)
                && let [(mine, theirs)] = on.as_slice()
            {
                let other = self.entity(to)?;
                if let Ok((g, n)) = step(&other, next)
                    && n == next.len()
                    && g.column.as_ref() == Some(theirs)
                    && g.kind == "value"
                {
                    let g = Field {
                        column: Some(mine.clone()),
                        table: f.table,
                        ..g
                    };
                    return Ok((at, g));
                }
            }
            at = self.through(at, &f)?;
            rest = next;
        }
    }

    /// The alias at the end of a relation that a path goes through.
    fn through(&mut self, at: (usize, usize), f: &Field) -> R<(usize, usize)> {
        let (sql, root) = {
            let a = self.at(at)?;
            (a.sql.clone(), a.root)
        };
        let known = (sql, f.name.clone());
        if let Some(i) = self.scopes.get(at.0).and_then(|s| s.paths.get(&known)) {
            return Ok((at.0, *i));
        }
        if self.scopes.get(at.0).is_some_and(|s| s.change) {
            return Err(format!(
                "a change that looks through `{}` is not translated",
                f.name
            ));
        }
        let what = self.end(f)?;
        let sql = self.fresh(f.name.rsplit('.').next().unwrap_or(&f.name));
        let kind = if self.keep_all { "left join" } else { "join" };
        let text = self.relation(at, f, &sql, kind)?;
        let s = self
            .scopes
            .get_mut(at.0)
            .ok_or("the query is not understood")?;
        if let Some(r) = s.from.get_mut(root) {
            r.push_str(&format!("\n{text}"));
        }
        let i = s.all.len();
        s.all.push(Alias {
            name: String::new(),
            sql,
            what,
            root,
            parents: BTreeMap::new(),
        });
        s.paths.insert(known, i);
        Ok((at.0, i))
    }

    /// The alias of the table that has a property: that of the entity, or that
    /// of a class above it.
    fn holder(&mut self, at: (usize, usize), table: usize) -> R<String> {
        let a = self.at(at)?;
        if table == 0 {
            return Ok(a.sql.clone());
        }
        if let Some(p) = a.parents.get(&table) {
            return Ok(p.clone());
        }
        let (own, root) = (a.sql.clone(), a.root);
        let e = self.entity_of(at)?;
        let t = self.table(&e, table);
        let sql = self.fresh(&t);
        let on: Vec<String> = e
            .key()
            .filter_map(|f| f.column.as_ref())
            .map(|k| format!("{sql}.{k} = {own}.{k}", k = self.name(k)))
            .collect();
        if on.is_empty() {
            return Err(format!("the key of `{}` is not known", e.name));
        }
        let s = self
            .scopes
            .get_mut(at.0)
            .ok_or("the query is not understood")?;
        if let Some(r) = s.from.get_mut(root) {
            r.push_str(&format!("\njoin {t} {sql} on {}", on.join(" and ")));
        }
        if let Some(a) = s.all.get_mut(at.1) {
            a.parents.insert(table, sql.clone());
        }
        Ok(sql)
    }

    /// `join customers c on c.id = o.customer_id`
    fn relation(&mut self, at: (usize, usize), f: &Field, new: &str, kind: &str) -> R<String> {
        let mine = self.holder(at, f.table)?;
        let me = self.entity_of(at)?;
        let pairs = |on: &[(Name, Name)], a: &str, b: &str, n: &Self| {
            on.iter()
                .map(|(x, y)| format!("{a}.{} = {b}.{}", n.name(x), n.name(y)))
                .collect::<Vec<_>>()
                .join(" and ")
        };
        if let Join::Values(t, on) = &f.join {
            let on = self.of_values(&me, on)?;
            let t = Self::beside(self, &me, t);
            return Ok(format!(
                "{kind} {t} {new} on {}",
                pairs(&on, new, &mine, self)
            ));
        }
        let to =
            f.to.ok_or_else(|| format!("where `{}` leads is not in this repository", f.name))?;
        let other = self.entity(to)?;
        let table = self.table(&other, 0);
        let only = self
            .only(&other, new)
            .map_or(String::new(), |o| format!(" and {o}"));
        let (join, turned) = match &f.join {
            Join::Mapped(name) => {
                let back = other.field(name).ok_or_else(|| {
                    format!("`{}` has no `{name}`, which `{}` names", other.name, f.name)
                })?;
                (back.join.clone(), true)
            }
            j => (j.clone(), false),
        };
        let text = match (join, turned) {
            (Join::Here(on), false) => {
                let on: Vec<_> = on.into_iter().map(|(a, b)| (b, a)).collect();
                format!("{kind} {table} {new} on {}", pairs(&on, new, &mine, self))
            }
            (Join::Here(on) | Join::There(on), _) => {
                format!("{kind} {table} {new} on {}", pairs(&on, new, &mine, self))
            }
            (Join::Between(t, a, b), turned) => {
                let (first, second) = if turned { (b, a) } else { (a, b) };
                let t = Self::beside(self, &me, &t);
                let mid = self.fresh(&t);
                let second: Vec<_> = second.into_iter().map(|(a, b)| (b, a)).collect();
                format!(
                    "{kind} {t} {mid} on {}\n{kind} {table} {new} on {}",
                    pairs(&first, &mid, &mine, self),
                    pairs(&second, new, &mid, self)
                )
            }
            _ => return Err(format!("how `{}` finds its rows is not known", f.name)),
        };
        Ok(format!("{text}{only}"))
    }

    /// A table without a class, in the schema of the entity it belongs to.
    fn beside(&self, e: &Entity, t: &Name) -> String {
        match &e.schema {
            Some(s) => format!("{}.{}", self.name(s), self.name(t)),
            None => self.name(t),
        }
    }

    fn of_values(&self, e: &Entity, on: &[(Name, Name)]) -> R<Vec<(Name, Name)>> {
        let key: Vec<Name> = e.key().filter_map(|f| f.column.clone()).collect();
        if on.is_empty() {
            // `Order_id`, as the class and its key are named.
            return Ok(key
                .into_iter()
                .map(|k| {
                    (
                        Name {
                            text: format!("{}_{}", snake(&e.name), k.text),
                            exact: false,
                        },
                        k,
                    )
                })
                .collect());
        }
        Ok(on
            .iter()
            .enumerate()
            .map(|(i, (a, b))| {
                let b = if b.text.is_empty() {
                    key.get(i).cloned().unwrap_or_else(|| b.clone())
                } else {
                    b.clone()
                };
                (a.clone(), b)
            })
            .collect())
    }

    /// Every column of an alias.
    fn whole(&mut self, scope: usize, i: usize) -> R<String> {
        let a = (scope, i);
        if let What::Value(c) = &self.at(a)?.what {
            return Ok(format!("{}.{c}", self.at(a)?.sql));
        }
        let e = self.entity_of(a)?;
        let mut out = Vec::new();
        for t in 0..e.tables.len() {
            out.push(format!("{}.*", self.holder(a, t)?));
        }
        Ok(out.join(", "))
    }

    fn dotted(alias: &str, column: &str) -> String {
        if alias.is_empty() {
            column.to_owned()
        } else {
            format!("{alias}.{column}")
        }
    }

    /// What a path stands for.
    fn resolve(&mut self, a: (usize, usize), path: &[String]) -> R<Found> {
        if path.is_empty() {
            return Ok(match &self.at(a)?.what {
                What::Value(c) => Found::Column(Self::dotted(&self.at(a)?.sql, c)),
                What::Entity(_) => Found::Whole(a.0, a.1),
            });
        }
        let (at, f) = self.walk(a, path)?;
        self.last = None;
        match f.kind {
            "embedded" => {
                let e = self.entity_of(at)?;
                let lead = format!("{}.", f.name);
                let mut out = Vec::new();
                for g in e.fields.iter().filter(|g| g.name.starts_with(&lead)) {
                    if let Some(c) = &g.column {
                        let h = self.holder(at, g.table)?;
                        out.push(Self::dotted(&h, &self.name(c)));
                    }
                }
                Ok(Found::Many(out))
            }
            "formula" => Err(format!(
                "`{}` is a formula, not a column: it is not translated",
                f.name
            )),
            "many" | "values" => Err(format!(
                "`{}` has many: it can only be joined, counted with `size`, or asked `is empty`",
                f.name
            )),
            _ => {
                let Some(c) = &f.column else {
                    return Err(format!(
                        "`{}` has no column of its own in `{}`",
                        f.name,
                        self.entity_of(at)?.name
                    ));
                };
                self.last = Some(Used {
                    stored: f.stored,
                    constants: f.constants.clone(),
                });
                let h = self.holder(at, f.table)?;
                Ok(Found::Column(Self::dotted(&h, &self.name(c))))
            }
        }
    }

    /// `name = :name, o.total = o.total + 1`: what is set stands alone.
    fn assign(&mut self, t: &[Token]) -> R<String> {
        let mut parts = Vec::new();
        for p in commas(t) {
            let Some(eq) = p.iter().position(|x| x.sign("=")) else {
                return Err("what is `set` is not understood".to_owned());
            };
            let left = self.expr(p.get(..eq).unwrap_or_default(), false)?;
            let right = self.expr(p.get(eq + 1..).unwrap_or_default(), false)?;
            let left = left.trim();
            let left = left.rsplit_once('.').map_or(left, |x| x.1);
            parts.push(format!("{left} = {}", right.trim()));
        }
        Ok(parts.join(", "))
    }

    /// Whether a word may be a property of what the query is about.
    fn bare(&self, word: &str) -> Option<(usize, usize)> {
        let s = self.scopes.len().checked_sub(1)?;
        let scope = self.scopes.get(s)?;
        if scope.names.iter().any(|n| n == word) {
            return None;
        }
        let own: Vec<usize> = scope
            .all
            .iter()
            .enumerate()
            .filter(|(_, a)| match &a.what {
                What::Entity(e) => {
                    let lead = format!("{word}.");
                    e.fields
                        .iter()
                        .any(|f| f.name == word || f.name.starts_with(&lead))
                }
                What::Value(_) => false,
            })
            .filter(|(i, _)| !scope.paths.values().any(|p| p == i))
            .map(|(i, _)| i)
            .collect();
        own.first().map(|i| (s, *i))
    }

    /// A condition or a list, word by word; `select` when whole rows may stand there.
    #[allow(clippy::too_many_lines)]
    fn expr(&mut self, t: &[Token], select: bool) -> R<String> {
        let mut out = String::new();
        let mut i = 0;
        // Brackets of `new Dto(…)` that are left out.
        let mut dropped: Vec<usize> = Vec::new();
        let mut inside = 0_i32;
        while let Some(x) = t.get(i) {
            out.push_str(&x.gap);
            if dropped.contains(&i) {
                i += 1;
                continue;
            }
            match x.k {
                K::Text => {
                    // The name of a constant whose column keeps its number.
                    let name = x.text.trim_matches('\'');
                    let number = self
                        .last
                        .as_ref()
                        .filter(|l| l.stored == "number")
                        .and_then(|l| l.constants.iter().position(|k| k == name));
                    match number {
                        Some(n) => out.push_str(&n.to_string()),
                        None => out.push_str(&x.text),
                    }
                }
                K::Number => out.push_str(&x.text),
                K::Param => {
                    let name = x.text.get(1..).unwrap_or_default().to_owned();
                    let used = self.last.clone().unwrap_or_default();
                    if !self.used.iter().any(|(n, _)| *n == name) {
                        self.used.push((name.clone(), used));
                    }
                    out.push(':');
                    out.push_str(&name);
                }
                K::Sign => {
                    if x.sign("(") {
                        // A query of its own.
                        if t.get(i + 1).is_some_and(|n| n.is("select") || n.is("from")) {
                            let end = closes(t, i);
                            let inner = t.get(i + 1..end.saturating_sub(1)).unwrap_or_default();
                            out.push('(');
                            out.push_str(self.statement(inner)?.trim_start());
                            out.push(')');
                            i = end;
                            continue;
                        }
                        inside += 1;
                    } else if x.sign(")") {
                        inside -= 1;
                    } else if x.sign("#")
                        || x.sign("{") && t.get(i + 1).is_some_and(|n| n.sign("#"))
                    {
                        return Err("an expression of Spring in it is not translated".to_owned());
                    }
                    out.push_str(if x.text == "!=" { "<>" } else { &x.text });
                }
                K::Word => {
                    // The whole path, `o.customer.name`.
                    let mut path = vec![x.text.clone()];
                    let mut end = i + 1;
                    while t.get(end).is_some_and(|d| d.sign("."))
                        && let Some(w) = t.get(end + 1).filter(|w| w.k == K::Word)
                    {
                        path.push(w.text.clone());
                        end += 2;
                    }
                    let calls = t.get(end).is_some_and(|n| n.sign("("));
                    if x.is("new") && path.len() == 1 {
                        // `new com.shop.Total(a, b)` is only a list here.
                        let mut e = i + 1;
                        while t.get(e).is_some_and(|w| w.k == K::Word || w.sign(".")) {
                            e += 1;
                        }
                        if t.get(e).is_some_and(|n| n.sign("(")) {
                            dropped.push(closes(t, e).saturating_sub(1));
                            i = e + 1;
                            continue;
                        }
                    }
                    if x.is("as") && path.len() == 1 {
                        out.push_str(&x.text);
                        if let Some(n) = t.get(i + 1).filter(|n| n.k == K::Word) {
                            out.push_str(&n.gap);
                            out.push_str(&n.text);
                            i += 1;
                        }
                        i += 1;
                        continue;
                    }
                    if calls && path.len() == 1 && !WORDS.contains(&x.text.to_lowercase().as_str())
                    {
                        let stop = closes(t, end);
                        let args = t.get(end + 1..stop.saturating_sub(1)).unwrap_or_default();
                        out.push_str(&self.call(&x.text, args)?);
                        i = stop;
                        continue;
                    }
                    if path.len() == 1
                        && self.alias(&x.text).is_none()
                        && WORDS.contains(&x.text.to_lowercase().as_str())
                        && !(select && x.is("select"))
                    {
                        if x.is("member") {
                            return Err("`member of` is not translated".to_owned());
                        }
                        if matches!(self.engine, "oracle" | "sqlserver")
                            && (x.is("true") || x.is("false"))
                        {
                            out.push_str(if x.is("true") { "1" } else { "0" });
                            i += 1;
                            continue;
                        }
                        out.push_str(&x.text);
                        i += 1;
                        continue;
                    }
                    if select && x.is("select") && path.len() == 1 {
                        out.push_str(&x.text);
                        i += 1;
                        continue;
                    }
                    let known = self
                        .alias(&x.text)
                        .map(|a| (a, 1))
                        .or_else(|| self.bare(&x.text).map(|a| (a, 0)));
                    let Some((a, from)) = known else {
                        out.push_str(&self.constant(&path)?);
                        i = end;
                        continue;
                    };
                    let props = path.get(from..).unwrap_or_default().to_vec();
                    // `o.items is [not] empty`
                    let not = usize::from(t.get(end + 1).is_some_and(|n| n.is("not")));
                    if t.get(end).is_some_and(|n| n.is("is"))
                        && t.get(end + 1 + not).is_some_and(|n| n.is("empty"))
                    {
                        let any = self.any(a, &props)?;
                        if not == 0 {
                            out.push_str("not ");
                        }
                        out.push_str(&format!("exists (select 1 from {any})"));
                        i = end + 2 + not;
                        continue;
                    }
                    // A part of the list by itself, not of something in it.
                    let alone = select
                        && inside == 0
                        && (i == 0
                            || t.get(i - 1).is_some_and(|b| {
                                b.is("select") || b.is("distinct") || b.sign(",") || b.sign("(")
                            }))
                        && (dropped.contains(&end)
                            || t.get(end)
                                .is_none_or(|n| n.sign(",") || n.k == K::Word && !n.is("is")));
                    let found = self.resolve(a, &props)?;
                    let several = alone && !matches!(found, Found::Column(_))
                        || alone
                            && !self.keep_all
                            && !props.is_empty()
                            && self.is_one(a, &props)?;
                    out.push_str(&match found {
                        Found::Column(c) => {
                            // A relation as a whole in `select` is its rows.
                            if several {
                                self.rows_of(a, &props)?.unwrap_or(c)
                            } else {
                                c
                            }
                        }
                        Found::Many(c) if alone => c.join(", "),
                        Found::Many(_) => {
                            return Err(format!(
                                "`{}` is several columns; compare them one by one",
                                path.join(".")
                            ));
                        }
                        Found::Whole(s, j) if alone => self.whole(s, j)?,
                        Found::Whole(s, j) => self.key((s, j))?,
                    });
                    i = end;
                    // Several columns have no name together.
                    if several && t.get(i).is_some_and(|n| n.is("as")) {
                        i += 2;
                    }
                    continue;
                }
            }
            i += 1;
        }
        Ok(out)
    }

    fn is_one(&mut self, a: (usize, usize), path: &[String]) -> R<bool> {
        Ok(self.walk(a, path)?.1.kind == "one")
    }

    /// All columns behind a relation to one, if the path is one.
    fn rows_of(&mut self, a: (usize, usize), path: &[String]) -> R<Option<String>> {
        let (at, f) = self.walk(a, path)?;
        if f.kind != "one" {
            return Ok(None);
        }
        let (s, i) = self.through(at, &f)?;
        self.whole(s, i).map(Some)
    }

    /// The one column of a key.
    fn key(&mut self, a: (usize, usize)) -> R<String> {
        let e = self.entity_of(a)?;
        let keys: Vec<&Field> = e.key().collect();
        let [k] = keys.as_slice() else {
            return Err(format!(
                "the key of `{}` is {}: a comparison of whole rows is not translated",
                e.name,
                if keys.is_empty() {
                    "not known"
                } else {
                    "several columns"
                }
            ));
        };
        self.last = None;
        let c = k.column.as_ref().map(|c| self.name(c)).unwrap_or_default();
        Ok(Self::dotted(&self.at(a)?.sql, &c))
    }

    /// `items i where i.order_id = o.id`: what a collection has.
    fn any(&mut self, a: (usize, usize), path: &[String]) -> R<String> {
        let (at, f) = self.walk(a, path)?;
        if !matches!(f.kind, "many" | "values") {
            return Err(format!("`{}` is no collection", f.name));
        }
        let new = self.fresh(f.name.rsplit('.').next().unwrap_or(&f.name));
        let text = self.relation(at, &f, &new, "join")?;
        // The first join becomes `from`, its condition the `where`.
        let text = text.strip_prefix("join ").unwrap_or(&text);
        let (table, rest) = text
            .split_once(" on ")
            .ok_or("the collection is not understood")?;
        Ok(match rest.split_once('\n') {
            Some((on, more)) => format!("{table}\n{more} where {on}"),
            None => format!("{table} where {rest}"),
        })
    }

    /// `Status.OPEN`, or a name the query does not explain.
    fn constant(&self, path: &[String]) -> R<String> {
        let full = path.join(".");
        if let [.., of, name] = path
            && let Some(id) = self
                .model
                .resolve(
                    self.source,
                    &path.get(..path.len() - 1).unwrap_or_default().join("."),
                )
                .or_else(|| self.model.resolve(self.source, of))
                .or_else(|| self.model.any_named(of))
            && let Some(c) = self.model.class(id).filter(|c| c.kind == "enum")
        {
            let Some(n) = c.constants.iter().position(|k| k == name) else {
                return Err(format!("`{}` has no `{name}`", c.simple()));
            };
            return Ok(match self.last.as_ref().map(|l| l.stored) {
                Some("number") => n.to_string(),
                _ => format!("'{name}'"),
            });
        }
        // Hibernate takes the name alone where the other side is that enum.
        if let [one] = path
            && let Some(l) = &self.last
            && let Some(n) = l.constants.iter().position(|k| k == one)
        {
            return Ok(if l.stored == "number" {
                n.to_string()
            } else {
                format!("'{one}'")
            });
        }
        if let [one] = path {
            // A name from `select`, or a word of the database.
            if self
                .scopes
                .last()
                .is_some_and(|s| s.names.iter().any(|n| n == one))
                || self.scopes.iter().all(|s| s.all.is_empty())
            {
                return Ok(one.clone());
            }
            let of: Vec<&str> = self
                .scopes
                .last()
                .into_iter()
                .flat_map(|s| &s.all)
                .filter_map(|a| match &a.what {
                    What::Entity(e) => Some(e.name.as_str()),
                    What::Value(_) => None,
                })
                .collect();
            return Err(match of.as_slice() {
                [e] => format!("`{e}` has no `{one}`"),
                _ => format!("`{one}` is not known in this query"),
            });
        }
        Err(format!("`{full}` is not known in this query"))
    }

    /// A function, as the database has it.
    #[allow(clippy::too_many_lines)]
    fn call(&mut self, name: &str, args: &[Token]) -> R<String> {
        let l = name.to_lowercase();
        let e = self.engine;
        let list = commas(args);
        let mysql = matches!(e, "mysql" | "mariadb");
        let one = |me: &mut Self, i: usize| -> R<String> {
            let a = list
                .get(i)
                .ok_or_else(|| format!("`{name}` misses something in its brackets"))?;
            Ok(me.expr(a, false)?.trim().to_owned())
        };
        match l.as_str() {
            "size" => {
                let p: Vec<String> = args
                    .iter()
                    .filter(|x| x.k == K::Word)
                    .map(|x| x.text.clone())
                    .collect();
                let head = p.first().map_or("", String::as_str);
                let (a, n) = self
                    .alias(head)
                    .map(|a| (a, 1))
                    .or_else(|| self.bare(head).map(|a| (a, 0)))
                    .ok_or_else(|| format!("`{head}` is not known in this query"))?;
                let any = self.any(a, p.get(n..).unwrap_or_default())?;
                Ok(format!("(select count(*) from {any})"))
            }
            "type" | "treat" | "key" | "value" | "entry" | "index" | "elements" | "indices"
            | "maxelement" | "minelement" | "maxindex" | "minindex" => {
                Err(format!("`{l}(…)` is not translated"))
            }
            "function" | "sql" => {
                let f = list
                    .first()
                    .and_then(|a| a.first())
                    .filter(|x| x.k == K::Text)
                    .map(|x| x.text.trim_matches('\'').to_owned())
                    .ok_or_else(|| format!("`{l}` names no function"))?;
                if l == "sql" {
                    return Err("`sql(…)` is not translated".to_owned());
                }
                let rest = (1..list.len())
                    .map(|i| one(self, i))
                    .collect::<R<Vec<_>>>()?;
                Ok(format!("{f}({})", rest.join(", ")))
            }
            "concat" => {
                let all = (0..list.len())
                    .map(|i| one(self, i))
                    .collect::<R<Vec<_>>>()?;
                Ok(if mysql || e == "sqlserver" {
                    format!("concat({})", all.join(", "))
                } else {
                    all.join(" || ")
                })
            }
            "locate" => {
                let (what, whole) = (one(self, 0)?, one(self, 1)?);
                Ok(match e {
                    "postgresql" => format!("strpos({whole}, {what})"),
                    "oracle" | "sqlite" => format!("instr({whole}, {what})"),
                    "sqlserver" => format!("charindex({what}, {whole})"),
                    _ => format!("locate({what}, {whole})"),
                })
            }
            "year" | "month" | "day" | "hour" | "minute" | "second"
                if e == "postgresql" || e == "oracle" =>
            {
                Ok(format!("extract({l} from {})", one(self, 0)?))
            }
            "length" | "character_length" if e == "sqlserver" => {
                Ok(format!("len({})", one(self, 0)?))
            }
            "mod" if e == "sqlserver" || e == "sqlite" => {
                Ok(format!("({} % {})", one(self, 0)?, one(self, 1)?))
            }
            "str" => Ok(format!("cast({} as {})", one(self, 0)?, text_type(e))),
            "cast" => {
                let Some(at) = args.iter().rposition(|x| x.is("as")) else {
                    return Err("`cast` names no type".to_owned());
                };
                let v = self.expr(args.get(..at).unwrap_or_default(), false)?;
                let ty: String = args
                    .get(at + 1..)
                    .unwrap_or_default()
                    .iter()
                    .map(|x| x.text.as_str())
                    .collect();
                let ty = match ty.to_lowercase().as_str() {
                    "string" => text_type(e).to_owned(),
                    "integer" | "int" if mysql => "signed".to_owned(),
                    "long" if mysql => "signed".to_owned(),
                    "long" => "bigint".to_owned(),
                    "double" => "double precision".to_owned(),
                    "localdate" => "date".to_owned(),
                    "localdatetime" | "instant" => "timestamp".to_owned(),
                    "bigdecimal" => "decimal(38,2)".to_owned(),
                    other => other.to_owned(),
                };
                Ok(format!("cast({} as {ty})", v.trim()))
            }
            // `count(o)` counts keys, `count(*)` stays.
            _ => {
                let inner = self.expr(args, false)?;
                Ok(format!("{name}({inner})"))
            }
        }
    }
}

fn text_type(engine: &str) -> &'static str {
    match engine {
        "mysql" | "mariadb" => "char",
        "oracle" => "varchar2(4000)",
        "sqlserver" => "nvarchar(max)",
        "postgresql" | "sqlite" => "text",
        _ => "varchar(4000)",
    }
}

fn snake(n: &str) -> String {
    let mut out = String::new();
    let mut small = false;
    for c in n.chars() {
        if c.is_uppercase() && small {
            out.push('_');
        }
        small = c.is_lowercase() || c.is_ascii_digit();
        out.extend(c.to_lowercase());
    }
    out
}

/// The parts between commas that are not in brackets.
fn commas(t: &[Token]) -> Vec<&[Token]> {
    let mut out = Vec::new();
    let (mut deep, mut from) = (0_i32, 0);
    for (i, x) in t.iter().enumerate() {
        if x.sign("(") {
            deep += 1;
        } else if x.sign(")") {
            deep -= 1;
        } else if deep == 0 && x.sign(",") {
            out.push(t.get(from..i).unwrap_or_default());
            from = i + 1;
        }
    }
    if from < t.len() {
        out.push(t.get(from..).unwrap_or_default());
    }
    out
}

/// The property a path begins with, and how much of the path it is.
fn step(e: &Entity, path: &[String]) -> R<(Field, usize)> {
    for n in (1..=path.len()).rev() {
        let name = path.get(..n).unwrap_or_default().join(".");
        if let Some(f) = e.field(&name) {
            return Ok((f.clone(), n));
        }
    }
    let first = path.first().map_or("", String::as_str);
    // `o.id` is the key, whatever it is called.
    if first == "id"
        && let Some(f) = e.fields.iter().find(|f| f.id)
    {
        return Ok((f.clone(), 1));
    }
    Err(format!("`{}` has no `{first}`", e.name))
}

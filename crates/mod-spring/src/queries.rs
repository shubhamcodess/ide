//! What a method of a repository asks the database: the query its name says,
//! the one its annotation has, and what it is asked with (ADR-0083).

use serde::Serialize;

use crate::checks::split_words;
use crate::entities::Entity;
use crate::facts::{Kind, Member, Param, Ty};
use crate::jpql::{Translator, Used, limited};
use crate::model::{ClassId, Model, shown};

/// Something a query wants to know before it runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Asked {
    /// What it is called in the SQL.
    pub name: String,
    /// Its type in words.
    pub ty: String,
    /// Several values.
    pub many: bool,
    /// Always a text, also when it looks like a number.
    pub text: bool,
    /// What it can be, with the value that is kept.
    pub choices: Vec<(String, String)>,
}

/// A query that can be sent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Query {
    /// What it was made of: `name`, `jpql`, `sql`.
    pub from: &'static str,
    /// The query as JPA has it, if it is one.
    pub jpql: Option<String>,
    /// As the database takes it.
    pub sql: String,
    /// What it is asked with.
    pub params: Vec<Asked>,
    /// What to know about it.
    pub notes: Vec<String>,
}

type R<T> = Result<T, String>;

/// Parameters of a method that are not of the query.
const BESIDE: &[&str] = &[
    "Pageable",
    "PageRequest",
    "Sort",
    "Limit",
    "ScrollPosition",
    "KeysetScrollPosition",
    "OffsetScrollPosition",
    "Class",
    "KClass",
    "Continuation",
];
const MANY: &[&str] = &[
    "Collection",
    "Iterable",
    "List",
    "Set",
    "Array",
    "LongArray",
    "IntArray",
];

/// How a part of a name compares, longer words before shorter ones.
const HOW: &[(&str, &str, usize)] = &[
    ("IsGreaterThanEqual", ">=", 1),
    ("GreaterThanEqual", ">=", 1),
    ("IsLessThanEqual", "<=", 1),
    ("LessThanEqual", "<=", 1),
    ("IsGreaterThan", ">", 1),
    ("GreaterThan", ">", 1),
    ("IsLessThan", "<", 1),
    ("LessThan", "<", 1),
    ("IsStartingWith", "starts", 1),
    ("StartingWith", "starts", 1),
    ("StartsWith", "starts", 1),
    ("IsEndingWith", "ends", 1),
    ("EndingWith", "ends", 1),
    ("EndsWith", "ends", 1),
    ("IsNotContaining", "lacks", 1),
    ("NotContaining", "lacks", 1),
    ("NotContains", "lacks", 1),
    ("IsContaining", "has", 1),
    ("Containing", "has", 1),
    ("Contains", "has", 1),
    ("IsNotNull", "is not null", 0),
    ("NotNull", "is not null", 0),
    ("IsNotEmpty", "is not empty", 0),
    ("NotEmpty", "is not empty", 0),
    ("IsEmpty", "is empty", 0),
    ("Empty", "is empty", 0),
    ("IsNull", "is null", 0),
    ("Null", "is null", 0),
    ("IsNotLike", "not like", 1),
    ("NotLike", "not like", 1),
    ("IsLike", "like", 1),
    ("Like", "like", 1),
    ("IsBetween", "between", 2),
    ("Between", "between", 2),
    ("IsBefore", "<", 1),
    ("Before", "<", 1),
    ("IsAfter", ">", 1),
    ("After", ">", 1),
    ("IsNotIn", "not in", 1),
    ("NotIn", "not in", 1),
    ("IsIn", "in", 1),
    ("In", "in", 1),
    ("IsTrue", "= true", 0),
    ("True", "= true", 0),
    ("IsFalse", "= false", 0),
    ("False", "= false", 0),
    ("MatchesRegex", "", 1),
    ("Matches", "", 1),
    ("Regex", "", 1),
    ("IsNear", "", 1),
    ("Near", "", 1),
    ("IsWithin", "", 1),
    ("Within", "", 1),
    ("IsNot", "<>", 1),
    ("Not", "<>", 1),
    ("Equals", "=", 1),
    ("Is", "=", 1),
];

fn given(m: &Member) -> impl Iterator<Item = &Param> {
    m.params
        .iter()
        .filter(|p| !BESIDE.contains(&p.ty.name.as_str()))
}

/// What a parameter is called in a query: by `@Param`, else by itself.
fn called(p: &Param) -> &str {
    p.anns
        .iter()
        .find(|a| a.name == "Param")
        .and_then(|a| a.text(&["value"]))
        .map_or(p.name.as_str(), |t| t.0)
}

/// Java's `\n` and `\"` as what they mean.
fn unescaped(t: &str) -> String {
    let mut out = String::new();
    let mut c = t.chars();
    while let Some(x) = c.next() {
        if x != '\\' {
            out.push(x);
            continue;
        }
        match c.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => {}
            // The end of a line in a text block that goes on.
            Some('\n') => {}
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

/// A text of several lines without what they all begin with.
#[must_use]
pub fn tidy(t: &str) -> String {
    let lead = t
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    t.lines()
        .enumerate()
        .map(|(i, l)| {
            if i == 0 {
                l.trim_end()
            } else {
                l.get(lead..).unwrap_or("").trim_end()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

/// A property of an entity by a part of a method's name, `CustomerName` also as
/// `customer.name`.
fn property(m: &Model, e: &Entity, lead: &str, name: &str, depth: usize) -> Option<String> {
    let name = name.trim_matches('_');
    if name.is_empty() || depth > 8 {
        return None;
    }
    let find = |n: &str| {
        e.fields.iter().find(|f| {
            f.name
                .strip_prefix(lead)
                .is_some_and(|f| f == crate::model::short(n) || f.eq_ignore_ascii_case(n))
        })
    };
    if let Some(f) = find(name) {
        return Some(f.name.clone());
    }
    if lead.is_empty() && name.eq_ignore_ascii_case("id") {
        return e.fields.iter().find(|f| f.id).map(|f| f.name.clone());
    }
    let cuts: Vec<usize> = name
        .char_indices()
        .skip(1)
        .filter(|(_, c)| c.is_uppercase() || *c == '_')
        .map(|(i, _)| i)
        .collect();
    for cut in cuts.into_iter().rev() {
        let (a, b) = name.split_at(cut);
        let Some(f) = find(a) else { continue };
        if f.kind == "embedded" {
            if let Some(p) = property(m, e, &format!("{}.", f.name), b, depth + 1) {
                return Some(p);
            }
        } else if let Some(o) = f.to.and_then(|t| m.entity(t))
            && let Some(p) = property(m, &o, "", b, depth + 1)
        {
            return Some(format!("{}.{p}", f.name));
        }
    }
    None
}

/// What a method's name says, in JPQL, and how many rows at most.
struct Said {
    jpql: String,
    rows: Option<String>,
    notes: Vec<String>,
}

#[allow(clippy::too_many_lines)]
fn by_name(m: &Model, e: &Entity, method: &Member) -> R<Said> {
    const STARTS: &[&str] = &[
        "find", "read", "get", "query", "search", "stream", "count", "exists", "delete", "remove",
    ];
    let name = method.name.as_str();
    let verb = STARTS
        .iter()
        .find(|s| name.starts_with(**s))
        .ok_or("The name says no query, and there is no `@Query`")?;
    let i = name
        .match_indices("By")
        .map(|x| x.0)
        .find(|i| {
            name.get(i + 2..)
                .is_some_and(|r| r.starts_with(char::is_uppercase))
        })
        .ok_or("The name says no query, and there is no `@Query`")?;
    let subject = name.get(verb.len()..i).unwrap_or_default();
    let rest = name.get(i + 2..).unwrap_or_default();
    let (rest, order) = match rest.find("OrderBy") {
        Some(o) => (
            rest.get(..o).unwrap_or_default(),
            rest.get(o + 7..).unwrap_or_default(),
        ),
        None => (rest, ""),
    };
    let all_cases = rest
        .strip_suffix("AllIgnoreCase")
        .or(rest.strip_suffix("AllIgnoringCase"));
    let rest = all_cases.unwrap_or(rest);
    let mut args = given(method);
    let mut notes = Vec::new();
    let mut many_joined = false;
    let mut joins = String::new();
    let mut ors = Vec::new();
    for or in split_words(rest, &["Or"]).iter().filter(|p| !p.is_empty()) {
        let mut ands = Vec::new();
        for part in split_words(or, &["And"]).iter().filter(|p| !p.is_empty()) {
            let bare = part
                .strip_suffix("IgnoreCase")
                .or_else(|| part.strip_suffix("IgnoringCase"));
            let part_ = bare.unwrap_or(part);
            let whole = property(m, e, "", part_, 0).map(|p| (p, "=", 1));
            let (path, how, wants) = whole
                .or_else(|| {
                    HOW.iter().find_map(|(w, how, n)| {
                        let p = part_.strip_suffix(w).filter(|p| !p.is_empty())?;
                        Some((property(m, e, "", p, 0)?, *how, *n))
                    })
                })
                .ok_or_else(|| format!("`{}` has no property for `{part}` in the name", e.name))?;
            if how.is_empty() {
                return Err(format!("`{part}` has no counterpart in SQL"));
            }
            let mut arg = || {
                args.next()
                    .map(|p| (format!(":{}", called(p)), &p.ty))
                    .ok_or_else(|| {
                        "The method has fewer parameters than its name asks for".to_owned()
                    })
            };
            // Through a collection only a join leads.
            let (mut path, mut lead) = (path, "e".to_owned());
            if let Some((many, tail)) = through_many(m, e, &path) {
                joins.push_str(&format!(
                    " left join {lead}.{many} m{}",
                    ors.len() + ands.len()
                ));
                lead = format!("m{}", ors.len() + ands.len());
                path = tail;
                many_joined = true;
            }
            let of = format!("{lead}.{path}");
            let field = e.field(&path).filter(|_| lead == "e");
            let texts = |t: &Ty| matches!(t.name.as_str(), "String" | "CharSequence" | "");
            if field.is_some_and(|f| matches!(f.kind, "many" | "values")) && wants > 0 {
                return Err(format!("`{path}` has many: `{part}` is not translated"));
            }
            let folded =
                (bare.is_some() || all_cases.is_some()) && field.is_none_or(|f| texts(&f.ty));
            let (l, u) = if folded { ("upper(", ")") } else { ("", "") };
            ands.push(match how {
                "between" => {
                    let (a, b) = (arg()?.0, arg()?.0);
                    format!("{of} between {a} and {b}")
                }
                "starts" => format!("{l}{of}{u} like {l}concat({}, '%'){u}", arg()?.0),
                "ends" => format!("{l}{of}{u} like {l}concat('%', {}){u}", arg()?.0),
                "has" => format!("{l}{of}{u} like {l}concat('%', {}, '%'){u}", arg()?.0),
                "lacks" => format!("{l}{of}{u} not like {l}concat('%', {}, '%'){u}", arg()?.0),
                "in" | "not in" => format!("{of} {how} ({})", arg()?.0),
                _ if wants == 0 => format!("{of} {how}"),
                _ => format!("{l}{of}{u} {how} {l}{}{u}", arg()?.0),
            });
        }
        if !ands.is_empty() {
            ors.push(ands.join(" and "));
        }
    }
    let test = match ors.as_slice() {
        [] => String::new(),
        all => format!(" where {}", all.join(" or ")),
    };
    let mut sorts = Vec::new();
    let mut left = order;
    while !left.is_empty() {
        let end = ["Asc", "Desc"]
            .iter()
            .filter_map(|w| {
                left.match_indices(w)
                    .map(|x| x.0)
                    .find(|i| {
                        left.get(i + w.len()..)
                            .is_some_and(|r| r.is_empty() || r.starts_with(char::is_uppercase))
                    })
                    .map(|i| (i, w.len(), *w))
            })
            .min();
        let (p, down, next) = match end {
            Some((i, n, w)) => (left.get(..i), w == "Desc", left.get(i + n..)),
            None => (Some(left), false, None),
        };
        let p = property(m, e, "", p.unwrap_or_default(), 0)
            .ok_or_else(|| format!("`{}` has no property for `OrderBy{order}`", e.name))?;
        sorts.push(format!("e.{p}{}", if down { " desc" } else { "" }));
        left = next.unwrap_or_default();
    }
    let sort = if sorts.is_empty() {
        String::new()
    } else {
        format!(" order by {}", sorts.join(", "))
    };
    let distinct = if subject.contains("Distinct") || many_joined && *verb != "delete" {
        "distinct "
    } else {
        ""
    };
    let rows = ["First", "Top"].iter().find_map(|w| {
        let n = subject.get(subject.find(w)? + w.len()..)?;
        let digits: String = n.chars().take_while(char::is_ascii_digit).collect();
        Some(if digits.is_empty() {
            "1".to_owned()
        } else {
            digits
        })
    });
    let of = &e.name;
    let (jpql, rows) = match *verb {
        "count" => (
            format!("select count({distinct}e) from {of} e{joins}{test}"),
            None,
        ),
        "exists" => {
            notes.push("The method says whether there is any; here they are counted".to_owned());
            (
                format!("select count({distinct}e) from {of} e{joins}{test}"),
                None,
            )
        }
        "delete" | "remove" => {
            notes.push("The method reads the rows first and removes each with what belongs to it; this removes the rows alone".to_owned());
            let far = !joins.is_empty()
                || test.split(['(', ' ']).any(|w| {
                    w.strip_prefix("e.").is_some_and(|p| {
                        p.contains('.')
                            && !e.fields.iter().any(|f| f.name == p.trim_end_matches(')'))
                    })
                });
            if far {
                let inner = test.clone();
                (
                    format!(
                        "delete from {of} d where d.id in (select e.id from {of} e{joins}{inner})"
                    ),
                    None,
                )
            } else {
                (format!("delete from {of} e{test}"), None)
            }
        }
        _ => (
            format!("select {distinct}e from {of} e{joins}{test}{sort}"),
            rows,
        ),
    };
    Ok(Said { jpql, rows, notes })
}

/// Cuts a path behind the first property that has many, `items.product.name`
/// as `items` and `product.name`.
fn through_many(m: &Model, e: &Entity, path: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = path.split('.').collect();
    let mut at = e.clone();
    let mut lead: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < parts.len() {
        let n = (i + 1..=parts.len()).rev().find(|n| {
            at.field(&parts.get(i..*n).unwrap_or_default().join("."))
                .is_some()
        })?;
        let f = at.field(&parts.get(i..n)?.join("."))?.clone();
        lead.extend(parts.get(i..n)?);
        i = n;
        if f.kind == "many" && i < parts.len() {
            return Some((lead.join("."), parts.get(i..)?.join(".")));
        }
        at = m.entity(f.to?)?;
    }
    None
}

impl Model {
    /// The method of a repository at a line, with the repository.
    #[must_use]
    pub fn repository_method(&self, path: &str, line: u32) -> Option<(ClassId, &Member)> {
        let i = self.sources.iter().position(|s| s.path == path)?;
        let s = self.sources.get(i)?;
        s.facts.classes.iter().enumerate().find_map(|(j, c)| {
            self.repository((i, j))?;
            c.members
                .iter()
                .filter(|m| m.kind == Kind::Method && !m.body && !m.mods.fixed)
                .find(|m| m.at.line == line)
                .or_else(|| {
                    // Also from its annotation or its parameters.
                    c.members.iter().find(|m| {
                        m.kind == Kind::Method
                            && !m.body
                            && !m.mods.fixed
                            && m.whole.line <= line
                            && line <= m.at.line
                    })
                })
                .map(|m| ((i, j), m))
        })
    }

    /// The entity of a repository whose queries go to a relational database.
    #[must_use]
    pub fn repository(&self, id: ClassId) -> Option<ClassId> {
        let e = self.entity_of(id)?;
        let elsewhere = self.beans.iter().find(|b| b.class == id).is_some_and(|b| {
            b.types.iter().any(|t| {
                [
                    "Mongo",
                    "Redis",
                    "Elasticsearch",
                    "Neo4j",
                    "Cassandra",
                    "KeyValue",
                ]
                .iter()
                .any(|w| t.contains(w))
            })
        });
        let known = self
            .class(e)
            .is_some_and(|c| c.ann(&["Document", "RedisHash", "Node"]).is_some());
        (!elsewhere && !known && self.is_entity(e)).then_some(e)
    }

    /// What a repository's method asks the database.
    ///
    /// # Errors
    /// Why that cannot be said.
    pub fn method_query(&self, id: ClassId, m: &Member, engine: &str) -> R<Query> {
        let of = self
            .repository(id)
            .ok_or("This is no repository of a relational database")?;
        let e = self.entity(of).ok_or("The entity is not known")?;
        let a = m
            .anns
            .iter()
            .find(|a| matches!(a.name.as_str(), "Query" | "NativeQuery"));
        if m.anns.iter().any(|a| a.name == "Procedure") {
            return Err("A stored procedure is called by the service only".to_owned());
        }
        let names: Vec<(String, &Param)> = given(m).map(|p| (called(p).to_owned(), p)).collect();
        if let Some(a) = a {
            let text = self
                .texts(Some(id), a, &["value", "query"])
                .into_iter()
                .next();
            let named = a.text(&["name"]).map(|t| t.0.to_owned());
            let (text, native) = match (text, named) {
                (Some(t), _) => (
                    t,
                    a.name == "NativeQuery" || a.says("nativeQuery", "true") || e.plain,
                ),
                (None, Some(n)) => self
                    .named_query(&n)
                    .ok_or_else(|| format!("The query `{n}` is not found in this repository"))?,
                (None, None) => {
                    return Err("The text of the query is not written here".to_owned());
                }
            };
            return self.written(&text, native, &e, id, &names, engine);
        }
        if let Some((t, native)) = self.named_query(&format!("{}.{}", e.name, m.name)) {
            return self.written(&t, native, &e, id, &names, engine);
        }
        let said = by_name(self, &e, m)?;
        let mut t = Translator::new(self, id.0, engine);
        let mut sql = t.query(&said.jpql)?;
        if let Some(n) = &said.rows {
            sql = limited(&sql, engine, n, None);
        }
        let mut notes = said.notes;
        notes.extend(e.notes.iter().cloned());
        if m.params.iter().any(|p| p.ty.name == "Pageable") {
            notes.push("Without its page: rows are read as you scroll".to_owned());
        }
        Ok(Query {
            from: "name",
            jpql: Some(said.jpql),
            sql: layout(&sql),
            params: self.asked(&t.used, &names, id.0),
            notes,
        })
    }

    /// A query that annotations of an entity give a name.
    fn named_query(&self, name: &str) -> Option<(String, bool)> {
        self.sources.iter().enumerate().find_map(|(i, s)| {
            s.facts.classes.iter().enumerate().find_map(|(j, c)| {
                c.anns
                    .iter()
                    .filter(|a| matches!(a.name.as_str(), "NamedQuery" | "NamedNativeQuery"))
                    .find(|a| a.text(&["name"]).is_some_and(|t| t.0 == name))
                    .and_then(|a| {
                        let t = self.texts(Some((i, j)), a, &["query"]).into_iter().next()?;
                        Some((t, a.name == "NamedNativeQuery"))
                    })
            })
        })
    }

    fn written(
        &self,
        text: &str,
        native: bool,
        e: &Entity,
        id: ClassId,
        names: &[(String, &Param)],
        engine: &str,
    ) -> R<Query> {
        let mut notes = Vec::new();
        let text = tidy(&unescaped(text));
        let text = spring_parts(&text, &e.name, names, &mut notes)?;
        if native {
            let schema = e
                .schema
                .as_ref()
                .map_or(String::new(), |s| format!("{}.", s.text));
            let sql = text.replace("{h-schema}", &schema);
            let used: Vec<(String, Used)> = params_in(&sql)
                .into_iter()
                .map(|n| (n, Used::default()))
                .collect();
            return Ok(Query {
                from: "sql",
                jpql: None,
                params: self.asked(&used, names, id.0),
                sql,
                notes,
            });
        }
        let mut t = Translator::new(self, id.0, engine);
        let sql = t.query(&text)?;
        notes.extend(e.notes.iter().cloned());
        Ok(Query {
            from: "jpql",
            sql: layout(&sql),
            params: self.asked(&t.used, names, id.0),
            jpql: Some(text),
            notes,
        })
    }

    /// A query in the words of the entities, written by the person.
    ///
    /// # Errors
    /// Why it is not translated.
    pub fn free_query(&self, source: usize, text: &str, engine: &str, keep: bool) -> R<Query> {
        let mut notes = Vec::new();
        let text = spring_parts(&tidy(&unescaped(text)), "", &[], &mut notes)?;
        let mut t = Translator::new(self, source, engine);
        t.keep_all = keep;
        let sql = t.query(&text)?;
        Ok(Query {
            from: "jpql",
            sql: layout(&sql),
            params: self.asked(&t.used, &[], source),
            jpql: Some(text),
            notes,
        })
    }

    fn asked(
        &self,
        used: &[(String, Used)],
        names: &[(String, &Param)],
        source: usize,
    ) -> Vec<Asked> {
        used.iter()
            .map(|(n, u)| {
                let p = names.iter().find(|(x, _)| x == n).map(|x| x.1);
                let ty = p.map(|p| &p.ty);
                let many = ty
                    .is_some_and(|t| MANY.contains(&t.name.as_str()) || t.full.ends_with("[]"))
                    || p.is_some_and(|p| p.anns.is_empty() && p.ty.full.contains("..."));
                let one = ty.map(|t| if many { t.args.last().unwrap_or(t) } else { t });
                let class = one.and_then(|t| self.resolve(source, &t.full));
                let constants = class
                    .and_then(|c| self.class(c))
                    .filter(|c| c.kind == "enum")
                    .map(|c| c.constants.clone())
                    .unwrap_or_else(|| u.constants.clone());
                let entity = class.filter(|c| self.is_entity(*c));
                Asked {
                    name: n.clone(),
                    ty: match (ty, entity.and_then(|e| self.class(e))) {
                        (_, Some(c)) => format!("id of {}", c.simple()),
                        (Some(t), None) => shown(t),
                        (None, None) => String::new(),
                    },
                    many,
                    text: one.is_some_and(|t| t.name == "String")
                        || !constants.is_empty() && u.stored != "number",
                    choices: constants
                        .iter()
                        .enumerate()
                        .map(|(i, c)| {
                            (
                                c.clone(),
                                if u.stored == "number" {
                                    i.to_string()
                                } else {
                                    c.clone()
                                },
                            )
                        })
                        .collect(),
                }
            })
            .collect()
    }
}

/// `:name` in SQL, each once; not those in a text, nor `::type`.
fn params_in(sql: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut quote: Option<char> = None;
    let mut before = ' ';
    for (i, c) in sql.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if matches!(c, '\'' | '"' | '`') => quote = Some(c),
            None if c == ':' && before != ':' => {
                let n: String = sql
                    .get(i + 1..)
                    .unwrap_or_default()
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if !n.is_empty()
                    && !n.starts_with(|c: char| c.is_ascii_digit())
                    && !out.contains(&n)
                {
                    out.push(n);
                }
            }
            None => {}
        }
        before = c;
    }
    out
}

/// What Spring puts in before the query is one: `#{#entityName}`, `?1` as the
/// name of the parameter, `:#{…}` as something that is asked.
fn spring_parts(
    text: &str,
    entity: &str,
    names: &[(String, &Param)],
    notes: &mut Vec<String>,
) -> R<String> {
    let mut out = String::new();
    let mut quote = false;
    let mut i = 0;
    while let Some(c) = text.get(i..).and_then(|r| r.chars().next()) {
        let rest = text.get(i..).unwrap_or_default();
        if c == '\'' {
            quote = !quote;
        }
        if !quote {
            if let Some(tail) = rest.strip_prefix("#{") {
                let end = tail.find('}').ok_or("An expression of Spring has no end")?;
                let inner = tail.get(..end).unwrap_or_default().trim();
                if inner.trim_start_matches('#') != "entityName" || entity.is_empty() {
                    return Err(format!("`#{{{inner}}}` is worked out by Spring only"));
                }
                out.push_str(entity);
                i += 2 + end + 1;
                continue;
            }
            if let Some(tail) = rest
                .strip_prefix(":#{")
                .or_else(|| rest.strip_prefix("?#{"))
            {
                let end = tail.find('}').ok_or("An expression of Spring has no end")?;
                let inner = tail.get(..end).unwrap_or_default().trim();
                let name: String = inner
                    .trim_start_matches('#')
                    .chars()
                    .map(|c| if c.is_alphanumeric() { c } else { '_' })
                    .collect();
                let name = name.trim_matches('_').to_owned();
                if !names.iter().any(|(n, _)| *n == name) {
                    notes.push(format!(
                        "`{name}` stands for `{inner}`, which Spring works out"
                    ));
                }
                out.push(':');
                out.push_str(&name);
                i += 3 + end + 1;
                continue;
            }
            if let Some(tail) = rest.strip_prefix('?') {
                let n: String = tail.chars().take_while(char::is_ascii_digit).collect();
                if let Ok(at) = n.parse::<usize>() {
                    out.push(':');
                    match at.checked_sub(1).and_then(|a| names.get(a)) {
                        Some((name, _)) => out.push_str(name),
                        None => out.push_str(&format!("p{at}")),
                    }
                    i += 1 + n.len();
                    continue;
                }
            }
        }
        out.push(c);
        i += c.len_utf8();
    }
    Ok(out)
}

/// A long line in lines, one for each part of it.
#[must_use]
pub fn layout(sql: &str) -> String {
    if sql.contains("\nwhere") || sql.contains("\nfrom") || sql.contains("\nset") {
        return sql.to_owned();
    }
    let mut out = String::new();
    let (mut deep, mut quote) = (0_i32, false);
    for (i, c) in sql.char_indices() {
        match c {
            '\'' => quote = !quote,
            '(' if !quote => deep += 1,
            ')' if !quote => deep -= 1,
            ' ' if !quote && deep == 0 => {
                let rest = sql.get(i + 1..).unwrap_or_default();
                if [
                    "from ",
                    "where ",
                    "group by ",
                    "having ",
                    "order by ",
                    "set ",
                ]
                .iter()
                .any(|w| rest.starts_with(w))
                    && !sql.starts_with("delete ") | rest.starts_with("where ")
                {
                    out.push('\n');
                    continue;
                }
            }
            _ => {}
        }
        out.push(c);
    }
    out
}

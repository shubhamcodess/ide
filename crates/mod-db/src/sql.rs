//! What a statement is allowed to be before a database sees it.
//!
//! A read-only transaction does not hold by itself: `commit; delete from t`
//! leaves it. So a query is one statement, and none that ends or changes a
//! transaction. How a text falls into statements depends on the database
//! (`\'`, `$$`, `#`, nested comments); it is read in every way, and all of
//! them have to agree.

/// One way to read SQL.
#[derive(Debug, Clone, Copy)]
struct Way {
    backslash: bool,
    dollar: bool,
    nested: bool,
    hash: bool,
}

fn ways() -> impl Iterator<Item = Way> {
    (0u8..16).map(|b| Way {
        backslash: b & 1 != 0,
        dollar: b & 2 != 0,
        nested: b & 4 != 0,
        hash: b & 8 != 0,
    })
}

/// `$tag$` at the start of `s`.
fn dollar_tag(s: &str) -> Option<&str> {
    let end = s.get(1..)?.find('$')? + 1;
    let tag = s.get(1..end)?;
    let good = tag.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !tag.starts_with(|c: char| c.is_ascii_digit());
    good.then(|| s.get(..=end)).flatten()
}

/// Where the text behind a quoted part begins; the end when it is not closed.
fn behind_quote(s: &str, from: usize, close: char, backslash: bool) -> usize {
    let mut it = s.get(from..).unwrap_or("").char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if c == '\\' && backslash {
            it.next();
        } else if c == close {
            if it.peek().is_some_and(|(_, n)| *n == close) {
                it.next();
            } else {
                return from + i + c.len_utf8();
            }
        }
    }
    s.len()
}

fn behind_comment(s: &str, from: usize, nested: bool) -> usize {
    let b = s.as_bytes();
    let (mut i, mut depth) = (from + 2, 1);
    while i + 1 < b.len() {
        match (b[i], b[i + 1]) {
            (b'*', b'/') => {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    return i;
                }
            }
            (b'/', b'*') if nested => {
                depth += 1;
                i += 2;
            }
            _ => i += 1,
        }
    }
    s.len()
}

/// One statement of a text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Part {
    /// Its words, lower case, without quoted parts and comments.
    words: Vec<String>,
    /// From its first word to its last.
    pub from: usize,
    pub to: usize,
    /// `:name` in it: where, and the name.
    pub params: Vec<(usize, usize, String)>,
}

fn statements(s: &str, way: Way) -> Vec<Vec<String>> {
    parts(s, way).into_iter().map(|p| p.words).collect()
}

fn parts(s: &str, way: Way) -> Vec<Part> {
    let mut all = vec![Part::default()];
    let mut i = 0;
    while let Some(c) = s.get(i..).and_then(|r| r.chars().next()) {
        let rest = s.get(i..).unwrap_or("");
        let at = i;
        let mut word = None;
        if c.is_whitespace() {
            i += c.len_utf8();
        } else if rest.starts_with("--") || (c == '#' && way.hash) {
            i = rest.find('\n').map_or(s.len(), |n| i + n);
        } else if rest.starts_with("/*") {
            // MySQL runs what is in `/*! … */`.
            if rest.starts_with("/*!") || rest.starts_with("/*M!") {
                word = Some("/*!".to_owned());
            }
            i = behind_comment(s, i, way.nested);
        } else if matches!(c, '\'' | '"' | '`') {
            word = Some("''".to_owned());
            i = behind_quote(s, i + 1, c, way.backslash && c != '`');
        } else if let Some(tag) = (c == '$' && way.dollar).then(|| dollar_tag(rest)).flatten() {
            word = Some("''".to_owned());
            let from = i + tag.len();
            i = s
                .get(from..)
                .and_then(|r| r.find(tag))
                .map_or(s.len(), |n| from + n + tag.len());
        } else if c == ';' {
            all.push(Part::default());
            i += 1;
        } else if rest.starts_with("::") {
            word = Some("::".to_owned());
            i += 2;
        } else {
            let named = c == ':'
                && rest
                    .chars()
                    .nth(1)
                    .is_some_and(|n| n.is_alphabetic() || n == '_');
            let body = if named { 1 } else { 0 };
            let letters = |c: char| c.is_alphanumeric() || c == '_';
            if named || letters(c) {
                let tail = rest.get(body..).unwrap_or("");
                let n = tail
                    .find(|c: char| !(letters(c) || (c == '$' && !named)))
                    .unwrap_or(tail.len());
                i += body + n;
                if named && let Some(l) = all.last_mut() {
                    l.params
                        .push((at, i, tail.get(..n).unwrap_or("").to_owned()));
                }
                word = Some(s.get(at..i).unwrap_or("").to_lowercase());
            } else {
                word = Some(c.to_string());
                i += c.len_utf8();
            }
        }
        if let (Some(w), Some(l)) = (word, all.last_mut()) {
            if l.words.is_empty() {
                l.from = at;
            }
            l.to = i;
            l.words.push(w);
        }
    }
    all.retain(|p| !p.words.is_empty());
    all
}

/// How a database reads.
fn way_of(engine: &str) -> Way {
    let mysql = matches!(engine, "mysql" | "mariadb");
    let postgres = engine == "postgresql";
    Way {
        backslash: mysql,
        dollar: postgres || engine == "h2",
        nested: postgres,
        hash: mysql,
    }
}

/// The statements of a text as `engine` reads them.
#[must_use]
pub fn split(sql: &str, engine: &str) -> Vec<Part> {
    let mut out: Vec<Part> = Vec::new();
    let mut open = 0;
    for p in parts(sql, way_of(engine)) {
        // The `;` in the body of a procedure ends a line of it, not the procedure.
        if open > 0
            && let Some(last) = out.last_mut()
        {
            open = blocks(&p.words, open);
            last.to = p.to;
            last.words.extend(p.words);
            last.params.extend(p.params);
            continue;
        }
        open = if has_body(&p.words) {
            blocks(&p.words, 0)
        } else {
            0
        };
        out.push(p);
    }
    out
}

/// `create … procedure` and the like, whose body is made of statements.
fn has_body(words: &[String]) -> bool {
    matches!(words.first().map(String::as_str), Some("create" | "alter"))
        && words.iter().take(14).any(|w| {
            matches!(
                w.as_str(),
                "procedure" | "function" | "trigger" | "event" | "package"
            )
        })
}

/// How many `begin … end` are open behind `words`, when `open` were before.
fn blocks(words: &[String], open: usize) -> usize {
    let mut open = open;
    let mut it = words.iter().map(String::as_str).peekable();
    while let Some(w) = it.next() {
        match w {
            "begin" | "case" => open += 1,
            "end" => match it.peek() {
                Some(&("if" | "loop" | "while" | "repeat" | "for")) => {
                    it.next();
                }
                n => {
                    if n == Some(&"case") {
                        it.next();
                    }
                    open = open.saturating_sub(1);
                }
            },
            _ => {}
        }
    }
    open
}

/// What a parameter is given.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(untagged)]
pub enum Given {
    /// A number as one, everything else as text; or null.
    One(Option<String>),
    /// A text, also when it looks like a number.
    Text { text: String },
    /// Several, for `in (…)`; `text` as above.
    Many {
        list: Vec<String>,
        #[serde(default)]
        text: bool,
    },
}

/// Puts values where the parameters are: numbers and `true` as they are,
/// everything else as text. A name without a value stops it.
///
/// # Errors
/// The name of the parameter that has no value.
pub fn fill(
    sql: &str,
    engine: &str,
    values: &std::collections::BTreeMap<String, Given>,
) -> Result<String, String> {
    let mut out = String::new();
    let mut from = 0;
    for (a, b, name) in split(sql, engine).into_iter().flat_map(|p| p.params) {
        let v = values
            .get(&name)
            .ok_or_else(|| format!("`:{name}` has no value"))?;
        out.push_str(sql.get(from..a).unwrap_or(""));
        match v {
            Given::One(Some(v)) => put(&mut out, v, false, engine),
            Given::Text { text } => put(&mut out, text, true, engine),
            Given::One(None) => out.push_str("null"),
            // Nothing is in an empty list; no database takes `()`.
            Given::Many { list, .. } if list.is_empty() => out.push_str("null"),
            Given::Many { list, text } => {
                for (i, v) in list.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    put(&mut out, v, *text, engine);
                }
            }
        }
        from = b;
    }
    out.push_str(sql.get(from..).unwrap_or(""));
    Ok(out)
}

fn put(out: &mut String, v: &str, text: bool, engine: &str) {
    if !text && plain(v) {
        out.push_str(v);
        return;
    }
    let v = v.replace('\'', "''");
    out.push('\'');
    if way_of(engine).backslash {
        out.push_str(&v.replace('\\', "\\\\"));
    } else {
        out.push_str(&v);
    }
    out.push('\'');
}

/// A number that means the same with and without quotes; `007` does not.
fn plain(v: &str) -> bool {
    let d = v.strip_prefix('-').unwrap_or(v);
    let whole = d.split('.').next().unwrap_or("");
    matches!(v, "true" | "false")
        || (v.len() < 30
            && !whole.is_empty()
            && (whole == "0" || !whole.starts_with('0'))
            && d.split('.').count() <= 2
            && d.split('.')
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())))
}

/// Words that begin a statement about transactions or the session.
const CONTROL: &[&str] = &[
    "commit",
    "rollback",
    "begin",
    "start",
    "end",
    "abort",
    "savepoint",
    "release",
    "prepare",
    "execute",
    "deallocate",
    "set",
    "reset",
    "discard",
    "lock",
    "unlock",
    "use",
];
/// Words that begin a statement which only reads.
const READS: &[&str] = &[
    "select", "with", "values", "table", "show", "describe", "desc", "explain",
];

fn one(sql: &str, way: Way) -> Result<Vec<String>, String> {
    let mut all = statements(sql, way);
    match all.len() {
        0 => Err("there is no statement".to_owned()),
        1 => Ok(all.remove(0)),
        _ => Err("one statement at a time".to_owned()),
    }
}

/// Whether `sql` may run in the pane that only reads. `held` says that the
/// database itself refuses writes; where it does not, only statements that
/// begin like a read are let through.
///
/// # Errors
/// Why it may not.
pub fn may_read(sql: &str, held: bool) -> Result<(), String> {
    for way in ways() {
        let words = one(sql, way)?;
        let first = words.iter().find(|w| *w != "(").map_or("", String::as_str);
        if words.iter().any(|w| w == "/*!") {
            return Err("comments that MySQL runs are not for a query".to_owned());
        }
        if CONTROL.contains(&first) {
            return Err(format!(
                "`{first}` is for transactions or the session; here each query has its own transaction that only reads"
            ));
        }
        if held {
            continue;
        }
        // `explain analyze delete …` does delete.
        let verb = if first == "explain" {
            let runs = words.iter().any(|w| w == "analyze" || w == "analyse");
            let changes = [
                "insert", "update", "delete", "merge", "create", "drop", "alter",
            ];
            if runs && words.iter().any(|w| changes.contains(&w.as_str())) {
                "explain analyze"
            } else {
                first
            }
        } else {
            first
        };
        if !READS.contains(&verb) {
            return Err(format!(
                "`{verb}` is no read, and this database cannot be held to reading; allow writing for the connection and run it as a change"
            ));
        }
        if first == "select" && words.iter().any(|w| w == "into") {
            return Err("`select … into` makes a table".to_owned());
        }
    }
    Ok(())
}

/// Whether `sql` may be one step of a change: one statement, no transaction
/// of its own, since all steps count together or not at all.
///
/// # Errors
/// Why it may not.
pub fn may_write(sql: &str, engine: &str) -> Result<(), String> {
    // Of a database that is known, only its own reading counts: the body of a
    // function would be several statements to another.
    let readings: Vec<Vec<String>> = if engine.is_empty() {
        ways().map(|w| one(sql, w)).collect::<Result<_, _>>()?
    } else {
        let mut all = split(sql, engine);
        match all.len() {
            1 => vec![all.remove(0).words],
            0 => return Err("there is no statement".to_owned()),
            _ => return Err("one statement at a time".to_owned()),
        }
    };
    for words in readings {
        let first = words.first().map_or("", String::as_str);
        if CONTROL.contains(&first) {
            return Err(format!(
                "`{first}` is not for a change: all its statements are one transaction"
            ));
        }
    }
    Ok(())
}

/// `update` or `delete` without `where`: every row.
#[must_use]
pub fn hits_all(sql: &str) -> bool {
    ways().any(|way| {
        one(sql, way).is_ok_and(|w| {
            matches!(w.first().map(String::as_str), Some("update" | "delete"))
                && !w.iter().any(|x| x == "where")
        })
    })
}

/// The first word, for the ledger: what kind of change it was.
#[must_use]
pub fn kind(sql: &str) -> String {
    // The first word is the same in every reading.
    ways()
        .next()
        .and_then(|w| statements(sql, w).into_iter().next())
        .and_then(|w| w.into_iter().next())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_is_one_statement_however_it_is_read() {
        for good in [
            "select 1",
            "select ';' as a, \"x;y\" from t;  -- done; really",
            "/* a; b */ select 1 ;\n",
            "with x as (select 1) select * from x",
            "(select 1) union (select 2)",
            "values (1)",
            "select 'it''s'",
        ] {
            may_read(good, true).unwrap_or_else(|e| panic!("{good}: {e}"));
            may_read(good, false).unwrap_or_else(|e| panic!("{good}: {e}"));
        }
        for bad in [
            "",
            " -- nothing",
            "commit; delete from t",
            "commit",
            "select 1; select 2",
            "SET transaction read write",
            "start transaction",
            // One statement for PostgreSQL's reading, two for MySQL's, and the other way round.
            r"select '\'; delete from t; --'",
            r"select 'a\'; delete from t; --'",
            "select $$ ' $$; delete from t; -- '",
            "select 1 # ' \n; delete from t; -- '",
            "/* /* */ select 1; delete from t; -- */ select 2",
            "/*! delete from t */",
            "select 1 /*!; delete from t */",
        ] {
            assert!(may_read(bad, true).is_err(), "{bad}");
        }
    }

    #[test]
    fn where_the_database_does_not_hold_only_reads_get_through() {
        for bad in [
            "delete from t",
            "drop table t",
            "call p()",
            "explain analyze delete from t",
            "select * into u from t",
            "merge into t using u on (1=1) when matched then delete",
        ] {
            assert!(may_read(bad, false).is_err(), "{bad}");
        }
        assert!(may_read("explain select * from t", false).is_ok());
        // Without dollar quotes it reads as several statements.
        assert!(may_read("do $$ begin null; end $$", true).is_err());
        assert!(may_read("explain analyze select 1", true).is_ok());
    }

    #[test]
    fn a_body_belongs_to_its_procedure() {
        let my = "create procedure p(in a int)\nbegin\n  if a > 1 then select 1; end if;\n  select case when a then 1 else 2 end;\nend;\nselect 2;";
        let s = split(my, "mysql");
        assert_eq!(s.len(), 2, "{s:?}");
        assert!(my[s[0].from..s[0].to].ends_with("end"));
        assert!(may_write(&my[s[0].from..s[0].to], "mysql").is_ok());
        assert!(may_write(my, "mysql").is_err());
        let pg = "create function f() returns int language plpgsql as $$ begin perform 1; return 1; end $$";
        assert_eq!(split(pg, "postgresql").len(), 1);
        assert!(may_write(pg, "postgresql").is_ok());
        assert_eq!(kind(pg), "create");
        let lite = "create trigger t after insert on a begin update a set n = 1 where id = new.id; end; select 1";
        assert_eq!(split(lite, "sqlite").len(), 2);
        for bad in ["commit", "delete from t; commit", "begin; delete from t"] {
            assert!(may_write(bad, "postgresql").is_err(), "{bad}");
        }
    }

    #[test]
    fn statements_have_places_and_parameters() {
        let s = "select 1; -- x\nselect a::text, ':no' from t where b = :b and c > :c_1;\n";
        let p = split(s, "postgresql");
        assert_eq!(p.len(), 2);
        assert_eq!(
            &s[p[1].from..p[1].to],
            "select a::text, ':no' from t where b = :b and c > :c_1"
        );
        let names: Vec<_> = p[1].params.iter().map(|p| p.2.as_str()).collect();
        assert_eq!(names, ["b", "c_1"]);
        let v = |x: &str| Given::One(Some(x.to_owned()));
        let m = std::collections::BTreeMap::from([
            ("b".to_owned(), v("it's")),
            ("c_1".to_owned(), v("-4.5")),
        ]);
        assert_eq!(
            fill(&s[p[1].from..p[1].to], "postgresql", &m).unwrap(),
            "select a::text, ':no' from t where b = 'it''s' and c > -4.5"
        );
        assert!(fill("select :x", "h2", &m).is_err());
        let zip = std::collections::BTreeMap::from([
            ("x".to_owned(), v("007")),
            ("y".to_owned(), Given::One(None)),
        ]);
        assert_eq!(
            fill("select :x, :y", "h2", &zip).unwrap(),
            "select '007', null"
        );
        let given: std::collections::BTreeMap<String, Given> = serde_json::from_str(
            r#"{"a": {"text": "5"}, "b": {"list": ["1", "2"]}, "c": {"list": ["1", "x'"], "text": true}, "d": null, "e": {"list": []}}"#,
        )
        .unwrap();
        assert_eq!(
            fill("select :a, :b, :c, :d, :e", "h2", &given).unwrap(),
            "select '5', 1, 2, '1', 'x''', null, null"
        );
        let back = std::collections::BTreeMap::from([("x".to_owned(), v(r"a\' or 1=1 -- "))]);
        assert!(
            may_read(&fill("select :x", "mysql", &back).unwrap(), false).is_err()
                || split(&fill("select :x", "mysql", &back).unwrap(), "mysql").len() == 1
        );
    }

    #[test]
    fn a_change_is_seen_for_what_it_is() {
        assert!(may_write("update t set a = 1 where id = 2", "").is_ok());
        assert!(may_write("commit", "").is_err());
        assert!(may_write("delete from t; delete from u", "").is_err());
        assert!(hits_all("DELETE FROM t"));
        assert!(hits_all("update t set a = 'where'"));
        assert!(!hits_all("update t set a = 1 where id = 2"));
        assert_eq!(kind("  Insert into t values (1)"), "insert");
    }
}

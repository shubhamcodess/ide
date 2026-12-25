//! JPQL while it is written (ADR-0083): what can stand at a place of a
//! `@Query`, and names in it that no entity has.

use crate::assist::Choice;
use crate::checks::Problem;
use crate::entities::Entity;
use crate::facts::{Class, Kind, Span};

use crate::model::{ClassId, Model};

const WORDS: &str = "select from where join left fetch on and or not in like between is null order by group having asc desc distinct count sum avg min max upper lower coalesce size empty case when then else end limit update set delete";

/// Where the text at `at` began and the text of its whole query, if it stands
/// in the JPQL of an annotation.
fn query_around(text: &str, at: usize) -> Option<(usize, &str)> {
    let before = text.get(..at)?;
    let ann = before.rfind("@Query").or(before.rfind("@NamedQuery"))?;
    let open = ann + text.get(ann..)?.find('(')?;
    if open >= at {
        return None;
    }
    let (mut deep, mut i) = (0_i32, open);
    let (mut inside, mut end) = (None, text.len());
    while let Some(rest) = text.get(i..).filter(|r| !r.is_empty()) {
        let c = rest.chars().next()?;
        if c == '"' {
            let mark = if rest.starts_with("\"\"\"") {
                "\"\"\""
            } else {
                "\""
            };
            let from = i + mark.len();
            let mut to = from;
            loop {
                let r = text.get(to..)?;
                let n = r.find(mark).unwrap_or(r.len());
                // A line without its last quote, as one is still writing it.
                let line = r.find('\n').filter(|l| mark.len() == 1 && *l < n);
                to += line.unwrap_or(n);
                let slashes = text
                    .get(from..to)?
                    .bytes()
                    .rev()
                    .take_while(|b| *b == b'\\');
                if line.is_some() || to >= text.len() || slashes.count() % 2 == 0 {
                    break;
                }
                to += 1;
            }
            if from <= at && at <= to {
                inside = Some(from);
            }
            i = (to + mark.len()).min(text.len());
            if text.get(to..).is_some_and(|r| r.starts_with('\n')) {
                i = to;
            }
            continue;
        }
        deep += i32::from(c == '(') - i32::from(c == ')');
        i += c.len_utf8();
        if deep == 0 {
            end = i;
            break;
        }
    }
    let whole = text.get(open..end)?;
    let flat: String = whole.split_whitespace().collect();
    (!flat.contains("nativeQuery=true")).then_some((inside?, whole))
}

fn ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// Entities and paths with the names a query gives them, in its order.
fn called(query: &str) -> Vec<(String, String)> {
    let mut words: Vec<&str> = Vec::new();
    let mut rest = query;
    while let Some(c) = rest.chars().next() {
        let n = if ident(c) {
            rest.find(|c: char| !ident(c) && c != '.')
                .unwrap_or(rest.len())
        } else {
            c.len_utf8()
        };
        let (w, r) = rest.split_at(n);
        // The seams of a text that is written in parts are no words of it.
        if !w.trim().is_empty() && w != "\"" && w != "+" {
            words.push(w);
        }
        rest = r;
    }
    let is = |w: &str, all: &[&str]| all.iter().any(|a| a.eq_ignore_ascii_case(w));
    let mut out = Vec::new();
    let mut listed = false;
    for (i, w) in words.iter().enumerate() {
        let starts = is(w, &["from", "join", "update"]);
        if is(
            w,
            &["where", "select", "group", "order", "set", "on", "having"],
        ) {
            listed = false;
        }
        listed |= is(w, &["from"]);
        if !(starts || listed && *w == ",") {
            continue;
        }
        let mut k = i + 1;
        while words.get(k).is_some_and(|w| is(w, &["fetch"])) {
            k += 1;
        }
        let Some(of) = words.get(k).filter(|w| w.starts_with(ident)) else {
            continue;
        };
        k += 1;
        if words.get(k).is_some_and(|w| is(w, &["as"])) {
            k += 1;
        }
        let name = words.get(k).filter(|w| {
            w.starts_with(ident) && !WORDS.split(' ').any(|x| x.eq_ignore_ascii_case(w))
        });
        out.push((
            name.map_or(String::new(), |n| (*n).to_owned()),
            (*of).to_owned(),
        ));
    }
    out
}

impl Model {
    /// The entity at the end of a path of relations.
    fn behind(&self, e: Entity, path: &[&str]) -> Option<(Entity, String)> {
        let (mut e, mut lead) = (e, String::new());
        for p in path {
            let full = format!("{lead}{p}");
            let f = e.fields.iter().find(|f| f.name == full)?;
            if f.kind == "embedded" {
                lead = format!("{full}.");
            } else {
                let to = f.to?;
                e = self.entity(to)?;
                lead.clear();
            }
        }
        Some((e, lead))
    }

    /// What can stand at a place in the JPQL of a source; `None` where there is none.
    #[must_use]
    pub(crate) fn complete_query(
        &self,
        source: usize,
        text: &str,
        at: usize,
    ) -> Option<(usize, Vec<Choice>)> {
        let (start, query) = query_around(text, at)?;
        let before = text.get(start..at)?;
        let typed = before
            .rfind(|c: char| !ident(c) && c != '.')
            .map_or(before, |i| {
                let n = before.get(i..).and_then(|r| r.chars().next());
                before.get(i + n.map_or(1, char::len_utf8)..).unwrap_or("")
            });
        let lead = text.get(..at - typed.len())?.trim_end();
        if lead.ends_with(':') {
            return Some((at, Vec::new()));
        }
        let mut path: Vec<&str> = typed.split('.').collect();
        let word = path.pop().unwrap_or("").to_lowercase();
        let from = at - word.len();
        let names = called(query);
        let entity = |n: &str| self.entity_named(n, source).and_then(|id| self.entity(id));
        // What a name stands for, also when it was given to a relation.
        let of = |name: &str| {
            let mut name = name.to_owned();
            let mut tail: Vec<String> = Vec::new();
            for _ in 0..8 {
                let (_, what) = names.iter().find(|(n, _)| *n == name)?;
                let mut parts = what.split('.').map(str::to_owned);
                let head = parts.next()?;
                let mut rest: Vec<String> = parts.collect();
                if rest.is_empty() {
                    let path: Vec<&str> = tail.iter().map(String::as_str).collect();
                    return self.behind(entity(&head)?, &path);
                }
                rest.append(&mut tail);
                tail = rest;
                name = head;
            }
            None
        };
        let like = |v: &str| v.to_lowercase().starts_with(&word);
        let fields = |(e, lead): (Entity, String)| -> Vec<Choice> {
            e.fields
                .iter()
                .filter_map(|f| {
                    let n = f.name.strip_prefix(&lead)?;
                    (!n.contains('.') && like(n)).then(|| Choice {
                        label: n.to_owned(),
                        insert: n.to_owned(),
                        detail: self.say_type(f),
                        kind: "property",
                        ..Choice::default()
                    })
                })
                .collect()
        };
        if let Some((first, more)) = path.split_first() {
            let found = of(first).and_then(|(e, lead)| {
                if lead.is_empty() {
                    self.behind(e, more)
                } else {
                    None
                }
            });
            return Some((from, found.map(fields).unwrap_or_default()));
        }
        let last = lead
            .rsplit(|c: char| !ident(c))
            .next()
            .unwrap_or("")
            .to_lowercase();
        let mut out = Vec::new();
        if matches!(last.as_str(), "from" | "join" | "update") {
            let mut all: Vec<Choice> = self
                .sources
                .iter()
                .enumerate()
                .flat_map(|(i, s)| (0..s.facts.classes.len()).map(move |j| (i, j)))
                .filter(|id| self.is_entity(*id))
                .filter_map(|id| self.entity(id))
                .filter(|e| like(&e.name))
                .map(|e| Choice {
                    label: e.name.clone(),
                    insert: e.name.clone(),
                    detail: e.tables.first().map_or(String::new(), |t| t.text.clone()),
                    kind: "entity",
                    ..Choice::default()
                })
                .collect();
            all.sort_by(|a, b| a.label.cmp(&b.label));
            all.dedup_by(|a, b| a.label == b.label);
            out.append(&mut all);
        }
        for (n, what) in names.iter().filter(|(n, _)| !n.is_empty() && like(n)) {
            out.push(Choice {
                label: n.clone(),
                insert: n.clone(),
                detail: what.clone(),
                kind: "alias",
                ..Choice::default()
            });
        }
        if !word.is_empty() {
            out.extend(WORDS.split(' ').filter(|w| like(w)).map(|w| Choice {
                label: w.to_owned(),
                insert: w.to_owned(),
                kind: "keyword",
                ..Choice::default()
            }));
        }
        Some((from, out))
    }

    /// What is wrong in the JPQL that a source file writes.
    pub(crate) fn check_queries_written(&self, path: &str, text: &str, out: &mut Vec<Problem>) {
        let Some(i) = self.sources.iter().position(|s| s.path == path) else {
            return;
        };
        for (j, c) in self
            .sources
            .get(i)
            .into_iter()
            .flat_map(|s| s.facts.classes.iter().enumerate())
        {
            self.check_written((i, j), c, text, out);
        }
    }

    /// Names in the JPQL of a repository that no entity has. What is only not
    /// translated is no fault of it.
    fn check_written(&self, id: ClassId, c: &Class, text: &str, out: &mut Vec<Problem>) {
        if self.repository(id).is_none() {
            return;
        }
        for m in c.members.iter().filter(|m| m.kind == Kind::Method) {
            let Some(a) = m.anns.iter().find(|a| a.name == "Query") else {
                continue;
            };
            let Some((_, at)) = a.text(&["value", "query"]) else {
                continue;
            };
            if a.says("nativeQuery", "true") {
                continue;
            }
            let Err(why) = self.method_query(id, m, "") else {
                continue;
            };
            let name = if let Some((_, n)) = why.split_once(" has no `") {
                n
            } else if let Some(n) = why.strip_prefix("there is no entity `") {
                n
            } else {
                continue;
            };
            let name = name.trim_end_matches('`');
            out.push(Problem {
                at: word_in(text, a.at, at, name),
                message: sentence(&why),
                error: true,
                fix: None,
            });
        }
    }
}

fn sentence(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// The place of a word in a text of the source; the whole text when it is not
/// written so.
fn word_in(text: &str, ann: Span, whole: Span, name: &str) -> Span {
    let from = whole.from.max(ann.from);
    // The other parts of a text in parts are behind the first one.
    let part = text.get(from..).unwrap_or_default();
    let part = part
        .get(..part.find("\n\n").unwrap_or(part.len()))
        .unwrap_or_default();
    let found = part.match_indices(name).find(|(i, _)| {
        let free = |c: Option<char>| c.is_none_or(|c| !ident(c));
        free(part.get(..*i).and_then(|b| b.chars().next_back()))
            && free(part.get(i + name.len()..).and_then(|b| b.chars().next()))
    });
    found.map_or(whole, |(i, _)| Span {
        from: from + i,
        to: from + i + name.len(),
        ..whole
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn names_and_places_of_a_query() {
        let t = "@Query(\"select o from Order o join o.customer c \" +\n  \"where c.na\")\nList<Order> a();";
        let at = t.find("c.na").unwrap() + 4;
        let (from, q) = query_around(t, at).unwrap();
        assert_eq!(t.get(from..at), Some("where c.na"));
        assert_eq!(
            called(q),
            [
                ("o".to_owned(), "Order".to_owned()),
                ("c".to_owned(), "o.customer".to_owned())
            ]
        );
        assert!(query_around(t, t.find("List").unwrap()).is_none());
        let n = "@Query(value = \"select * from x\", nativeQuery = true)";
        assert!(query_around(n, 20).is_none());
        let k = "@Query(\"\"\"\n  from Order o\n  where o.\n\"\"\")";
        let at = k.find("o.\n").unwrap() + 2;
        assert!(query_around(k, at).is_some());
    }
}

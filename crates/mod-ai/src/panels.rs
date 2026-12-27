//! Panels (ADR-0124): an answer that is a small screen. An agent describes it
//! with parts we have; nothing of what it sends is ever run or drawn as markup.

use serde_json::{Map, Value, json};

/// The tools of this group show something to the person.
pub(crate) const GROUP: &str = "panels";

const PARTS: usize = 12;
const ROWS: usize = 200;
const COLUMNS: usize = 12;
const POINTS: usize = 500;
const SERIES: usize = 5;
const FEW: usize = 12;
const WORDS: usize = 400;
const TEXT: usize = 4000;
const STATES: &[&str] = &["good", "warn", "bad", "busy", "off"];
const FIELDS: &[&str] = &["text", "number", "choice", "yes"];

type R<T> = Result<T, String>;

fn short(v: &Value, most: usize) -> Option<String> {
    let t = match v {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => if *b { "yes" } else { "no" }.to_owned(),
        _ => return None,
    };
    let kept = |c: &char| !c.is_control() || *c == '\n';
    Some(t.chars().filter(kept).take(most).collect())
}

/// One thing of a list, by the names it may have.
struct One<'a> {
    of: &'a str,
    map: &'a Map<String, Value>,
}

impl One<'_> {
    fn must(&self, key: &str) -> R<String> {
        self.may(key)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| format!("each of `{}` needs `{key}`", self.of))
    }
    fn may(&self, key: &str) -> Option<String> {
        self.map.get(key).and_then(|v| short(v, WORDS))
    }
    /// One of these words, or none.
    fn word(&self, key: &str, of: &[&str]) -> R<Option<String>> {
        match self.may(key).filter(|t| !t.is_empty()) {
            Some(w) if !of.contains(&w.as_str()) => {
                Err(format!("`{key}` is one of {}, not `{w}`", of.join(", ")))
            }
            w => Ok(w),
        }
    }
}

fn list<'a>(v: &'a Value, of: &str, most: usize) -> R<&'a Vec<Value>> {
    let l = v
        .as_array()
        .filter(|l| !l.is_empty())
        .ok_or_else(|| format!("`{of}` is a list with something in it"))?;
    if l.len() > most {
        return Err(format!("`{of}` has {}, at most {most} fit", l.len()));
    }
    Ok(l)
}

fn each(v: &Value, of: &str, most: usize, make: impl Fn(One<'_>) -> R<Value>) -> R<Value> {
    list(v, of, most)?
        .iter()
        .map(|x| {
            let map = x
                .as_object()
                .ok_or_else(|| format!("each of `{of}` is an object"))?;
            make(One { of, map })
        })
        .collect::<R<Vec<_>>>()
        .map(Value::Array)
}

fn texts(v: &Value, of: &str, most: usize) -> R<Vec<String>> {
    list(v, of, most)?
        .iter()
        .map(|t| short(t, WORDS).ok_or_else(|| format!("`{of}` is a list of texts")))
        .collect()
}

fn table(v: &Value) -> R<Value> {
    let columns = texts(&v["columns"], "columns", COLUMNS)?;
    let rows = list(&v["rows"], "rows", ROWS)?
        .iter()
        .map(|row| {
            let row = row.as_array().filter(|r| r.len() == columns.len());
            let row = row.ok_or_else(|| {
                format!(
                    "each row is a list of {} values, one for each column",
                    columns.len()
                )
            })?;
            row.iter()
                .map(|cell| match cell {
                    Value::Null => Ok(json!("")),
                    // A number stays one, so that it can be sorted as such.
                    Value::Number(_) => Ok(cell.clone()),
                    Value::Object(map) => {
                        let one = One { of: "rows", map };
                        let state = one.word("state", STATES)?;
                        Ok(json!({ "text": one.must("text")?, "state": state }))
                    }
                    v => short(v, WORDS)
                        .map(Value::String)
                        .ok_or_else(|| "a cell is a text, a number or {text, state}".to_owned()),
                })
                .collect::<R<Vec<_>>>()
        })
        .collect::<R<Vec<_>>>()?;
    Ok(json!({ "columns": columns, "rows": rows }))
}

fn chart(v: &Value) -> R<Value> {
    let kind = v["kind"].as_str().unwrap_or("bars");
    if !["bars", "line"].contains(&kind) {
        return Err("`kind` of a chart is `bars` or `line`".to_owned());
    }
    let x = texts(&v["x"], "x", if kind == "bars" { 40 } else { POINTS })?;
    let series = each(&v["series"], "series", SERIES, |s| {
        let values = s.map.get("values").and_then(Value::as_array);
        let values =
            values.filter(|l| l.len() == x.len() && l.iter().all(|n| n.is_number() || n.is_null()));
        let values = values.ok_or_else(|| {
            format!(
                "`values` is a list of {} numbers, one for each of `x`",
                x.len()
            )
        })?;
        Ok(json!({ "name": s.must("name")?, "values": values }))
    })?;
    let unit = short(&v["unit"], 20).unwrap_or_default();
    Ok(json!({ "kind": kind, "x": x, "series": series, "unit": unit }))
}

fn form(v: &Value) -> R<Value> {
    let fields = each(&v["fields"], "fields", FEW, |f| {
        let kind = f.word("kind", FIELDS)?.unwrap_or_else(|| "text".to_owned());
        let options = match f.map.get("options") {
            Some(o) if kind == "choice" => texts(o, "options", 40)?,
            _ if kind == "choice" => return Err("a `choice` needs `options`".to_owned()),
            _ => Vec::new(),
        };
        Ok(
            json!({ "label": f.must("label")?, "kind": kind, "options": options, "value": f.may("value") }),
        )
    })?;
    let say = short(&v["say"], WORDS).filter(|t| !t.is_empty());
    let say = say.ok_or("a `form` needs `say`: what the person says with these values")?;
    Ok(json!({ "fields": fields, "say": say }))
}

fn part(v: &Value) -> R<Value> {
    let known = "text, figures, table, chart, states, steps, buttons or form";
    let one = v.as_object().filter(|m| m.len() == 1);
    let (name, v) = one
        .and_then(|m| m.iter().next())
        .ok_or_else(|| format!("each part is an object with one name: {known}"))?;
    let made = match name.as_str() {
        "text" => short(v, TEXT)
            .filter(|t| !t.is_empty())
            .map(Value::String)
            .ok_or("`text` is a text")?,
        "figures" => each(v, name, FEW, |f| {
            Ok(json!({
                "label": f.must("label")?, "value": f.must("value")?,
                "note": f.may("note"), "state": f.word("state", STATES)?,
            }))
        })?,
        "table" => table(v)?,
        "chart" => chart(v)?,
        "states" => each(v, name, 60, |s| {
            Ok(json!({
                "name": s.must("name")?, "note": s.may("note"),
                "state": s.word("state", STATES)?.ok_or("each of `states` needs `state`")?,
            }))
        })?,
        "steps" => each(v, name, 40, |s| {
            Ok(json!({ "text": s.must("text")?, "state": s.word("state", STATES)? }))
        })?,
        "buttons" => each(v, name, 6, |b| {
            Ok(json!({ "label": b.must("label")?, "say": b.must("say")? }))
        })?,
        "form" => form(v)?,
        _ => return Err(format!("there is no part `{name}`; there are {known}")),
    };
    Ok(json!({ "kind": name, "of": made }))
}

/// What an agent described, as it can be drawn; what is wrong is said so that
/// the agent can put it right.
pub(crate) fn read(args: &Map<String, Value>) -> R<(String, Vec<Value>)> {
    let title = args.get("title").and_then(|t| short(t, 120));
    let title = title.filter(|t| !t.is_empty()).ok_or("`title` is empty")?;
    let parts = list(args.get("parts").unwrap_or(&Value::Null), "parts", PARTS)?;
    let parts = parts
        .iter()
        .enumerate()
        .map(|(i, p)| part(p).map_err(|e| format!("part {}: {e}", i + 1)))
        .collect::<R<Vec<_>>>()?;
    Ok((title, parts))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(parts: &Value) -> R<Vec<Value>> {
        let args = json!({ "title": "Pods", "parts": parts });
        read(args.as_object().ok_or("")?).map(|(_, p)| p)
    }

    #[test]
    fn known_parts_are_taken_as_they_are_meant() -> R<()> {
        let p = said(&json!([
            { "figures": [{ "label": "Up", "value": 3, "state": "good" }] },
            { "table": { "columns": ["Pod", "MB"], "rows": [["a", 12.5], [{ "text": "b", "state": "bad" }, null]] } },
            { "chart": { "kind": "line", "x": ["1", "2"], "series": [{ "name": "ms", "values": [1, null] }] } },
            { "form": { "say": "Scale it", "fields": [{ "label": "Copies", "kind": "number", "value": 2 }] } },
        ]))?;
        assert_eq!(p[0]["of"][0]["value"], "3");
        assert_eq!(p[1]["of"]["rows"][0][1], 12.5);
        assert_eq!(p[1]["of"]["rows"][1][0]["state"], "bad");
        assert_eq!(p[3]["of"]["fields"][0]["value"], "2");
        Ok(())
    }

    #[test]
    fn what_is_wrong_is_said() {
        for (parts, word) in [
            (json!([]), "something in it"),
            (json!([{ "html": "<b>" }]), "no part `html`"),
            (
                json!([{ "table": { "columns": ["a", "b"], "rows": [["1"]] } }]),
                "2 values",
            ),
            (
                json!([{ "chart": { "x": ["a"], "series": [{ "name": "n", "values": ["1"] }] } }]),
                "1 numbers",
            ),
            (
                json!([{ "states": [{ "name": "a", "state": "green" }] }]),
                "one of good",
            ),
            (json!([{ "buttons": [{ "label": "Go" }] }]), "needs `say`"),
        ] {
            let e = said(&parts).err().unwrap_or_default();
            assert!(e.contains(word), "{e}");
        }
    }
}

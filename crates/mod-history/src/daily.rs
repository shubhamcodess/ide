//! The daily update: a day's recorded work, grouped by repository, put into
//! a template the user can change.

use serde_json::{Value, json};
use time::format_description::FormatItem;
use time::macros::format_description;
use time::{Date, Duration, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};

/// Template used when neither the request nor the `history.daily_template`
/// setting gives one. Placeholders: `{date}`, `{done}`, `{notes}`, `{next}`,
/// `{blockers}`.
pub const DEFAULT_TEMPLATE: &str = "Update for {date}\n\nDone:\n{done}\n\nNotes:\n{notes}\n\nNext:\n{next}\n\nBlockers:\n{blockers}\n";

const DAY: &[FormatItem<'static>] = format_description!("[year]-[month]-[day]");
const LEDGER_TS: &[FormatItem<'static>] =
    format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z");

/// Start and end (exclusive) of a local day, in the ledger's timestamp
/// format, so they compare as text against `ts`.
///
/// # Errors
/// A date that is not `YYYY-MM-DD`, or an offset beyond ±18 hours.
pub fn window(date: Option<&str>, offset_minutes: i32) -> Result<(String, String, String), String> {
    let out_of_range = || format!("utc offset {offset_minutes} minutes is out of range");
    if offset_minutes.abs() > 18 * 60 {
        return Err(out_of_range());
    }
    let offset = UtcOffset::from_whole_seconds(offset_minutes * 60).map_err(|_| out_of_range())?;
    let day = match date {
        Some(d) => {
            Date::parse(d, DAY).map_err(|_| format!("`{d}` is not a date like 2026-12-16"))?
        }
        None => OffsetDateTime::now_utc().to_offset(offset).date(),
    };
    let start = PrimitiveDateTime::new(day, Time::MIDNIGHT)
        .assume_offset(offset)
        .to_offset(UtcOffset::UTC);
    let end = start + Duration::days(1);
    let fmt = |t: OffsetDateTime| t.format(LEDGER_TS).map_err(|e| e.to_string());
    let label = day.format(DAY).map_err(|e| e.to_string())?;
    Ok((label, fmt(start)?, fmt(end)?))
}

/// The done list: entries grouped by repository in the order each repository
/// was first worked on, repeated lines folded into one with a count.
#[must_use]
pub fn group(entries: &[Value]) -> Vec<Value> {
    let mut groups: Vec<(String, Vec<(String, usize)>)> = Vec::new();
    for e in entries {
        let repo = e
            .get("repo")
            .and_then(Value::as_str)
            .unwrap_or("Other")
            .to_owned();
        let Some(line) = e.get("summary").and_then(Value::as_str) else {
            continue;
        };
        let idx = match groups.iter().position(|(r, _)| *r == repo) {
            Some(i) => i,
            None => {
                groups.push((repo, Vec::new()));
                groups.len() - 1
            }
        };
        let items = &mut groups[idx].1;
        match items.iter_mut().find(|(l, _)| l == line) {
            Some(item) => item.1 += 1,
            None => items.push((line.to_owned(), 1)),
        }
    }
    groups
        .into_iter()
        .map(|(repo, items)| {
            let items: Vec<String> = items
                .into_iter()
                .map(|(l, n)| if n > 1 { format!("{l} (x{n})") } else { l })
                .collect();
            json!({ "repo": repo, "items": items })
        })
        .collect()
}

fn bullets(lines: &[String]) -> String {
    if lines.is_empty() {
        "- None".to_owned()
    } else {
        lines
            .iter()
            .map(|l| format!("- {l}"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn note_lines(notes: &[Value]) -> Vec<String> {
    notes
        .iter()
        .filter_map(|n| {
            let body = n.get("body").and_then(Value::as_str)?;
            Some(match n.get("repo").and_then(Value::as_str) {
                Some(r) => format!("{r}: {body}"),
                None => body.to_owned(),
            })
        })
        .collect()
}

/// Fills the template.
#[must_use]
pub fn render(
    template: &str,
    date: &str,
    done: &[Value],
    notes: &[Value],
    next: &[Value],
    blockers: &[Value],
) -> String {
    let mut lines = Vec::new();
    for g in done {
        let repo = g.get("repo").and_then(Value::as_str).unwrap_or("Other");
        lines.push(format!("{repo}:"));
        for item in g
            .get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(i) = item.as_str() {
                lines.push(format!("  - {i}"));
            }
        }
    }
    let done_text = if lines.is_empty() {
        "- None".to_owned()
    } else {
        lines.join("\n")
    };
    // One pass, so text inside a filled section is never treated as a
    // placeholder.
    let values = [
        ("{date}", date.to_owned()),
        ("{done}", done_text),
        ("{notes}", bullets(&note_lines(notes))),
        ("{next}", bullets(&note_lines(next))),
        ("{blockers}", bullets(&note_lines(blockers))),
    ];
    let mut out = String::with_capacity(template.len() + 256);
    let mut rest = template;
    'outer: while !rest.is_empty() {
        if rest.starts_with('{') {
            for (key, value) in &values {
                if let Some(after) = rest.strip_prefix(key) {
                    out.push_str(value);
                    rest = after;
                    continue 'outer;
                }
            }
        }
        let mut chars = rest.chars();
        if let Some(c) = chars.next() {
            out.push(c);
        }
        rest = chars.as_str();
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn window_follows_the_offset() {
        let (d, a, b) = window(Some("2026-12-16"), 330).unwrap();
        assert_eq!(d, "2026-12-16");
        assert_eq!(a, "2026-12-15T18:30:00.000Z");
        assert_eq!(b, "2026-12-16T18:30:00.000Z");
        let (_, a, _) = window(Some("2026-12-16"), -300).unwrap();
        assert_eq!(a, "2026-12-16T05:00:00.000Z");
        assert!(window(Some("16/12/2026"), 0).is_err());
        assert!(window(None, 19 * 60).is_err());
    }

    #[test]
    fn groups_and_renders() {
        let entries = vec![
            json!({ "repo": "acme/pay", "summary": "Committed a1: PAY-1 retry" }),
            json!({ "repo": "acme/ledger", "summary": "Pushed main" }),
            json!({ "repo": "acme/pay", "summary": "Pushed main" }),
            json!({ "repo": "acme/pay", "summary": "Pushed main" }),
        ];
        let done = group(&entries);
        assert_eq!(
            done[0]["items"],
            json!(["Committed a1: PAY-1 retry", "Pushed main (x2)"])
        );
        let notes = vec![json!({ "body": "has {done} inside", "repo": "acme/pay" })];
        let text = render(
            "{date}|{done}|{notes}|{next}|{x}",
            "D",
            &done,
            &notes,
            &[],
            &[],
        );
        assert_eq!(
            text,
            "D|acme/pay:\n  - Committed a1: PAY-1 retry\n  - Pushed main (x2)\nacme/ledger:\n  - Pushed main|- acme/pay: has {done} inside|- None|{x}"
        );
    }
}

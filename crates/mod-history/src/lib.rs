//! Built-in module for work history (northstar §9.4, Phase 4).
//!
//! It reads the ledger through its own projection: every event that carries
//! a `summary` (git operations and others) or is one of a few well-known
//! events becomes a line of history with its workspace, repository, branch
//! and ticket. On top of that it keeps work notes and writes a daily update
//! from a day's lines and notes through a template the user can change.
//!
//! Only the public plugin contract is used (rule M2).

mod daily;
mod projection;
mod ticket;

use std::sync::Arc;

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub use daily::DEFAULT_TEMPLATE;
pub use projection::HistoryProjector;
pub use ticket::ticket;

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "history.timeline",
    "history.note.add",
    "history.note.delete",
    "history.notes",
    "history.daily",
];

/// Kinds of work note.
pub const NOTE_KINDS: &[&str] = &["note", "next", "blocker"];

type R<T> = Result<T, PluginError>;

fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

fn params<T: DeserializeOwned>(v: Value) -> R<T> {
    let v = if v.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        v
    };
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

/// Filters shared by the timeline and the notes.
#[derive(Debug, Default, Deserialize)]
struct Filter {
    #[serde(default)]
    ws: Option<String>,
    #[serde(default)]
    repo: Option<String>,
    #[serde(default)]
    ticket: Option<String>,
    /// Ledger timestamps (`2026-12-16T09:00:00.000Z`) or plain dates.
    #[serde(default)]
    since: Option<String>,
    #[serde(default)]
    until: Option<String>,
    #[serde(default)]
    limit: Option<u32>,
    #[serde(default)]
    kind: Option<String>,
    /// Include lines whose operation was later undone.
    #[serde(default)]
    include_undone: bool,
}

impl Filter {
    fn sql(&self, args: &mut Vec<Value>) -> String {
        let mut sql = String::new();
        let mut add = |clause: &str, v: &str| {
            args.push(json!(v));
            sql.push_str(&clause.replace('?', &format!("?{}", args.len())));
        };
        if let Some(v) = &self.ws {
            add(" AND ws = ?", v);
        }
        if let Some(v) = &self.repo {
            add(" AND repo = ? COLLATE NOCASE", v);
        }
        if let Some(v) = &self.ticket {
            add(" AND ticket = ? COLLATE NOCASE", v);
        }
        if let Some(v) = &self.since {
            add(" AND ts >= ?", v);
        }
        if let Some(v) = &self.until {
            add(" AND ts < ?", v);
        }
        sql
    }

    fn limit(&self) -> u32 {
        self.limit.unwrap_or(200).clamp(1, 5000)
    }
}

async fn entries(ctx: &ModuleContext, f: &Filter, order: &str) -> R<Vec<Value>> {
    let mut args = Vec::new();
    let mut sql = "SELECT seq, ts, ws, module, type, repo, branch, ticket, summary, undone_by
                   FROM history_entries WHERE 1=1"
        .to_owned();
    sql.push_str(&f.sql(&mut args));
    if !f.include_undone {
        sql.push_str(" AND undone_by IS NULL AND type <> 'git.undone'");
    }
    sql.push_str(&format!(" ORDER BY seq {order} LIMIT {}", f.limit()));
    ctx.query(&sql, args).await
}

async fn notes(ctx: &ModuleContext, f: &Filter, order: &str) -> R<Vec<Value>> {
    let mut args = Vec::new();
    let mut sql =
        "SELECT id, ts, ws, repo, ticket, kind, body FROM history_notes WHERE 1=1".to_owned();
    sql.push_str(&f.sql(&mut args));
    if let Some(k) = &f.kind {
        args.push(json!(k));
        sql.push_str(&format!(" AND kind = ?{}", args.len()));
    }
    sql.push_str(&format!(" ORDER BY id {order} LIMIT {}", f.limit()));
    ctx.query(&sql, args).await
}

/// A plain date in `since`/`until` means the start of that day in UTC.
fn widen(v: &mut Option<String>) {
    if let Some(s) = v
        && s.len() == 10
    {
        s.push_str("T00:00:00.000Z");
    }
}

#[derive(Debug, Deserialize)]
struct NoteAdd {
    body: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    ws: Option<String>,
    #[serde(default)]
    repo: Option<String>,
    #[serde(default)]
    ticket: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Daily {
    #[serde(default)]
    date: Option<String>,
    #[serde(default)]
    utc_offset_minutes: Option<i32>,
    #[serde(default)]
    ws: Option<String>,
    #[serde(default)]
    template: Option<String>,
}

/// The history module.
#[derive(Debug, Default)]
pub struct HistoryModule;

impl HistoryModule {
    /// A fresh module.
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    /// The module and its projector, ready to register.
    #[must_use]
    pub fn bundle() -> (Arc<dyn Module>, Vec<Box<dyn core_state::Projector>>) {
        (Arc::new(Self::new()), vec![Box::new(HistoryProjector)])
    }
}

#[async_trait]
impl Module for HistoryModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.history".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(1),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["panel:history", "command:history.*"]),
            },
            permissions: plugin_sdk::Permissions::default(),
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: strings(&["history.*"]),
            },
        }
    }

    async fn invoke(&self, ctx: &ModuleContext, command: &str, p: Value) -> R<Value> {
        match command {
            "history.timeline" => {
                let mut f: Filter = params(p)?;
                widen(&mut f.since);
                widen(&mut f.until);
                let e = entries(ctx, &f, "DESC").await?;
                let n = notes(ctx, &f, "DESC").await?;
                Ok(json!({ "entries": e, "notes": n }))
            }
            "history.notes" => {
                let mut f: Filter = params(p)?;
                widen(&mut f.since);
                widen(&mut f.until);
                Ok(json!({ "notes": notes(ctx, &f, "DESC").await? }))
            }
            "history.note.add" => {
                let q: NoteAdd = params(p)?;
                let body = q.body.trim();
                if body.is_empty() {
                    return Err(fail("a note needs some text"));
                }
                let kind = q.kind.as_deref().unwrap_or("note");
                if !NOTE_KINDS.contains(&kind) {
                    return Err(fail(format!(
                        "kind must be one of {}",
                        NOTE_KINDS.join(", ")
                    )));
                }
                let id = ctx
                    .record(
                        "history.note.added",
                        q.ws.clone(),
                        json!({ "body": body, "kind": kind, "ws": q.ws, "repo": q.repo, "ticket": q.ticket }),
                    )
                    .await?;
                Ok(json!({ "id": id }))
            }
            "history.note.delete" => {
                let id = p
                    .get("id")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| fail("`id` is required"))?;
                let found = ctx
                    .query(
                        "SELECT id FROM history_notes WHERE id = ?1",
                        vec![json!(id)],
                    )
                    .await?;
                if found.is_empty() {
                    return Err(fail(format!("there is no note {id}")));
                }
                let seq = ctx
                    .record("history.note.deleted", None, json!({ "id": id }))
                    .await?;
                Ok(json!({ "deleted": id, "seq": seq }))
            }
            "history.daily" => {
                let q: Daily = params(p)?;
                let offset = q
                    .utc_offset_minutes
                    .or_else(|| {
                        ctx.setting("history.utc_offset_minutes")
                            .and_then(|v| v.as_i64())
                            .and_then(|v| i32::try_from(v).ok())
                    })
                    .unwrap_or(0);
                let (date, since, until) =
                    daily::window(q.date.as_deref(), offset).map_err(fail)?;
                let template = q
                    .template
                    .or_else(|| {
                        ctx.setting("history.daily_template")
                            .and_then(|v| v.as_str().map(str::to_owned))
                    })
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| DEFAULT_TEMPLATE.to_owned());
                let f = Filter {
                    ws: q.ws,
                    since: Some(since.clone()),
                    until: Some(until.clone()),
                    limit: Some(5000),
                    ..Filter::default()
                };
                let done = daily::group(&entries(ctx, &f, "ASC").await?);
                let all = notes(ctx, &f, "ASC").await?;
                let of = |k: &str| -> Vec<Value> {
                    all.iter()
                        .filter(|n| n.get("kind").and_then(Value::as_str) == Some(k))
                        .cloned()
                        .collect()
                };
                let (n, next, blockers) = (of("note"), of("next"), of("blocker"));
                let text = daily::render(&template, &date, &done, &n, &next, &blockers);
                Ok(json!({
                    "date": date, "from": since, "until": until, "text": text,
                    "done": done, "notes": n, "next": next, "blockers": blockers,
                }))
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}

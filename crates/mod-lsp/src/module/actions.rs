//! Code-changing commands: code actions (quick fixes, refactors, source
//! actions), rename, extract, organise imports, format, and a preview of
//! what an edit leaves behind. Every command answers with an edit; none
//! writes a file (ADR-0020).

use std::collections::BTreeMap;

use super::{Inner, PluginError, Server, fail, file, find_root, lock, path_to_uri};
use crate::edit;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;

/// A position or a range (`end_*` default to the start).
#[derive(Debug, Deserialize)]
pub(super) struct RangeParams {
    path: PathBuf,
    line: u32,
    character: u32,
    #[serde(default)]
    end_line: Option<u32>,
    #[serde(default)]
    end_character: Option<u32>,
    /// Code action kinds to ask for (`quickfix`, `refactor.extract`, ...).
    #[serde(default)]
    only: Option<Vec<String>>,
}

impl RangeParams {
    fn range(&self) -> Value {
        json!({
            "start": { "line": self.line, "character": self.character },
            "end": {
                "line": self.end_line.unwrap_or(self.line),
                "character": self.end_character.unwrap_or(self.character),
            },
        })
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct ResolveParams {
    path: PathBuf,
    action: Value,
}

#[derive(Debug, Deserialize)]
pub(super) struct RenameParams {
    path: PathBuf,
    line: u32,
    character: u32,
    #[serde(default)]
    new_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct ExtractParams {
    #[serde(flatten)]
    at: RangeParams,
    /// `variable`, `constant`, `field` or `method`.
    what: String,
    /// Replace every occurrence of the expression (variables and
    /// constants; default true).
    #[serde(default)]
    all: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub(super) struct FileParams {
    path: PathBuf,
}

#[derive(Debug, Deserialize)]
pub(super) struct FormatParams {
    path: PathBuf,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    character: Option<u32>,
    #[serde(default)]
    end_line: Option<u32>,
    #[serde(default)]
    end_character: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub(super) struct ApplyParams {
    edit: Value,
    /// path → current unsaved text; other files are read from disk.
    #[serde(default)]
    texts: BTreeMap<String, String>,
}

fn edit_err(e: edit::EditError) -> PluginError {
    fail(e.to_string())
}

/// One code action (or bare command) as `{title, kind, preferred,
/// disabled, has_edit, command, action}`; `action` is the server's own
/// object, passed back unchanged to `lsp.resolve_action`.
fn summary(a: &Value) -> Value {
    let bare = a.get("command").is_some_and(Value::is_string);
    let command = if bare {
        a.get("command").cloned()
    } else {
        a.pointer("/command/command").cloned()
    };
    json!({
        "title": a.get("title"),
        "kind": if bare { Value::Null } else { a.get("kind").cloned().unwrap_or(Value::Null) },
        "preferred": a.get("isPreferred").and_then(Value::as_bool).unwrap_or(false),
        "disabled": a.pointer("/disabled/reason"),
        "has_edit": a.get("edit").is_some(),
        "command": command,
        "action": a,
    })
}

fn kind_of(a: &Value) -> &str {
    a.get("kind").and_then(Value::as_str).unwrap_or_default()
}

/// `kind` is `want` or a sub-kind of it (`refactor.extract` covers
/// `refactor.extract.variable`).
fn kind_in(kind: &str, want: &str) -> bool {
    kind == want || kind.strip_prefix(want).is_some_and(|r| r.starts_with('.'))
}

/// Whether a range (`{start, end}` with lines) touches lines `a..=b`.
fn touches(range: &Value, a: u64, b: u64) -> bool {
    let s = range.pointer("/start/line").and_then(Value::as_u64);
    let e = range.pointer("/end/line").and_then(Value::as_u64);
    matches!((s, e), (Some(s), Some(e)) if s <= b && e >= a)
}

impl Inner {
    /// The raw code actions for a range, with the diagnostics there.
    async fn raw_actions(
        &self,
        server: &Server,
        uri: &str,
        q: &RangeParams,
    ) -> Result<Vec<Value>, PluginError> {
        let (a, b) = (
            u64::from(q.line),
            u64::from(q.end_line.unwrap_or(q.line).max(q.line)),
        );
        let diags: Vec<Value> = lock(&server.pushed)
            .diagnostics
            .get(uri)
            .and_then(|(_, d)| d.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter(|d| d.get("range").is_some_and(|r| touches(r, a, b)))
            .collect();
        let mut context = json!({ "diagnostics": diags, "triggerKind": 1 });
        if let Some(only) = &q.only {
            context["only"] = json!(only);
        }
        let r = self
            .request(
                server,
                "textDocument/codeAction",
                json!({ "textDocument": { "uri": uri }, "range": q.range(), "context": context }),
            )
            .await?;
        let list = r.as_array().cloned().unwrap_or_default();
        // Servers may answer with more than asked; keep what was asked.
        Ok(match &q.only {
            Some(only) => list
                .into_iter()
                .filter(|a| {
                    a.get("command").is_some_and(Value::is_string)
                        || only.iter().any(|w| kind_in(kind_of(a), w))
                })
                .collect(),
            None => list,
        })
    }

    pub(super) async fn code_actions(&self, q: RangeParams) -> Result<Value, PluginError> {
        let (server, uri) = self.ensure_open(&q.path).await?;
        let list = self.raw_actions(&server, &uri, &q).await?;
        let actions: Vec<Value> = list.iter().map(summary).collect();
        Ok(json!({ "actions": actions }))
    }

    /// The edit a code action makes: its own edit, the edit `codeAction/
    /// resolve` fills in, the edit JDT LS passes to its client command
    /// `java.apply.workspaceEdit`, and the edits the server sends back while
    /// one of its own commands runs. A command only a client could run is
    /// returned unrun.
    async fn edit_of(&self, server: &Server, action: Value) -> Result<Value, PluginError> {
        let mut a = action;
        let is_bare = a.get("command").is_some_and(Value::is_string);
        let can_resolve = server
            .caps
            .pointer("/codeActionProvider/resolveProvider")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        // Servers mark actions whose edit they fill in later with `data`.
        if !is_bare && a.get("edit").is_none() && a.get("data").is_some() && can_resolve {
            let r = self
                .request(server, "codeAction/resolve", a.clone())
                .await?;
            if r.is_object() {
                a = r;
            }
        }
        if let Some(reason) = a.pointer("/disabled/reason").and_then(Value::as_str) {
            return Err(fail(format!("this action is not available: {reason}")));
        }
        let mut edits = Vec::new();
        if let Some(e) = a.get("edit") {
            edits.push(edit::normalize(e).map_err(edit_err)?);
        }
        let command = if is_bare {
            Some(a.clone())
        } else {
            a.get("command").cloned()
        };
        let mut result = Value::Null;
        let mut unrun = Value::Null;
        if let Some(cmd) = command {
            let name = cmd
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let args = cmd.get("arguments").cloned().unwrap_or(json!([]));
            let server_runs = server
                .caps
                .pointer("/executeCommandProvider/commands")
                .and_then(Value::as_array)
                .is_some_and(|l| l.iter().any(|c| c.as_str() == Some(name.as_str())));
            if name == "java.apply.workspaceEdit" {
                for e in args.as_array().map(Vec::as_slice).unwrap_or_default() {
                    edits.push(edit::normalize(e).map_err(edit_err)?);
                }
            } else if server_runs {
                let _one = server.exec.lock().await;
                lock(&server.pushed).capture = Some(Vec::new());
                let r = self
                    .request(
                        server,
                        "workspace/executeCommand",
                        json!({ "command": name, "arguments": args }),
                    )
                    .await;
                let captured = lock(&server.pushed).capture.take().unwrap_or_default();
                result = r?;
                for e in &captured {
                    edits.push(edit::normalize(e).map_err(edit_err)?);
                }
            } else if !name.is_empty() {
                unrun = json!({ "command": name, "arguments": args });
            }
        }
        Ok(json!({
            "title": a.get("title"),
            "edit": edit::merge(&edits),
            "result": result,
            "client_command": unrun,
        }))
    }

    pub(super) async fn resolve_action(&self, q: ResolveParams) -> Result<Value, PluginError> {
        let (server, _) = self.ensure_open(&q.path).await?;
        self.edit_of(&server, q.action).await
    }

    pub(super) async fn rename(&self, q: RenameParams) -> Result<Value, PluginError> {
        let (server, uri) = self.ensure_open(&q.path).await?;
        let at = json!({
            "textDocument": { "uri": uri },
            "position": { "line": q.line, "character": q.character },
        });
        let prepare = server
            .caps
            .pointer("/renameProvider/prepareProvider")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut target = json!({ "range": null, "placeholder": null });
        if prepare {
            let r = self
                .request(&server, "textDocument/prepareRename", at.clone())
                .await?;
            if r.is_null() {
                return Err(fail("there is nothing to rename here"));
            }
            target = if r.get("start").is_some() {
                json!({ "range": r, "placeholder": null })
            } else {
                json!({ "range": r.get("range"), "placeholder": r.get("placeholder") })
            };
        }
        let Some(name) = q.new_name else {
            return Ok(target);
        };
        let name = name.trim();
        if name.is_empty() {
            return Err(fail("the new name is empty"));
        }
        let mut req = at;
        req["newName"] = json!(name);
        let r = self.request(&server, "textDocument/rename", req).await?;
        if r.is_null() {
            return Err(fail("the language server made no change for this rename"));
        }
        let edit = edit::normalize(&r).map_err(edit_err)?;
        Ok(json!({ "range": target["range"], "edit": edit }))
    }

    pub(super) async fn extract(&self, q: ExtractParams) -> Result<Value, PluginError> {
        let kind = match q.what.as_str() {
            "variable" => "refactor.extract.variable",
            "constant" => "refactor.extract.constant",
            "field" => "refactor.extract.field",
            "method" => "refactor.extract.function",
            other => {
                return Err(fail(format!(
                    "cannot extract `{other}`: use variable, constant, field or method"
                )));
            }
        };
        let mut at = q.at;
        at.only = Some(vec![kind.to_owned()]);
        let (server, uri) = self.ensure_open(&at.path).await?;
        let list: Vec<Value> = self
            .raw_actions(&server, &uri, &at)
            .await?
            .into_iter()
            .filter(|a| kind_in(kind_of(a), kind) && a.get("disabled").is_none())
            .collect();
        if list.is_empty() {
            return Err(fail(format!(
                "the language server offers no extract {} for this selection",
                q.what
            )));
        }
        // JDT LS offers "... (replace all occurrences)" beside the single one.
        let all = q.all.unwrap_or(true);
        let pick = list
            .iter()
            .position(|a| {
                let t = a.get("title").and_then(Value::as_str).unwrap_or_default();
                t.contains("all occurrences") == all
            })
            .unwrap_or(0);
        let alternatives: Vec<Value> = list
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != pick)
            .map(|(_, a)| summary(a))
            .collect();
        let chosen = list.into_iter().nth(pick).unwrap_or(Value::Null);
        let mut out = self.edit_of(&server, chosen).await?;
        out["alternatives"] = json!(alternatives);
        Ok(out)
    }

    pub(super) async fn organize_imports(&self, q: FileParams) -> Result<Value, PluginError> {
        let at = RangeParams {
            path: q.path,
            line: 0,
            character: 0,
            end_line: None,
            end_character: None,
            only: Some(vec!["source.organizeImports".to_owned()]),
        };
        let (server, uri) = self.ensure_open(&at.path).await?;
        let list = self.raw_actions(&server, &uri, &at).await?;
        let Some(action) = list
            .into_iter()
            .find(|a| kind_in(kind_of(a), "source.organizeImports"))
        else {
            return Ok(json!({ "title": null, "edit": edit::merge(&[]) }));
        };
        self.edit_of(&server, action).await
    }

    pub(super) async fn format(&self, q: FormatParams) -> Result<Value, PluginError> {
        let path = file(&q.path)?;
        let root = find_root(&path);
        let explicit = self
            .ctx()?
            .setting("lsp.java.format_profile")
            .and_then(|v| v.as_str().map(str::to_owned));
        let profile = if path.extension().is_some_and(|e| e == "java") {
            crate::format::java_profile(&root, explicit.as_deref())
        } else {
            None
        };
        let (options, from) = crate::format::options(&path, &root, profile.as_ref());
        let (server, uri) = self.ensure_open(&path).await?;
        let (method, mut req) = match q.line {
            Some(line) => (
                "textDocument/rangeFormatting",
                json!({ "range": {
                    "start": { "line": line, "character": q.character.unwrap_or(0) },
                    "end": {
                        "line": q.end_line.unwrap_or(line),
                        "character": q.end_character.unwrap_or(u32::MAX / 2),
                    },
                }}),
            ),
            None => ("textDocument/formatting", json!({})),
        };
        req["textDocument"] = json!({ "uri": uri });
        req["options"] = options.clone();
        let r = self.request(&server, method, req).await?;
        let edits = r.as_array().cloned().unwrap_or_default();
        let edit = edit::normalize(&json!({ "changes": { path_to_uri(&path): edits } }))
            .map_err(edit_err)?;
        Ok(json!({
            "edit": edit,
            "options": options,
            "options_from": from,
            "formatter": profile.map(|p| p.source),
        }))
    }
}

pub(super) async fn apply_edit(q: ApplyParams) -> Result<Value, PluginError> {
    tokio::task::spawn_blocking(move || edit::preview(&q.edit, &q.texts))
        .await
        .map_err(|e| fail(e.to_string()))?
        .map_err(edit_err)
}

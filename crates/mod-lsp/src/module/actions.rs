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
    /// Also rename usages in the other repositories of this workspace folder.
    #[serde(default)]
    workspace: Option<PathBuf>,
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

/// `lsp.change_signature`: without `change`, the method's current signature;
/// with it, the edit that gives the method the new one.
#[derive(Debug, Deserialize)]
pub(super) struct SignatureParams {
    path: PathBuf,
    line: u32,
    character: u32,
    #[serde(default)]
    change: Option<SignatureChange>,
}

/// The new signature. Parameters are listed in their new order; one that
/// already existed keeps its `original_index`, a new one has none and needs
/// a `default_value` for the existing callers.
#[derive(Debug, Deserialize)]
pub(super) struct SignatureChange {
    name: String,
    modifier: String,
    return_type: String,
    parameters: Vec<SignatureParam>,
    #[serde(default)]
    exceptions: Vec<String>,
    /// Keep the old signature as a method that calls the new one.
    #[serde(default)]
    delegate: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct SignatureParam {
    #[serde(rename = "type")]
    ty: String,
    name: String,
    #[serde(default)]
    default_value: Option<String>,
    #[serde(default)]
    original_index: Option<u32>,
}

/// `lsp.completion_resolve`: an item of the latest `lsp.completion` list.
#[derive(Debug, Deserialize)]
pub(super) struct CompletionPick {
    path: PathBuf,
    index: usize,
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

/// Whether a completion has no text of its own: the server writes it, with
/// its import and brackets, through the item's command.
pub(super) fn written_by_server(item: &Value) -> bool {
    item.pointer("/textEdit/newText").and_then(Value::as_str) == Some("")
        && item
            .pointer("/command/command")
            .is_some_and(Value::is_string)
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

/// JDT LS runs some refactorings as a command the client sends back with
/// `java/getRefactorEdit`: `java.action.applyRefactoringCommand` with
/// arguments `[name, CodeActionParams, ...]`.
const REFACTOR_COMMAND: &str = "java.action.applyRefactoringCommand";

/// `(name, context, rest)` when a command is one of those.
fn refactor_command(cmd: &Value) -> Option<(&str, &Value, &[Value])> {
    if cmd.get("command").and_then(Value::as_str) != Some(REFACTOR_COMMAND) {
        return None;
    }
    let args = cmd.get("arguments")?.as_array()?;
    let name = args.first()?.as_str()?;
    let context = args.get(1)?;
    Some((name, context, args.get(2..).unwrap_or_default()))
}

/// The server's change-signature details as the method's current signature.
fn signature_of(info: &Value) -> Value {
    let params: Vec<Value> = info
        .get("parameters")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .enumerate()
        .map(|(i, p)| {
            json!({
                "type": p.get("type"),
                "name": p.get("name"),
                "original_index": p.get("originalIndex").and_then(Value::as_u64).unwrap_or(i as u64),
            })
        })
        .collect();
    let exceptions: Vec<Value> = info
        .get("exceptions")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|e| e.get("type").cloned())
        .collect();
    json!({
        "name": info.get("methodName"),
        "modifier": info.get("modifier"),
        "return_type": info.get("returnType"),
        "parameters": params,
        "exceptions": exceptions,
    })
}

/// The eight `commandArguments` JDT LS takes for `changeSignature`, in its
/// order: method handle, delegate, name, modifier, return type, parameters,
/// exceptions, preview.
fn signature_arguments(info: &Value, c: &SignatureChange) -> Result<Value, PluginError> {
    let handle = info
        .get("methodIdentifier")
        .and_then(Value::as_str)
        .ok_or_else(|| fail("the language server did not identify the method"))?;
    let old = info
        .get("parameters")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let mut params = Vec::with_capacity(c.parameters.len());
    for p in &c.parameters {
        let (ty, name) = (p.ty.trim(), p.name.trim());
        if ty.is_empty() || name.is_empty() {
            return Err(fail("every parameter needs a type and a name"));
        }
        let index = match p.original_index {
            Some(i) if (i as usize) < old => i64::from(i),
            Some(i) => return Err(fail(format!("there is no parameter {}", i + 1))),
            None => {
                if p.default_value
                    .as_deref()
                    .is_none_or(|v| v.trim().is_empty())
                {
                    return Err(fail(format!(
                        "the new parameter `{name}` needs a value for the existing callers"
                    )));
                }
                // ParameterInfo.INDEX_FOR_ADDED in Eclipse.
                -1
            }
        };
        params.push(json!({
            "type": ty,
            "name": name,
            "defaultValue": p.default_value.as_deref().map_or("null", str::trim),
            "originalIndex": index,
        }));
    }
    let exceptions: Vec<Value> = c
        .exceptions
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .map(|t| json!({ "type": t, "typeHandleIdentifier": null }))
        .collect();
    if c.name.trim().is_empty() || c.return_type.trim().is_empty() {
        return Err(fail("the method needs a name and a return type"));
    }
    Ok(json!([
        handle,
        c.delegate,
        c.name.trim(),
        c.modifier.trim(),
        c.return_type.trim(),
        params,
        exceptions,
        false,
    ]))
}

impl Inner {
    /// Asks JDT LS for the edit of a refactoring it runs as a command
    /// (`java/getRefactorEdit`), formatted like the repository.
    async fn refactor_edit(
        &self,
        server: &Server,
        command: &str,
        context: &Value,
        arguments: Value,
    ) -> Result<Value, PluginError> {
        let path = context
            .pointer("/textDocument/uri")
            .and_then(Value::as_str)
            .and_then(core_lsp::uri_to_path)
            .ok_or_else(|| fail("the refactoring names no file"))?;
        let ctx = self.ctx()?;
        let usual = crate::style::indent(&|k| ctx.setting(k));
        let (options, _) = crate::format::options(&path, &find_root(&path), None, usual);
        let r = self
            .request(
                server,
                "java/getRefactorEdit",
                json!({
                    "command": command,
                    "context": context,
                    "options": options,
                    "commandArguments": arguments,
                }),
            )
            .await?;
        if let Some(msg) = r.get("errorMessage").and_then(Value::as_str) {
            return Err(fail(msg.to_owned()));
        }
        let edit = r
            .get("edit")
            .filter(|e| !e.is_null())
            .ok_or_else(|| fail("the language server made no change for this refactoring"))?;
        Ok(json!({
            "edit": edit::normalize(edit).map_err(edit_err)?,
            // JDT LS may ask to rename what it just made (`java.action.rename`).
            "follow_up": r.get("command").cloned().unwrap_or(Value::Null),
        }))
    }

    /// What else a completion changes when it is picked: usually the import
    /// of the type it names (`additionalTextEdits`, filled in by
    /// `completionItem/resolve`), as `doc.edit` edits from the end of the file.
    /// Runs a command on the server and takes the edits it asks for, and where
    /// it puts the cursor after them, instead of having them made.
    async fn run_command(
        &self,
        server: &Server,
        command: &Value,
    ) -> Result<(Value, Vec<Value>, Value), PluginError> {
        let _one = server.exec.lock().await;
        {
            let mut pushed = lock(&server.pushed);
            pushed.capture = Some(Vec::new());
            pushed.cursor = None;
        }
        let r = self
            .request(
                server,
                "workspace/executeCommand",
                json!({
                    "command": command.get("command"),
                    "arguments": command.get("arguments").cloned().unwrap_or_else(|| json!([])),
                }),
            )
            .await;
        let mut pushed = lock(&server.pushed);
        let captured = pushed.capture.take().unwrap_or_default();
        let cursor = pushed.cursor.take().unwrap_or(Value::Null);
        drop(pushed);
        Ok((r?, captured, cursor))
    }

    pub(super) async fn completion_resolve(&self, q: CompletionPick) -> Result<Value, PluginError> {
        let (server, uri) = self.ensure_open(&q.path).await?;
        let item = lock(&server.completions)
            .get(q.index)
            .cloned()
            .ok_or_else(|| fail("that completion is no longer offered; complete again"))?;
        if written_by_server(&item) {
            let (_, captured, cursor) = self.run_command(&server, &item["command"]).await?;
            let mut sets = Vec::with_capacity(captured.len());
            for e in &captured {
                sets.push(edit::normalize(e).map_err(edit_err)?);
            }
            let edits = edit::merge(&sets)
                .pointer("/changes/0/edits")
                .cloned()
                .unwrap_or_else(|| json!([]));
            let cursor = cursor
                .get("line")
                .map(|line| json!({ "line": line, "col": cursor["character"] }));
            return Ok(json!({ "edits": edits, "cursor": cursor }));
        }
        let resolves = server
            .caps
            .pointer("/completionProvider/resolveProvider")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let item = if item.get("additionalTextEdits").is_none() && resolves {
            self.request(&server, "completionItem/resolve", item)
                .await?
        } else {
            item
        };
        let extra = item
            .get("additionalTextEdits")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if extra.is_empty() {
            return Ok(json!({ "edits": [] }));
        }
        let set = edit::normalize(&json!({ "changes": { uri: extra } })).map_err(edit_err)?;
        let edits = set
            .pointer("/changes/0/edits")
            .cloned()
            .unwrap_or_else(|| json!([]));
        Ok(json!({ "edits": edits }))
    }

    /// The method's current signature, or the edit for a new one.
    pub(super) async fn change_signature(&self, q: SignatureParams) -> Result<Value, PluginError> {
        let at = RangeParams {
            path: q.path,
            line: q.line,
            character: q.character,
            end_line: None,
            end_character: None,
            only: Some(vec!["refactor".to_owned()]),
        };
        let (server, uri) = self.ensure_open(&at.path).await?;
        let list = self.raw_actions(&server, &uri, &at).await?;
        let found = list.iter().find_map(|a| {
            let cmd = if a.get("command").is_some_and(Value::is_string) {
                a
            } else {
                a.get("command")?
            };
            match refactor_command(cmd) {
                Some(("changeSignature", context, rest)) => {
                    Some((context.clone(), rest.first().cloned()))
                }
                _ => None,
            }
        });
        let Some((context, Some(info))) = found else {
            return Err(fail("there is no method signature to change here"));
        };
        let Some(change) = q.change else {
            return Ok(json!({ "signature": signature_of(&info) }));
        };
        let args = signature_arguments(&info, &change)?;
        self.refactor_edit(&server, "changeSignature", &context, args)
            .await
    }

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
            .and_then(|d| d.list.as_array().cloned())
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
        let mut follow_up = Value::Null;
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
            if let Some((refactor, context, rest)) = refactor_command(&cmd) {
                if refactor == "changeSignature" {
                    // Needs the new signature from the person: `lsp.change_signature`.
                    unrun = json!({ "command": "changeSignature", "arguments": [] });
                } else {
                    let r = self
                        .refactor_edit(server, refactor, context, json!(rest))
                        .await?;
                    edits.push(r["edit"].clone());
                    follow_up = r["follow_up"].clone();
                }
            } else if name == "java.apply.workspaceEdit" {
                for e in args.as_array().map(Vec::as_slice).unwrap_or_default() {
                    edits.push(edit::normalize(e).map_err(edit_err)?);
                }
            } else if server_runs {
                let (r, captured, _) = self
                    .run_command(server, &json!({ "command": name, "arguments": args }))
                    .await?;
                result = r;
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
            "follow_up": follow_up,
        }))
    }

    pub(super) async fn resolve_action(&self, q: ResolveParams) -> Result<Value, PluginError> {
        let (server, _) = self.ensure_open(&q.path).await?;
        self.edit_of(&server, q.action).await
    }

    pub(super) async fn rename(
        &self,
        ctx: &plugin_sdk::ModuleContext,
        q: RenameParams,
    ) -> Result<Value, PluginError> {
        // What the other language declares is renamed there.
        let mut q = q;
        if let Some((path, line, character)) =
            self.declared_elsewhere(&q.path, q.line, q.character).await
        {
            let written = super::interop::name_at(&q.path, q.line, q.character);
            if q.new_name.is_none() {
                return Ok(json!({ "range": null, "placeholder": written }));
            }
            // `getTotal` in Java is `total` in Kotlin.
            let there = super::interop::name_at(&path, line, character);
            if let (Some(written), Some(there)) = (written, there) {
                q.new_name = q
                    .new_name
                    .map(|n| super::interop::spelled_there(&written, &there, n.trim()));
            }
            (q.path, q.line, q.character) = (path, line, character);
        }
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
        let both = self
            .rename_both(&q.path, q.line, q.character, name, false)
            .await?;
        let mut edit = if let Some(edit) = both {
            edit
        } else {
            let mut req = at;
            req["newName"] = json!(name);
            match self.request(&server, "textDocument/rename", req).await {
                Ok(r) if r.is_null() => {
                    return Err(fail("the language server made no change for this rename"));
                }
                Ok(r) => {
                    let edit = edit::normalize(&r).map_err(edit_err)?;
                    match self
                        .rename_in_kotlin(&q.path, q.line, q.character, name)
                        .await?
                    {
                        Some(kotlin) => edit::merge(&[edit, kotlin]),
                        None => edit,
                    }
                }
                Err(e) => self
                    .rename_both(&q.path, q.line, q.character, name, true)
                    .await?
                    .ok_or(e)?,
            }
        };
        let mut skipped = Vec::new();
        if let Some(ws) = &q.workspace
            && let Some(origin) = self.origin(&q.path, q.line, q.character).await?
        {
            let more = self.across(ctx, ws, &origin).await?;
            skipped = more.skipped;
            if !more.locations.is_empty() {
                let extra = super::across::rename_changes(&more.locations, name);
                edit = edit::merge(&[edit, extra]);
            }
        }
        Ok(json!({ "range": target["range"], "edit": edit, "skipped": skipped }))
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

    /// How a file is to be indented, by its repository or else the person:
    /// for a file without code yet. Starts nothing.
    pub(super) fn indent(&self, q: &FormatParams) -> Result<Value, PluginError> {
        let path = file(&q.path)?;
        let (options, _, _) = self.layout_of(&path)?;
        Ok(options)
    }

    /// The formatting options of a file and where they come from.
    fn layout_of(
        &self,
        path: &std::path::Path,
    ) -> Result<(Value, Value, Option<String>), PluginError> {
        let ctx = self.ctx()?;
        let root = find_root(path);
        let explicit = ctx
            .setting("lsp.java.format_profile")
            .and_then(|v| v.as_str().map(str::to_owned));
        let profile = if path.extension().is_some_and(|e| e == "java") {
            crate::format::java_profile(&root, explicit.as_deref())
        } else {
            None
        };
        let usual = crate::style::indent(&|k| ctx.setting(k));
        let (options, from) = crate::format::options(path, &root, profile.as_ref(), usual);
        Ok((options, from, profile.map(|p| p.source)))
    }

    pub(super) async fn format(&self, q: FormatParams) -> Result<Value, PluginError> {
        let path = file(&q.path)?;
        let (options, from, source) = self.layout_of(&path)?;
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
            "formatter": source,
        }))
    }
}

pub(super) async fn apply_edit(q: ApplyParams) -> Result<Value, PluginError> {
    tokio::task::spawn_blocking(move || {
        // Edits name files by their real path; the editor may know them through
        // a link (`/var` is `/private/var` on macOS).
        let texts: BTreeMap<String, String> = q
            .texts
            .into_iter()
            .map(|(p, t)| {
                let real =
                    std::fs::canonicalize(&p).map_or(p, |c| c.to_string_lossy().into_owned());
                (real, t)
            })
            .collect();
        edit::preview(&q.edit, &texts)
    })
    .await
    .map_err(|e| fail(e.to_string()))?
    .map_err(edit_err)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn info() -> Value {
        json!({
            "methodIdentifier": "=demo/src<p{A.java[A~issue~QString;~J",
            "modifier": "public",
            "returnType": "Refund",
            "methodName": "issue",
            "parameters": [
                { "type": "String", "name": "orderId", "defaultValue": "null", "originalIndex": 0 },
                { "type": "long", "name": "amount", "defaultValue": "null", "originalIndex": 1 },
            ],
            "exceptions": [{ "type": "java.io.IOException", "typeHandleIdentifier": "x" }],
        })
    }

    fn change(params: Value) -> SignatureChange {
        serde_json::from_value(json!({
            "name": "issue", "modifier": "public", "return_type": "Refund", "parameters": params,
        }))
        .unwrap()
    }

    #[test]
    fn refactor_commands_are_recognised() {
        let cmd = json!({ "command": REFACTOR_COMMAND, "arguments": ["extractField", { "c": 1 }, "constructor"] });
        let (name, context, rest) = refactor_command(&cmd).unwrap();
        assert_eq!(name, "extractField");
        assert_eq!(context, &json!({ "c": 1 }));
        assert_eq!(rest, [json!("constructor")]);
        assert!(refactor_command(&json!({ "command": "java.apply.workspaceEdit" })).is_none());
        assert!(
            refactor_command(&json!({ "command": REFACTOR_COMMAND, "arguments": ["x"] })).is_none()
        );
    }

    #[test]
    fn current_signature_is_read() {
        let s = signature_of(&info());
        assert_eq!(s["name"], "issue");
        assert_eq!(s["return_type"], "Refund");
        assert_eq!(
            s["parameters"][1],
            json!({ "type": "long", "name": "amount", "original_index": 1 })
        );
        assert_eq!(s["exceptions"], json!(["java.io.IOException"]));
    }

    #[test]
    fn new_signature_becomes_eight_arguments() {
        let c = change(json!([
            { "type": "long", "name": "cents", "original_index": 1 },
            { "type": "String", "name": "orderId", "original_index": 0 },
            { "type": "Currency", "name": "currency", "default_value": " Currency.EUR " },
        ]));
        let a = signature_arguments(&info(), &c).unwrap();
        let a = a.as_array().unwrap();
        assert_eq!(a.len(), 8);
        assert_eq!(a[0], info()["methodIdentifier"]);
        assert_eq!(a[1], false);
        assert_eq!(
            a[5][0],
            json!({ "type": "long", "name": "cents", "defaultValue": "null", "originalIndex": 1 })
        );
        assert_eq!(a[5][2]["originalIndex"], -1);
        assert_eq!(a[5][2]["defaultValue"], "Currency.EUR");
        assert_eq!(a[6], json!([]));
        assert_eq!(a[7], false);
    }

    #[test]
    fn bad_signatures_are_refused() {
        let missing_value = change(json!([{ "type": "int", "name": "n" }]));
        let e = signature_arguments(&info(), &missing_value).unwrap_err();
        assert!(e.to_string().contains("needs a value"), "{e}");
        let unknown = change(json!([{ "type": "int", "name": "n", "original_index": 5 }]));
        assert!(signature_arguments(&info(), &unknown).is_err());
        let blank = change(json!([{ "type": " ", "name": "n", "original_index": 0 }]));
        assert!(signature_arguments(&info(), &blank).is_err());
        let no_handle = change(json!([]));
        assert!(signature_arguments(&json!({}), &no_handle).is_err());
    }
}

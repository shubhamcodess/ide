//! Workspace edits from a language server, in one shape for every server,
//! and a pure way to apply them to texts.
//!
//! Nothing here writes to disk. A caller previews the result and applies it
//! through the editor's documents (`doc.edit`), which keep undo and refuse
//! stale versions (ADR-0020).

use std::collections::BTreeMap;
use std::path::PathBuf;

use core_lsp::uri_to_path;
use serde_json::{Value, json};

/// Why an edit could not be read or applied.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EditError {
    /// The server sent something that is not a workspace edit.
    #[error("malformed edit: {0}")]
    Malformed(String),
    /// A position is outside the text.
    #[error("{path}: position {line}:{character} is outside the file")]
    OutOfRange {
        /// File.
        path: String,
        /// Line.
        line: u64,
        /// UTF-16 column.
        character: u64,
    },
    /// Two edits of one file overlap.
    #[error("{0}: edits overlap")]
    Overlap(String),
    /// A file the edit needs is missing, or exists where it must not.
    #[error("{0}")]
    File(String),
}

pub(crate) fn path_of(uri: &str) -> Result<String, EditError> {
    uri_to_path(uri)
        .map(|p| p.to_string_lossy().into_owned())
        .ok_or_else(|| EditError::Malformed(format!("not a file uri: {uri}")))
}

fn pos(v: &Value) -> Option<(u64, u64)> {
    Some((v.get("line")?.as_u64()?, v.get("character")?.as_u64()?))
}

/// One `TextEdit` (or `AnnotatedTextEdit`) as `{range: {start: {line, col},
/// end}, text}`, the shape `doc.edit` takes.
fn text_edit(e: &Value) -> Result<Value, EditError> {
    let range = e
        .get("range")
        .ok_or_else(|| EditError::Malformed("text edit without a range".to_owned()))?;
    let (sl, sc) = range
        .get("start")
        .and_then(pos)
        .ok_or_else(|| EditError::Malformed("bad range start".to_owned()))?;
    let (el, ec) = range
        .get("end")
        .and_then(pos)
        .ok_or_else(|| EditError::Malformed("bad range end".to_owned()))?;
    let text = e
        .get("newText")
        .and_then(Value::as_str)
        .ok_or_else(|| EditError::Malformed("text edit without newText".to_owned()))?;
    Ok(json!({
        "range": { "start": { "line": sl, "col": sc }, "end": { "line": el, "col": ec } },
        "text": text,
    }))
}

fn start_of(e: &Value) -> (u64, u64) {
    let s = &e["range"]["start"];
    (
        s["line"].as_u64().unwrap_or(0),
        s["col"].as_u64().unwrap_or(0),
    )
}

/// Text edits of one file, sorted from the end of the file to the start so
/// that applying them one after another (as `doc.edit` does) gives the same
/// result as the server's all-at-once edits. Edits at the same position keep
/// the server's order.
fn file_change(path: String, edits: &[Value]) -> Result<Value, EditError> {
    let mut list = edits.iter().map(text_edit).collect::<Result<Vec<_>, _>>()?;
    // Stable sort by start, then reverse runs so same-start edits stay in
    // server order once applied back to front.
    let mut indexed: Vec<(usize, Value)> = list.drain(..).enumerate().collect();
    indexed.sort_by(|(ia, a), (ib, b)| start_of(b).cmp(&start_of(a)).then(ib.cmp(ia)));
    let edits: Vec<Value> = indexed.into_iter().map(|(_, e)| e).collect();
    Ok(json!({ "kind": "text", "path": path, "edits": edits }))
}

/// Reads a `WorkspaceEdit` into `{changes: [...], files, edits}`, where each
/// change is, in the server's order, one of
/// `{kind: "text", path, edits}`, `{kind: "create", path, options}`,
/// `{kind: "rename", from, to, options}` or `{kind: "delete", path, options}`.
///
/// # Errors
/// The value is not a workspace edit.
pub fn normalize(we: &Value) -> Result<Value, EditError> {
    let mut changes = Vec::new();
    if let Some(dc) = we.get("documentChanges").and_then(Value::as_array) {
        for c in dc {
            match c.get("kind").and_then(Value::as_str) {
                None => {
                    let uri = c
                        .pointer("/textDocument/uri")
                        .and_then(Value::as_str)
                        .ok_or_else(|| EditError::Malformed("document edit without uri".into()))?;
                    let edits = c
                        .get("edits")
                        .and_then(Value::as_array)
                        .map(Vec::as_slice)
                        .unwrap_or_default();
                    changes.push(file_change(path_of(uri)?, edits)?);
                }
                Some("create" | "delete") => {
                    let kind = c["kind"].clone();
                    let uri = c
                        .get("uri")
                        .and_then(Value::as_str)
                        .ok_or_else(|| EditError::Malformed("file operation without uri".into()))?;
                    changes.push(json!({
                        "kind": kind,
                        "path": path_of(uri)?,
                        "options": c.get("options").cloned().unwrap_or(json!({})),
                    }));
                }
                Some("rename") => {
                    let from = c.get("oldUri").and_then(Value::as_str);
                    let to = c.get("newUri").and_then(Value::as_str);
                    let (Some(from), Some(to)) = (from, to) else {
                        return Err(EditError::Malformed("rename without uris".into()));
                    };
                    changes.push(json!({
                        "kind": "rename",
                        "from": path_of(from)?,
                        "to": path_of(to)?,
                        "options": c.get("options").cloned().unwrap_or(json!({})),
                    }));
                }
                Some(k) => return Err(EditError::Malformed(format!("unknown change `{k}`"))),
            }
        }
    } else if let Some(map) = we.get("changes").and_then(Value::as_object) {
        let mut sorted: Vec<_> = map.iter().collect();
        sorted.sort_by(|a, b| a.0.cmp(b.0));
        for (uri, edits) in sorted {
            let edits = edits.as_array().map(Vec::as_slice).unwrap_or_default();
            changes.push(file_change(path_of(uri)?, edits)?);
        }
    } else if !we.is_object() {
        return Err(EditError::Malformed("expected an object".into()));
    }
    Ok(merge(&[json!({ "changes": changes })]))
}

/// Joins normalized edits (in order) into one.
#[must_use]
pub fn merge(edits: &[Value]) -> Value {
    let changes: Vec<Value> = edits
        .iter()
        .filter_map(|e| e.get("changes").and_then(Value::as_array))
        .flatten()
        .cloned()
        .collect();
    let count: usize = changes
        .iter()
        .filter_map(|c| c.get("edits").and_then(Value::as_array))
        .map(Vec::len)
        .sum();
    let mut files: Vec<&str> = changes
        .iter()
        .filter_map(|c| c.get("path").or_else(|| c.get("to")))
        .filter_map(Value::as_str)
        .collect();
    files.sort_unstable();
    files.dedup();
    json!({ "changes": changes, "files": files.len(), "edits": count })
}

/// Byte offset of a 0-based line and UTF-16 column. A column past the end of
/// its line clamps to the line end (as LSP allows); a line past the end of
/// the text is an error, except the line right after the last one.
fn offset(text: &str, line: u64, col: u64) -> Option<usize> {
    let mut start = 0usize;
    for _ in 0..line {
        start += text.get(start..)?.find('\n')? + 1;
    }
    let rest = text.get(start..)?;
    let line_end = rest.find('\n').unwrap_or(rest.len());
    let line_text = rest.get(..line_end)?;
    let line_text = line_text.strip_suffix('\r').unwrap_or(line_text);
    let mut units = 0u64;
    for (i, ch) in line_text.char_indices() {
        if units >= col {
            return Some(start + i);
        }
        units += u64::try_from(ch.len_utf16()).ok()?;
    }
    Some(start + line_text.len())
}

/// Applies text edits in `doc.edit` order (each against the result of the
/// one before).
///
/// # Errors
/// A position outside the text, or overlapping edits.
pub fn apply_text(path: &str, text: &str, edits: &[Value]) -> Result<String, EditError> {
    let mut out = text.to_owned();
    let mut floor: Option<usize> = None;
    for e in edits {
        let get = |p: &str| -> (u64, u64) {
            let v = &e["range"][p];
            (
                v["line"].as_u64().unwrap_or(0),
                v["col"].as_u64().unwrap_or(0),
            )
        };
        let (sl, sc) = get("start");
        let (el, ec) = get("end");
        let oor = |line, character| EditError::OutOfRange {
            path: path.to_owned(),
            line,
            character,
        };
        let a = offset(&out, sl, sc).ok_or_else(|| oor(sl, sc))?;
        let b = offset(&out, el, ec).ok_or_else(|| oor(el, ec))?;
        if b < a || floor.is_some_and(|f| b > f) {
            return Err(EditError::Overlap(path.to_owned()));
        }
        let new = e["text"].as_str().unwrap_or_default();
        out.replace_range(a..b, new);
        floor = Some(a);
    }
    Ok(out)
}

/// The files an edit leaves behind, from `texts` (path → current text, for
/// unsaved documents) or disk: `{files: [{path, text, created}], deleted:
/// [path], renamed: [{from, to}]}`. Nothing is written.
///
/// # Errors
/// The edit does not fit the current files.
pub fn preview(edit: &Value, texts: &BTreeMap<String, String>) -> Result<Value, EditError> {
    // path → (current text or None when deleted, created by this edit)
    let mut state: BTreeMap<String, (Option<String>, bool)> = BTreeMap::new();
    let mut touched: Vec<String> = Vec::new();
    let mut renamed = Vec::new();
    let load = |state: &mut BTreeMap<String, (Option<String>, bool)>,
                path: &str|
     -> Result<(), EditError> {
        if state.contains_key(path) {
            return Ok(());
        }
        let text = match texts.get(path) {
            Some(t) => Some(t.clone()),
            None => match std::fs::read_to_string(PathBuf::from(path)) {
                Ok(t) => Some(t),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(EditError::File(format!("cannot read {path}: {e}"))),
            },
        };
        state.insert(path.to_owned(), (text, false));
        Ok(())
    };
    let opt = |c: &Value, k: &str| c.pointer(&format!("/options/{k}")) == Some(&Value::Bool(true));
    let changes = edit
        .get("changes")
        .and_then(Value::as_array)
        .ok_or_else(|| EditError::Malformed("expected `changes`".into()))?;
    for c in changes {
        let path = c.get("path").and_then(Value::as_str).unwrap_or_default();
        match c.get("kind").and_then(Value::as_str) {
            Some("text") => {
                load(&mut state, path)?;
                let entry = state
                    .get_mut(path)
                    .ok_or_else(|| EditError::File(path.into()))?;
                let current = entry
                    .0
                    .as_deref()
                    .ok_or_else(|| EditError::File(format!("{path} does not exist")))?;
                let edits = c
                    .get("edits")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                entry.0 = Some(apply_text(path, current, edits)?);
                touched.push(path.to_owned());
            }
            Some("create") => {
                load(&mut state, path)?;
                let entry = state
                    .get_mut(path)
                    .ok_or_else(|| EditError::File(path.into()))?;
                if entry.0.is_some() && !opt(c, "overwrite") {
                    if opt(c, "ignoreIfExists") {
                        continue;
                    }
                    return Err(EditError::File(format!("{path} already exists")));
                }
                *entry = (Some(String::new()), true);
                touched.push(path.to_owned());
            }
            Some("delete") => {
                load(&mut state, path)?;
                let entry = state
                    .get_mut(path)
                    .ok_or_else(|| EditError::File(path.into()))?;
                if entry.0.is_none() {
                    if opt(c, "ignoreIfNotExists") {
                        continue;
                    }
                    return Err(EditError::File(format!("{path} does not exist")));
                }
                entry.0 = None;
                touched.push(path.to_owned());
            }
            Some("rename") => {
                let from = c.get("from").and_then(Value::as_str).unwrap_or_default();
                let to = c.get("to").and_then(Value::as_str).unwrap_or_default();
                load(&mut state, from)?;
                load(&mut state, to)?;
                if state.get(to).is_some_and(|e| e.0.is_some()) && !opt(c, "overwrite") {
                    if opt(c, "ignoreIfExists") {
                        continue;
                    }
                    return Err(EditError::File(format!("{to} already exists")));
                }
                let moved = state
                    .get_mut(from)
                    .and_then(|e| e.0.take())
                    .ok_or_else(|| EditError::File(format!("{from} does not exist")))?;
                state.insert(to.to_owned(), (Some(moved), true));
                touched.push(from.to_owned());
                touched.push(to.to_owned());
                renamed.push(json!({ "from": from, "to": to }));
            }
            _ => return Err(EditError::Malformed("unknown change".into())),
        }
    }
    touched.sort();
    touched.dedup();
    let mut files = Vec::new();
    let mut deleted = Vec::new();
    for p in touched {
        match state.get(&p) {
            Some((Some(text), created)) => {
                files.push(json!({ "path": p, "text": text, "created": created }));
            }
            _ => deleted.push(p),
        }
    }
    Ok(json!({ "files": files, "deleted": deleted, "renamed": renamed }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn te(sl: u64, sc: u64, el: u64, ec: u64, t: &str) -> Value {
        json!({ "range": { "start": { "line": sl, "character": sc }, "end": { "line": el, "character": ec } }, "newText": t })
    }

    #[test]
    fn changes_map_is_sorted_back_to_front_and_applies() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("A.java");
        std::fs::write(&p, "int a = 1;\nint b = a;\n").unwrap();
        let uri = core_lsp::path_to_uri(&p);
        let we = json!({ "changes": { uri: [te(0, 4, 0, 5, "x"), te(1, 8, 1, 9, "x")] } });
        let n = normalize(&we).unwrap();
        assert_eq!(n["edits"], 2);
        assert_eq!(n["changes"][0]["edits"][0]["range"]["start"]["line"], 1);
        let out = preview(&n, &BTreeMap::new()).unwrap();
        assert_eq!(out["files"][0]["text"], "int x = 1;\nint b = x;\n");
        // Unsaved text wins over disk.
        let mut texts = BTreeMap::new();
        texts.insert(
            p.to_string_lossy().into_owned(),
            "int a = 1;\nint b = a; // unsaved\n".to_owned(),
        );
        let out = preview(&n, &texts).unwrap();
        assert_eq!(
            out["files"][0]["text"],
            "int x = 1;\nint b = x; // unsaved\n"
        );
    }

    #[test]
    fn inserts_at_one_point_keep_server_order_and_utf16_columns_count() {
        let n = normalize(&json!({ "changes": { "file:///t/A.java": [
            te(0, 0, 0, 0, "a"), te(0, 0, 0, 0, "b"), te(0, 3, 0, 4, "!")
        ] } }))
        .unwrap();
        let out = apply_text("A", "é😀x;", n["changes"][0]["edits"].as_array().unwrap()).unwrap();
        assert_eq!(out, "abé😀!;");
    }

    #[test]
    fn document_changes_with_rename_create_and_errors() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("Old.java");
        std::fs::write(&old, "class Old {}\n").unwrap();
        let new = dir.path().join("New.java");
        let made = dir.path().join("Made.java");
        let u = |p: &std::path::Path| core_lsp::path_to_uri(p);
        let we = json!({ "documentChanges": [
            { "textDocument": { "uri": u(&old), "version": 3 }, "edits": [te(0, 6, 0, 9, "New")] },
            { "kind": "rename", "oldUri": u(&old), "newUri": u(&new) },
            { "kind": "create", "uri": u(&made) },
            { "textDocument": { "uri": u(&made), "version": null }, "edits": [te(0, 0, 0, 0, "class Made {}\n")] },
        ]});
        let n = normalize(&we).unwrap();
        assert_eq!(n["files"], 3);
        let out = preview(&n, &BTreeMap::new()).unwrap();
        let files = out["files"].as_array().unwrap();
        let text_of = |p: &std::path::Path| {
            files
                .iter()
                .find(|f| f["path"] == p.to_string_lossy().as_ref())
                .map(|f| f["text"].as_str().unwrap().to_owned())
        };
        assert_eq!(text_of(&new).as_deref(), Some("class New {}\n"));
        assert_eq!(text_of(&made).as_deref(), Some("class Made {}\n"));
        assert_eq!(out["deleted"][0], old.to_string_lossy().as_ref());
        assert!(std::fs::read_to_string(&old).is_ok(), "nothing is written");

        let clash = json!({ "changes": [{ "kind": "create", "path": old.to_string_lossy() }] });
        assert!(matches!(
            preview(&clash, &BTreeMap::new()),
            Err(EditError::File(_))
        ));
        let bad = json!({ "changes": { "file:///t/A.java": [te(0, 0, 0, 5, "x"), te(0, 2, 0, 3, "y")] } });
        let n = normalize(&bad).unwrap();
        assert_eq!(
            apply_text("A", "abcdef", n["changes"][0]["edits"].as_array().unwrap()),
            Err(EditError::Overlap("A".into()))
        );
        assert!(matches!(
            apply_text(
                "A",
                "x",
                &[
                    json!({"range": {"start": {"line": 5, "col": 0}, "end": {"line": 5, "col": 0}}, "text": "y"})
                ]
            ),
            Err(EditError::OutOfRange { .. })
        ));
    }
}

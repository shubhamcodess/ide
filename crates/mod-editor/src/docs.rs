//! Open documents: the daemon keeps a parsed copy of each open file so
//! highlighting, outline, folding and syntax errors follow every edit.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;

use core_syntax::{Document, Registry, TextEdit, encode_tokens};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{R, fail};

#[derive(Debug)]
struct Open {
    root: PathBuf,
    path: String,
    doc: Option<Document>,
    text: String,
    version: u64,
    /// The file's lines end with `\r\n`; `text` always has `\n`.
    crlf: bool,
    /// Disk version when opened or last saved.
    disk: Option<String>,
}

/// Open documents by id.
#[derive(Debug, Default)]
pub(crate) struct Docs {
    next: Mutex<u64>,
    open: Mutex<HashMap<u64, Open>>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct EditParams {
    pub(crate) id: u64,
    pub(crate) version: u64,
    pub(crate) edits: Vec<TextEdit>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub(crate) struct LinesParams {
    pub(crate) id: u64,
    pub(crate) first: Option<u32>,
    pub(crate) last: Option<u32>,
}

fn snapshot(o: &Open, id: u64) -> Value {
    let (tokens, outline, folding, issues, language) = match &o.doc {
        Some(d) => (
            encode_tokens(&d.tokens()),
            json!(d.outline()),
            json!(d.folding()),
            json!(d.issues()),
            Some(d.language().id()),
        ),
        None => (Vec::new(), json!([]), json!([]), json!([]), None),
    };
    json!({
        "id": id,
        "root": o.root,
        "path": o.path,
        "version": o.version,
        "disk_version": o.disk,
        "eol": if o.crlf { "crlf" } else { "lf" },
        "language": language,
        "tokens": tokens,
        "outline": outline,
        "folding": folding,
        "issues": issues,
    })
}

impl Docs {
    pub(crate) fn open(
        &self,
        registry: &Registry,
        root: PathBuf,
        path: String,
        text: String,
        crlf: bool,
        disk: Option<String>,
    ) -> R<Value> {
        let doc = match registry.for_path(std::path::Path::new(&path)) {
            Some(lang) => Some(Document::new(lang, text.clone()).map_err(|e| fail(e.to_string()))?),
            None => None,
        };
        let id = {
            let mut n = self.next.lock().unwrap_or_else(PoisonError::into_inner);
            *n += 1;
            *n
        };
        let o = Open {
            root,
            path,
            doc,
            text,
            version: 1,
            crlf,
            disk,
        };
        let snap = snapshot(&o, id);
        self.open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, o);
        Ok(snap)
    }

    fn with<T>(&self, id: u64, f: impl FnOnce(&mut Open) -> R<T>) -> R<T> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let o = open
            .get_mut(&id)
            .ok_or_else(|| fail(format!("document {id} is not open")))?;
        f(o)
    }

    /// Applies edits made against `version`.
    pub(crate) fn edit(&self, p: &EditParams) -> R<Value> {
        self.with(p.id, |o| {
            if p.version != o.version {
                return Err(fail(format!(
                    "stale edit: document is at version {}, edit was for {}",
                    o.version, p.version
                )));
            }
            match &mut o.doc {
                Some(d) => {
                    d.edit(&p.edits).map_err(|e| fail(e.to_string()))?;
                    o.text = d.text().to_owned();
                }
                None => {
                    o.text = apply_plain(&o.text, &p.edits)?;
                }
            }
            o.version += 1;
            let issues = o.doc.as_ref().map_or(0, |d| d.issues().len());
            Ok(json!({ "version": o.version, "issues": issues }))
        })
    }

    pub(crate) fn tokens(&self, p: &LinesParams) -> R<Value> {
        self.with(p.id, |o| {
            let tokens = match (&o.doc, p.first, p.last) {
                (Some(d), Some(a), Some(b)) => d.tokens_in_lines(a, b),
                (Some(d), _, _) => d.tokens(),
                (None, _, _) => Vec::new(),
            };
            Ok(json!({ "version": o.version, "tokens": encode_tokens(&tokens) }))
        })
    }

    pub(crate) fn view(&self, id: u64, what: &str) -> R<Value> {
        self.with(id, |o| {
            let v = match (&o.doc, what) {
                (Some(d), "outline") => json!(d.outline()),
                (Some(d), "folding") => json!(d.folding()),
                (Some(d), "issues") => json!(d.issues()),
                (Some(d), "symbols") => json!(d.symbols()),
                (None, _) => json!([]),
                _ => return Err(fail(format!("unknown view `{what}`"))),
            };
            Ok(json!({ "version": o.version, what: v }))
        })
    }

    /// The text, location and disk version of an open document.
    pub(crate) fn content(&self, id: u64) -> R<(PathBuf, String, String, bool, Option<String>)> {
        self.with(id, |o| {
            Ok((
                o.root.clone(),
                o.path.clone(),
                o.text.clone(),
                o.crlf,
                o.disk.clone(),
            ))
        })
    }

    pub(crate) fn saved(&self, id: u64, disk: String) -> R<()> {
        self.with(id, |o| {
            o.disk = Some(disk);
            Ok(())
        })
    }

    pub(crate) fn close(&self, id: u64) -> bool {
        self.open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id)
            .is_some()
    }

    pub(crate) fn list(&self) -> Value {
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let mut v: Vec<Value> = open
            .iter()
            .map(
                |(id, o)| json!({ "id": id, "root": o.root, "path": o.path, "version": o.version }),
            )
            .collect();
        v.sort_by_key(|x| x.get("id").and_then(Value::as_u64));
        json!(v)
    }
}

/// Applies edits to text with no language (no syntax tree).
fn apply_plain(text: &str, edits: &[TextEdit]) -> R<String> {
    let mut s = text.to_owned();
    for e in edits {
        let lines = core_syntax::LineIndex::new(&s);
        let a = lines
            .byte(&s, e.range.start)
            .map_err(|e| fail(e.to_string()))?;
        let b = lines
            .byte(&s, e.range.end)
            .map_err(|e| fail(e.to_string()))?;
        if a > b || b > s.len() {
            return Err(fail("edit range out of order"));
        }
        s.replace_range(a..b, &e.text);
    }
    Ok(s)
}

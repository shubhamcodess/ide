//! Open documents: the daemon keeps a parsed copy of each open file so
//! highlighting, outline, folding and syntax errors follow every edit.

use crate::encoding::Encoding;
use crate::files;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::{Duration, Instant};

use core_syntax::{
    Document, FoldRange, OutlineItem, PlainDocument, Registry, SymbolDef, SyntaxIssue, TextEdit,
    Token, encode_tokens,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{R, fail};

/// An open text with a language: read with a grammar, or by a reader of its own.
#[derive(Debug)]
enum Doc {
    Tree(Box<Document>),
    Plain(Box<PlainDocument>),
}

/// The same question to either.
macro_rules! ask {
    ($self:ident, $d:ident => $e:expr) => {
        match $self {
            Doc::Tree($d) => $e,
            Doc::Plain($d) => $e,
        }
    };
}

impl Doc {
    fn language(&self) -> &'static str {
        match self {
            Self::Tree(d) => d.language().id(),
            Self::Plain(d) => d.id(),
        }
    }
    fn text(&self) -> &str {
        ask!(self, d => d.text())
    }
    fn edit(&mut self, edits: &[TextEdit]) -> Result<(), core_syntax::SyntaxError> {
        ask!(self, d => d.edit(edits))
    }
    fn tokens(&self) -> Vec<Token> {
        ask!(self, d => d.tokens())
    }
    fn tokens_in_lines(&self, first: u32, last: u32) -> Vec<Token> {
        ask!(self, d => d.tokens_in_lines(first, last))
    }
    fn outline(&self) -> Vec<OutlineItem> {
        ask!(self, d => d.outline())
    }
    fn folding(&self) -> Vec<FoldRange> {
        ask!(self, d => d.folding())
    }
    fn issues(&self) -> Vec<SyntaxIssue> {
        ask!(self, d => d.issues())
    }
    fn symbols(&self) -> Vec<SymbolDef> {
        ask!(self, d => d.symbols())
    }
}

#[derive(Debug)]
struct Open {
    root: PathBuf,
    path: String,
    doc: Option<Doc>,
    text: String,
    version: u64,
    /// The file's lines end with `\r\n`; `text` always has `\n`.
    crlf: bool,
    /// How the file keeps its characters.
    encoding: Encoding,
    /// Disk version when opened or last saved.
    disk: Option<String>,
    /// When it was typed in last, until that text is saved or kept.
    typed: Option<Instant>,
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

/// Ranges to grow a selection from; more than one with several cursors.
#[derive(Debug, Deserialize)]
pub(crate) struct AroundParams {
    pub(crate) id: u64,
    pub(crate) ranges: Vec<core_syntax::Range>,
}

/// A text without what is typed behind the dot, and where that dot was.
#[derive(Debug, Deserialize)]
pub(crate) struct EndingParams {
    pub(crate) path: String,
    pub(crate) text: String,
    pub(crate) at: core_syntax::Pos,
}

/// The values that end at a place; none in a file without a grammar.
pub(crate) fn ending_at(registry: &Registry, p: EndingParams) -> R<Value> {
    let Some(lang) = registry.for_path(std::path::Path::new(&p.path)) else {
        return Ok(json!({ "values": [] }));
    };
    let bad = |e: core_syntax::SyntaxError| fail(e.to_string());
    let d = Document::new(lang, p.text).map_err(bad)?;
    Ok(json!({ "values": d.ending_at(p.at).map_err(bad)? }))
}

fn snapshot(o: &Open, id: u64) -> Value {
    let (tokens, outline, folding, issues, language) = match &o.doc {
        Some(d) => (
            encode_tokens(&d.tokens()),
            json!(d.outline()),
            json!(d.folding()),
            json!(d.issues()),
            Some(d.language()),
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
        "encoding": files::encoding_json(&o.encoding),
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
        // `read_as`: a name to choose the reader by in place of its own.
        (root, path, read_as): (PathBuf, String, Option<String>),
        text: String,
        (encoding, crlf): (Encoding, bool),
        disk: Option<String>,
    ) -> R<Value> {
        let name = std::path::Path::new(read_as.as_deref().unwrap_or(&path));
        let bad = |e: core_syntax::SyntaxError| fail(e.to_string());
        let doc = if let Some(lang) = registry.for_path(name) {
            let d = Document::new(lang, text.clone()).map_err(bad)?;
            Some(Doc::Tree(Box::new(d)))
        } else if let Some(lang) = registry.plain_for(name) {
            // Too large to read on every key: plain text, as any other data file.
            PlainDocument::new(lang, text.clone())
                .ok()
                .map(|d| Doc::Plain(Box::new(d)))
        } else {
            None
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
            encoding,
            disk,
            typed: None,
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
            o.typed = Some(Instant::now());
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

    /// For each range, those it grows through.
    pub(crate) fn around(&self, p: &AroundParams) -> R<Value> {
        self.with(p.id, |o| {
            let Some(Doc::Tree(d)) = &o.doc else {
                return Ok(json!({ "around": [] }));
            };
            let all = p
                .ranges
                .iter()
                .map(|r| d.around(*r))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| fail(e.to_string()))?;
            Ok(json!({ "around": all }))
        })
    }

    /// An open document as it is written to its file.
    pub(crate) fn content(&self, id: u64) -> R<files::WriteParams> {
        self.with(id, |o| {
            Ok(files::WriteParams {
                root: o.root.clone(),
                path: o.path.clone(),
                text: if o.crlf {
                    files::line_ends(&o.text, true)
                } else {
                    o.text.clone()
                },
                expected_version: Some(o.disk.clone()),
                keep_eol: false,
                encoding: Some(o.encoding.clone()),
            })
        })
    }

    pub(crate) fn saved(&self, id: u64, disk: String) -> R<()> {
        self.with(id, |o| {
            o.disk = Some(disk);
            o.typed = None;
            Ok(())
        })
    }

    /// Closes a document; its text where that was neither saved nor kept.
    pub(crate) fn close(&self, id: u64) -> (bool, Option<Unsaved>) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let gone = open.remove(&id);
        let left = gone.as_ref().filter(|o| o.typed.is_some()).map(as_kept);
        (gone.is_some(), left)
    }

    /// Whether some text is neither saved nor kept.
    pub(crate) fn typed(&self) -> bool {
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        open.values().any(|o| o.typed.is_some())
    }

    /// Unsaved text in which nothing was typed for a while; each only once.
    pub(crate) fn idle(&self, since: Duration) -> Vec<Unsaved> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        open.values_mut()
            .filter(|o| o.typed.is_some_and(|t| t.elapsed() >= since))
            .map(|o| {
                o.typed = None;
                as_kept(o)
            })
            .collect()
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

/// Root, path and text as the file would have it.
pub(crate) type Unsaved = (PathBuf, String, String);

fn as_kept(o: &Open) -> Unsaved {
    let text = if o.crlf {
        files::line_ends(&o.text, true)
    } else {
        o.text.clone()
    };
    (o.root.clone(), o.path.clone(), text)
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

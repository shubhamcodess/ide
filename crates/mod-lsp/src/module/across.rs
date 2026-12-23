//! Usages and rename across repositories (U2, ADR-0038). A language server
//! sees one repository; a workspace holds several, where one uses another's
//! classes through a built jar. The index finds candidate files in the other
//! repositories by the name (no JVM), and each repository's own server
//! confirms a candidate by resolving its definition back to the same class,
//! in that repository's sources or in the jar built from them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use plugin_sdk::ModuleContext;
use serde_json::{Value, json};

use super::{Inner, PluginError, find_root, locations};

/// Repositories searched at most, and candidates confirmed at most, per call.
const MAX_REPOS: usize = 8;
const MAX_CANDIDATES: usize = 600;

/// What is being looked for: a name declared in a class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// The simple name at the cursor.
    pub name: String,
    /// The top-level class it belongs to, fully qualified.
    pub class: String,
    /// The build root of the file the search started in.
    pub root: PathBuf,
}

/// Results from the other repositories.
#[derive(Debug, Default)]
pub struct Across {
    /// Confirmed usages, as `{uri, path, range}`.
    pub locations: Vec<Value>,
    /// Repositories that could not be searched, with the reason.
    pub skipped: Vec<Value>,
    /// Repositories searched.
    pub repos: usize,
}

/// The identifier around a UTF-16 column of a line.
#[must_use]
pub fn word_at(line: &str, character: u32) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut units = 0u32;
    let mut at = chars.len();
    for (i, c) in chars.iter().enumerate() {
        if units >= character {
            at = i;
            break;
        }
        units += u32::try_from(c.len_utf16()).unwrap_or(1);
    }
    let ident = |c: &char| c.is_alphanumeric() || *c == '_' || *c == '$';
    let mut start = at.min(chars.len());
    if start == chars.len() || !ident(&chars[start]) {
        // The cursor may sit just after the name.
        if start > 0 && ident(&chars[start - 1]) {
            start -= 1;
        } else {
            return None;
        }
    }
    let mut end = start;
    while start > 0 && ident(&chars[start - 1]) {
        start -= 1;
    }
    while end < chars.len() && ident(&chars[end]) {
        end += 1;
    }
    let w: String = chars[start..end].iter().collect();
    (!w.is_empty() && !w.starts_with(|c: char| c.is_ascii_digit())).then_some(w)
}

/// The package a Java source declares (empty for the default package).
#[must_use]
pub fn package_of(text: &str) -> String {
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("package ") {
            return rest.trim_end_matches(';').trim().to_owned();
        }
        if t.starts_with("import ") || t.starts_with("public ") || t.starts_with("class ") {
            break;
        }
    }
    String::new()
}

/// The top-level class of a Java source file: its package and file name.
#[must_use]
pub fn class_of_file(path: &Path) -> Option<String> {
    if path.extension()? != "java" {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    let text = std::fs::read_to_string(path).ok()?;
    let pkg = package_of(&text);
    Some(if pkg.is_empty() {
        stem.to_owned()
    } else {
        format!("{pkg}.{stem}")
    })
}

/// The top-level class of a JDT LS class-file URI,
/// `jdt://contents/<jar>/<package>/<Class>.class?...`.
#[must_use]
pub fn class_of_jdt_uri(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("jdt://contents/")?;
    let path = rest.split('?').next()?;
    let parts: Vec<&str> = path.split('/').collect();
    let [.., pkg, class] = parts.as_slice() else {
        return None;
    };
    let class = class.strip_suffix(".class")?.replace("%24", "$");
    let top = class.split('$').next()?;
    let pkg = pkg.replace("%28", "(").replace("%29", ")");
    Some(if pkg.is_empty() || pkg.starts_with('(') {
        top.to_owned()
    } else {
        format!("{pkg}.{top}")
    })
}

/// The top-level class a definition location points into.
fn class_of_location(loc: &Value) -> Option<String> {
    if let Some(p) = loc.get("path").and_then(Value::as_str) {
        return class_of_file(Path::new(p));
    }
    class_of_jdt_uri(loc.get("uri").and_then(Value::as_str)?)
}

impl Inner {
    /// The name at a position and the class that declares it.
    pub(super) async fn origin(
        &self,
        path: &Path,
        line: u32,
        character: u32,
    ) -> Result<Option<Origin>, PluginError> {
        let text = std::fs::read_to_string(path).map_err(|e| super::fail(e.to_string()))?;
        let Some(name) = text
            .lines()
            .nth(line as usize)
            .and_then(|l| word_at(l, character))
        else {
            return Ok(None);
        };
        let (server, uri) = self.ensure_open(path).await?;
        let r = self
            .request(
                &server,
                "textDocument/definition",
                json!({
                    "textDocument": { "uri": uri },
                    "position": { "line": line, "character": character },
                }),
            )
            .await?;
        let Some(class) = locations(&r).iter().find_map(class_of_location) else {
            return Ok(None);
        };
        Ok(Some(Origin {
            name,
            class,
            root: find_root(path),
        }))
    }

    /// Usages of `origin` in the workspace's other repositories.
    pub(super) async fn across(
        &self,
        ctx: &ModuleContext,
        workspace: &Path,
        origin: &Origin,
    ) -> Result<Across, PluginError> {
        let found = ctx
            .invoke(
                "search.text",
                json!({
                    "pattern": origin.name,
                    "literal": true,
                    "case_sensitive": true,
                    "whole_word": true,
                    "include": ["**/*.java"],
                    "max_results": MAX_CANDIDATES,
                    "roots": [workspace],
                }),
            )
            .await?;
        // Candidates by repository, leaving out the one the search started in.
        let mut by_repo: BTreeMap<PathBuf, Vec<(PathBuf, Value)>> = BTreeMap::new();
        for f in found["files"].as_array().into_iter().flatten() {
            let (Some(root), Some(rel)) = (f["root"].as_str(), f["path"].as_str()) else {
                continue;
            };
            let abs = Path::new(root).join(rel);
            let repo = find_root(&abs);
            if same_dir(&repo, &origin.root) {
                continue;
            }
            for m in f["matches"].as_array().into_iter().flatten() {
                by_repo
                    .entry(repo.clone())
                    .or_default()
                    .push((abs.clone(), m.clone()));
            }
        }
        let mut out = Across::default();
        for (i, (repo, hits)) in by_repo.into_iter().enumerate() {
            if i >= MAX_REPOS {
                out.skipped
                    .push(json!({ "root": repo, "reason": "too many repositories" }));
                continue;
            }
            out.repos += 1;
            match self.confirm(&origin.class, &hits).await {
                Ok(mut locs) => out.locations.append(&mut locs),
                Err(e) => out
                    .skipped
                    .push(json!({ "root": repo, "reason": e.to_string() })),
            }
        }
        Ok(out)
    }

    /// The candidates whose definition is in `class`.
    async fn confirm(
        &self,
        class: &str,
        hits: &[(PathBuf, Value)],
    ) -> Result<Vec<Value>, PluginError> {
        let mut out = Vec::new();
        for (path, m) in hits {
            let (Some(line), Some(col), Some(end)) =
                (m["line"].as_u64(), m["col"].as_u64(), m["end_col"].as_u64())
            else {
                continue;
            };
            let (server, uri) = self.ensure_open(path).await?;
            let r = self
                .request(
                    &server,
                    "textDocument/definition",
                    json!({
                        "textDocument": { "uri": uri },
                        "position": { "line": line, "character": col },
                    }),
                )
                .await?;
            if locations(&r)
                .iter()
                .any(|l| class_of_location(l).as_deref() == Some(class))
            {
                out.push(json!({
                    "uri": uri,
                    "path": path,
                    "range": {
                        "start": { "line": line, "character": col },
                        "end": { "line": line, "character": end },
                    },
                }));
            }
        }
        Ok(out)
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let c = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    c(a) == c(b)
}

/// Rename edits for usages found in other repositories: each range takes the
/// new name, or the `text` it carries. Grouped per file in the `edit::normalize` shape.
#[must_use]
pub fn rename_changes(locations: &[Value], new_name: &str) -> Value {
    let mut by_file: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for l in locations {
        let Some(path) = l["path"].as_str() else {
            continue;
        };
        let r = &l["range"];
        by_file.entry(path.to_owned()).or_default().push(json!({
            "range": {
                "start": { "line": r["start"]["line"], "col": r["start"]["character"] },
                "end": { "line": r["end"]["line"], "col": r["end"]["character"] },
            },
            "text": l["text"].as_str().unwrap_or(new_name),
        }));
    }
    let changes: Vec<Value> = by_file
        .into_iter()
        .map(|(path, mut edits)| {
            // Back to front, as `doc.edit` applies them one after another.
            edits.sort_by_key(|e| {
                std::cmp::Reverse((
                    e["range"]["start"]["line"].as_u64().unwrap_or(0),
                    e["range"]["start"]["col"].as_u64().unwrap_or(0),
                ))
            });
            json!({ "kind": "text", "path": path, "edits": edits })
        })
        .collect();
    json!({ "changes": changes })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn the_word_at_a_column() {
        let l = "        return f.add(1, 2) + twice();";
        assert_eq!(word_at(l, 18).as_deref(), Some("add"));
        assert_eq!(
            word_at(l, 20).as_deref(),
            Some("add"),
            "just after the name"
        );
        assert_eq!(word_at(l, 8).as_deref(), Some("return"));
        assert_eq!(word_at(l, 21), None, "on `(1`");
        assert_eq!(word_at("ä x", 2).as_deref(), Some("x"), "UTF-16 columns");
    }

    #[test]
    fn packages_and_classes() {
        assert_eq!(
            package_of("// c\npackage com.a.b;\n\nclass X {}"),
            "com.a.b"
        );
        assert_eq!(package_of("import x.Y;\npackage no;"), "");
        assert_eq!(
            class_of_jdt_uri(
                "jdt://contents/lib-1.0.jar/com.acme.lib/Greeter%24Inner.class?=app/%3Ccom.acme.lib(Greeter.class"
            )
            .as_deref(),
            Some("com.acme.lib.Greeter")
        );
        assert_eq!(class_of_jdt_uri("file:///a/B.java"), None);
    }

    #[test]
    fn rename_edits_per_file_back_to_front() {
        let loc = |l: u64, c: u64| {
            json!({ "path": "/w/app/A.java", "range": {
                "start": { "line": l, "character": c }, "end": { "line": l, "character": c + 5 } } })
        };
        let v = rename_changes(&[loc(3, 4), loc(9, 1), loc(3, 20)], "hello");
        let edits = v["changes"][0]["edits"].as_array().unwrap();
        let starts: Vec<(u64, u64)> = edits
            .iter()
            .map(|e| {
                (
                    e["range"]["start"]["line"].as_u64().unwrap(),
                    e["range"]["start"]["col"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(starts, [(9, 1), (3, 20), (3, 4)]);
        assert_eq!(edits[0]["text"], "hello");
    }
}

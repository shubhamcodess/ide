//! Classes of libraries: their source (attached, else decompiled by JDT LS) as
//! a read-only file in our cache, so the editor shows it like any other; and
//! the method an overriding method overrides.

use std::path::{Path, PathBuf};

use plugin_sdk::{ModuleContext, PluginError};
use serde::Deserialize;
use serde_json::{Value, json};

use super::across::class_of_jdt_uri;
use super::{Inner, PosParams, fail, locations};

#[derive(Debug, Deserialize)]
pub(super) struct LibraryParams {
    /// A file of the repository whose server knows the library.
    path: PathBuf,
    uri: String,
}

/// Where a class file's source goes: `<jar>/<package>/<Class>.java`.
#[must_use]
pub fn library_path(uri: &str) -> Option<PathBuf> {
    let jar = uri.strip_prefix("jdt://contents/")?.split('/').next()?;
    let class = class_of_jdt_uri(uri)?;
    let safe = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.chars().all(|c| c.is_alphanumeric() || "._-$".contains(c))
    };
    let mut out = PathBuf::from(jar);
    let mut parts: Vec<&str> = class.split('.').collect();
    let name = parts.pop()?;
    if !safe(jar) || !safe(name) || !parts.iter().all(|p| safe(p)) {
        return None;
    }
    out.extend(parts);
    Some(out.join(format!("{name}.java")))
}

fn write_read_only(file: &Path, text: &str) -> std::io::Result<()> {
    if std::fs::read_to_string(file).is_ok_and(|t| t == text) {
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // A read-only file cannot be written over, so an old one goes first.
    if file.exists() {
        std::fs::remove_file(file)?;
    }
    std::fs::write(file, text)?;
    let mut perms = std::fs::metadata(file)?.permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(file, perms)
}

impl Inner {
    pub(super) async fn library(
        &self,
        ctx: &ModuleContext,
        q: LibraryParams,
    ) -> Result<Value, PluginError> {
        let rel = library_path(&q.uri).ok_or_else(|| fail("not a class of a library"))?;
        let (server, _) = self.ensure_open(&q.path).await?;
        let r = self
            .request(&server, "java/classFileContents", json!({ "uri": q.uri }))
            .await?;
        let text = r
            .as_str()
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| fail("the server has no source for this class"))?;
        let root = ctx
            .data_dir("cache")
            .ok_or_else(|| fail("the host has no cache directory"))?
            .join("lsp")
            .join("library");
        write_read_only(&root.join(&rel), text)
            .map_err(|e| fail(format!("cannot write the library source: {e}")))?;
        Ok(json!({ "root": root, "path": rel.to_string_lossy().replace('\\', "/") }))
    }

    /// Where the method at a position is first declared, when it overrides one.
    pub(super) async fn super_of(&self, q: PosParams) -> Result<Value, PluginError> {
        let (server, uri) = self.ensure_open(&q.path).await?;
        let r = self
            .request(
                &server,
                "java/findLinks",
                json!({
                    "type": "superImplementation",
                    "position": {
                        "textDocument": { "uri": uri },
                        "position": { "line": q.line, "character": q.character },
                    },
                }),
            )
            .await?;
        let names: Vec<Value> = r
            .as_array()
            .into_iter()
            .flatten()
            .map(|l| l.get("displayName").cloned().unwrap_or(Value::Null))
            .collect();
        Ok(json!({ "locations": locations(&r), "names": names }))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn library_files_stay_inside_the_cache() {
        assert_eq!(
            library_path("jdt://contents/lib-1.0.jar/com.acme/Greeter%24In.class?=x").unwrap(),
            Path::new("lib-1.0.jar/com/acme/Greeter.java")
        );
        assert_eq!(library_path("jdt://contents/../a/B.class"), None);
        assert_eq!(library_path("file:///a/B.java"), None);
    }
}

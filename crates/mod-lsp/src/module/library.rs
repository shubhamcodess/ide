//! Classes of libraries: their source (attached, else made from the class) as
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
    if let Some(rest) = uri.strip_prefix("jar://").or(uri.strip_prefix("jrt://")) {
        return in_archive(rest);
    }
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

/// `/m2/lib-1.0-sources.jar!/pkg/A.kt` as `lib-1.0-sources.jar/pkg/A.kt`. A
/// JDK's own sources are all called `src.zip`, so they carry a mark of theirs.
fn in_archive(rest: &str) -> Option<PathBuf> {
    let (archive, inside) = rest.split_once("!/")?;
    let safe = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.chars()
                .all(|c| c.is_alphanumeric() || "._-$+".contains(c))
    };
    let name = archive.rsplit('/').next()?;
    let mut out = if name.ends_with(".jar") {
        safe(name).then(|| PathBuf::from(name))?
    } else {
        PathBuf::from(format!("jdk-{}", mod_build::cache_key(Path::new(archive))))
    };
    for part in inside.split('/') {
        out.push(safe(part).then_some(part)?);
    }
    Some(out)
}

/// The name a class file's text is shown under: by the language it is in.
fn as_source(rel: PathBuf, text: &str) -> PathBuf {
    if rel
        .extension()
        .is_some_and(|e| e == "java" || e == "kt" || e == "kts")
    {
        return rel;
    }
    let java = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("package "))
        .is_some_and(|p| p.trim_end().ends_with(';'));
    rel.with_extension(if java { "java" } else { "kt" })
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
        let (method, at) = if q.uri.starts_with("jdt:") {
            ("java/classFileContents", None)
        } else {
            ("workspace/textDocumentContent", Some("text"))
        };
        let r = self
            .request(&server, method, json!({ "uri": q.uri }))
            .await?;
        let text = at
            .map_or(Some(&r), |k| r.get(k))
            .and_then(Value::as_str)
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| fail("the server has no source for this class"))?;
        let rel = as_source(rel, text);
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
        assert_eq!(
            library_path("jar:///m2/k/std-2.2.jar!/kotlin/io/ConsoleKt.class").unwrap(),
            Path::new("std-2.2.jar/kotlin/io/ConsoleKt.class")
        );
        assert_eq!(library_path("jar:///m2/a.jar!/../../x.kt"), None);
        assert_eq!(library_path("jar:///m2/a.jar!/a//x.kt"), None);
        let a = library_path("jar:///jdk17/lib/src.zip!/java.base/java/time/Duration.java");
        let b = library_path("jar:///jdk21/lib/src.zip!/java.base/java/time/Duration.java");
        assert!(a.is_some() && a != b);
    }

    #[test]
    fn a_class_file_is_shown_in_its_own_language() {
        let of = |text| as_source(PathBuf::from("a.jar/A.class"), text);
        assert_eq!(of("// x\npackage a\n"), Path::new("a.jar/A.kt"));
        assert_eq!(of("package a;\n"), Path::new("a.jar/A.java"));
        assert_eq!(
            as_source(PathBuf::from("a.jar/A.java"), "package a"),
            Path::new("a.jar/A.java")
        );
    }
}

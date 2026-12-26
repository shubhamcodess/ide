//! Servers that agents on this computer have of their own. Their files are
//! read, never written, and what is secret in them is not told.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};

use crate::line;

/// A file is read up to this size.
const MOST: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Found {
    /// Whose it is: `Claude Code`, `Copilot`, …
    pub(crate) of: &'static str,
    pub(crate) file: PathBuf,
    /// The project it is for; everywhere when none.
    pub(crate) project: Option<PathBuf>,
    pub(crate) name: String,
    /// With its values: never sent anywhere as it is.
    #[serde(skip)]
    pub(crate) given: Value,
}

fn read(file: &Path) -> Option<Value> {
    if std::fs::metadata(file).ok()?.len() > MOST {
        return None;
    }
    let text = std::fs::read_to_string(file).ok()?;
    if file.extension().is_some_and(|e| e == "toml") {
        return toml::from_str(&text).ok();
    }
    serde_json::from_str(&text).ok()
}

fn homes(home: &Path) -> Vec<PathBuf> {
    // Whoever has several accounts has several folders: `~/.claude-work`.
    let mut out = vec![home.join(".claude.json")];
    let mut more: Vec<PathBuf> = std::fs::read_dir(home)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(".claude"))
        .map(|e| e.path().join(".claude.json"))
        .filter(|p| p.is_file())
        .collect();
    more.sort();
    out.extend(more);
    out
}

/// All that is found for these projects.
pub(crate) fn all(home: Option<&Path>, roots: &[PathBuf]) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    let mut add = |of,
                   file: &Path,
                   project: Option<&PathBuf>,
                   table: Option<&serde_json::Map<String, Value>>| {
        for (name, v) in table.into_iter().flatten() {
            if let Some(given) = line::of_file(name, v) {
                out.push(Found {
                    of,
                    file: file.to_path_buf(),
                    project: project.cloned(),
                    name: name.clone(),
                    given,
                });
            }
        }
    };
    if let Some(home) = home {
        for file in homes(home) {
            let Some(v) = read(&file) else { continue };
            add("Claude Code", &file, None, line::table(&v));
            for root in roots {
                let own = &v["projects"][root.to_string_lossy().as_ref()];
                add("Claude Code", &file, Some(root), line::table(own));
            }
        }
        for (of, at) in [
            ("Copilot", ".copilot/mcp-config.json"),
            ("Codex", ".codex/config.toml"),
            ("Cursor", ".cursor/mcp.json"),
            ("Gemini", ".gemini/settings.json"),
        ] {
            let file = home.join(at);
            if let Some(v) = read(&file) {
                add(of, &file, None, line::table(&v));
            }
        }
    }
    for root in roots {
        for (of, at) in [
            ("The project", ".mcp.json"),
            ("The project", ".github/mcp.json"),
            ("The project", ".vscode/mcp.json"),
            ("The project", ".cursor/mcp.json"),
        ] {
            let file = root.join(at);
            if let Some(v) = read(&file) {
                add(of, &file, Some(root), line::table(&v));
            }
        }
    }
    out
}

/// What may be shown of one: how it is reached, and the names of its values.
pub(crate) fn shown(f: &Found) -> Value {
    let given = serde_json::from_value(f.given.clone()).unwrap_or_default();
    let mut v = json!(f);
    match crate::server::take(given, &crate::server::Values::new(), true) {
        Ok((server, _)) => v["server"] = json!(server),
        Err(e) => v["why"] = json!(e.to_string()),
    }
    v
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn files_of_all_agents_without_their_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let (home, root) = (dir.path().join("me"), dir.path().join("shop"));
        for d in [".copilot", ".codex", ".claude-work"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        std::fs::create_dir_all(&root).unwrap();
        let put = |at: PathBuf, text: &str| std::fs::write(at, text).unwrap();
        let mine = json!({"mcpServers": {"a": {"command": "x", "env": {"TOKEN": "made-up-value"}}},
            "projects": {root.to_string_lossy().as_ref(): {"mcpServers": {"b": {"type": "http", "url": "https://b.example/mcp"}}},
                "/other": {"mcpServers": {"no": {"command": "x"}}}}});
        put(home.join(".claude.json"), &mine.to_string());
        put(
            home.join(".claude-work/.claude.json"),
            r#"{"mcpServers": {"w": {"command": "x"}}}"#,
        );
        put(
            home.join(".copilot/mcp-config.json"),
            r#"{"mcpServers": {"c": {"type": "local", "command": "x", "tools": ["*"]}}}"#,
        );
        put(
            home.join(".codex/config.toml"),
            "[mcp_servers.d]\ncommand = \"x\"\n",
        );
        put(
            root.join(".mcp.json"),
            r#"{"mcpServers": {"e": {"command": "x"}, "broken": 3}}"#,
        );
        let found = all(Some(&home), std::slice::from_ref(&root));
        let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["a", "b", "w", "c", "d", "e"]);
        assert_eq!(found[1].project.as_ref(), Some(&root));
        let told: Vec<Value> = found.iter().map(shown).collect();
        assert!(!json!(told).to_string().contains("made-up-value"));
        assert_eq!(told[0]["server"]["env"], json!(["TOKEN"]));
    }
}

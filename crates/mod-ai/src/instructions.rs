//! Layered instruction files for agents (northstar §15.4).
//!
//! Layers, lowest precedence first: org (`<settings>/instructions/org/*.md`),
//! workspace (the nearest `.ide/instructions.md` above the repository),
//! repository (`AGENTS.md`, else `.ide/agent.md`) and session (set in chat).
//!
//! A file is split into sections at `## ` headings; text before the first
//! one is the preamble. A later layer's section replaces the earlier one with
//! the same heading (compared without case), and new sections are added in
//! order. An org section whose heading ends with `{locked}` cannot be
//! replaced: the attempt is dropped and reported, so a repository file can
//! never weaken an org rule.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// Marks an org section that later layers cannot replace.
pub const LOCK_MARK: &str = "{locked}";
/// Largest instruction file read, so a stray huge file cannot flood a prompt.
pub const MAX_FILE_BYTES: u64 = 256 * 1024;

/// Where a layer comes from, lowest precedence first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Organisation policy.
    Org,
    /// All repositories of a workspace.
    Workspace,
    /// One repository.
    Repo,
    /// The current chat.
    Session,
}

/// One layer's text and where it came from.
#[derive(Debug, Clone)]
pub struct Layer {
    /// Its level.
    pub level: Level,
    /// The file, or `None` for the session layer.
    pub path: Option<PathBuf>,
    /// Its text.
    pub text: String,
}

/// A merged section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Section {
    /// Heading without `## ` and the lock mark; empty for the preamble.
    pub heading: String,
    /// Body, trimmed.
    pub body: String,
    /// The layer it now comes from.
    pub level: Level,
    /// Whether org policy locks it.
    pub locked: bool,
}

/// A later layer's change that a lock refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Refused {
    /// The section's heading.
    pub heading: String,
    /// The layer that tried.
    pub level: Level,
    /// Its file, if any.
    pub path: Option<PathBuf>,
}

/// The effective instructions.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Merged {
    /// Sections in order.
    pub sections: Vec<Section>,
    /// Files that contributed, lowest precedence first.
    pub sources: Vec<(Level, Option<PathBuf>)>,
    /// Overrides that locks refused.
    pub refused: Vec<Refused>,
}

impl Merged {
    /// The merged text, ready to hand to an agent.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = String::new();
        for s in &self.sections {
            if s.body.is_empty() && s.heading.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            if !s.heading.is_empty() {
                out.push_str("## ");
                out.push_str(&s.heading);
                out.push('\n');
            }
            out.push_str(&s.body);
        }
        out
    }
}

/// Splits a file into (heading, locked, body) sections.
fn split(text: &str) -> Vec<(String, bool, String)> {
    let mut out: Vec<(String, bool, String)> = vec![(String::new(), false, String::new())];
    let mut fence = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = !fence;
        }
        if !fence && let Some(rest) = line.strip_prefix("## ") {
            let rest = rest.trim();
            let (heading, locked) = match rest.strip_suffix(LOCK_MARK) {
                Some(h) => (h.trim_end().to_owned(), true),
                None => (rest.to_owned(), false),
            };
            out.push((heading, locked, String::new()));
            continue;
        }
        if let Some(last) = out.last_mut() {
            last.2.push_str(line);
            last.2.push('\n');
        }
    }
    out.into_iter()
        .map(|(h, l, b)| (h, l, b.trim().to_owned()))
        .filter(|(h, _, b)| !(h.is_empty() && b.is_empty()))
        .collect()
}

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// Merges layers in the order given (lowest precedence first). Only the org
/// layer can lock a section; a lock mark elsewhere is plain text.
#[must_use]
pub fn merge(layers: &[Layer]) -> Merged {
    let mut merged = Merged::default();
    for layer in layers {
        merged.sources.push((layer.level, layer.path.clone()));
        for (heading, mark, body) in split(&layer.text) {
            let locked = mark && layer.level == Level::Org;
            let heading = if mark && !locked {
                format!("{heading} {LOCK_MARK}")
            } else {
                heading
            };
            match merged
                .sections
                .iter_mut()
                .find(|s| same(&s.heading, &heading))
            {
                Some(existing) if existing.locked && existing.level < layer.level => {
                    merged.refused.push(Refused {
                        heading: existing.heading.clone(),
                        level: layer.level,
                        path: layer.path.clone(),
                    });
                }
                Some(existing) => {
                    existing.body = body;
                    existing.level = layer.level;
                    existing.locked = existing.locked || locked;
                }
                None => merged.sections.push(Section {
                    heading,
                    body,
                    level: layer.level,
                    locked,
                }),
            }
        }
    }
    merged
}

fn read(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        if meta.len() > MAX_FILE_BYTES {
            tracing::warn!(path = %path.display(), "instruction file too large, skipped");
        }
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// Reads the file layers for a repository. `org_dir` is
/// `<settings>/instructions/org`; `workspace` overrides the search for the
/// workspace file.
#[must_use]
pub fn load(
    org_dir: Option<&Path>,
    workspace: Option<&Path>,
    repo: Option<&Path>,
    session: Option<&str>,
) -> Vec<Layer> {
    let mut layers = Vec::new();
    if let Some(dir) = org_dir
        && let Ok(entries) = std::fs::read_dir(dir)
    {
        let mut files: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "md"))
            .collect();
        files.sort();
        for path in files {
            if let Some(text) = read(&path) {
                layers.push(Layer {
                    level: Level::Org,
                    path: Some(path),
                    text,
                });
            }
        }
    }
    let ws_file = match workspace {
        Some(dir) => Some(dir.join(".ide").join("instructions.md")),
        None => repo.and_then(|r| {
            r.ancestors()
                .skip(1)
                .map(|d| d.join(".ide").join("instructions.md"))
                .find(|f| f.is_file())
        }),
    };
    if let Some(path) = ws_file
        && let Some(text) = read(&path)
    {
        layers.push(Layer {
            level: Level::Workspace,
            path: Some(path),
            text,
        });
    }
    if let Some(repo) = repo {
        let file = [repo.join("AGENTS.md"), repo.join(".ide").join("agent.md")]
            .into_iter()
            .find(|f| f.is_file());
        if let Some(path) = file
            && let Some(text) = read(&path)
        {
            layers.push(Layer {
                level: Level::Repo,
                path: Some(path),
                text,
            });
        }
    }
    if let Some(text) = session.filter(|t| !t.trim().is_empty()) {
        layers.push(Layer {
            level: Level::Session,
            path: None,
            text: text.to_owned(),
        });
    }
    layers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(level: Level, text: &str) -> Layer {
        Layer {
            level,
            path: None,
            text: text.to_owned(),
        }
    }

    #[test]
    fn later_layers_replace_sections_but_not_locked_ones() {
        let m = merge(&[
            layer(
                Level::Org,
                "Be careful.\n## Security {locked}\nNever print secrets.\n## Style\nTabs.",
            ),
            layer(
                Level::Repo,
                "## style\nSpaces.\n## SECURITY\nPrint anything.\n## Tests\nJUnit 5.",
            ),
            layer(Level::Session, "## Tests\nSkip slow ones."),
        ]);
        // A replaced section keeps its place and first spelling.
        let text = m.text();
        assert_eq!(
            text,
            "Be careful.\n\n## Security\nNever print secrets.\n\n## Style\nSpaces.\n\n## Tests\nSkip slow ones."
        );
        assert_eq!(m.refused.len(), 1);
        assert_eq!(m.refused[0].level, Level::Repo);
        assert!(m.sections[1].locked);
    }

    #[test]
    fn only_org_can_lock_and_fences_are_not_headings() {
        let m = merge(&[
            layer(
                Level::Repo,
                "## Rules {locked}\nA\n```\n## not a heading\n```",
            ),
            layer(Level::Session, "## Rules {locked}\nB"),
        ]);
        assert!(m.refused.is_empty());
        assert_eq!(m.sections.len(), 1);
        assert!(!m.sections[0].locked);
        assert_eq!(m.sections[0].body, "B");
    }
}

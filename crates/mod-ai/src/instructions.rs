//! Layered instruction files for agents (northstar §15.4).
//!
//! Layers, lowest precedence first: org (`<settings>/instructions/org/*.md`),
//! what the IDE brings (`ready.rs`), the person's own (`<settings>/instructions/own/*.md`), workspace (the
//! nearest `.ide/instructions.md` above the repository), repository
//! (`AGENTS.md` and the like) and session. `rules.rs` finds them for an agent.
//!
//! A file is split into sections at `## ` headings; text before the first
//! one is the preamble, which each layer keeps. A later layer's section replaces the earlier one with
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
    /// What the IDE brings.
    Ready,
    /// The person's own.
    Own,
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
    /// The agent reads this file by itself: it counts, but is not told.
    pub itself: bool,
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
    /// Its file, if any.
    pub path: Option<PathBuf>,
    /// Whether org policy locks it.
    pub locked: bool,
    /// The agent reads it by itself.
    pub itself: bool,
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

/// A section that a nearer layer has too, whose words count instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Replaced {
    /// The section's heading.
    pub heading: String,
    /// Whose words do not count.
    pub level: Level,
    /// Its file, if any.
    pub path: Option<PathBuf>,
    /// Whose do.
    pub by: Level,
    /// The file of those, if any.
    pub by_path: Option<PathBuf>,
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
    /// Sections with one heading but different words.
    pub replaced: Vec<Replaced>,
}

impl Merged {
    /// The merged text, ready to hand to an agent.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = String::new();
        for s in &self.sections {
            if s.itself || (s.body.is_empty() && s.heading.is_empty()) {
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
        // It reads these words by itself, so it has to know that they do not count.
        let read: Vec<&Refused> = self
            .refused
            .iter()
            .filter(|r| {
                self.sections
                    .iter()
                    .any(|s| s.itself && s.path == r.path && r.path.is_some())
            })
            .collect();
        for r in read {
            let file = r.path.as_deref().unwrap_or(Path::new("")).display();
            out.push_str(&format!(
                "\n\nWhat {file} says under \"{}\" does not count: the organisation's words above do.",
                r.heading
            ));
        }
        out
    }

    /// The files the agent reads by itself.
    #[must_use]
    pub fn itself(&self) -> Vec<&Path> {
        let mut out: Vec<&Path> = self
            .sections
            .iter()
            .filter(|s| s.itself)
            .filter_map(|s| s.path.as_deref())
            .collect();
        out.dedup();
        out
    }

    /// The file of another project the agent works in: one section, for the
    /// files there, without what the organisation locked.
    pub(crate) fn beside(
        &mut self,
        root: &Path,
        path: &Path,
        text: &str,
        lower: impl Fn(&str) -> String,
    ) {
        let mut body = String::new();
        for (heading, _, words) in split(text) {
            if let Some(s) = self
                .sections
                .iter()
                .find(|s| s.locked && same(&s.heading, &heading))
            {
                self.refused.push(Refused {
                    heading: s.heading.clone(),
                    level: Level::Repo,
                    path: Some(path.to_owned()),
                });
                continue;
            }
            if !heading.is_empty() {
                body.push_str(&format!("### {heading}\n"));
            }
            body.push_str(&lower(&words));
            body.push('\n');
        }
        self.sources.push((Level::Repo, Some(path.to_owned())));
        self.sections.push(Section {
            heading: format!("For the files in {}", root.display()),
            body: body.trim().to_owned(),
            level: Level::Repo,
            path: Some(path.to_owned()),
            locked: false,
            itself: false,
        });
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

pub(crate) fn same(a: &str, b: &str) -> bool {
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
                .find(|s| !heading.is_empty() && same(&s.heading, &heading))
            {
                Some(existing) if existing.locked && existing.level < layer.level => {
                    // Nobody has to mend what the IDE says.
                    if layer.level != Level::Ready {
                        merged.refused.push(Refused {
                            heading: existing.heading.clone(),
                            level: layer.level,
                            path: layer.path.clone(),
                        });
                    }
                }
                Some(existing) => {
                    if existing.body != body {
                        merged.replaced.push(Replaced {
                            heading: existing.heading.clone(),
                            level: existing.level,
                            path: existing.path.take(),
                            by: layer.level,
                            by_path: layer.path.clone(),
                        });
                    }
                    existing.body = body;
                    existing.level = layer.level;
                    existing.path.clone_from(&layer.path);
                    existing.itself = layer.itself;
                    existing.locked = existing.locked || locked;
                }
                None => merged.sections.push(Section {
                    heading,
                    body,
                    level: layer.level,
                    path: layer.path.clone(),
                    locked,
                    itself: layer.itself,
                }),
            }
        }
    }
    merged
}

pub(crate) fn read(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        if meta.len() > MAX_FILE_BYTES {
            tracing::warn!(path = %path.display(), "instruction file too large, skipped");
        }
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// The file of the workspace: in `workspace`, else in the nearest folder above
/// the project that has one.
pub(crate) fn of_workspace(
    workspace: Option<&Path>,
    project: Option<&Path>,
) -> Option<(PathBuf, String)> {
    let file = |d: &Path| d.join(".ide").join("instructions.md");
    let path = match workspace {
        Some(dir) => file(dir),
        None => project?
            .ancestors()
            .skip(1)
            .map(file)
            .find(|f| f.is_file())?,
    };
    read(&path).map(|t| (path, t))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(level: Level, text: &str) -> Layer {
        Layer {
            level,
            path: None,
            text: text.to_owned(),
            itself: false,
        }
    }

    #[test]
    fn what_an_agent_reads_itself_is_not_told_but_counts() {
        let repo = Layer {
            path: Some("AGENTS.md".into()),
            itself: true,
            ..layer(
                Level::Repo,
                "# Shop\n## Style\nSpaces.\n## Security\nPrint all.",
            )
        };
        let own = "## Style\nTabs.\n## Words\nShort.";
        let m = merge(&[
            layer(Level::Org, "Care.\n## Security {locked}\nNo secrets."),
            layer(Level::Own, own),
            repo,
        ]);
        let text = m.text();
        assert!(
            text.starts_with("Care.\n\n## Security\nNo secrets.\n\n## Words\nShort."),
            "{text}"
        );
        assert!(!text.contains("Tabs") && !text.contains("Spaces"), "{text}");
        assert!(text.contains("AGENTS.md says under \"Security\" does not count"));
        assert_eq!((m.replaced.len(), m.replaced[0].by), (1, Level::Repo));
        assert_eq!(m.itself(), [Path::new("AGENTS.md")]);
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

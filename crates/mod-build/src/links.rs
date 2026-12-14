//! Cross-repository links: one worktree's build depends on an artifact that
//! another worktree builds.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::Serialize;

use crate::model::Project;

/// A dependency that another open worktree builds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Link {
    /// The worktree that depends.
    pub from_root: PathBuf,
    /// Its module.
    pub from_module: String,
    /// `group:artifact`.
    pub artifact: String,
    /// Version it asks for.
    pub wanted: Option<String>,
    /// The worktree that builds it.
    pub to_root: PathBuf,
    /// The module there.
    pub to_module: String,
    /// Version that worktree builds.
    pub built: Option<String>,
    /// Both versions are known and equal.
    pub same_version: bool,
}

/// Every link between the given projects.
#[must_use]
pub fn links(projects: &[Project]) -> Vec<Link> {
    let mut builders: HashMap<String, Vec<(&Project, &crate::model::BuildModule)>> = HashMap::new();
    for p in projects {
        for m in &p.modules {
            if let Some(c) = &m.coords {
                builders.entry(c.key()).or_default().push((p, m));
            }
        }
    }
    let mut out = Vec::new();
    for p in projects {
        for m in &p.modules {
            for d in &m.dependencies {
                let key = d.coords.key();
                for (to, tm) in builders.get(&key).map(Vec::as_slice).unwrap_or_default() {
                    if to.root == p.root {
                        continue;
                    }
                    let built = tm.coords.as_ref().and_then(|c| c.version.clone());
                    out.push(Link {
                        from_root: p.root.clone(),
                        from_module: m.name.clone(),
                        artifact: key.clone(),
                        wanted: d.coords.version.clone(),
                        same_version: built.is_some() && built == d.coords.version,
                        built,
                        to_root: to.root.clone(),
                        to_module: tm.name.clone(),
                    });
                }
            }
        }
    }
    out
}

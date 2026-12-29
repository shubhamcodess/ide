//! Finds what a worktree can run: each `main` in production sources, with
//! the framework it starts (a Spring Boot application, a Kafka Streams
//! topology, a plain main) and the build module that holds it. The answer
//! is what a new profile is filled from.

use std::path::{Path, PathBuf};

use mod_build::RootKind;
use mod_tests::parse::{Lang, parse};
use serde::Serialize;

use crate::profile::Kind;

/// Files larger than this are not parsed (generated sources).
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// One launchable main.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    /// Binary class name (`com.acme.App`, `com.acme.AppKt`).
    pub main: String,
    /// What it starts.
    pub kind: Kind,
    /// Build module that holds it, when the build model is known.
    pub module: Option<String>,
    /// File relative to the worktree.
    pub file: String,
    /// Line of the `main`.
    pub line: u32,
    /// A profile name to suggest.
    pub suggested_name: String,
}

/// Launchable mains of a worktree, Spring Boot and Kafka Streams ones first.
#[must_use]
pub fn detect(root: &Path) -> Vec<Candidate> {
    let project = mod_build::read(root).ok().flatten();
    let dirs: Vec<PathBuf> = match &project {
        Some(p) => p
            .modules
            .iter()
            .flat_map(|m| m.sources.iter())
            .filter(|s| s.kind == RootKind::Main)
            .map(|s| root.join(&s.path))
            .collect(),
        None => Vec::new(),
    };
    let mut parser = tree_sitter::Parser::new();
    let mut out = Vec::new();
    let files: Vec<(PathBuf, String)> = if project.is_some() {
        mod_tests::discover::source_files(root, &dirs)
    } else {
        let rel = |p: &Path| {
            p.strip_prefix(root)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/")
        };
        crate::plain::files(root)
            .into_iter()
            .map(|p| (p.clone(), rel(&p)))
            .collect()
    };
    for (path, rel) in files {
        let Some(lang) = Lang::of(&path) else {
            continue;
        };
        if std::fs::metadata(&path).map_or(true, |m| m.len() > MAX_FILE_BYTES) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if !text.contains("main") {
            continue;
        }
        let Ok(unit) = parse(&mut parser, lang, &text) else {
            continue;
        };
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let mains = mod_tests::lenses::mains(lang, &unit, stem);
        if mains.is_empty() {
            continue;
        }
        let kind = kind_of(&text);
        let module = project.as_ref().and_then(|p| {
            p.modules
                .iter()
                .filter(|m| {
                    m.dir.is_empty() || m.dir == "." || rel.starts_with(&format!("{}/", m.dir))
                })
                .max_by_key(|m| if m.dir == "." { 0 } else { m.dir.len() })
                .map(|m| m.name.clone())
        });
        for (line, main, _) in mains {
            out.push(Candidate {
                suggested_name: suggest(&main, module.as_deref()),
                main,
                kind,
                module: module.clone(),
                file: rel.clone(),
                line,
            });
        }
    }
    let rank = |k: Kind| match k {
        Kind::SpringBoot => 0,
        Kind::KafkaStreams => 1,
        Kind::Main | Kind::Tests | Kind::Build => 2,
    };
    out.sort_by(|a, b| {
        rank(a.kind)
            .cmp(&rank(b.kind))
            .then(a.file.cmp(&b.file))
            .then(a.line.cmp(&b.line))
    });
    out
}

/// What a run setting can be filled from beside its class.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Around {
    /// Spring profiles that have a configuration file (`application-dev.yml`).
    pub profiles: Vec<String>,
    /// Files with environment variables, relative to the worktree.
    pub env_files: Vec<String>,
}

/// Looks for profiles and `.env` files, a few folders deep.
#[must_use]
pub fn around(root: &Path) -> Around {
    const DEEP: usize = 8;
    const SKIP: [&str; 6] = ["target", "build", "node_modules", "out", "bin", "dist"];
    let mut found = Around::default();
    let mut stack = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                if depth < DEEP && !name.starts_with('.') && !SKIP.contains(&name.as_str()) {
                    stack.push((e.path(), depth + 1));
                }
                continue;
            }
            let profile = name.strip_prefix("application-").and_then(|n| {
                [".yml", ".yaml", ".properties"]
                    .iter()
                    .find_map(|end| n.strip_suffix(end))
            });
            if let Some(p) = profile.filter(|p| !p.is_empty()) {
                found.profiles.push(p.to_owned());
            } else if name == ".env" || name.starts_with(".env.") || name.ends_with(".env") {
                let path = e.path();
                let rel = path.strip_prefix(root).unwrap_or(&path);
                found
                    .env_files
                    .push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    found.profiles.sort();
    found.profiles.dedup();
    found.env_files.sort();
    found
}

fn kind_of(text: &str) -> Kind {
    if text.contains("@SpringBootApplication")
        || text.contains("SpringApplication.run")
        || text.contains("runApplication<")
    {
        Kind::SpringBoot
    } else if text.contains("KafkaStreams") || text.contains("StreamsBuilder") {
        Kind::KafkaStreams
    } else {
        Kind::Main
    }
}

/// `payments` for module `:payments`, else the class's simple name in
/// kebab case without a trailing `Application`/`App`/`Kt`.
fn suggest(main: &str, module: Option<&str>) -> String {
    let from_module = module
        .map(|m| m.trim_start_matches(':').replace(':', "-"))
        .filter(|m| !m.is_empty());
    let raw = from_module.unwrap_or_else(|| {
        let simple = main.rsplit(['.', '$']).next().unwrap_or(main);
        let simple = simple.strip_suffix("Kt").unwrap_or(simple);
        let simple = simple
            .strip_suffix("Application")
            .or_else(|| simple.strip_suffix("App"))
            .filter(|s| !s.is_empty())
            .unwrap_or(simple);
        let mut s = String::new();
        for (i, c) in simple.chars().enumerate() {
            if c.is_ascii_uppercase() && i > 0 {
                s.push('-');
            }
            s.push(c.to_ascii_lowercase());
        }
        s
    });
    let clean: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if clean.is_empty() {
        "service".to_owned()
    } else {
        clean
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn finds_profiles_and_env_files_but_not_built_ones() {
        let dir = tempfile::tempdir().unwrap();
        let put = |path: &str| {
            let file = dir.path().join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        };
        for path in [
            "app/src/main/resources/application-local.yml",
            "app/src/main/resources/application-dev.properties",
            "app/src/test/resources/application-dev.yaml",
            "app/src/main/resources/application.yml",
            "app/target/classes/application-built.yml",
            ".env",
            "deploy/local.env",
        ] {
            put(path);
        }
        let found = around(dir.path());
        assert_eq!(found.profiles, ["dev", "local"]);
        assert_eq!(found.env_files, [".env", "deploy/local.env"]);
    }

    #[test]
    fn finds_mains_and_their_frameworks() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src/main/java/com/acme");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(
            src.join("PaymentsApplication.java"),
            "package com.acme;\n@SpringBootApplication\npublic class PaymentsApplication {\n  public static void main(String[] args) { SpringApplication.run(PaymentsApplication.class, args); }\n}\n",
        )
        .unwrap();
        std::fs::write(
            src.join("Tool.java"),
            "package com.acme;\npublic class Tool {\n  public static void main(String[] args) {}\n  void helper() {}\n}\n",
        )
        .unwrap();
        std::fs::write(
            src.join("Helper.java"),
            "package com.acme;\nclass Helper { void run(String[] args) {} }\n",
        )
        .unwrap();
        let kt = dir.path().join("src/main/kotlin/com/acme");
        std::fs::create_dir_all(&kt).unwrap();
        std::fs::write(
            kt.join("Router.kt"),
            "package com.acme\nfun main() { val b = StreamsBuilder(); KafkaStreams(b.build(), props).start() }\n",
        )
        .unwrap();
        let found = detect(dir.path());
        let names: Vec<(&str, Kind)> = found.iter().map(|c| (c.main.as_str(), c.kind)).collect();
        assert_eq!(
            names,
            vec![
                ("com.acme.PaymentsApplication", Kind::SpringBoot),
                ("com.acme.RouterKt", Kind::KafkaStreams),
                ("com.acme.Tool", Kind::Main),
            ]
        );
        assert_eq!(found[0].suggested_name, "payments");
        assert_eq!(found[1].suggested_name, "router");
        assert_eq!(
            found[0].file,
            "src/main/java/com/acme/PaymentsApplication.java"
        );
    }

    #[test]
    fn names() {
        assert_eq!(suggest("a.b.OrderServiceApp", None), "order-service");
        assert_eq!(suggest("a.b.App", None), "app");
        assert_eq!(
            suggest("a.b.X", Some(":services:ledger")),
            "services-ledger"
        );
    }
}

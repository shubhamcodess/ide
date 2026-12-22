//! Configuration files and scripts in the editor: JSON, YAML, properties,
//! TOML, Dockerfile, SQL and shell (ADR-0052).
//!
//! Each has a reader of its own in place of a grammar: such files are half
//! written while one types, and a reader says in words what is wrong and
//! still colours what comes after.

mod docker;
mod json;
mod properties;
mod scan;
mod shell;
mod sql;
mod toml;
mod yaml;

use core_syntax::PlainLanguage;

fn ends(name: &str, with: &[&str]) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, e)| with.contains(&e))
}

const fn lang(
    id: &'static str,
    takes: fn(&str) -> bool,
    read: fn(&str) -> core_syntax::Reading,
) -> PlainLanguage {
    PlainLanguage { id, takes, read }
}

/// Every language of this crate; the first that takes a name has it.
#[must_use]
pub fn languages() -> Vec<PlainLanguage> {
    vec![
        lang(
            "jsonc",
            |n| {
                ends(n, &["jsonc", "json5", "code-workspace"])
                    || (n.starts_with("tsconfig") && n.ends_with(".json"))
                    || matches!(
                        n,
                        "settings.json"
                            | "launch.json"
                            | "tasks.json"
                            | "extensions.json"
                            | "keybindings.json"
                            | "devcontainer.json"
                            | ".eslintrc.json"
                            | ".babelrc"
                    )
            },
            json::with_comments,
        ),
        lang("jsonl", |n| ends(n, &["jsonl", "ndjson"]), json::lines),
        lang(
            "json",
            |n| {
                ends(n, &["json", "avsc", "har", "geojson", "webmanifest"])
                    || matches!(n, ".prettierrc" | "composer.lock" | "pipfile.lock")
            },
            json::strict,
        ),
        lang("yaml", |n| ends(n, &["yml", "yaml"]), yaml::read),
        lang("properties", |n| ends(n, &["properties"]), properties::read),
        lang(
            "env",
            |n| n == ".env" || n.starts_with(".env.") || ends(n, &["env"]),
            properties::env,
        ),
        lang(
            "toml",
            |n| ends(n, &["toml"]) || matches!(n, "cargo.lock" | "poetry.lock"),
            toml::read,
        ),
        lang(
            "ini",
            |n| ends(n, &["ini", "cfg"]) || matches!(n, ".editorconfig" | ".gitconfig" | ".npmrc"),
            toml::ini,
        ),
        lang(
            "ignore",
            |n| {
                (n.starts_with('.') && n.ends_with("ignore"))
                    || matches!(n, ".gitattributes" | "codeowners")
            },
            properties::ignore,
        ),
        lang(
            "dockerfile",
            |n| {
                n == "dockerfile"
                    || n == "containerfile"
                    || n.starts_with("dockerfile.")
                    || ends(n, &["dockerfile"])
            },
            docker::read,
        ),
        lang("sql", |n| ends(n, &["sql", "ddl", "dml"]), sql::read),
        lang(
            "shell",
            |n| {
                ends(n, &["sh", "bash", "ksh"])
                    || matches!(
                        n,
                        "mvnw" | "gradlew" | ".bashrc" | ".bash_profile" | ".profile"
                    )
            },
            shell::read,
        ),
        // The same words; what else zsh allows is not checked.
        lang(
            "zsh",
            |n| ends(n, &["zsh"]) || matches!(n, ".zshrc" | ".zshenv" | ".zprofile"),
            shell::colours,
        ),
    ]
}

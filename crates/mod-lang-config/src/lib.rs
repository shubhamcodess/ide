//! Configuration files and scripts in the editor: JSON, YAML, properties,
//! TOML, Dockerfile, SQL and shell (ADR-0052); and the pages, documents and
//! other files that stand beside the code (ADR-0068).
//!
//! Each has a reader of its own in place of a grammar: such files are half
//! written while one types, and a reader says in words what is wrong and
//! still colours what comes after.

mod code;
mod compose;
mod css;
mod docker;
mod html;
mod json;
mod keys;
mod known;
mod properties;
mod scan;
mod shell;
mod sql;
mod suggest;
mod text;
mod toml;
mod yaml;

use core_syntax::PlainLanguage;
pub use suggest::{Choice, Suggestions, about, suggest};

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

const NO_DOCKERFILE: &[&str] = &[
    "ts",
    "tsx",
    "js",
    "mjs",
    "cjs",
    "py",
    "go",
    "rs",
    "rb",
    "java",
    "kt",
    "md",
    "txt",
    "json",
    "yml",
    "yaml",
    "dockerignore",
];

/// `compose.yaml`, `docker-compose.yml`, `compose.dev.yaml`.
fn is_compose(n: &str) -> bool {
    ends(n, &["yml", "yaml"])
        && n.strip_prefix("docker-")
            .unwrap_or(n)
            .strip_prefix("compose")
            .is_some_and(|r| r.starts_with(['.', '-', '_']))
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
        lang(
            "compose",
            |n| {
                let stem = n.strip_prefix("docker-").unwrap_or(n);
                matches!(stem, "compose.yaml" | "compose.yml")
            },
            compose::whole,
        ),
        // `compose.dev.yaml` is laid over `compose.yaml`.
        lang("compose", is_compose, compose::part),
        lang("yaml", |n| ends(n, &["yml", "yaml"]), yaml::read),
        lang(
            "properties",
            |n| ends(n, &["properties", "factories"]),
            properties::read,
        ),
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
                // `Dockerfile.dev`, but not code that writes such files.
                let kind = n
                    .strip_prefix("dockerfile")
                    .or_else(|| n.strip_prefix("containerfile"));
                match kind {
                    Some("") => true,
                    Some(k) => k.starts_with('.') && !ends(n, NO_DOCKERFILE),
                    None => ends(n, &["dockerfile"]),
                }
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
        lang("html", |n| ends(n, &["html", "htm"]), html::read),
        // Templates and components: what a tag needs is not known here.
        lang(
            "template",
            |n| {
                ends(
                    n,
                    &[
                        "ftl", "ftlh", "mustache", "hbs", "vm", "jsp", "jspx", "tag", "vue", "svg",
                        "peb",
                    ],
                )
            },
            html::colours,
        ),
        lang("css", |n| ends(n, &["css"]), css::css),
        lang("scss", |n| ends(n, &["scss", "less"]), css::nested),
        lang(
            "script",
            |n| ends(n, &["js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx"]),
            code::script,
        ),
        lang(
            "groovy",
            |n| ends(n, &["groovy", "gradle", "gvy"]) || n.starts_with("jenkinsfile"),
            code::groovy,
        ),
        lang("scala", |n| ends(n, &["scala", "sbt", "sc"]), code::scala),
        lang("python", |n| ends(n, &["py", "pyi"]), code::python),
        lang("go", |n| ends(n, &["go"]) || n == "go.mod", code::go),
        lang("proto", |n| ends(n, &["proto"]), code::proto),
        lang(
            "graphql",
            |n| ends(n, &["graphql", "graphqls", "gql"]),
            code::graphql,
        ),
        lang(
            "conf",
            |n| ends(n, &["conf", "hocon", "tf", "tfvars", "hcl"]),
            code::conf,
        ),
        lang(
            "markdown",
            |n| ends(n, &["md", "markdown", "mdx"]),
            text::markdown,
        ),
        lang("csv", |n| ends(n, &["csv", "tsv"]), text::table),
        lang("http", |n| ends(n, &["http", "rest"]), text::http),
        lang("manifest", |n| ends(n, &["mf"]), text::manifest),
        lang("batch", |n| ends(n, &["cmd", "bat"]), text::batch),
        lang(
            "list",
            |n| {
                ends(n, &["imports"])
                    || matches!(
                        n,
                        "requirements.txt" | "robots.txt" | "cmakelists.txt" | "makefile"
                    )
            },
            text::list,
        ),
        lang(
            "text",
            |n| {
                ends(n, &["txt", "text", "adoc", "asciidoc", "rst"])
                    || matches!(
                        n,
                        "license"
                            | "licence"
                            | "notice"
                            | "readme"
                            | "changelog"
                            | "authors"
                            | "contributors"
                            | "copying"
                            | "version"
                    )
            },
            text::text,
        ),
    ]
}

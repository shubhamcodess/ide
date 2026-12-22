//! Built-in module between types and JSON (northstar §24.8, ADR-0050).
//!
//! - `code.sample {root, path, line?, col?, text?}`: sample JSON of a Java
//!   or Kotlin type, with the types it is made of, as Jackson writes it.
//!   Answers `{name, json, missing, cut}`: the types no repository
//!   declares, and whether a very large one was cut short.
//! - `code.from_json {json, name, style, package?}`: a Java record or class
//!   or a Kotlin data class that reads this JSON. Answers `{text}`.
//! - `data.convert {text, from, to}`: `json`, `yaml` or `properties` as
//!   another of them. Answers `{text}`.
//! - `data.format {text, format}`: `xml` or `yaml` laid out again, white space
//!   only. Answers `{text}`.

pub mod convert;
pub mod generate;
pub mod json;
pub mod layout;
pub mod sample;
pub mod shape;

use std::path::PathBuf;
use std::sync::Arc;

use plugin_sdk::{Manifest, Module, ModuleContext, PluginError, async_trait};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// Commands this module contributes.
pub const COMMANDS: &[&str] = &[
    "code.sample",
    "code.from_json",
    "data.convert",
    "data.format",
];

pub(crate) fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Failed(msg.into())
}

fn params<T: DeserializeOwned>(v: Value) -> Result<T, PluginError> {
    serde_json::from_value(v).map_err(|e| fail(format!("invalid parameters: {e}")))
}

#[derive(Debug, Deserialize)]
struct SampleParams {
    root: PathBuf,
    path: String,
    #[serde(default)]
    line: Option<usize>,
    #[serde(default)]
    col: usize,
    #[serde(default)]
    text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FormatParams {
    text: String,
    format: String,
}

#[derive(Debug, Deserialize)]
struct FromParams {
    json: String,
    name: String,
    style: generate::Style,
    #[serde(default)]
    package: String,
}

#[derive(Debug, Deserialize)]
struct ConvertParams {
    text: String,
    from: convert::Format,
    to: convert::Format,
}

/// The module.
#[derive(Debug, Default)]
pub struct ShapesModule;

impl ShapesModule {
    /// The module, ready to register.
    #[must_use]
    pub fn bundle() -> Arc<dyn Module> {
        Arc::new(Self)
    }
}

#[async_trait]
impl Module for ShapesModule {
    fn manifest(&self) -> Manifest {
        let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Manifest {
            id: "dev.core.shapes".to_owned(),
            version: semver::Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            api: semver::VersionReq {
                comparators: vec![semver::Comparator {
                    op: semver::Op::Caret,
                    major: 1,
                    minor: Some(5),
                    patch: None,
                    pre: semver::Prerelease::EMPTY,
                }],
            },
            kind: plugin_sdk::PluginKind::Builtin,
            activation: plugin_sdk::Activation {
                on: strings(&["command:code.*", "command:data.*"]),
            },
            permissions: plugin_sdk::Permissions {
                network: Vec::new(),
                secrets: Vec::new(),
                fs: strings(&["worktrees:read"]),
                process: false,
                commands: strings(&["nav.resolve"]),
            },
            contributes: plugin_sdk::Contributes {
                commands: strings(COMMANDS),
                ledger_events: Vec::new(),
            },
        }
    }

    async fn invoke(
        &self,
        ctx: &ModuleContext,
        command: &str,
        p: Value,
    ) -> Result<Value, PluginError> {
        match command {
            "code.sample" => {
                let q: SampleParams = params(p)?;
                sample::answer(ctx, q.root, q.path, q.text, q.line.map(|l| (l, q.col))).await
            }
            "code.from_json" => {
                let q: FromParams = params(p)?;
                let v = generate::read(&q.json).map_err(fail)?;
                let text = generate::source(&v, &q.name, &q.package, q.style).map_err(fail)?;
                Ok(json!({ "text": text }))
            }
            "data.convert" => {
                let q: ConvertParams = params(p)?;
                Ok(json!({ "text": convert::convert(&q.text, q.from, q.to).map_err(fail)? }))
            }
            "data.format" => {
                let q: FormatParams = params(p)?;
                let text = q.text.replace("\r\n", "\n");
                let out = match q.format.as_str() {
                    "xml" => layout::xml(&text),
                    "yaml" => layout::yaml(&text),
                    other => Err(format!("`{other}` cannot be laid out")),
                };
                Ok(json!({ "text": out.map_err(fail)? }))
            }
            other => Err(PluginError::UnknownCommand(other.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_valid() {
        let m = ShapesModule.manifest();
        assert_eq!(m.contributes.commands.len(), COMMANDS.len());
        assert!(m.validate().is_ok());
    }
}

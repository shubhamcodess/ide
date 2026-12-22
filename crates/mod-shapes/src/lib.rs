//! Built-in module between types and JSON (northstar §24.8, ADR-0050).
//!
//! - `code.sample {root, path, line?, col?, text?}`: sample JSON of a Java
//!   or Kotlin type, with the types it is made of, as Jackson writes it.
//!   Answers `{name, json, missing, cut}`: the types no repository
//!   declares, and whether a very large one was cut short.
//! - `code.from_json {json, name, style, package?}`: a Java record or class
//!   or a Kotlin data class that reads this JSON. Answers `{text}`.
//! - `code.to_kotlin {text, root?}`: Java as Kotlin; with a root, enums of
//!   constants after `case` are looked up in the index. Answers `{text, notes}`, a note
//!   `{line, message}` for each place to look at, by its line in the Java.
//! - `data.convert {text, from, to}`: `json`, `yaml` or `properties` as
//!   another of them. Answers `{text}`.
//! - `data.format {text, format}`: `xml` or `yaml` laid out again, white space
//!   only. Answers `{text}`.

pub mod convert;
pub mod generate;
pub mod json;
pub mod kotlin;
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
    "code.to_kotlin",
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

#[derive(Deserialize)]
struct JavaParams {
    text: String,
    #[serde(default)]
    root: Option<PathBuf>,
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
                commands: strings(&["nav.resolve", "search.symbols"]),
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
            "code.to_kotlin" => {
                let q: JavaParams = params(p)?;
                let text = q.text.replace("\r\n", "\n");
                let mut k = kotlin::convert(&text).map_err(fail)?;
                let known = enums_of(ctx, q.root.as_deref(), &k.unknown).await;
                if !known.is_empty() {
                    k = kotlin::convert_with(&text, &known).map_err(fail)?;
                }
                Ok(json!({ "text": k.text, "notes": k.notes }))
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

/// The enums that have all constants of a `switch`, from the index: this
/// repository's first, then any. Two that fit are no answer.
async fn enums_of(
    ctx: &ModuleContext,
    root: Option<&std::path::Path>,
    unknown: &[Vec<String>],
) -> Vec<kotlin::EnumOf> {
    let mut out: Vec<kotlin::EnumOf> = Vec::new();
    let Some(root) = root else { return out };
    for names in unknown {
        if out.iter().any(|e| &e.names == names) {
            continue;
        }
        for scope in [json!({ "roots": [root] }), json!({ "all": true })] {
            let mut left: Option<std::collections::BTreeSet<(String, String)>> = None;
            for name in names {
                let mut q = scope.clone();
                q["query"] = json!(name);
                q["limit"] = json!(200);
                let Ok(found) = ctx.invoke("search.symbols", q).await else {
                    return out;
                };
                let here = symbols(&found)
                    .filter(|s| s["kind"] == "enum_member" && s["name"] == name.as_str())
                    .filter_map(|s| {
                        Some((
                            s["package"].as_str()?.to_owned(),
                            s["container"].as_str()?.to_owned(),
                        ))
                    })
                    .collect();
                left = Some(match left {
                    None => here,
                    Some(l) => l.intersection(&here).cloned().collect(),
                });
            }
            let left = left.unwrap_or_default();
            if left.len() == 1
                && let Some((package, show)) = left.into_iter().next()
            {
                let outer = show.split('.').next().unwrap_or_default();
                let import = if package.is_empty() {
                    outer.to_owned()
                } else {
                    format!("{package}.{outer}")
                };
                out.push(kotlin::EnumOf {
                    names: names.clone(),
                    show,
                    import,
                });
                break;
            }
        }
    }
    out
}

/// The hits of a symbol search.
fn symbols(answer: &Value) -> impl Iterator<Item = &Value> {
    let list = answer.as_array().or_else(|| answer["symbols"].as_array());
    list.into_iter().flatten()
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

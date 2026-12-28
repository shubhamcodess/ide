//! Plugins that an agent has by itself (ADR-0136): installed with its own
//! command, read from its folder, never written there. What an agent has of its
//! own is not given to it a second time.

use std::path::{Path, PathBuf};

use plugin_sdk::ModuleContext;
use serde_json::Value;

use crate::kinds::Vendor;
use crate::plugins::name_of;
use crate::providers;

const LARGEST: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) name: String,
    pub(crate) dir: PathBuf,
    /// The agent uses it, in every folder.
    pub(crate) counts: bool,
}

/// What one account has.
pub(crate) struct Has {
    pub(crate) agent: String,
    pub(crate) kind: &'static str,
    home: Option<PathBuf>,
    pub(crate) plugins: Vec<Found>,
}

/// Accounts that share a folder.
pub(crate) struct Group {
    pub(crate) kind: &'static str,
    pub(crate) agents: Vec<String>,
    pub(crate) plugins: Vec<Found>,
}

fn json_in(path: &Path) -> Option<Value> {
    let m = std::fs::metadata(path).ok()?;
    let bytes = (m.is_file() && m.len() <= LARGEST).then(|| std::fs::read(path).ok())??;
    serde_json::from_slice(&bytes).ok()
}

fn of_claude(home: &Path) -> Vec<Found> {
    let Some(v) = json_in(&home.join("plugins/installed_plugins.json")) else {
        return Vec::new();
    };
    let on = json_in(&home.join("settings.json")).unwrap_or_default();
    let mut out: Vec<Found> = Vec::new();
    for (key, places) in v["plugins"].as_object().into_iter().flatten() {
        for p in places.as_array().into_iter().flatten() {
            let Some(dir) = p["installPath"].as_str().map(PathBuf::from) else {
                continue;
            };
            let name = name_of(key.split('@').next().unwrap_or(key));
            let whole = p["scope"].as_str().unwrap_or("user") == "user";
            let counts = whole && on["enabledPlugins"][key] == true;
            if dir.is_dir() && !out.iter().any(|f| f.name == name && f.dir == dir) {
                out.push(Found { name, dir, counts });
            }
        }
    }
    out
}

fn of_copilot(home: &Path) -> Vec<Found> {
    let below = |d: &Path| -> Vec<PathBuf> {
        let mut l: Vec<PathBuf> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        l.sort();
        l
    };
    let lists = below(&home.join("installed-plugins"));
    if lists.is_empty() {
        return Vec::new();
    }
    let on = json_in(&home.join("settings.json")).unwrap_or_default();
    let mut out = Vec::new();
    for l in lists {
        let list = l.file_name().unwrap_or_default().to_string_lossy();
        for dir in below(&l) {
            let folder = dir.file_name().unwrap_or_default().to_string_lossy();
            let off = on["enabledPlugins"][format!("{folder}@{list}")] == false;
            // Those got without a list lie in a folder that is not their name.
            let own = crate::plugins::manifest_in(&dir)
                .and_then(|m| json_in(&dir.join(m)))
                .and_then(|v| v["name"].as_str().map(str::to_owned));
            out.push(Found {
                name: name_of(own.as_deref().unwrap_or(&folder)),
                counts: !off,
                dir: dir.clone(),
            });
        }
    }
    out
}

/// Every account with what it has by itself.
pub(crate) fn by_agent(ctx: &ModuleContext) -> Vec<Has> {
    let agents = ctx.data_dir("agents");
    let mut out: Vec<Has> = Vec::new();
    for p in providers::agents(|k| ctx.setting(k)) {
        let usual = match p.vendor {
            Vendor::Claude => ".claude",
            Vendor::Copilot => ".copilot",
            _ => "",
        };
        let var = p.vendor.home().unwrap_or_default();
        let home = (!usual.is_empty())
            .then(|| {
                let own = p.home(agents.as_deref()).map(|(_, d)| d);
                p.env
                    .get(var)
                    .map(PathBuf::from)
                    .or(own)
                    .or_else(|| std::env::var_os(var).map(PathBuf::from))
                    .or_else(|| crate::reach::user_home().map(|h| h.join(usual)))
            })
            .flatten();
        let mine = |h: &&Has| home.is_some() && h.home == home && h.kind == p.vendor.id();
        let same = out.iter().find(mine);
        let plugins = match (&home, same) {
            (_, Some(h)) => h.plugins.clone(),
            (Some(h), _) if p.vendor == Vendor::Claude => of_claude(h),
            (Some(h), _) => of_copilot(h),
            (None, _) => Vec::new(),
        };
        out.push(Has {
            agent: p.id.clone(),
            kind: p.vendor.id(),
            home,
            plugins,
        });
    }
    out
}

/// The same, each folder once.
pub(crate) fn places(ctx: &ModuleContext) -> Vec<Group> {
    let mut out: Vec<(Option<PathBuf>, Group)> = Vec::new();
    for h in by_agent(ctx) {
        if h.plugins.is_empty() {
            continue;
        }
        match out
            .iter_mut()
            .find(|(home, g)| *home == h.home && g.kind == h.kind)
        {
            Some((_, g)) => g.agents.push(h.agent),
            None => out.push((
                h.home,
                Group {
                    kind: h.kind,
                    agents: vec![h.agent],
                    plugins: h.plugins,
                },
            )),
        }
    }
    out.into_iter().map(|(_, g)| g).collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::json;

    #[test]
    fn what_agents_have_by_themselves_is_read_from_their_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let put = |f: &str, v: Value| {
            let at = home.join(f);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, v.to_string()).unwrap();
        };
        let kit = home.join("plugins/cache/kit");
        std::fs::create_dir_all(&kit).unwrap();
        let at = |scope: &str| json!([{ "scope": scope, "installPath": kit }]);
        put(
            "plugins/installed_plugins.json",
            json!({ "plugins": {
                "kit@team": at("user"), "idle@team": at("user"), "shop@team": at("project"),
                "lost@team": [{ "scope": "user", "installPath": home.join("gone") }],
            } }),
        );
        put(
            "settings.json",
            json!({ "enabledPlugins": { "kit@team": true, "shop@team": true, "two@team": false } }),
        );
        let read = |l: Vec<Found>| -> Vec<(String, bool)> {
            l.into_iter().map(|f| (f.name, f.counts)).collect()
        };
        let is = |n: &str, c| (n.to_owned(), c);
        let mut all = read(of_claude(home));
        all.sort();
        assert_eq!(all, [is("idle", false), is("kit", true), is("shop", false)]);
        put(
            "installed-plugins/_direct/a1b2/plugin.json",
            json!({ "name": "Direct" }),
        );
        put("installed-plugins/team/two/plugin.json", json!({}));
        assert_eq!(
            read(of_copilot(home)),
            [is("direct", true), is("two", false)]
        );
    }
}

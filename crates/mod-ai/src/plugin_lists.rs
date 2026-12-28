//! Lists of plugins (`marketplace.json`, ADR-0136): which are used, what they
//! name, and where one of them is fetched. A list is read when the person asks
//! for it; nothing that it names is fetched before they look at it.

use std::path::{Path, PathBuf};

use plugin_sdk::ModuleContext;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::peer::fail;
use crate::plugins::{R, inside, name_of, off_thread};
use crate::session::{now, own_dir, put_own};
use crate::skills;

/// Settings: the lists, and whether plugins come from them only.
const LISTS: &str = "ai.plugins.lists";
const ONLY: &str = "ai.plugins.only_lists";
const PLACE: &str = "plugin-lists";
const MOST: usize = 2_000;
const FILES: [&str; 5] = [
    ".claude-plugin/marketplace.json",
    ".github/plugin/marketplace.json",
    ".plugin/marketplace.json",
    ".agents/plugins/marketplace.json",
    "marketplace.json",
];

/// The list in this folder.
pub(crate) fn in_folder(dir: &Path) -> Result<Value, String> {
    let at = FILES
        .iter()
        .map(|f| dir.join(f))
        .find(|f| f.is_file())
        .ok_or("there is no list of plugins in it: one is a file marketplace.json")?;
    let text = std::fs::read_to_string(&at).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("it cannot be read: {e}"))?;
    if v["plugins"].is_array() {
        Ok(v)
    } else {
        Err("it names no plugins".to_owned())
    }
}

/// Where a plugin of a list is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum At {
    /// Beside the list, below its folder.
    Beside(String),
    Git {
        url: String,
        branch: Option<String>,
        commit: Option<String>,
        below: String,
    },
}

/// Where this entry is, or why it cannot be had.
fn at_of(list: &Value, entry: &Value) -> Result<At, String> {
    let s = &entry["source"];
    if let Some(path) = s.as_str() {
        let root = list["metadata"]["pluginRoot"].as_str().unwrap_or_default();
        // Only a bare name stands below the folder that the list names.
        let path = if path.contains('/') || path == "." {
            path.to_owned()
        } else {
            format!("{root}/{path}")
        };
        let path = path.trim_start_matches('/');
        return inside(path)
            .map(At::Beside)
            .ok_or_else(|| "its place leads out of the list".to_owned());
    }
    let text = |k: &str| {
        s[k].as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
    };
    let kind = s["source"].as_str().unwrap_or_default();
    let url = match kind {
        "github" => text("repo"),
        "url" | "git-subdir" | "git" => text("url"),
        "npm" => return Err("it comes as a package of npm, which cannot be read here".to_owned()),
        "archive" => {
            return Err("it comes as an archive: download it and add the file".to_owned());
        }
        "command" => {
            return Err("a program would have to run to find it, before it is seen".to_owned());
        }
        other => return Err(format!("its kind of place, `{other}`, is not known here")),
    }
    .ok_or("the list does not say where it is")?;
    let commit = text("sha").or_else(|| text("commit"));
    let known = |c: &String| c.len() == 40 && c.chars().all(|c| c.is_ascii_hexdigit());
    if commit.as_ref().is_some_and(|c| !known(c)) {
        return Err("the list names a commit that is none".to_owned());
    }
    Ok(At::Git {
        url: skills::address(&url),
        branch: text("ref"),
        commit,
        below: inside(&text("path").unwrap_or_default()).ok_or("its place leads out of it")?,
    })
}

/// What was read of a list.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Read {
    source: String,
    read: u64,
    /// Where it was brought to; gone after a while.
    dir: PathBuf,
    list: Value,
}

pub(crate) fn lists(ctx: &ModuleContext) -> Vec<String> {
    ctx.setting(LISTS)
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

/// Whether plugins come from the lists only.
pub(crate) fn only(ctx: &ModuleContext) -> bool {
    ctx.setting(ONLY).and_then(|v| v.as_bool()).unwrap_or(false)
}

/// Whether one that came from this list may be used; empty for no list.
pub(crate) fn may(ctx: &ModuleContext, list: &str) -> Result<(), String> {
    if !only(ctx) || (!list.is_empty() && lists(ctx).iter().any(|l| l == list)) {
        return Ok(());
    }
    let by = if ctx.setting_locked(ONLY) {
        "your organisation"
    } else {
        "Settings, Agent plugins"
    };
    Err(format!(
        "{by} lets plugins come only from the lists that are named there"
    ))
}

fn file_of(ctx: &ModuleContext, source: &str) -> R<PathBuf> {
    let mut sum = core_fetch::sha256_bytes(source.as_bytes());
    sum.truncate(24);
    ctx.data_dir("agents")
        .map(|d| d.join(PLACE).join(format!("{sum}.json")))
        .ok_or_else(|| fail("there is no folder for lists"))
}

fn kept(ctx: &ModuleContext, source: &str) -> Option<Read> {
    let bytes = std::fs::read(file_of(ctx, source).ok()?).ok()?;
    let r: Read = serde_json::from_slice(&bytes).ok()?;
    (r.source == source).then_some(r)
}

/// Fetches a list and keeps what it says.
async fn read(ctx: &ModuleContext, source: &str) -> R<Read> {
    let dir = skills::bring(ctx, source, "plugins-in").await?;
    let from = dir.clone();
    let list = off_thread(move || in_folder(&from)).await?;
    let r = Read {
        source: source.to_owned(),
        read: now(),
        dir,
        list,
    };
    let at = file_of(ctx, source)?;
    let e = |e: std::io::Error| fail(format!("it could not be kept: {e}"));
    if let Some(d) = at.parent() {
        own_dir(d).map_err(e)?;
    }
    let bytes = serde_json::to_vec(&r).map_err(|e| fail(e.to_string()))?;
    put_own(&at, &bytes).map_err(e)?;
    Ok(r)
}

fn entries(list: &Value) -> impl Iterator<Item = &Value> {
    let all = list["plugins"].as_array().into_iter().flatten();
    all.filter(|p| p["name"].is_string()).take(MOST)
}

/// The lists for the page. `again` names one that is fetched now.
pub(crate) async fn listed(
    ctx: &ModuleContext,
    again: &str,
    had: impl Fn(&str, &str) -> Option<bool>,
) -> R<Value> {
    let named = lists(ctx);
    if !again.is_empty() {
        if only(ctx) && !named.iter().any(|l| l == again) {
            may(ctx, "").map_err(fail)?;
        }
        read(ctx, again).await?;
    }
    let mut all = named.clone();
    // One that is looked at before it is kept in the settings.
    if !again.is_empty() && !named.iter().any(|l| l == again) {
        all.push(again.to_owned());
    }
    let out: Vec<Value> = all
        .iter()
        .map(|source| {
            let Some(r) = kept(ctx, source) else {
                return json!({ "source": source, "read": null, "plugins": [] });
            };
            let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_owned();
            let plugins: Vec<Value> = entries(&r.list)
                .map(|p| {
                    let name = text(&p["name"]);
                    let title = text(&p["displayName"]);
                    let author = p["author"]["name"]
                        .as_str()
                        .or_else(|| p["author"].as_str());
                    json!({
                        "name": name,
                        "title": if title.is_empty() { name.clone() } else { title },
                        "about": text(&p["description"]),
                        "version": text(&p["version"]),
                        "author": author.unwrap_or_default(),
                        "category": text(&p["category"]),
                        "had": had(&name_of(&name), source),
                        "cannot": at_of(&r.list, p).err(),
                    })
                })
                .collect();
            let about = text(&r.list["description"]);
            let about = if about.is_empty() {
                text(&r.list["metadata"]["description"])
            } else {
                about
            };
            json!({
                "source": source, "read": r.read, "name": text(&r.list["name"]),
                "about": about, "plugins": plugins,
            })
        })
        .collect();
    Ok(json!({ "lists": out, "only": only(ctx) }))
}

/// Forgets what was read of lists that are no longer used.
pub(crate) fn tidy(ctx: &ModuleContext) {
    let named = lists(ctx);
    let keep: Vec<PathBuf> = named.iter().filter_map(|l| file_of(ctx, l).ok()).collect();
    let Some(dir) = ctx.data_dir("agents").map(|d| d.join(PLACE)) else {
        return;
    };
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if !keep.contains(&f.path()) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// Brings one of a list to where it can be looked at. With `again` the list is
/// read anew, for what it says now.
pub(crate) async fn bring(
    ctx: &ModuleContext,
    source: &str,
    name: &str,
    again: bool,
) -> R<PathBuf> {
    may(ctx, source).map_err(fail)?;
    let mut list = match kept(ctx, source).filter(|_| !again) {
        Some(r) => r,
        None => read(ctx, source).await?,
    };
    let find = |l: &Value| entries(l).find(|p| p["name"] == name).cloned();
    let gone = || fail(format!("the list has no plugin `{name}`"));
    let mut entry = find(&list.list).ok_or_else(gone)?;
    let mut at = at_of(&list.list, &entry).map_err(fail)?;
    if matches!(at, At::Beside(_)) && !list.dir.is_dir() {
        list = read(ctx, source).await?;
        entry = find(&list.list).ok_or_else(gone)?;
        at = at_of(&list.list, &entry).map_err(fail)?;
    }
    let (top, below) = match at {
        At::Beside(below) => (list.dir, below),
        At::Git {
            url,
            branch,
            commit,
            below,
        } => {
            let dest = skills::new_place(ctx, "plugins-in")?;
            let q = json!({
                "url": url, "dest": dest, "branch": branch, "commit": commit, "shallow": true,
            });
            ctx.invoke("git.clone", q).await?;
            (dest, below)
        }
    };
    let fresh = skills::new_place(ctx, "plugins-in")?;
    off_thread(move || {
        let top = top.canonicalize().map_err(|e| e.to_string())?;
        let dir = top
            .join(&below)
            .canonicalize()
            .ok()
            .filter(|d| d.is_dir() && d.starts_with(&top))
            .ok_or_else(|| format!("there is no folder `{below}` in it"))?;
        whole(&dir, &entry, &fresh)
    })
    .await
}

/// The folder with a manifest: one that has none is told about by the list, so
/// a copy gets what stands there.
fn whole(dir: &Path, entry: &Value, fresh: &Path) -> Result<PathBuf, String> {
    if crate::plugins::manifest_in(dir).is_some() {
        return Ok(dir.to_owned());
    }
    let mut about = entry.clone();
    if let Some(m) = about.as_object_mut() {
        for k in ["source", "strict", "category", "tags"] {
            m.remove(k);
        }
    }
    let files = crate::plugins::files_in(dir)?;
    skills::copy_files(dir, files.iter().map(String::as_str), fresh)?;
    let to = fresh.join(".claude-plugin");
    std::fs::create_dir_all(&to)
        .and_then(|()| std::fs::write(to.join("plugin.json"), about.to_string()))
        .map_err(|e| e.to_string())?;
    fresh.canonicalize().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn places_of_a_list_are_understood_and_none_leads_out() {
        let list = json!({ "metadata": { "pluginRoot": "./plugins" } });
        let at = |s: Value| at_of(&list, &json!({ "name": "x", "source": s }));
        assert_eq!(at(json!("./a/b")), Ok(At::Beside("a/b".into())));
        assert_eq!(at(json!("kit")), Ok(At::Beside("plugins/kit".into())));
        assert_eq!(at(json!("./")), Ok(At::Beside(String::new())));
        assert!(at(json!("../x")).is_err());
        let sha = "a".repeat(40);
        let git = |repo: &str, below: &str| At::Git {
            url: repo.to_owned(),
            branch: Some("v1".to_owned()),
            commit: Some(sha.clone()),
            below: below.to_owned(),
        };
        let url = "https://github.com/team/kit";
        for (kind, key, below) in [("github", "repo", ""), ("git-subdir", "url", "in/it")] {
            let s =
                json!({ "source": kind, key: "team/kit", "path": below, "ref": "v1", "sha": sha });
            assert_eq!(at(s), Ok(git(url, below)));
        }
        for s in [
            json!({ "source": "command", "command": "x" }),
            json!({ "source": "npm", "package": "x" }),
            json!({ "source": "url", "url": "https://h.example/a.git", "sha": "--upload-pack" }),
            json!({ "source": "git-subdir", "url": "https://h.example/a.git", "path": "../.." }),
        ] {
            assert!(at(s.clone()).is_err(), "{s}");
        }
    }
}

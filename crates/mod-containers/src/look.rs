//! Looking at containers and images: logs, use of processor and memory, what
//! an image holds; and what holds a container still.

use std::collections::HashMap;

use bollard::Docker;
use bollard::query_parameters as q;
use futures_util::StreamExt;
use plugin_sdk::ModuleContext;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::module::{Inner, Which, connect, err, resolve, short};
use crate::{R, fail, params};

const HIDDEN: &str = "••••";
/// So many are looked at in one call.
const MOST: usize = 60;

/// Variables as name and value; what looks secret is not shown.
pub(crate) fn env_of(list: &Value) -> Vec<Value> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|e| {
            let (k, v) = e.split_once('=').unwrap_or((e, ""));
            let up = k.to_uppercase();
            let hide = ["PASSWORD", "SECRET", "TOKEN", "KEY", "CREDENTIAL"]
                .iter()
                .any(|s| up.contains(s));
            // An address may carry a name and a password before its host.
            let inside = v
                .split_once("://")
                .and_then(|(_, rest)| rest.split('/').next())
                .and_then(|host| host.rsplit_once('@'))
                .is_some_and(|(who, _)| who.contains(':'));
            json!({"name": k, "value": if hide || inside { HIDDEN.to_owned() } else { without_password(v) }})
        })
        .collect()
}

/// `…password=secret&…`, as in the address of a database, without the secret.
fn without_password(text: &str) -> String {
    const WORD: &str = "password=";
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.to_ascii_lowercase().find(WORD) {
        let from = at + WORD.len();
        let after = &rest[from..];
        let end = after
            .find(|c: char| c.is_whitespace() || "&;,\"'".contains(c))
            .unwrap_or(after.len());
        out.push_str(&rest[..from]);
        out.push_str(HIDDEN);
        rest = &after[end..];
    }
    out + rest
}

/// A program and what it is given, in one line.
pub(crate) fn command_of(program: &Value, args: &Value) -> String {
    let mut all: Vec<&str> = program
        .as_str()
        .into_iter()
        .chain(
            program
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str),
        )
        .collect();
    all.extend(
        args.as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str),
    );
    without_password(&all.join(" "))
}

fn said(stream: &str, line: &str, stamps: bool) -> Value {
    match line.split_once(' ') {
        Some((at, text)) if stamps => json!({"stream": stream, "line": text, "stamp": at}),
        // An empty line has its time alone.
        None if stamps => json!({"stream": stream, "line": "", "stamp": line}),
        _ => json!({"stream": stream, "line": line}),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct LogsP {
    #[serde(default)]
    ws: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    container: Option<String>,
    #[serde(default)]
    tail: Option<usize>,
    /// Seconds since the epoch.
    #[serde(default)]
    since: Option<i32>,
    #[serde(default)]
    grep: Option<String>,
    /// Each line with the time the engine got it.
    #[serde(default)]
    stamps: bool,
    /// With `stamps`: only what came after the line of this time. Give `since`
    /// too, so that the engine does not send all of it again.
    #[serde(default)]
    after: Option<String>,
}

pub(crate) async fn logs(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: LogsP = params(p)?;
    let w = Which {
        ws: p.ws.clone(),
        name: p.name.clone(),
        container: p.container.clone(),
    };
    let name = resolve(ctx, &w).await?;
    let (d, _) = connect(inner, ctx, false).await?;
    let tail = p.tail.unwrap_or(200).min(10_000);
    let mut s = d.logs(
        &name,
        Some(q::LogsOptions {
            stdout: true,
            stderr: true,
            tail: tail.to_string(),
            since: p.since.unwrap_or(0),
            timestamps: p.stamps,
            ..Default::default()
        }),
    );
    let mut lines = Vec::new();
    let mut partial: HashMap<&'static str, String> = HashMap::new();
    while let Some(item) = s.next().await {
        let chunk = item.map_err(err)?;
        let stream = match chunk {
            bollard::container::LogOutput::StdErr { .. } => "stderr",
            _ => "stdout",
        };
        let buf = partial.entry(stream).or_default();
        buf.push_str(&chunk.to_string());
        while let Some(nl) = buf.find('\n') {
            let line: String = buf.drain(..=nl).collect();
            lines.push(said(stream, line.trim_end_matches(['\n', '\r']), p.stamps));
        }
    }
    for (stream, rest) in partial {
        if !rest.is_empty() {
            lines.push(said(stream, &rest, p.stamps));
        }
    }
    if let Some(after) = &p.after
        && let Some(at) = lines.iter().rposition(|l| l["stamp"] == after.as_str())
    {
        lines.drain(..=at);
    }
    if let Some(g) = &p.grep {
        lines.retain(|l| l["line"].as_str().is_some_and(|s| s.contains(g.as_str())));
    }
    Ok(json!({"container": name, "lines": lines}))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct StatsP {
    #[serde(default)]
    ws: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    container: Option<String>,
    /// Several at once, by the engine's names; one that ended meanwhile is left out.
    #[serde(default)]
    containers: Option<Vec<String>>,
}

pub(crate) async fn stats(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: StatsP = params(p)?;
    let (d, _) = connect(inner, ctx, false).await?;
    if let Some(all) = &p.containers {
        let found =
            futures_util::future::join_all(all.iter().take(MOST).map(|n| stats_of(&d, n))).await;
        let list: Vec<Value> = found.into_iter().filter_map(Result::ok).collect();
        return Ok(json!({ "stats": list }));
    }
    let w = Which {
        ws: p.ws,
        name: p.name,
        container: p.container,
    };
    stats_of(&d, &resolve(ctx, &w).await?).await
}

async fn stats_of(d: &Docker, name: &str) -> R<Value> {
    let mut s = d.stats(
        name,
        Some(q::StatsOptions {
            stream: false,
            one_shot: false,
        }),
    );
    let st = s
        .next()
        .await
        .ok_or_else(|| fail("the engine returned no stats"))?
        .map_err(err)?;
    let v = serde_json::to_value(st).unwrap_or_default();
    let f = |x: &Value| x.as_f64().unwrap_or(0.0);
    let cpu_delta = f(&v["cpu_stats"]["cpu_usage"]["total_usage"])
        - f(&v["precpu_stats"]["cpu_usage"]["total_usage"]);
    let sys_delta =
        f(&v["cpu_stats"]["system_cpu_usage"]) - f(&v["precpu_stats"]["system_cpu_usage"]);
    let cpus = v["cpu_stats"]["online_cpus"]
        .as_f64()
        .unwrap_or(1.0)
        .max(1.0);
    let cpu_percent = if sys_delta > 0.0 && cpu_delta >= 0.0 {
        (cpu_delta / sys_delta) * cpus * 100.0
    } else {
        0.0
    };
    let cache = f(&v["memory_stats"]["stats"]["inactive_file"]);
    let usage = (f(&v["memory_stats"]["usage"]) - cache).max(0.0);
    let limit = f(&v["memory_stats"]["limit"]);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let out = json!({
        "container": name,
        "cpu_percent": (cpu_percent * 10.0).round() / 10.0,
        "memory_bytes": usage as u64,
        "memory_limit_bytes": limit as u64,
        "memory_percent": if limit > 0.0 { ((usage / limit) * 1000.0).round() / 10.0 } else { 0.0 },
        "pids": v["pids_stats"]["current"],
    });
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PauseP {
    container: String,
    /// False lets it go on.
    on: bool,
}

pub(crate) async fn pause(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: PauseP = params(p)?;
    let (d, _) = connect(inner, ctx, false).await?;
    if p.on {
        d.pause_container(&p.container).await.map_err(err)?;
    } else {
        d.unpause_container(&p.container).await.map_err(err)?;
    }
    Ok(json!({ "container": p.container, "paused": p.on }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KillP {
    container: String,
}

pub(crate) async fn kill(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: KillP = params(p)?;
    let (d, _) = connect(inner, ctx, false).await?;
    d.kill_container(&p.container, None::<q::KillContainerOptions>)
        .await
        .map_err(err)?;
    Ok(json!({ "killed": p.container }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImageP {
    image: String,
}

/// What an image is started with, and the steps it was built in.
pub(crate) async fn image(inner: &Inner, ctx: &ModuleContext, p: Value) -> R<Value> {
    let p: ImageP = params(p)?;
    let (d, _) = connect(inner, ctx, false).await?;
    let (about, steps) = tokio::join!(
        d.inspect_image(&p.image, None::<q::InspectImageOptions>),
        d.image_history(&p.image)
    );
    let i = serde_json::to_value(about.map_err(err)?).unwrap_or_default();
    let c = &i["Config"];
    // Some engines say a list, some a map of empty things.
    let names = |v: &Value| -> Vec<String> {
        v.as_object().map_or_else(
            || {
                v.as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect()
            },
            |m| m.keys().cloned().collect(),
        )
    };
    let steps: Vec<Value> = steps
        .unwrap_or_default()
        .into_iter()
        .map(|h| {
            let h = serde_json::to_value(h).unwrap_or_default();
            json!({ "step": h["CreatedBy"], "size_bytes": h["Size"] })
        })
        .collect();
    let platform = [&i["Os"], &i["Architecture"]]
        .iter()
        .filter_map(|x| x.as_str())
        .collect::<Vec<_>>()
        .join("/");
    Ok(json!({
        "id": short(i["Id"].as_str().unwrap_or_default().trim_start_matches("sha256:")),
        "tags": i["RepoTags"],
        "created": i["Created"],
        "size_bytes": i["Size"],
        "platform": platform,
        "command": command_of(&c["Entrypoint"], &c["Cmd"]),
        "folder": c["WorkingDir"],
        "user": c["User"],
        "ports": names(&c["ExposedPorts"]),
        "volumes": names(&c["Volumes"]),
        "env": env_of(&c["Env"]),
        "steps": steps,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_what_looks_secret() {
        let e = env_of(&json!([
            "DB_PASSWORD=x",
            "MODE=dev",
            "URL=postgres://me:pw@db/shop",
            "SITE=http://shop/a:b@c"
        ]));
        let v: Vec<&str> = e.iter().filter_map(|x| x["value"].as_str()).collect();
        assert_eq!(v, ["••••", "dev", "••••", "http://shop/a:b@c"]);
        assert_eq!(
            without_password("jdbc:x://db/shop?user=me&Password=pw&ssl=on"),
            "jdbc:x://db/shop?user=me&Password=••••&ssl=on"
        );
    }

    #[test]
    fn a_line_with_its_time() {
        assert_eq!(said("stdout", "T1 a b", true)["line"], "a b");
        assert_eq!(said("stdout", "T1 a b", true)["stamp"], "T1");
        assert_eq!(said("stdout", "T1", true)["line"], "");
        assert_eq!(said("stdout", "a b", false)["line"], "a b");
    }
}

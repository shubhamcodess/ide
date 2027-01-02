//! Looking at a provider before it is used (ADR-0148): which models it has,
//! whether the key is taken, whether a model calls tools, answers piece by
//! piece and how much it reads; and which servers run on this computer.
//!
//! The shapes are those of the makers' pages as of 2027-01-02. A field that is
//! not there is not known, and said so; nothing here is guessed.

use std::io::{BufRead, BufReader, Read};
use std::time::Duration;

use core_secrets::Secret;
use serde_json::{Value, json};

use crate::own::{Api, Connection, ENOUGH, Kind, Model, Wire};
use crate::own_use::{Meter, Spent};
use crate::own_words::{self, Trouble, thousands};
use crate::relay::{client, key_header};

/// A list of models; OpenRouter's is some megabytes.
const LIST: u64 = 24 * 1024 * 1024;
/// Models that are shown.
const MOST: usize = 2000;
/// Models of Ollama that are asked about one by one.
const ASKED: usize = 80;
const LIST_WITHIN: Duration = Duration::from_secs(30);
/// What a test reads at most, and how long it waits: a large model on this
/// computer is loaded first.
const TEST: u64 = 2 * 1024 * 1024;
const TEST_WITHIN: Duration = Duration::from_secs(5 * 60);
/// What a test may have written; models that think need some of it.
const WRITES: u64 = 400;
const FIND_WITHIN: Duration = Duration::from_millis(1500);

/// One question without words: an address and its JSON.
fn get(
    c: &Connection,
    key: Option<&Secret>,
    url: &str,
    body: Option<&Value>,
    within: Duration,
) -> Result<Value, Trouble> {
    let mut b = ureq::http::Request::builder()
        .method(if body.is_some() { "POST" } else { "GET" })
        .uri(url)
        .header("accept", "application/json");
    if c.kind.wire() == Wire::Anthropic {
        b = b.header("anthropic-version", "2023-06-01");
    }
    if let Some(k) = key {
        let (name, value) = header(c, k)?;
        b = b.header(name, value);
    }
    let odd = |_| Trouble::last("address", "This address cannot be asked.");
    let agent = client(c.here(), within, within);
    let got = match body {
        Some(v) => agent.run(
            b.header("content-type", "application/json")
                .body(v.to_string())
                .map_err(odd)?,
        ),
        None => agent.run(b.body(()).map_err(odd)?),
    }
    .map_err(|e| own_words::of_silence(c, &e))?;
    let status = got.status().as_u16();
    let mut text = Vec::new();
    got.into_body()
        .into_reader()
        .take(LIST + 1)
        .read_to_end(&mut text)
        .map_err(|_| broke(c))?;
    if text.len() as u64 > LIST {
        return Err(Trouble::last(
            "other",
            format!("{} sends more than a list of models can be.", c.host()),
        ));
    }
    if !(200..300).contains(&status) {
        return Err(own_words::of_answer(
            c,
            None,
            status,
            &String::from_utf8_lossy(&text),
            key.map(Secret::expose),
        ));
    }
    serde_json::from_slice(&text).map_err(|_| {
        Trouble::last(
            "address",
            format!(
                "{} answers, but not as {} does. Look at the address.",
                c.host(),
                c.kind.title()
            ),
        )
    })
}

fn broke(c: &Connection) -> Trouble {
    Trouble {
        text: format!("The answer of {} broke off. Try it again.", c.host()),
        last: false,
        what: "server",
    }
}

fn header(
    c: &Connection,
    key: &Secret,
) -> Result<(&'static str, ureq::http::HeaderValue), Trouble> {
    let (name, value) = key_header(c, key);
    let mut v = ureq::http::HeaderValue::from_str(&value).map_err(|_| {
        Trouble::last(
            "key",
            "The key has characters that no key has. Copy it again.",
        )
    })?;
    v.set_sensitive(true);
    Ok((name, v))
}

/// The address without the part that speaks as OpenAI does.
fn root(c: &Connection) -> &str {
    c.address.strip_suffix("/v1").unwrap_or(&c.address)
}

/// A model that is not known by more than its name.
pub(crate) fn bare(id: &str) -> Option<Model> {
    let id = id.trim();
    (!id.is_empty() && id.len() <= 200 && !id.chars().any(char::is_control)).then(|| Model {
        id: id.to_owned(),
        name: String::new(),
        reads: None,
        writes: None,
        tools: None,
        pictures: false,
        known: None,
        elsewhere: false,
    })
}

fn length(v: &Value) -> Option<u64> {
    v.as_u64().filter(|n| *n > 0)
}

/// `{"data": [{"id": …}]}`, with what OpenRouter, vLLM and Anthropic add.
fn of_data(v: &Value) -> Vec<Model> {
    v["data"]
        .as_array()
        .or_else(|| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let mut out = bare(m["id"].as_str()?)?;
            let name = ["display_name", "name"].iter().find_map(|k| m[*k].as_str());
            if let Some(n) = name.filter(|n| *n != out.id) {
                out.name = own_words::plain(n, None);
            }
            out.reads = ["context_length", "max_input_tokens", "max_model_len"]
                .iter()
                .find_map(|k| length(&m[*k]))
                .or_else(|| length(&m["top_provider"]["context_length"]));
            out.writes = length(&m["top_provider"]["max_completion_tokens"])
                .or_else(|| length(&m["max_tokens"]));
            out.tools = m["supported_parameters"]
                .as_array()
                .map(|a| a.iter().any(|p| p == "tools"));
            out.pictures = m["capabilities"]["image_input"]["supported"] == true
                || m["architecture"]["input_modalities"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|p| p == "image"));
            Some(out)
        })
        .take(MOST)
        .collect()
}

/// What Ollama says of one model. `loaded` is how much it reads as it runs now.
fn of_ollama(tag: &Value, show: &Value, loaded: Option<u64>) -> Option<Model> {
    let mut m = bare(tag["model"].as_str().or_else(|| tag["name"].as_str())?)?;
    let can = |w: &str| {
        show["capabilities"]
            .as_array()
            .or_else(|| tag["capabilities"].as_array())
            .map(|a| a.iter().any(|c| c == w))
    };
    // One for searching, not for answering.
    if can("completion") == Some(false) && can("embedding") == Some(true) {
        return None;
    }
    m.tools = can("tools");
    m.pictures = can("vision") == Some(true);
    // Its models in the cloud stand in the same list.
    m.elsewhere = [tag, show]
        .iter()
        .any(|v| v["remote_host"].as_str().is_some_and(|h| !h.is_empty()))
        || m.id.ends_with(":cloud")
        || m.id.ends_with("-cloud");
    let whole = show["model_info"].as_object().and_then(|o| {
        o.iter()
            .find(|(k, _)| k.ends_with(".context_length"))
            .and_then(|(_, v)| length(v))
    });
    // What it can read is not what it does: that is set where it is started.
    m.reads = loaded
        .or_else(|| length(&show["serving_context_length"]))
        .or_else(|| {
            show["parameters"].as_str().and_then(|p| {
                p.lines()
                    .filter_map(|l| l.trim().strip_prefix("num_ctx"))
                    .find_map(|n| n.trim().parse().ok())
            })
        });
    if m.elsewhere {
        m.reads = m.reads.or(whole);
    }
    Some(m)
}

fn of_lmstudio(v: &Value) -> Vec<Model> {
    // Its way of today, and the one before.
    let today = v["models"].as_array();
    today
        .or_else(|| v["data"].as_array())
        .into_iter()
        .flatten()
        .filter(|m| {
            m["type"]
                .as_str()
                .is_none_or(|t| matches!(t, "llm" | "vlm"))
        })
        .filter_map(|m| {
            let mut out = bare(m["key"].as_str().or_else(|| m["id"].as_str())?)?;
            if let Some(n) = m["display_name"].as_str() {
                out.name = own_words::plain(n, None);
            }
            let loaded = m["loaded_instances"]
                .as_array()
                .into_iter()
                .flatten()
                .find_map(|i| length(&i["config"]["context_length"]));
            out.reads = loaded.or_else(|| length(&m["loaded_context_length"]));
            let c = &m["capabilities"];
            out.tools = c["trained_for_tool_use"]
                .as_bool()
                .or_else(|| c.as_array().map(|a| a.iter().any(|x| x == "tool_use")));
            out.pictures = c["vision"] == true || m["type"] == "vlm";
            Some(out)
        })
        .take(MOST)
        .collect()
}

fn ollama(c: &Connection, key: Option<&Secret>, within: Duration) -> Result<Vec<Model>, Trouble> {
    let at = root(c);
    let tags = get(c, key, &format!("{at}/api/tags"), None, within)?;
    let Some(list) = tags["models"].as_array() else {
        return Err(Trouble::last(
            "address",
            format!(
                "{} answers, but not as Ollama does. Look at the address.",
                c.host()
            ),
        ));
    };
    let runs = running(c, key);
    Ok(list
        .iter()
        .take(MOST)
        .enumerate()
        .filter_map(|(n, t)| {
            let name = t["model"].as_str().or_else(|| t["name"].as_str())?;
            let show = if n < ASKED {
                let ask = json!({ "model": name });
                get(c, key, &format!("{at}/api/show"), Some(&ask), within).unwrap_or(Value::Null)
            } else {
                Value::Null
            };
            of_ollama(t, &show, runs_with(&runs, name))
        })
        .collect())
}

/// What Ollama has loaded.
fn running(c: &Connection, key: Option<&Secret>) -> Value {
    get(c, key, &format!("{}/api/ps", root(c)), None, LIST_WITHIN).unwrap_or(Value::Null)
}

fn runs_with(runs: &Value, name: &str) -> Option<u64> {
    let whole = |n: &str| {
        if n.contains(':') {
            n.to_owned()
        } else {
            format!("{n}:latest")
        }
    };
    runs["models"].as_array()?.iter().find_map(|m| {
        (whole(m["model"].as_str().or_else(|| m["name"].as_str())?) == whole(name))
            .then(|| length(&m["context_length"]))
            .flatten()
    })
}

/// The models that a provider says it has. Costs nothing. Blocks.
pub(crate) fn models(c: &Connection, key: Option<&Secret>) -> Result<Vec<Model>, Trouble> {
    let within = LIST_WITHIN;
    let mut out = match c.kind {
        // It lists what could be deployed, not what is.
        Kind::Azure => return Ok(Vec::new()),
        Kind::Ollama => ollama(c, key, within)?,
        Kind::Lmstudio => {
            let at = root(c);
            let list = get(c, key, &format!("{at}/api/v1/models"), None, within).or_else(|e| {
                match e.what {
                    "server" | "key" => Err(e),
                    _ => get(c, key, &format!("{at}/api/v0/models"), None, within),
                }
            })?;
            of_lmstudio(&list)
        }
        Kind::Anthropic => of_data(&get(
            c,
            key,
            &format!("{}/v1/models?limit=1000", c.address),
            None,
            within,
        )?),
        _ => of_data(&get(
            c,
            key,
            &format!("{}/models", c.address),
            None,
            within,
        )?),
    };
    let mut seen = std::collections::HashSet::new();
    out.retain(|m| seen.insert(m.id.clone()));
    Ok(out)
}

/// One thing that was tested.
fn step(ok: Option<bool>, what: &str, text: impl Into<String>) -> Value {
    json!({ "ok": ok, "what": what, "text": text.into() })
}

/// The question of a test, in the way of the connection.
fn question(c: &Connection, model: &Model, tools: bool) -> Value {
    let say = if tools {
        "Call the tool named ready now. Say nothing."
    } else {
        "Say ok."
    };
    let about = "Call it when you are ready.";
    let none = json!({ "type": "object", "properties": {} });
    let mut q = json!({ "model": model.id, "stream": true });
    match (c.kind.wire(), c.api) {
        (Wire::Anthropic, _) => {
            q["max_tokens"] = json!(WRITES);
            q["messages"] = json!([{ "role": "user", "content": say }]);
            if tools {
                q["tools"] =
                    json!([{ "name": "ready", "description": about, "input_schema": none }]);
            }
        }
        (_, Api::Responses) => {
            q["max_output_tokens"] = json!(WRITES);
            q["store"] = json!(false);
            q["input"] = json!([{ "role": "user", "content": say }]);
            if tools {
                q["tools"] = json!([{ "type": "function", "name": "ready", "description": about, "parameters": none }]);
            }
        }
        (_, Api::Completions) => {
            // OpenAI's own models take only the newer name, others the older.
            let most = if matches!(c.kind, Kind::Openai | Kind::Azure) {
                "max_completion_tokens"
            } else {
                "max_tokens"
            };
            q[most] = json!(WRITES);
            q["stream_options"] = json!({ "include_usage": true });
            q["messages"] = json!([{ "role": "user", "content": say }]);
            if tools {
                q["tools"] = json!([{ "type": "function", "function": { "name": "ready", "description": about, "parameters": none } }]);
            }
        }
    }
    q
}

fn asked_at(c: &Connection, model: &Model) -> String {
    let a = &c.address;
    match (c.kind.wire(), c.api, &c.version) {
        (Wire::Anthropic, ..) => format!("{a}/v1/messages"),
        (Wire::Azure, _, Some(v)) => {
            format!(
                "{a}/openai/deployments/{}/chat/completions?api-version={v}",
                model.id
            )
        }
        (Wire::Azure, Api::Completions, None) => format!("{a}/openai/v1/chat/completions"),
        (Wire::Azure, Api::Responses, None) => format!("{a}/openai/v1/responses"),
        (Wire::Openai, Api::Completions, _) => format!("{a}/chat/completions"),
        (Wire::Openai, Api::Responses, _) => format!("{a}/responses"),
    }
}

/// What came of a question of a test.
struct Heard {
    pieces: usize,
    called: bool,
    spent: Spent,
}

/// Whether a piece of an answer calls a tool.
fn calls(v: &Value) -> bool {
    let chat = v
        .pointer("/choices/0/delta/tool_calls")
        .or_else(|| v.pointer("/choices/0/message/tool_calls"));
    chat.and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty())
        || v["content_block"]["type"] == "tool_use"
        || v["item"]["type"] == "function_call"
}

fn ask(c: &Connection, key: Option<&Secret>, model: &Model, tools: bool) -> Result<Heard, Trouble> {
    let body = question(c, model, tools).to_string();
    let mut b = ureq::http::Request::builder()
        .method("POST")
        .uri(asked_at(c, model))
        .header("content-type", "application/json")
        .header("accept-encoding", "identity");
    if c.kind.wire() == Wire::Anthropic {
        b = b.header("anthropic-version", "2023-06-01");
    }
    if let Some(k) = key {
        let (name, value) = header(c, k)?;
        b = b.header(name, value);
    }
    let request = b
        .body(body.as_str())
        .map_err(|_| Trouble::last("address", "This address cannot be asked."))?;
    let got = client(c.here(), TEST_WITHIN, TEST_WITHIN)
        .run(request)
        .map_err(|e| own_words::of_silence(c, &e))?;
    let status = got.status().as_u16();
    let pieces_come = got
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("text/event-stream"));
    let mut from = BufReader::new(got.into_body().into_reader().take(TEST));
    if !(200..300).contains(&status) {
        let mut text = Vec::new();
        let _ = from.take(64 * 1024).read_to_end(&mut text);
        return Err(own_words::of_answer(
            c,
            Some(model),
            status,
            &String::from_utf8_lossy(&text),
            key.map(Secret::expose),
        ));
    }
    let mut meter = Meter::new(pieces_come);
    let mut heard = Heard {
        pieces: 0,
        called: false,
        spent: Spent::default(),
    };
    let mut line = Vec::new();
    loop {
        line.clear();
        if from.read_until(b'\n', &mut line).map_err(|_| broke(c))? == 0 {
            break;
        }
        meter.feed(&line);
        let data = line.strip_prefix(b"data:").unwrap_or(&line);
        if let Ok(v) = serde_json::from_slice::<Value>(data) {
            heard.pieces += usize::from(pieces_come);
            heard.called |= calls(&v);
        }
    }
    let (spent, wrong) = meter.done(body.len(), true);
    heard.spent = spent;
    if let Some(e) = wrong {
        return Err(own_words::of_answer(
            c,
            Some(model),
            400,
            &json!({ "error": e }).to_string(),
            key.map(Secret::expose),
        ));
    }
    Ok(heard)
}

/// How to have it read more, where it runs here.
fn more(c: &Connection) -> &'static str {
    match c.kind {
        Kind::Ollama => {
            " Set more in Ollama's app under Settings, Context length, or start it with OLLAMA_CONTEXT_LENGTH=64000."
        }
        Kind::Lmstudio => " Load it in LM Studio with a larger context length.",
        _ if c.here() => " Start your server with a larger context length.",
        _ => "",
    }
}

/// Tries a connection with one of its models: a list, and one or two short
/// questions. What was learnt of the model comes back with it. Blocks.
pub(crate) fn test(c: &Connection, key: Option<&Secret>, model: &Model) -> (Value, Spent) {
    let mut steps = Vec::new();
    let mut spent = Spent::default();
    let mut now = model.clone();
    let end = |steps: Vec<Value>, now: &Model, spent: Spent| {
        let bad = steps
            .iter()
            .any(|s| s["ok"] == false && s["what"] != "length" && s["what"] != "tools");
        (
            json!({ "ok": !bad, "steps": steps, "model": now, "tokens": spent.all() }),
            spent,
        )
    };
    match models(c, key) {
        Ok(list) => {
            let text = if c.kind == Kind::Azure {
                // Nothing was asked yet.
                String::new()
            } else {
                format!("{} answers and has {} models", c.host(), list.len())
            };
            if !text.is_empty() {
                steps.push(step(Some(true), "reached", text));
            }
            if let Some(m) = list.into_iter().find(|m| m.id == model.id) {
                now = Model {
                    name: if model.name.is_empty() {
                        m.name
                    } else {
                        model.name.clone()
                    },
                    reads: m.reads.or(model.reads),
                    writes: m.writes.or(model.writes),
                    tools: m.tools.or(model.tools),
                    pictures: m.pictures || model.pictures,
                    elsewhere: m.elsewhere,
                    ..now
                };
            }
        }
        // Some gateways have no list; the question says more.
        Err(t) if matches!(t.what, "address" | "other") => {}
        Err(t) => {
            steps.push(step(Some(false), t.what, t.text));
            return end(steps, &now, spent);
        }
    }
    let heard = match ask(c, key, model, true) {
        Ok(h) => Some(h),
        Err(t) if t.what == "tools" => None,
        Err(t) => {
            steps.push(step(Some(false), t.what, t.text));
            return end(steps, &now, spent);
        }
    };
    let heard = match heard {
        Some(h) => {
            now.tools = Some(h.called);
            h
        }
        None => {
            now.tools = Some(false);
            match ask(c, key, model, false) {
                Ok(h) => h,
                Err(t) => {
                    steps.push(step(Some(false), t.what, t.text));
                    return end(steps, &now, spent);
                }
            }
        }
    };
    spent.add(heard.spent);
    if key.is_some() {
        steps.push(step(Some(true), "key", "The key is taken"));
    }
    let name = now.title().to_owned();
    steps.push(if heard.pieces > 0 {
        step(
            Some(true),
            "stream",
            format!("{name} answers piece by piece"),
        )
    } else {
        step(
            Some(false),
            "stream",
            format!("{name} does not answer piece by piece, which Copilot needs"),
        )
    });
    steps.push(if now.tools == Some(true) {
        step(Some(true), "tools", "It calls tools")
    } else {
        step(
            Some(false),
            "tools",
            "It did not call the tool it was asked to call: use it for questions, not as an agent",
        )
    });
    // Now that it is loaded, its server says how much it reads.
    if c.kind == Kind::Ollama && !now.elsewhere {
        now.reads = runs_with(&running(c, key), &model.id).or(now.reads);
    } else if c.kind == Kind::Lmstudio
        && let Ok(list) = models(c, key)
    {
        now.reads = list
            .into_iter()
            .find(|m| m.id == model.id)
            .and_then(|m| m.reads)
            .or(now.reads);
    }
    steps.push(match now.reads {
        Some(r) if r < ENOUGH => step(
            Some(false),
            "length",
            format!(
                "It reads {} tokens at once; an agent wants at least {}.{}",
                thousands(r),
                thousands(ENOUGH),
                more(c)
            ),
        ),
        Some(r) => step(
            Some(true),
            "length",
            format!("It reads {} tokens at once", thousands(r)),
        ),
        None => step(
            None,
            "length",
            "It does not say how much it reads at once. Without a number, 128,000 tokens are taken",
        ),
    });
    end(steps, &now, spent)
}

/// Servers of models that run on this computer, with what they have. Only
/// looks; starts nothing. Blocks.
pub(crate) fn found(ollama_host: Option<&str>) -> Vec<Value> {
    let place = |kind: Kind, address: &str| {
        let v = json!({ "kind": kind.id(), "address": address });
        Connection::read("found", &v).ok().filter(Connection::here)
    };
    // `127.0.0.1:11500`, `http://localhost`, or a name elsewhere, which is not
    // on this computer.
    let given = ollama_host
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .map(|h| {
            let h = h.replace("0.0.0.0", "127.0.0.1");
            let whole = if h.contains("://") {
                h
            } else {
                format!("http://{h}")
            };
            match whole.split_once("://") {
                Some((s, rest)) if !rest.trim_start_matches('[').contains(':') => {
                    format!("{s}://{rest}:11434")
                }
                _ => whole,
            }
        });
    let mut out = Vec::new();
    let ollama_at = given.as_deref().unwrap_or("http://127.0.0.1:11434");
    for (kind, address, what) in [
        (Kind::Ollama, ollama_at, "/api/tags"),
        (Kind::Lmstudio, "http://127.0.0.1:1234", "/api/v1/models"),
    ] {
        let Some(c) = place(kind, address) else {
            continue;
        };
        let there = get(&c, None, &format!("{}{what}", root(&c)), None, FIND_WITHIN)
            .is_ok_and(|v| v["models"].is_array());
        if !there {
            continue;
        }
        if let Ok(list) = models(&c, None) {
            out.push(json!({
                "kind": kind.id(), "title": kind.title(), "address": c.address, "models": list,
            }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_of_the_makers() {
        let open = of_data(
            &json!({ "object": "list", "data": [{ "id": "gpt-x", "object": "model" }, { "id": "" }, { "no": 1 }] }),
        );
        assert_eq!((open.len(), open[0].reads, open[0].tools), (1, None, None));
        let router = of_data(
            &json!({ "data": [{ "id": "a/b", "name": "A: B", "context_length": 128_000, "architecture": { "input_modalities": ["text", "image"] }, "top_provider": { "context_length": 128_000, "max_completion_tokens": 16384 }, "supported_parameters": ["tools"] }, { "id": "c/d", "supported_parameters": [], "top_provider": { "max_completion_tokens": null } }] }),
        );
        assert_eq!(
            (
                router[0].reads,
                router[0].writes,
                router[0].tools,
                router[0].pictures
            ),
            (Some(128_000), Some(16384), Some(true), true)
        );
        assert_eq!((router[1].tools, router[1].writes), (Some(false), None));
        let claude = of_data(
            &json!({ "data": [{ "type": "model", "id": "claude-x", "display_name": "Claude X", "max_input_tokens": 200_000, "max_tokens": 64000, "capabilities": { "image_input": { "supported": true } } }, { "id": "old", "max_input_tokens": 0, "capabilities": null }] }),
        );
        assert_eq!(
            (
                claude[0].title(),
                claude[0].reads,
                claude[0].writes,
                claude[0].pictures
            ),
            ("Claude X", Some(200_000), Some(64000), true)
        );
        assert_eq!(claude[1].reads, None);
        let many: Vec<Value> = (0..5000)
            .map(|n| json!({ "id": format!("m{n}") }))
            .collect();
        assert_eq!(of_data(&json!({ "data": many })).len(), MOST);
        let v = of_data(&json!({ "data": [{ "id": "x", "max_model_len": 32768 }] }));
        assert_eq!(v[0].reads, Some(32768));
    }

    #[test]
    fn ollama_says_what_it_can_and_what_it_does() {
        let tag = json!({ "name": "qwen3:30b", "model": "qwen3:30b", "details": {} });
        let show = json!({ "capabilities": ["completion", "tools", "vision"], "model_info": { "general.architecture": "qwen3", "qwen3.context_length": 262_144 }, "parameters": "stop \"x\"\nnum_ctx                        32768" });
        let m = of_ollama(&tag, &show, None).unwrap();
        assert_eq!(
            (m.reads, m.tools, m.pictures, m.elsewhere),
            (Some(32768), Some(true), true, false)
        );
        assert_eq!(
            of_ollama(&tag, &show, Some(4096)).unwrap().reads,
            Some(4096)
        );
        // What it could read at most is not what it reads.
        let show = json!({ "capabilities": ["completion"], "model_info": { "qwen3.context_length": 262_144 } });
        assert_eq!(of_ollama(&tag, &show, None).unwrap().reads, None);
        let cloud = json!({ "name": "gpt-oss:120b-cloud", "remote_host": "https://ollama.com:443", "remote_model": "gpt-oss:120b" });
        let m = of_ollama(&cloud, &show, None).unwrap();
        assert!(m.elsewhere && m.reads == Some(262_144));
        assert!(
            of_ollama(&json!({ "name": "glm:cloud" }), &Value::Null, None)
                .unwrap()
                .elsewhere
        );
        assert!(
            of_ollama(
                &json!({ "name": "nomic" }),
                &json!({ "capabilities": ["embedding"] }),
                None
            )
            .is_none()
        );
        let runs = json!({ "models": [{ "name": "llama:latest", "model": "llama:latest", "context_length": 8192 }] });
        assert_eq!(
            (runs_with(&runs, "llama"), runs_with(&runs, "other")),
            (Some(8192), None)
        );
    }

    #[test]
    fn lm_studio_of_today_and_before() {
        let today = of_lmstudio(
            &json!({ "models": [{ "type": "llm", "key": "google/gemma", "display_name": "Gemma", "loaded_instances": [{ "id": "x", "config": { "context_length": 4096 } }], "max_context_length": 262_144, "capabilities": { "vision": true, "trained_for_tool_use": true } }, { "type": "embedding", "key": "nomic" }, { "type": "llm", "key": "r1", "loaded_instances": [], "max_context_length": 131_072 }] }),
        );
        assert_eq!(today.len(), 2);
        assert_eq!(
            (today[0].reads, today[0].tools, today[0].pictures),
            (Some(4096), Some(true), true)
        );
        assert_eq!((today[1].reads, today[1].tools), (None, None));
        let before = of_lmstudio(
            &json!({ "data": [{ "id": "q", "type": "vlm", "max_context_length": 32768, "loaded_context_length": 8192, "capabilities": ["tool_use"] }] }),
        );
        assert_eq!(
            (before[0].reads, before[0].tools, before[0].pictures),
            (Some(8192), Some(true), true)
        );
    }

    #[test]
    fn a_call_of_a_tool_in_each_way() {
        for v in [
            json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0 }] } }] }),
            json!({ "type": "content_block_start", "content_block": { "type": "tool_use" } }),
            json!({ "type": "response.output_item.added", "item": { "type": "function_call" } }),
        ] {
            assert!(calls(&v), "{v}");
        }
        assert!(!calls(
            &json!({ "choices": [{ "delta": { "content": "x", "tool_calls": [] } }] })
        ));
        assert!(!calls(&json!({ "choices": [] })));
    }
}

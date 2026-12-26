//! What a person pastes: a command such as `claude mcp add …`, a piece of a
//! settings file, an address or a plain command.

use serde_json::{Map, Value, json};

/// The words of a line as a shell would see them. Nothing is run or put in.
fn words(line: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut now: Option<String> = None;
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some('"') | None, '\\') => match chars.next() {
                // A line that goes on in the next one.
                Some('\n') => {}
                Some('\r') => {
                    chars.next_if_eq(&'\n');
                }
                Some(n) => {
                    let word = now.get_or_insert_default();
                    if quote.is_some() && !matches!(n, '"' | '\\' | '$' | '`') {
                        word.push('\\');
                    }
                    word.push(n);
                }
                None => {}
            },
            (Some(_), _) => now.get_or_insert_default().push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                now.get_or_insert_default();
            }
            (None, _) if c.is_whitespace() => out.extend(now.take()),
            (None, _) => now.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err("a quote is not closed".to_owned());
    }
    out.extend(now);
    Ok(out)
}

fn is_url(text: &str) -> bool {
    text.starts_with("https://") || text.starts_with("http://")
}

/// One of a settings file, whoever wrote it, as we take it.
pub(crate) fn of_file(name: &str, v: &Value) -> Option<Value> {
    let o = v.as_object()?;
    let text = |k: &str| o.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
    let mut out = Map::new();
    out.insert("name".to_owned(), json!(name));
    // Some write the command as one list with its arguments.
    let (command, args) = match o.get("command") {
        Some(Value::Array(a)) => {
            let (first, rest) = a.split_first()?;
            (first.as_str(), json!(rest))
        }
        _ => (
            text("command"),
            o.get("args").cloned().unwrap_or_else(|| json!([])),
        ),
    };
    let url = text("url")
        .or_else(|| text("httpUrl"))
        .or_else(|| text("serverUrl"));
    let kind = match text("type").or_else(|| text("transport")) {
        Some("sse") => "sse",
        Some("http" | "streamable-http" | "streamable_http" | "streamableHttp" | "remote") => {
            "http"
        }
        Some("stdio" | "local") => "stdio",
        // Not a way that we speak.
        Some(_) => return None,
        None if url.is_some() => "http",
        None => "stdio",
    };
    out.insert("type".to_owned(), json!(kind));
    if kind == "stdio" {
        out.insert("command".to_owned(), json!(command?));
        out.insert("args".to_owned(), args);
    } else {
        out.insert("url".to_owned(), json!(url?));
    }
    let strings = |keys: &[&str]| {
        let mut all = Map::new();
        for v in keys.iter().filter_map(|k| o.get(*k)?.as_object()) {
            for (k, v) in v {
                let v = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
                all.insert(k.clone(), json!(v));
            }
        }
        all
    };
    out.insert("env".to_owned(), json!(strings(&["env", "environment"])));
    out.insert(
        "headers".to_owned(),
        json!(strings(&["headers", "http_headers"])),
    );
    if let Some(d) = text("cwd") {
        out.insert("cwd".to_owned(), json!(d));
    }
    if let Some(id) = v["oauth"]["clientId"].as_str() {
        out.insert("client_id".to_owned(), json!(id));
    }
    if let Some(s) = v["oauth"]["scopes"].as_str() {
        out.insert("scopes".to_owned(), json!(s));
    }
    if let Some(p) = v["oauth"]["callbackPort"].as_u64() {
        out.insert("callback_port".to_owned(), json!(p));
    }
    Some(Value::Object(out))
}

/// The table of servers in a settings file.
pub(crate) fn table(v: &Value) -> Option<&Map<String, Value>> {
    ["mcpServers", "servers", "mcp_servers"]
        .iter()
        .find_map(|k| v.get(*k)?.as_object())
}

fn json_text(text: &str) -> Result<Vec<Value>, String> {
    let v: Value =
        serde_json::from_str(text).map_err(|e| format!("this JSON cannot be read: {e}"))?;
    let one = |name: &str, v: &Value| of_file(name, v);
    let found: Vec<Value> = if let Some(t) = table(&v) {
        t.iter().filter_map(|(n, v)| one(n, v)).collect()
    } else if v.get("command").is_some() || v.get("url").is_some() {
        one(v["name"].as_str().unwrap_or_default(), &v)
            .into_iter()
            .collect()
    } else {
        v.as_object()
            .into_iter()
            .flatten()
            .filter_map(|(n, v)| one(n, v))
            .collect()
    };
    if found.is_empty() {
        return Err("there is no server in this JSON".to_owned());
    }
    Ok(found)
}

/// A name for one that has none.
fn name_for(url: Option<&str>, words: &[String]) -> String {
    let from = match url {
        Some(u) => {
            let host = crate::server::parts(u).map_or("", |(_, h, _)| h);
            let host = host.split(':').next().unwrap_or_default();
            let usual = [
                "mcp", "api", "www", "com", "io", "app", "dev", "net", "org", "ai",
            ];
            let all: Vec<&str> = host.split('.').collect();
            if host.parse::<std::net::Ipv4Addr>().is_ok() {
                "local"
            } else {
                all.iter()
                    .rev()
                    .find(|p| !usual.contains(p))
                    .copied()
                    .unwrap_or("server")
            }
        }
        // The package, not the program that gets it.
        None => {
            let rest = words.get(1..).unwrap_or_default();
            let word = rest
                .iter()
                .find(|w| {
                    !w.starts_with('-') && !matches!(w.as_str(), "run" | "x" | "dlx" | "exec")
                })
                .or(words.first())
                .map_or("server", String::as_str);
            word.rsplit(['/', '\\']).next().unwrap_or(word)
        }
    };
    let from = from.split('@').find(|p| !p.is_empty()).unwrap_or(from);
    let from = from
        .trim_start_matches("server-")
        .trim_start_matches("mcp-server-");
    let name: String = from
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    name.trim_matches('-').to_owned()
}

/// `KEY=value`, as options take it.
fn pair(text: &str, by: char) -> Option<(String, String)> {
    let (k, v) = text.split_once(by)?;
    let k = k.trim();
    (!k.is_empty() && !k.contains(char::is_whitespace)).then(|| (k.to_owned(), v.trim().to_owned()))
}

fn added(all: &[String]) -> Result<Value, String> {
    let mut out = Map::new();
    let (mut env, mut headers) = (Map::new(), Map::new());
    let mut plain: Vec<String> = Vec::new();
    let mut kind: Option<&str> = None;
    let mut i = 0;
    while let Some(w) = all.get(i) {
        i += 1;
        if w == "--" {
            plain.extend(all.get(i..).unwrap_or_default().iter().cloned());
            break;
        }
        // What stands after the command belongs to it.
        if plain.len() >= 2 && !plain.get(1).is_some_and(|u| is_url(u)) && !out.contains_key("url")
        {
            plain.push(w.clone());
            continue;
        }
        if !w.starts_with('-') {
            plain.push(w.clone());
            continue;
        }
        let (flag, stuck) = match w.split_once('=') {
            Some((f, v)) if w.starts_with("--") => (f, Some(v.to_owned())),
            _ => (w.as_str(), None),
        };
        let mut value = || {
            stuck.clone().or_else(|| {
                let v = all.get(i).cloned();
                i += 1;
                v
            })
        };
        let need = |v: Option<String>| v.ok_or_else(|| format!("`{flag}` needs a value"));
        match flag {
            "--transport" | "-t" | "--type" => {
                kind = Some(match need(value())?.as_str() {
                    "http" | "streamable-http" => "http",
                    "sse" => "sse",
                    "stdio" | "local" => "stdio",
                    other => return Err(format!("`{other}` is no way to an MCP server")),
                });
            }
            "--env" | "-e" => {
                let v = need(value())?;
                let (k, v) = pair(&v, '=').ok_or("a variable is written NAME=value")?;
                env.insert(k, json!(v));
                // Several may stand behind one `--env`.
                while let Some((k, v)) = all
                    .get(i)
                    .filter(|w| !w.starts_with('-'))
                    .and_then(|w| pair(w, '='))
                    .filter(|(k, _)| k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
                {
                    env.insert(k, json!(v));
                    i += 1;
                }
            }
            "--header" | "-H" => {
                let v = need(value())?;
                let (k, v) = pair(&v, ':').ok_or("a header is written \"Name: value\"")?;
                headers.insert(k, json!(v));
            }
            "--url" => {
                out.insert("url".to_owned(), json!(need(value())?));
            }
            "--client-id" => {
                out.insert("client_id".to_owned(), json!(need(value())?));
            }
            "--scopes" => {
                out.insert("scopes".to_owned(), json!(need(value())?));
            }
            "--callback-port" => {
                let port = need(value())?;
                let port: u16 = port.parse().map_err(|_| format!("`{port}` is no port"))?;
                out.insert("callback_port".to_owned(), json!(port));
            }
            // Whose file it would go to, and what we have choices of our own for.
            "--scope" | "-s" | "--tools" | "--timeout" => {
                need(value())?;
            }
            "--client-secret" => {}
            _ => {
                return Err(format!(
                    "`{flag}` is not known here; put `--` before the command"
                ));
            }
        }
    }
    let mut plain = plain.into_iter();
    let name = plain.next().ok_or("the name is missing")?;
    let rest: Vec<String> = plain.collect();
    if let Some(u) = rest
        .first()
        .filter(|u| is_url(u))
        .filter(|_| kind != Some("stdio"))
    {
        out.insert("url".to_owned(), json!(u));
    }
    if out.contains_key("url") {
        out.insert("type".to_owned(), json!(kind.unwrap_or("http")));
    } else {
        if kind.is_some_and(|k| k != "stdio") {
            return Err("the address is missing".to_owned());
        }
        let (command, args) = rest.split_first().ok_or("the command is missing")?;
        out.insert("type".to_owned(), json!("stdio"));
        out.insert("command".to_owned(), json!(command));
        out.insert("args".to_owned(), json!(args));
    }
    out.insert("name".to_owned(), json!(name));
    out.insert("env".to_owned(), json!(env));
    out.insert("headers".to_owned(), json!(headers));
    Ok(Value::Object(out))
}

/// The servers of what was pasted.
pub(crate) fn read(text: &str) -> Result<Vec<Value>, String> {
    let text = text.trim().trim_start_matches("$ ").trim();
    if text.is_empty() {
        return Err("there is nothing to read".to_owned());
    }
    if text.starts_with('{') {
        return json_text(text);
    }
    // `"name": { … }`, cut out of a file.
    if text.starts_with('"') && text.ends_with(['}', ',']) {
        return json_text(&format!("{{{}}}", text.trim_end_matches(',')));
    }
    let all = words(text)?;
    let at = all
        .windows(2)
        .position(|w| w[0] == "mcp" && w[1].starts_with("add"));
    if let Some(at) = at.filter(|at| *at <= 4) {
        let rest = all.get(at + 2..).unwrap_or_default();
        if all.get(at + 1).is_some_and(|w| w == "add-json") {
            let mut own = rest.iter().filter(|w| {
                !w.starts_with('-') && !matches!(w.as_str(), "user" | "local" | "project")
            });
            let (Some(name), Some(json)) = (own.next(), own.next()) else {
                return Err("after `add-json` come a name and JSON".to_owned());
            };
            let v: Value =
                serde_json::from_str(json).map_err(|e| format!("this JSON cannot be read: {e}"))?;
            return of_file(name, &v)
                .map(|v| vec![v])
                .ok_or_else(|| "there is no server in this JSON".to_owned());
        }
        return added(rest).map(|v| vec![v]);
    }
    let (first, rest) = all.split_first().ok_or("there is nothing to read")?;
    if is_url(first) {
        let kind = if first.trim_end_matches('/').ends_with("/sse") {
            "sse"
        } else {
            "http"
        };
        return Ok(vec![
            json!({ "name": name_for(Some(first), &[]), "type": kind, "url": first, "env": {}, "headers": {} }),
        ]);
    }
    let mut env = Map::new();
    let mut command = Some(first);
    let mut rest = rest.iter();
    while let Some((k, v)) = command
        .and_then(|c| pair(c, '='))
        .filter(|(k, _)| !k.contains(['/', '-']))
    {
        env.insert(k, json!(v));
        command = rest.next();
    }
    let command = command.ok_or("the command is missing")?;
    let args: Vec<String> = rest.cloned().collect();
    let line: Vec<String> = std::iter::once(command.clone())
        .chain(args.iter().cloned())
        .collect();
    Ok(vec![
        json!({ "name": name_for(None, &line), "type": "stdio", "command": command, "args": args, "env": env, "headers": {} }),
    ])
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn one(text: &str) -> Value {
        let mut all = read(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_eq!(all.len(), 1, "{text}");
        all.remove(0)
    }

    #[test]
    fn commands_of_the_agents_are_understood() {
        let v = one(
            "claude mcp add --transport http --scope user linear https://mcp.linear.example/mcp --header \"Authorization: Bearer x y\"",
        );
        assert_eq!(
            (&v["name"], &v["type"], &v["url"]),
            (
                &json!("linear"),
                &json!("http"),
                &json!("https://mcp.linear.example/mcp")
            )
        );
        assert_eq!(v["headers"], json!({"Authorization": "Bearer x y"}));
        let v = one(
            "claude mcp add airtable --env KEY=a B=c \\\n  -- npx -y airtable-mcp --env not=ours",
        );
        assert_eq!(
            (&v["command"], &v["args"]),
            (
                &json!("npx"),
                &json!(["-y", "airtable-mcp", "--env", "not=ours"])
            )
        );
        assert_eq!(v["env"], json!({"KEY": "a", "B": "c"}));
        let v = one("claude mcp add -e A=1 thing npx -y thing-mcp");
        assert_eq!(
            (&v["name"], &v["args"]),
            (&json!("thing"), &json!(["-y", "thing-mcp"]))
        );
        let v = one(
            "claude mcp add old https://a.example/sse -t sse --client-id me --callback-port 8080",
        );
        assert_eq!(
            (&v["type"], &v["client_id"], &v["callback_port"]),
            (&json!("sse"), &json!("me"), &json!(8080))
        );
        let v = one("copilot mcp add --tools '*' files -- npx files /tmp");
        assert_eq!(
            (&v["name"], &v["args"]),
            (&json!("files"), &json!(["files", "/tmp"]))
        );
        let v = one("codex mcp add docs --url https://docs.example/mcp");
        assert_eq!(v["url"], "https://docs.example/mcp");
        let v = one(
            r#"claude mcp add-json w '{"type":"http","url":"https://w.example/mcp"}' --scope user"#,
        );
        assert_eq!(
            (&v["name"], &v["url"]),
            (&json!("w"), &json!("https://w.example/mcp"))
        );
    }

    #[test]
    fn so_are_files_addresses_and_commands() {
        let all = read(r#"{"mcpServers": {"a": {"command": "x", "env": {"N": 1}}, "b": {"type": "sse", "url": "https://b.example"}, "c": {"type": "ws", "url": "wss://c"}}}"#).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0]["env"], json!({"N": "1"}));
        assert_eq!(
            one(r#""a": {"command": ["uvx", "b"]},"#)["args"],
            json!(["b"])
        );
        assert_eq!(one("https://mcp.sentry.example.io/sse")["type"], "sse");
        assert_eq!(one("https://mcp.sentry.io/mcp")["name"], "sentry");
        let v = one("LEVEL=x npx -y @modelcontextprotocol/server-github@1.2");
        assert_eq!(
            (&v["name"], &v["command"]),
            (&json!("github"), &json!("npx"))
        );
        assert_eq!(v["env"], json!({"LEVEL": "x"}));
    }

    #[test]
    fn what_is_missing_is_said() {
        for (text, says) in [
            ("", "nothing"),
            ("claude mcp add", "name"),
            ("claude mcp add x", "command"),
            ("claude mcp add --transport http x", "address"),
            ("claude mcp add --what x y", "--what"),
            ("claude mcp add x -- 'open", "quote"),
            ("{\"a\": 1}", "no server"),
        ] {
            let e = read(text).unwrap_err();
            assert!(e.contains(says), "{text}: {e}");
        }
    }
}

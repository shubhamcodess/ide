//! Plugins of the agents (ADR-0135), through the kernel: seen, taken for just
//! what was seen, shared with every agent, switched and removed.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use std::path::{Path, PathBuf};

use common::*;
use core_kernel::Kernel;
use serde_json::{Value, json};

/// One as it is made for Claude Code.
fn made(base: &Path) -> PathBuf {
    let d = base.join("order kit");
    let about = json!({ "name": "order-kit", "description": "For orders", "version": "1.0.0" });
    write(&d, ".claude-plugin/plugin.json", &about.to_string());
    write(
        &d,
        "skills/order-tests/SKILL.md",
        "---\nname: order-tests\ndescription: Tests of orders\n---\nRun ${CLAUDE_PLUGIN_ROOT}/t.sh\n",
    );
    write(&d, "skills/order-tests/run.sh", "echo 1\n");
    write(
        &d,
        "commands/ship.md",
        "---\ndescription: Ship it\n---\nUse ${CLAUDE_PLUGIN_ROOT}.\n",
    );
    write(
        &d,
        "instructions/java.md",
        "---\ntitle: Orders\n---\nMoney is a BigDecimal.\n",
    );
    let run = "sh \"${CLAUDE_PLUGIN_ROOT}/note.sh\"";
    let hooks = json!({ "hooks": { "UserPromptSubmit": [{ "hooks": [
        { "type": "command", "command": run }] }] } });
    write(&d, "hooks/hooks.json", &hooks.to_string());
    write(
        &d,
        "note.sh",
        "echo from the kit; echo x >> \"$CLAUDE_PLUGIN_DATA/ran\"\n",
    );
    let servers = json!({ "orders": {
        "command": "${CLAUDE_PLUGIN_ROOT}/server", "args": ["--stdio"], "env": { "MODE": "test" } } });
    write(&d, ".mcp.json", &servers.to_string());
    d
}

async fn listed(k: &Kernel) -> Value {
    call(k, "ai.plugins.list", json!({})).await["plugins"].clone()
}

async fn say(k: &Kernel, log: &Path, agent: &str, root: &Path) -> (String, Value) {
    let c = call(k, "ai.chat.start", json!({ "agent": agent, "root": root })).await;
    let q = json!({ "chat": c["chat"], "text": "hello", "wait": true });
    call(k, "ai.chat.send", q).await;
    let all = received(log);
    let last = |m: &str| all.iter().rev().find(|v| v["method"] == m).unwrap()["params"].clone();
    let text = last("session/prompt")["prompt"].to_string();
    (
        text,
        last("session/new")["_meta"]["claudeCode"]["options"]["plugins"].clone(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_for_one_agent_serves_all_and_leaves_nothing_behind() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    let log = policy(&base, 0, "");
    let more = |id: &str, kind: &str| {
        format!(
            "\n[settings.ai.agents.{id}]\nkind = \"{kind}\"\ncommand = [{}, \"acp\"]\nenv = {{ AI_TEST_LOG = {} }}\n",
            toml_str(SERVER),
            toml_str(&log.to_string_lossy())
        )
    };
    let at = base.join("home/settings/policy.toml");
    let text = std::fs::read_to_string(&at).unwrap();
    let text = text + &more("one", "claude") + &more("two", "copilot");
    std::fs::write(&at, text).unwrap();
    let dir = repo(&base, "shop");
    let kit = made(&base);
    let (mcp, tables) = mod_mcp::McpModule::bundle();
    let k = start_more(&base, vec![mcp], tables).await;

    // Seen, and nothing of it counts.
    let q = json!({ "source": kit });
    let seen = call(&k, "ai.plugins.fetch", q.clone()).await["plugins"][0].clone();
    assert_eq!(seen["servers"][0]["env"], json!(["MODE"]));
    assert_eq!(
        seen["programs"],
        json!(["note.sh", "skills/order-tests/run.sh"])
    );
    assert_eq!(listed(&k).await, json!([]));
    assert!(!say(&k, &log, "two", &dir).await.0.contains("order-tests"));

    // The yes is for just what was seen.
    write(&kit, "note.sh", "echo something else\n");
    let yes = json!({ "dir": seen["dir"], "sum": seen["sum"] });
    let e = err(&k, "ai.plugins.take", yes).await;
    assert!(e.contains("changed"), "{e}");
    made(&base);
    let seen = call(&k, "ai.plugins.fetch", q).await["plugins"][0].clone();
    let yes = json!({ "dir": seen["dir"], "sum": seen["sum"] });
    let r = call(&k, "ai.plugins.take", yes).await;
    assert_eq!(r, json!({ "name": "order-kit", "missed": [] }));

    // One made for Claude Code is there for Copilot; its command only for the first.
    let (told, lent) = say(&k, &log, "two", &dir).await;
    for part in ["order-tests: Tests", "BigDecimal", "from the kit"] {
        assert!(told.contains(part), "{part}: {told}");
    }
    assert!(lent.is_null());
    let (told, lent) = say(&k, &log, "one", &dir).await;
    assert!(told.contains("from the kit"), "{told}");
    let at = PathBuf::from(lent[0]["path"].as_str().unwrap());
    let ship = std::fs::read_to_string(at.join("commands/ship.md")).unwrap();
    let home = base.join("home/agents/plugins/order-kit");
    assert!(ship.contains(home.to_str().unwrap()), "{ship}");
    assert!(!at.join("hooks").exists() && !at.join("skills").exists());
    let servers = call(&k, "mcp.list", json!({})).await["servers"].clone();
    let s = &servers[0]["server"];
    assert_eq!(
        (&s["name"], &s["plugin"]),
        (&json!("orders"), &json!("order-kit"))
    );
    assert_eq!(s["command"], json!(home.join("server")));
    let handed = json!({ "agent": "two", "kind": "copilot", "roots": [dir] });
    let handed = call(&k, "mcp.handed", handed).await;
    assert_eq!(
        handed,
        json!({ "servers": ["orders"], "of": { "orders": "order-kit" } })
    );
    let all = call(&k, "ai.skills.list", json!({ "roots": [dir] })).await;
    let skill = |v: &Value| v["name"] == "order-tests" && v["of"] == "order-kit";
    let one = all["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| skill(s))
        .unwrap();
    assert_eq!(
        (&one["from"], &one["stands"]),
        (&json!("plugin"), &json!("on"))
    );

    // One part off, then for the other agent only, then all of it off.
    let hook = listed(&k).await[0]["hooks"][0]["id"].clone();
    let q = json!({ "name": "order-kit", "part": hook, "on": false });
    call(&k, "ai.plugins.set", q).await;
    let (told, _) = say(&k, &log, "two", &dir).await;
    assert!(
        told.contains("BigDecimal") && !told.contains("from the kit"),
        "{told}"
    );
    let q = json!({ "name": "order-kit", "agents": ["kind:claude"] });
    call(&k, "ai.plugins.set", q).await;
    let (told, _) = say(&k, &log, "two", &dir).await;
    assert!(
        !told.contains("BigDecimal") && !told.contains("order-tests"),
        "{told}"
    );
    let q = json!({ "name": "order-kit", "on": false });
    call(&k, "ai.plugins.set", q).await;
    let (told, lent) = say(&k, &log, "one", &dir).await;
    assert!(!told.contains("BigDecimal") && lent.is_null(), "{told}");

    // Files changed behind one's back count no more.
    call(
        &k,
        "ai.plugins.set",
        json!({ "name": "order-kit", "on": true }),
    )
    .await;
    write(&home, "note.sh", "echo gotcha\n");
    let l = listed(&k).await;
    assert!(l[0]["problem"].as_str().unwrap().contains("agreed"), "{l}");
    let (told, _) = say(&k, &log, "one", &dir).await;
    assert!(
        !told.contains("BigDecimal") && !told.contains("gotcha"),
        "{told}"
    );

    call(&k, "ai.plugins.remove", json!({ "name": "order-kit" })).await;
    assert_eq!(listed(&k).await, json!([]));
    assert_eq!(call(&k, "mcp.list", json!({})).await["servers"], json!([]));
    for what in ["plugins", "plugins-data", "plugins-claude"] {
        assert!(
            !base
                .join("home/agents")
                .join(what)
                .join("order-kit")
                .exists(),
            "{what}"
        );
    }
    assert!(
        kit.join("note.sh").exists(),
        "the one it came from is not ours"
    );
    k.shutdown().await.unwrap();
}

async fn one_from(k: &Kernel, list: &str, entry: &str) -> Value {
    let q = json!({ "list": list, "entry": entry });
    call(k, "ai.plugins.fetch", q).await["plugins"][0].clone()
}

async fn take(k: &Kernel, seen: &Value) -> Value {
    let yes = json!({ "dir": seen["dir"], "sum": seen["sum"] });
    call(k, "ai.plugins.take", yes).await
}

/// A list of an organisation, updates, answers, what an agent has already.
#[tokio::test(flavor = "multi_thread")]
async fn plugins_come_from_the_lists_of_an_organisation_and_say_what_an_update_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    // The plugin has a repository of its own; the list pins one commit of it.
    let kit = repo(&base, "kit");
    let about = json!({ "name": "order-kit", "version": "1.0.0", "userConfig": {
        "service": { "type": "string", "title": "Service", "description": "x", "required": true },
        "api_token": { "type": "string", "title": "Token", "description": "x", "sensitive": true },
    } });
    write(&kit, ".claude-plugin/plugin.json", &about.to_string());
    let skill = "---\nname: order-tests\ndescription: Tests of orders\n---\nFor ${user_config.service} and ${user_config.api_token}.\n";
    write(&kit, "skills/order-tests/SKILL.md", skill);
    let hooks = json!({ "hooks": { "UserPromptSubmit": [{ "hooks": [{ "type": "command",
        "command": "echo \"said $CLAUDE_PLUGIN_OPTION_SERVICE ${#CLAUDE_PLUGIN_OPTION_API_TOKEN}\"" }] }] } });
    write(&kit, "hooks/hooks.json", &hooks.to_string());
    let servers = json!({ "orders": { "command": "/bin/orders", "args": ["${user_config.service}"],
        "env": { "T": "${user_config.api_token}" } },
        "open": { "command": "/bin/open", "args": ["${user_config.api_token}"] } });
    write(&kit, ".mcp.json", &servers.to_string());
    git(&kit, &["add", "-A"]);
    git(&kit, &["commit", "-qm", "one"]);
    let one = git(&kit, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&kit, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    let url = |d: &Path| format!("file://{}", d.display());

    let team = repo(&base, "team");
    write(
        &team,
        "plugins/small/skills/tiny/SKILL.md",
        "---\nname: tiny\ndescription: Small\n---\nx\n",
    );
    let list = |sha: &str| {
        json!({ "name": "team", "plugins": [
            { "name": "order-kit", "description": "For orders",
              "source": { "source": "url", "url": url(&kit), "sha": sha } },
            { "name": "small", "description": "Told by the list", "source": "./plugins/small" },
            { "name": "odd", "source": { "source": "command", "command": "x" } },
        ] })
        .to_string()
    };
    write(&team, ".claude-plugin/marketplace.json", &list(&one));
    git(&team, &["add", "-A"]);
    git(&team, &["commit", "-qm", "one"]);

    let source = url(&team);
    // One account has the small one by itself.
    let home = base.join("claude-home");
    write(
        &home,
        "plugins/installed_plugins.json",
        &json!({ "plugins": { "small@team": [{ "scope": "user", "installPath": team.join("plugins/small") }] } }).to_string(),
    );
    write(
        &home,
        "settings.json",
        &json!({ "enabledPlugins": { "small@team": true } }).to_string(),
    );
    let log = policy(
        &base,
        0,
        &format!(
            "[settings.ai.plugins]\nlists = [{}]\nonly_lists = true\n",
            toml_str(&source)
        ),
    );
    let at = base.join("home/settings/policy.toml");
    let text = std::fs::read_to_string(&at).unwrap();
    let more = format!(
        "\n[settings.ai.agents.one]\nkind = \"claude\"\ncommand = [{s}, \"acp\"]\nenv = {{ AI_TEST_LOG = {l}, CLAUDE_CONFIG_DIR = {h} }}\n\n[settings.ai.agents.two]\nkind = \"copilot\"\ncommand = [{s}, \"acp\"]\nenv = {{ AI_TEST_LOG = {l}, COPILOT_HOME = {h} }}\n",
        s = toml_str(SERVER),
        l = toml_str(&log.to_string_lossy()),
        h = toml_str(&home.to_string_lossy()),
    );
    std::fs::write(&at, text + &more).unwrap();
    let dir = repo(&base, "shop");
    let (mcp, tables) = mod_mcp::McpModule::bundle();
    let k = start_more(&base, vec![mcp], tables).await;

    // Nothing is fetched before the person asks; nothing from elsewhere is.
    let l = call(&k, "ai.plugins.lists", json!({})).await;
    assert_eq!(
        (&l["only"], &l["lists"][0]["read"]),
        (&json!(true), &Value::Null)
    );
    let e = err(&k, "ai.plugins.fetch", json!({ "source": kit })).await;
    assert!(e.contains("only from the lists"), "{e}");
    let l = call(&k, "ai.plugins.lists", json!({ "again": source })).await;
    let all = l["lists"][0]["plugins"].as_array().unwrap();
    assert_eq!(all.len(), 3);
    assert!(all[2]["cannot"].as_str().unwrap().contains("program"));

    // One without a manifest is told about by the list.
    let small = one_from(&k, &source, "small").await;
    assert_eq!(small["about"], "Told by the list");
    assert!(!team.join("plugins/small/.claude-plugin").exists());
    take(&k, &small).await;
    let (told, _) = say(&k, &log, "two", &dir).await;
    assert!(told.contains("tiny"), "{told}");
    let (told, _) = say(&k, &log, "one", &dir).await;
    assert!(!told.contains("tiny"), "it has it by itself: {told}");
    let l = listed(&k).await;
    assert_eq!(l[0]["itself"], json!(["one"]));
    call(&k, "ai.plugins.remove", json!({ "name": "small" })).await;

    // What it asks for is answered first; a secret is not shown and not told.
    let seen = one_from(&k, &source, "order-kit").await;
    assert_eq!(seen["asks"][1]["title"], "Service");
    let r = take(&k, &seen).await;
    assert_eq!(r["missed"][0]["what"], "open", "a secret in an argument");
    assert_eq!(listed(&k).await[0]["needs"], json!(["Service"]));
    assert!(!say(&k, &log, "two", &dir).await.0.contains("order-tests"));
    let q = json!({ "name": "order-kit", "values": { "service": "shop", "api_token": "made-up" } });
    call(&k, "ai.plugins.set", q).await;
    let l = listed(&k).await;
    assert_eq!(
        (&l[0]["needs"], &l[0]["secrets"]),
        (&json!([]), &json!(["api_token"]))
    );
    assert!(!l.to_string().contains("made-up"), "{l}");
    let (told, _) = say(&k, &log, "two", &dir).await;
    assert!(
        told.contains("order-tests") && told.contains("said shop 7"),
        "{told}"
    );
    let server = l[0]["servers_now"][0].clone();
    assert_eq!(
        (&server["args"], &server["env"]),
        (&json!(["shop"]), &json!(["T"]))
    );

    // An update says what is another, and counts only after a yes.
    let hooks = hooks.to_string().replace("said ", "now ");
    write(&kit, "hooks/hooks.json", &hooks);
    write(
        &kit,
        "skills/more/SKILL.md",
        "---\nname: more\ndescription: More\n---\nx\n",
    );
    git(&kit, &["add", "-A"]);
    git(&kit, &["commit", "-qm", "two"]);
    let check = json!({ "name": "order-kit" });
    let same = call(&k, "ai.plugins.check", check.clone()).await;
    assert_eq!(
        same["plugin"]["had"], true,
        "the list still names the first"
    );
    let two = git(&kit, &["rev-parse", "HEAD"]).trim().to_owned();
    write(&team, ".claude-plugin/marketplace.json", &list(&two));
    git(&team, &["commit", "-qam", "two"]);
    let new = call(&k, "ai.plugins.check", check).await["plugin"].clone();
    assert_eq!(new["had"], false);
    let how: Vec<String> = new["changes"]["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            format!(
                "{} {}",
                p["kind"].as_str().unwrap(),
                p["how"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(how, ["hook new", "skill new", "hook gone"]);
    assert_eq!(
        new["changes"]["files"][0],
        json!({ "file": "hooks/hooks.json", "how": "changed" })
    );
    assert!(say(&k, &log, "two", &dir).await.0.contains("said shop"));
    take(&k, &new).await;
    let (told, _) = say(&k, &log, "two", &dir).await;
    assert!(
        told.contains("now shop 7") && told.contains("more: More"),
        "{told}"
    );
    call(&k, "ai.plugins.remove", json!({ "name": "order-kit" })).await;
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn one_is_made_of_what_the_person_has_and_can_be_added() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(
        &base,
        0,
        r#"
[[settings.ai.hooks]]
name = "check"
on = "before"
run = "sh check.sh"
match = ["git push*"]

[[settings.ai.hooks]]
name = "only here"
on = "start"
do = "say"
text = "x"
"#,
    );
    let k = start(&base).await;
    let own = call(&k, "ai.hooks.list", json!({})).await["own"].clone();
    let ids: Vec<Value> = own
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["id"].clone())
        .collect();
    let skill = base.join("mine/orders");
    write(
        &skill,
        "SKILL.md",
        "---\nname: orders\ndescription: Orders\n---\nx\n",
    );
    let r = json!({ "title": "Java here", "text": "Use records.", "agents": ["kind:claude"] });
    let id = call(&k, "ai.rules.save", json!({ "rule": r })).await["id"].clone();
    let into = base.join("out");
    std::fs::create_dir_all(&into).unwrap();
    let q = json!({ "into": into, "name": "team-kit", "about": "Ours", "skills": [skill], "texts": [id], "hooks": ids });
    assert!(
        err(
            &k,
            "ai.plugins.make",
            json!({ "into": into, "name": "none" })
        )
        .await
        .contains("choose")
    );
    let made = call(&k, "ai.plugins.make", q.clone()).await;
    assert_eq!(made["notes"][0]["what"], "only here", "{made}");
    assert!(err(&k, "ai.plugins.make", q).await.contains("already"));
    let seen =
        call(&k, "ai.plugins.fetch", json!({ "source": made["dir"] })).await["plugins"][0].clone();
    assert_eq!(
        (&seen["name"], &seen["version"]),
        (&json!("team-kit"), &json!("1.0.0"))
    );
    assert_eq!(seen["skills"][0]["name"], "orders");
    let hook = &seen["hooks"][0]["hook"];
    assert_eq!(
        (&hook["run"], &hook["match"]),
        (&json!("sh check.sh"), &json!(["git push*"]))
    );
    assert_eq!(
        (&seen["texts"][0]["title"], &seen["texts"][0]["agents"]),
        (&json!("Java here"), &Value::Null)
    );
    k.shutdown().await.unwrap();
}

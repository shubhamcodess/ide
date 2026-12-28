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

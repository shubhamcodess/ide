#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A session connects to a cluster, hears that the sign-in ran out and has the
//! person sign in. `kubectl` and the sign-in are small scripts.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::*;
use serde_json::{Value, json};

const CONFIG: &str = r#"apiVersion: v1
kind: Config
clusters:
- {name: a, cluster: {server: "https://a.example.com"}}
users:
- {name: me, user: {token: made-up-token}}
contexts:
- {name: gke_p_europe_shop, context: {cluster: a, user: me, namespace: shop}}
- {name: other, context: {cluster: a, user: me}}
"#;

/// It knows nobody before the file `in` is there.
const KUBECTL: &str = r#"#!/bin/sh
at="$(dirname "$0")"
case "$*" in
  "config view"*) cat "$KUBECONFIG"; exit 0 ;;
esac
[ -f "$at/in" ] || { echo 'error: You must be logged in to the server (Unauthorized)' >&2; exit 1; }
case "$*" in
  "get --raw /version"*) echo '{"gitVersion":"v1.31.0"}' ;;
  "auth can-i"*) echo yes ;;
  "top pods"*) echo 'api-1 app 450m 38Mi' ;;
  "get pods -o json"*) echo '{"items":[{"kind":"Pod","metadata":{"name":"api-1","namespace":"shop"},"spec":{"containers":[{"name":"app","resources":{"limits":{"cpu":"500m","memory":"40Mi"}}}]},"status":{"containerStatuses":[{"name":"app","restartCount":2,"state":{"running":{"startedAt":"2026-01-01T00:00:00Z"}},"lastState":{"terminated":{"reason":"OOMKilled","exitCode":137,"finishedAt":"2026-01-01T00:00:00Z"}}}]}}]}' ;;
  "get events"*) echo '{"items":[{"kind":"Event","type":"Warning","reason":"BackOff","message":"restarting","metadata":{"name":"b"},"involvedObject":{"kind":"Pod","name":"api-1"},"lastTimestamp":"2026-01-01T00:00:01Z"}]}' ;;
  *) echo "no answer" >&2; exit 1 ;;
esac
"#;

fn executable(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Uses a tool and says yes when it asks; gives what was asked, too.
async fn used(
    k: &core_kernel::Kernel,
    chat: &str,
    name: &str,
    args: Value,
) -> (String, bool, Option<String>) {
    let q = json!({ "session": chat, "name": name, "arguments": args });
    let work = call(k, "ai.tools.call", q);
    tokio::pin!(work);
    let mut asked = None;
    loop {
        tokio::select! {
            v = &mut work => {
                return (v["text"].as_str().unwrap().to_owned(), v["failed"] == true, asked);
            }
            () = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
        }
        let open = call(k, "ai.chat.questions", json!({ "chat": chat })).await;
        if let Some(a) = open["questions"].as_array().and_then(|l| l.first()) {
            asked = Some(a.to_string());
            let yes = json!({ "id": a["id"], "option": "allow_once" });
            call(k, "ai.chat.answer", yes).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cluster_is_connected_and_signed_in_to_from_a_session() {
    let tmp = tempfile::tempdir().unwrap();
    let base = canonical(tmp.path());
    policy(&base, 0, "");
    let repo = repo(&base, "svc");
    executable(&base.join("kubectl"), KUBECTL);
    std::fs::write(base.join("config"), CONFIG).unwrap();
    let login = base.join("corp-login");
    executable(
        &login,
        &format!(
            "#!/bin/sh\nsleep 1\necho code-made-up\ntouch '{}/in'\n",
            base.display()
        ),
    );
    let (kube, projectors) = mod_kube::KubeModule::bundle();
    let k = start_more(&base, vec![kube], projectors).await;
    for (key, v) in [
        ("kube.kubectl", json!(base.join("kubectl"))),
        ("ai.tools.sign_in_commands", json!([login])),
    ] {
        k.handle()
            .settings()
            .write()
            .unwrap()
            .set_user(key, v)
            .unwrap();
    }
    let c = call(
        &k,
        "ai.chat.start",
        json!({ "agent": "test", "root": repo }),
    )
    .await;
    let chat = c["chat"].as_str().unwrap();
    // Only an agent at work asks.
    let (h, p) = (k.handle(), json!({ "chat": chat, "text": "wait" }));
    let turn = tokio::spawn(async move { h.plugins().invoke("ai.chat.send", p).await });
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;

    let secret = json!({ "command": "fetch --token=made-up" });
    let (text, failed, _) = used(&k, chat, "kube_connect", secret).await;
    assert!(failed && text.contains("no password"), "{text}");

    // Two contexts: it asks which one, and saves nothing.
    let fetch = format!("cp '{}' \"$KUBECONFIG\"", base.join("config").display());
    let (text, failed, asked) = used(&k, chat, "kube_connect", json!({ "command": fetch })).await;
    assert!(
        !failed && text.contains("Nothing is saved") && text.contains("other"),
        "{text}"
    );
    assert!(
        asked.unwrap().contains("$KUBECONFIG"),
        "the person sees the command"
    );
    assert!(!text.contains("made-up-token"), "{text}");
    let found = text
        .split("`found`: \"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let args = json!({ "found": found, "context": "gke_p_europe_shop", "namespace": "shop" });
    let (text, failed, _) = used(&k, chat, "kube_connect", args).await;
    assert!(!failed && text.contains("Saved as `shop`"), "{text}");
    assert!(text.contains("kube_sign_in"), "it says what to do: {text}");

    // Only what signs in is typed, and no terminal is opened for the rest.
    let bad = json!({ "cluster": "shop", "command": "ls -la" });
    let (text, failed, asked) = used(&k, chat, "kube_sign_in", bad).await;
    assert!(
        failed && asked.is_none() && text.contains("only signs in"),
        "{text}"
    );
    let lent = call(&k, "ai.terminal.lent", json!({})).await;
    assert!(lent[chat].as_array().is_none_or(Vec::is_empty), "{lent}");

    let args = json!({ "cluster": "shop", "command": login });
    let (text, failed, asked) = used(&k, chat, "kube_sign_in", args).await;
    assert!(!failed && asked.is_some(), "{text}");
    assert!(
        text.contains("Signed in.") && text.contains("v1.31.0"),
        "{text}"
    );
    assert!(
        !text.contains("code-made-up"),
        "what it printed stays there: {text}"
    );
    let (text, failed, _) = used(&k, chat, "kube_test", json!({ "cluster": "shop" })).await;
    assert!(!failed, "{text}");

    // What it uses, against what it may, and why it was killed.
    // Never Google in a trial: only what is measured here.
    k.handle()
        .settings()
        .write()
        .unwrap()
        .set_user("kube.usage.outside", json!(false))
        .unwrap();
    let args = json!({ "cluster": "shop", "name": "api" });
    let (text, failed, _) = used(&k, chat, "kube_usage", args).await;
    assert!(!failed, "{text}");
    for says in [
        "CPU: now 450m (90 % of the limit), request none, limit 500m",
        "Memory: now 38 MiB (95 % of the limit)",
        "OOMKilled, exit code 137",
        "WARNING BackOff api-1: restarting",
        "what the IDE measured itself",
    ] {
        assert!(text.contains(says), "{says} is not in {text}");
    }
    turn.abort();
    k.shutdown().await.unwrap();
}

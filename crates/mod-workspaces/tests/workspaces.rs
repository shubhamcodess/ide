#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Phase 1 end to end, through the real kernel and plugin host, against
//! local fixture remotes and a mocked GitHub API. No network.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use core_git::Git;
use core_git::fixture::{Fixture, commit_file};
use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use mod_workspaces::WorkspacesModule;
use serde_json::{Value, json};

async fn start(root: &Path) -> Kernel {
    let mut c = KernelConfig::new(Paths::under(root.join("home")));
    c.secrets = Arc::new(MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    let (module, projectors) = WorkspacesModule::bundle();
    c.modules = vec![module];
    c.projectors = projectors;
    Kernel::start(c).await.unwrap()
}

async fn call(k: &Kernel, cmd: &str, params: Value) -> Value {
    k.handle()
        .plugins()
        .invoke(cmd, params)
        .await
        .unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

async fn call_err(k: &Kernel, cmd: &str, params: Value) -> String {
    k.handle()
        .plugins()
        .invoke(cmd, params)
        .await
        .unwrap_err()
        .to_string()
}

fn head(path: &str) -> String {
    Git::new()
        .rev_parse(Path::new(path), "HEAD")
        .unwrap()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn workspaces_settings_and_policy_locks() {
    let tmp = tempfile::tempdir().unwrap();
    let settings = tmp.path().join("home/settings");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(
        settings.join("policy.toml"),
        "locked = [\"telemetry.enabled\"]\n[settings.telemetry]\nenabled = false\n",
    )
    .unwrap();
    let k = start(tmp.path()).await;

    let a = call(&k, "workspace.create", json!({ "name": "Payments Q1" })).await;
    assert_eq!(a["id"], "payments-q1");
    call(&k, "workspace.create", json!({ "name": "Fraud rules" })).await;
    assert!(
        call_err(&k, "workspace.create", json!({ "name": "payments q1" }))
            .await
            .contains("already exists")
    );

    let list = call(&k, "workspace.list", json!({})).await;
    let active: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["active"] == true)
        .collect();
    assert_eq!(active.len(), 1);
    assert_eq!(
        active[0]["id"], "payments-q1",
        "first workspace becomes active"
    );
    call(&k, "workspace.switch", json!({ "id": "fraud-rules" })).await;
    let list = call(&k, "workspace.list", json!({})).await;
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .any(|w| w["id"] == "fraud-rules" && w["active"] == true)
    );

    call(
        &k,
        "workspace.settings.set",
        json!({ "ws": "payments-q1", "key": "editor.keymap", "value": "vscode" }),
    )
    .await;
    let v = call(
        &k,
        "workspace.settings.get",
        json!({ "ws": "payments-q1", "key": "editor.keymap" }),
    )
    .await;
    assert_eq!(
        (v["value"].clone(), v["source"].clone()),
        (json!("vscode"), json!("workspace"))
    );
    let v = call(
        &k,
        "workspace.settings.get",
        json!({ "ws": "fraud-rules", "key": "editor.keymap" }),
    )
    .await;
    assert_eq!(
        (v["value"].clone(), v["source"].clone()),
        (json!("intellij"), json!("global"))
    );
    assert!(
        call_err(
            &k,
            "workspace.settings.set",
            json!({ "ws": "payments-q1", "key": "telemetry.enabled", "value": true })
        )
        .await
        .contains("locked")
    );
    let v = call(
        &k,
        "workspace.settings.get",
        json!({ "ws": "payments-q1", "key": "telemetry.enabled" }),
    )
    .await;
    assert_eq!(v["source"], "policy");
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn group_clone_decision_flow_dashboard_removal_ghosts_and_rebuild() {
    let tmp = tempfile::tempdir().unwrap();
    let fx = Fixture::new(&tmp.path().join("fx"));
    let names = [
        "gateway", "payments", "ledger", "fraud", "notify", "accounts",
    ];
    for n in names {
        fx.create_remote(n, &["feature/PAY-1-retry", "feature/old"])
            .unwrap();
    }
    let k = start(tmp.path()).await;
    call(&k, "workspace.create", json!({ "name": "Pay" })).await;
    call(&k, "workspace.create", json!({ "name": "Ops" })).await;

    // A 6-repo service group cloned and checked out in one action.
    let repos: Vec<Value> = names
        .iter()
        .map(|n| json!({ "repo": format!("acme/{n}"), "url": fx.url(n) }))
        .collect();
    call(
        &k,
        "group.save",
        json!({ "name": "payment flow", "repos": repos }),
    )
    .await;
    let t = Instant::now();
    let r = call(
        &k,
        "group.open",
        json!({ "ws": "pay", "name": "payment flow" }),
    )
    .await;
    eprintln!("group.open of 6 repos took {:?}", t.elapsed());
    assert_eq!(r["ok"], 6, "{r:#}");
    for res in r["results"].as_array().unwrap() {
        assert_eq!(res["result"]["action"], "created");
        assert_eq!(res["result"]["cloned"], true);
    }
    let store = tmp.path().join("home/repos/local/acme/payments.git");
    let filter = Git::new()
        .run(Some(&store), ["config", "remote.origin.partialclonefilter"])
        .unwrap();
    assert_eq!(filter.trim(), "blob:none");

    // Open again: up to date. Remote moves: fast-forward.
    let again = call(
        &k,
        "repo.open",
        json!({ "ws": "pay", "repo": "acme/payments" }),
    )
    .await;
    assert_eq!(again["action"], "up_to_date");
    assert_eq!(again["cloned"], false);
    let sha = fx.push_commit("payments", "main", "new.txt", "n").unwrap();
    let ff = call(
        &k,
        "repo.open",
        json!({ "ws": "pay", "repo": "acme/payments" }),
    )
    .await;
    assert_eq!(ff["action"], "fast_forwarded");
    assert_eq!(head(ff["path"].as_str().unwrap()), sha);

    // Dirty worktree: reported, not touched.
    let main_path = ff["path"].as_str().unwrap().to_owned();
    std::fs::write(Path::new(&main_path).join("wip.txt"), "wip").unwrap();
    fx.push_commit("payments", "main", "new2.txt", "n").unwrap();
    let dirty = call(
        &k,
        "repo.open",
        json!({ "ws": "pay", "repo": "acme/payments" }),
    )
    .await;
    assert_eq!(dirty["action"], "needs_attention");
    std::fs::remove_file(Path::new(&main_path).join("wip.txt")).unwrap();

    // A new branch starts where it is told to, else at the default branch.
    let work = call(
        &k,
        "repo.open",
        json!({ "ws": "pay", "repo": "acme/payments", "branch": "fix/old", "from": sha }),
    )
    .await;
    assert_eq!(work["action"], "created", "{work}");
    assert_eq!(head(work["path"].as_str().unwrap()), sha);

    // Same branch from another workspace: choose, link or new.
    let choose = call(
        &k,
        "repo.open",
        json!({ "ws": "ops", "repo": "acme/payments" }),
    )
    .await;
    assert_eq!(choose["action"], "choose");
    let linked = call(
        &k,
        "repo.open",
        json!({ "ws": "ops", "repo": "acme/payments", "mode": "link" }),
    )
    .await;
    assert_eq!(
        (linked["action"].clone(), linked["path"].clone()),
        (json!("linked"), json!(main_path))
    );
    let second = call(
        &k,
        "repo.open",
        json!({ "ws": "ops", "repo": "acme/gateway", "mode": "new" }),
    )
    .await;
    assert_eq!(second["branch"], "main-ops");
    assert_eq!(second["status"]["upstream"], "origin/main");
    // Unlinking leaves the shared checkout alone.
    let un = call(
        &k,
        "worktree.remove",
        json!({ "ws": "ops", "path": main_path }),
    )
    .await;
    assert_eq!(un["unlinked"], true);
    assert!(Path::new(&main_path).exists());

    // Feature branch with local work: removal blocked.
    let feat = call(
        &k,
        "repo.open",
        json!({ "ws": "pay", "repo": "acme/ledger", "branch": "feature/PAY-1-retry" }),
    )
    .await;
    assert_eq!(feat["status"]["upstream"], "origin/feature/PAY-1-retry");
    let fpath = feat["path"].as_str().unwrap().to_owned();
    commit_file(Path::new(&fpath), "work.txt", "w", "local work").unwrap();
    std::fs::write(Path::new(&fpath).join("notes.txt"), "uncommitted").unwrap();
    let blocked = call(&k, "worktree.remove", json!({ "ws": "pay", "path": fpath })).await;
    assert_eq!(blocked["blocked"], true, "{blocked:#}");
    assert_eq!(blocked["status"]["unpushed"], 1);
    assert!(Path::new(&fpath).exists());
    assert!(
        call_err(
            &k,
            "worktree.remove",
            json!({ "ws": "pay", "path": fpath, "resolution": "discard" })
        )
        .await
        .contains("confirm")
    );
    assert!(
        call_err(
            &k,
            "worktree.remove",
            json!({ "ws": "pay", "path": fpath, "resolution": "push" })
        )
        .await
        .contains("uncommitted")
    );

    // Dashboard and Estate see it all.
    let dash = call(&k, "repo.dashboard", json!({ "ws": "pay" })).await;
    let repos = dash["repos"].as_array().unwrap();
    assert_eq!(repos.len(), 6);
    let ledger = repos.iter().find(|r| r["repo"] == "acme/ledger").unwrap();
    assert_eq!(ledger["worktree_count"], 2);
    assert!(ledger["last_fetch"].as_u64().unwrap() > 0);
    let estate = call(&k, "repo.estate", json!({})).await;
    assert_eq!(estate["totals"]["workspaces"], 2);
    assert_eq!(estate["totals"]["worktrees"], 9);
    assert!(estate["totals"]["dirty"].as_u64().unwrap() >= 1);

    // Stash the uncommitted file to a safe ref, push the commit, remove.
    std::fs::remove_file(Path::new(&fpath).join("notes.txt")).unwrap();
    std::fs::write(Path::new(&fpath).join("README.md"), "changed").unwrap();
    let blocked = call(
        &k,
        "worktree.remove",
        json!({ "ws": "pay", "path": fpath, "resolution": "stash" }),
    )
    .await;
    assert_eq!(
        blocked["removed"], true,
        "stash keeps changes; commits stay on the branch"
    );
    let safe = blocked["safe_ref"].as_str().unwrap().to_owned();
    let ledger_store = tmp.path().join("home/repos/local/acme/ledger.git");
    assert!(
        Git::new()
            .rev_parse(&ledger_store, &safe)
            .unwrap()
            .is_some()
    );
    assert!(!Path::new(&fpath).exists());
    let ghost_id = blocked["ghost"].as_i64().unwrap();
    let ghosts = call(&k, "ghost.list", json!({ "ws": "pay" })).await;
    let g = ghosts
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["id"] == ghost_id)
        .unwrap()
        .clone();
    assert_eq!(g["ticket"], "PAY-1");
    assert_eq!(g["pushed"], 0, "commit was never pushed");

    // Remote moves on; drift says so; restore from the remote.
    let remote_sha = fx
        .push_commit("ledger", "feature/PAY-1-retry", "r.txt", "r")
        .unwrap();
    let drift = call(&k, "ghost.check", json!({ "id": ghost_id })).await;
    assert_eq!(drift[0]["drift"]["state"], "moved");
    assert_eq!(drift[0]["drift"]["remote_sha"], remote_sha);
    let restored = call(
        &k,
        "ghost.restore",
        json!({ "id": ghost_id, "mode": "remembered" }),
    )
    .await;
    assert_eq!(restored["branch"], "feature/PAY-1-retry-restored");
    assert_eq!(restored["status"]["head"], g["last_sha"]);

    // Pushed branch removed cleanly, then merged and deleted upstream.
    let old = call(
        &k,
        "repo.open",
        json!({ "ws": "pay", "repo": "acme/fraud", "branch": "feature/old" }),
    )
    .await;
    let removed = call(
        &k,
        "worktree.remove",
        json!({ "ws": "pay", "path": old["path"] }),
    )
    .await;
    assert_eq!(removed["removed"], true);
    let old_ghost = removed["ghost"].as_i64().unwrap();
    fx.merge_and_delete("fraud", "feature/old").unwrap();
    let drift = call(&k, "ghost.check", json!({ "id": old_ghost })).await;
    assert_eq!(drift[0]["drift"]["state"], "merged");
    assert!(
        call_err(
            &k,
            "ghost.restore",
            json!({ "id": old_ghost, "mode": "remote" })
        )
        .await
        .contains("no longer exists")
    );
    let fresh = call(
        &k,
        "ghost.restore",
        json!({ "id": old_ghost, "mode": "base", "branch": "feature/next" }),
    )
    .await;
    assert_eq!(fresh["status"]["exists"], true);

    // Remote branch moved after removal of a pushed worktree: restore remote.
    let n = call(
        &k,
        "repo.open",
        json!({ "ws": "pay", "repo": "acme/notify", "branch": "feature/old" }),
    )
    .await;
    let removed = call(
        &k,
        "worktree.remove",
        json!({ "ws": "pay", "path": n["path"] }),
    )
    .await;
    let moved_sha = fx
        .push_commit("notify", "feature/old", "z.txt", "z")
        .unwrap();
    let r = call(
        &k,
        "ghost.restore",
        json!({ "id": removed["ghost"], "mode": "remote" }),
    )
    .await;
    assert_eq!(
        head(r["path"].as_str().unwrap()),
        moved_sha,
        "restored at the remote's new head"
    );

    let before = call(&k, "repo.estate", json!({})).await;
    k.shutdown().await.unwrap();

    // Delete derived state and cache: everything comes back from the ledger.
    let paths = Paths::under(tmp.path().join("home"));
    std::fs::remove_file(&paths.state_db).unwrap();
    let _ = std::fs::remove_dir_all(&paths.cache);
    std::fs::remove_dir_all(paths.ledger.join("snapshots")).unwrap();
    let k = start(tmp.path()).await;
    let after = call(&k, "repo.estate", json!({})).await;
    assert_eq!(strip_times(before), strip_times(after));
    assert_eq!(
        call(&k, "group.list", json!({})).await[0]["name"],
        "payment flow"
    );
    k.shutdown().await.unwrap();
}

fn strip_times(mut v: Value) -> Value {
    for ws in v["workspaces"].as_array_mut().into_iter().flatten() {
        for r in ws["repos"].as_array_mut().into_iter().flatten() {
            r["last_fetch"] = Value::Null;
        }
    }
    v
}

/// A tiny mocked GitHub API serving `count` repositories.
fn mock_github(count: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut authed = false;
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap() == 0 || h.trim().is_empty() {
                    break;
                }
                authed |= h
                    .to_ascii_lowercase()
                    .starts_with("authorization: bearer secret-token");
            }
            if !authed {
                let _ = write!(
                    stream,
                    "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                continue;
            }
            let page: usize = line
                .split("&page=")
                .nth(1)
                .and_then(|p| p.split_whitespace().next()?.parse().ok())
                .unwrap_or(1);
            let items: Vec<Value> = ((page - 1) * 100..(page * 100).min(count))
                .map(|i| {
                    let org = if i.is_multiple_of(2) { "acme" } else { "globex" };
                    json!({ "full_name": format!("{org}/svc-{i:03}"), "name": format!("svc-{i:03}"), "owner": {"login": org},
                            "default_branch": "main", "topics": if i.is_multiple_of(4) { vec!["payments"] } else { vec![] },
                            "archived": false, "size": 10, "language": "Java", "clone_url": format!("https://example.invalid/{org}/svc-{i:03}.git") })
                })
                .collect();
            let body = serde_json::to_string(&items).unwrap();
            let next = if page * 100 < count {
                "Link: <x>; rel=\"next\"\r\n"
            } else {
                ""
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nETag: \"p{page}\"\r\n{next}Connection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    base
}

#[tokio::test(flavor = "multi_thread")]
async fn catalog_sync_filter_pin_tag_and_speed() {
    let tmp = tempfile::tempdir().unwrap();
    let api = mock_github(180);
    let k = start(tmp.path()).await;
    call(
        &k,
        "catalog.source.add",
        json!({ "id": "corp", "api_base": api, "token": "secret-token" }),
    )
    .await;
    let r = call(&k, "catalog.sync", json!({})).await;
    assert_eq!(r[0]["report"]["repos"], 180);
    // The token is in the secret store, never in the ledger.
    let ledger_dir = Paths::under(tmp.path().join("home")).ledger;
    for f in std::fs::read_dir(&ledger_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
    {
        assert!(!std::fs::read_to_string(f).unwrap().contains("secret-token"));
    }

    call(&k, "catalog.pin", json!({ "repo": "globex/svc-177" })).await;
    call(
        &k,
        "catalog.tag",
        json!({ "repo": "acme/svc-004", "tag": "team-pay" }),
    )
    .await;

    let t = Instant::now();
    let all = call(&k, "catalog.list", json!({})).await;
    let elapsed = t.elapsed();
    eprintln!("catalog.list of 180 repos took {elapsed:?}");
    assert!(elapsed.as_millis() <= 50, "catalog list took {elapsed:?}");
    assert_eq!(all["total"], 180);
    assert_eq!(
        all["repos"][0]["full_name"], "globex/svc-177",
        "pinned first"
    );

    let f = call(
        &k,
        "catalog.list",
        json!({ "owner": "acme", "topic": "payments" }),
    )
    .await;
    assert_eq!(f["total"], 45);
    let tagged = call(&k, "catalog.list", json!({ "tag": "team-pay" })).await;
    assert_eq!(tagged["repos"][0]["full_name"], "acme/svc-004");
    assert_eq!(
        call(&k, "catalog.list", json!({ "pinned": true })).await["total"],
        1
    );

    // The repo must come from the catalog to be opened without a URL.
    call(&k, "workspace.create", json!({ "name": "w" })).await;
    let err = call_err(
        &k,
        "repo.open",
        json!({ "ws": "w", "repo": "acme/missing" }),
    )
    .await;
    assert!(err.contains("not in the catalog"));

    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plain_folder_and_the_workspace_folder() {
    let t = tempfile::tempdir().unwrap();
    let k = start(&t.path().join("home")).await;
    let ws = call(&k, "workspace.create", json!({ "name": "Payments Q1" })).await;
    let root = ws["root"].as_str().unwrap();
    assert!(Path::new(root).is_dir(), "{ws}");
    let list = call(&k, "workspace.list", json!({})).await;
    assert_eq!(list[0]["root"], ws["root"]);

    let folder = t.path().join("src");
    let repo = folder.join("orders");
    std::fs::create_dir_all(&repo).unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "x",
        ],
    ] {
        assert!(
            std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .status()
                .unwrap()
                .success()
        );
    }
    core_git::Git::new()
        .run(
            Some(&repo),
            [
                "remote",
                "add",
                "origin",
                "https://me:key@git.example/acme/orders.git",
            ],
        )
        .unwrap();
    std::fs::write(repo.join("new.txt"), "x").unwrap();
    let seen = call(&k, "repo.scan", json!({ "path": folder })).await;
    let r = &seen["repos"][0];
    assert_eq!(r["repo"], "orders");
    // The organisation is told, the key in the address is not.
    assert_eq!(
        (&r["host"], &r["owner"]),
        (&json!("git.example"), &json!("acme"))
    );
    assert!(!seen.to_string().contains("key@"));
    assert_eq!(r["worktrees"][0]["branch"], "main");
    assert_eq!(r["worktrees"][0]["status"]["untracked"], 1);

    let src = call(&k, "catalog.source.list", json!({})).await;
    assert_eq!(src["sources"], json!([]));
    let e = call_err(&k, "catalog.source.from_cli", json!({ "host": "--evil" })).await;
    assert!(e.contains("not a host name"), "{e}");
    k.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_organisation_is_a_folder_that_takes_projects() {
    let tmp = tempfile::tempdir().unwrap();
    let fx = Fixture::new(&tmp.path().join("fx"));
    fx.create_remote("pay", &[]).unwrap();
    let k = start(tmp.path()).await;
    let made = call(
        &k,
        "folder.make",
        json!({ "parent": tmp.path(), "name": "Acme" }),
    )
    .await;
    assert_eq!(made["existed"], false);
    let org = made["path"].as_str().unwrap().to_owned();
    assert_eq!(
        call(&k, "folder.look", json!({ "path": org })).await["kind"],
        "empty"
    );

    let url = fx.url("pay");
    let got = call(
        &k,
        "project.clone",
        json!({ "into": org, "url": url, "name": "pay" }),
    )
    .await;
    assert!(
        Path::new(got["path"].as_str().unwrap())
            .join(".git")
            .is_dir()
    );
    let twice = call_err(
        &k,
        "project.clone",
        json!({ "into": org, "url": url, "name": "pay" }),
    )
    .await;
    assert!(twice.contains("already in Acme"), "{twice}");
    // A clone that fails leaves nothing behind.
    let nowhere = format!("file://{}/none", tmp.path().display());
    call_err(
        &k,
        "project.clone",
        json!({ "into": org, "url": nowhere, "name": "none" }),
    )
    .await;
    assert!(!Path::new(&org).join("none").exists());

    let own = tmp.path().join("tool");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("pom.xml"), "<project/>").unwrap();
    call(&k, "project.move", json!({ "into": org, "path": own })).await;
    assert!(!own.exists());
    let look = call(&k, "folder.look", json!({ "path": org })).await;
    assert_eq!(look["kind"], "organisation");
    assert_eq!(look["projects"].as_array().unwrap().len(), 2);
    // Making it again only opens it.
    let again = call(
        &k,
        "folder.make",
        json!({ "parent": tmp.path(), "name": "Acme" }),
    )
    .await;
    assert_eq!(again["existed"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_workspace_can_be_taken_away_and_a_full_one_not() {
    let tmp = tempfile::tempdir().unwrap();
    let fx = Fixture::new(&tmp.path().join("fx"));
    fx.create_remote("pay", &[]).unwrap();
    let k = start(tmp.path()).await;
    let a = call(&k, "workspace.create", json!({ "name": "Empty" })).await;
    call(&k, "workspace.create", json!({ "name": "Full" })).await;
    call(
        &k,
        "repo.open",
        json!({ "ws": "full", "repo": "acme/pay", "url": fx.url("pay") }),
    )
    .await;
    call(&k, "workspace.remove", json!({ "id": "empty" })).await;
    assert!(!Path::new(a["root"].as_str().unwrap()).exists());
    let no = call_err(&k, "workspace.remove", json!({ "id": "full" })).await;
    assert!(no.contains("still holds 1"), "{no}");
    let left = call(&k, "workspace.list", json!({})).await;
    assert_eq!(left.as_array().unwrap().len(), 1);
}

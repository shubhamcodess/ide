#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A real pseudo-terminal through the kernel.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_kernel::{Kernel, KernelConfig};
use core_secrets::MemoryStore;
use core_settings::Paths;
use mod_terminal::TerminalModule;
use serde_json::{Value, json};

async fn start(root: &Path) -> Kernel {
    let mut c = KernelConfig::new(Paths::under(root.join("home")));
    c.secrets = Arc::new(MemoryStore::default());
    c.api_enabled = false;
    c.snapshot_every = 0;
    c.modules = vec![TerminalModule::bundle()];
    Kernel::start(c).await.unwrap()
}

async fn call(k: &Kernel, cmd: &str, params: Value) -> Value {
    k.handle()
        .plugins()
        .invoke(cmd, params)
        .await
        .unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

/// Reads until `needle` shows up; returns all output and the next offset.
async fn until(k: &Kernel, id: u64, mut since: u64, needle: &str) -> (String, u64) {
    let mut all = String::new();
    let t = Instant::now();
    while !all.contains(needle) {
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "no `{needle}` in {all:?}"
        );
        let r = call(
            k,
            "terminal.read",
            json!({ "id": id, "since": since, "wait_ms": 2000 }),
        )
        .await;
        let data = r["data"].as_str().unwrap();
        // ConPTY asks for the cursor position at start and waits for the
        // answer, as a terminal emulator would give it.
        if data.contains("\u{1b}[6n") {
            call(
                k,
                "terminal.write",
                json!({ "id": id, "data": "\u{1b}[1;1R" }),
            )
            .await;
        }
        all.push_str(data);
        since = r["next"].as_u64().unwrap();
    }
    (all, since)
}

#[tokio::test(flavor = "multi_thread")]
async fn shell_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let (program, args, line_end) = if cfg!(windows) {
        ("cmd.exe", vec!["/Q", "/K"], "\r\n")
    } else {
        ("/bin/sh", vec![], "\n")
    };
    let open = call(
        &k,
        "terminal.open",
        json!({ "cwd": tmp.path(), "program": program, "args": args, "cols": 100, "rows": 20, "env": { "GREETING": "hi-there" } }),
    )
    .await;
    let id = open["id"].as_u64().unwrap();
    assert_eq!(open["running"], true);

    let echo = if cfg!(windows) {
        "echo %GREETING%-ok"
    } else {
        "echo \"$GREETING-ok\""
    };
    call(
        &k,
        "terminal.write",
        json!({ "id": id, "data": format!("{echo}{line_end}") }),
    )
    .await;
    let (out, next) = until(&k, id, 0, "hi-there-ok").await;
    assert!(out.contains("hi-there-ok"));

    call(
        &k,
        "terminal.resize",
        json!({ "id": id, "cols": 140, "rows": 40 }),
    )
    .await;
    let list = call(&k, "terminal.list", Value::Null).await;
    assert_eq!(list["terminals"][0]["id"], id);

    // A reader that reconnects from 0 still gets everything (under 1 MiB).
    let again = call(&k, "terminal.read", json!({ "id": id, "since": 0 })).await;
    assert!(again["data"].as_str().unwrap().contains("hi-there-ok"));

    // The shell exits; readers see the exit code.
    call(
        &k,
        "terminal.write",
        json!({ "id": id, "data": format!("exit 3{line_end}") }),
    )
    .await;
    let t = Instant::now();
    let mut since = next;
    loop {
        let r = call(
            &k,
            "terminal.read",
            json!({ "id": id, "since": since, "wait_ms": 2000 }),
        )
        .await;
        since = r["next"].as_u64().unwrap();
        if r["running"] == false {
            assert_eq!(r["exit_code"], 3);
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "shell did not exit");
    }
    call(&k, "terminal.close", json!({ "id": id })).await;
    assert!(
        k.handle()
            .plugins()
            .invoke("terminal.read", json!({ "id": id }))
            .await
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn close_ends_a_running_program() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let (program, args): (&str, Vec<&str>) = if cfg!(windows) {
        ("cmd.exe", vec!["/Q", "/K"])
    } else {
        ("/bin/sh", vec!["-c", "echo started; sleep 600"])
    };
    let open = call(
        &k,
        "terminal.open",
        json!({ "cwd": tmp.path(), "program": program, "args": args }),
    )
    .await;
    let id = open["id"].as_u64().unwrap();
    if !cfg!(windows) {
        until(&k, id, 0, "started").await;
    }
    call(&k, "terminal.close", json!({ "id": id })).await;
    assert_eq!(
        call(&k, "terminal.list", Value::Null).await["terminals"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    if let Some(pid) = open["pid"].as_u64().filter(|_| cfg!(unix)) {
        let t = Instant::now();
        while Path::new(&format!("/proc/{pid}")).exists() && cfg!(target_os = "linux") {
            // A zombie until reaped by the waiter thread; give it a moment.
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            if stat.contains(") Z") {
                break;
            }
            assert!(
                t.elapsed() < Duration::from_secs(10),
                "process {pid} still running"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_moves_a_waiting_shell_but_not_a_running_program() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let root = tmp.path().canonicalize().unwrap();
    let dir = root.join("it's a folder");
    std::fs::create_dir(&dir).unwrap();
    let t = call(&k, "terminal.open", json!({ "cwd": root })).await;
    let id = t["id"].as_u64().unwrap();
    call(
        &k,
        "terminal.write",
        json!({ "id": id, "data": "echo rea''dy\r" }),
    )
    .await;
    let (_, since) = until(&k, id, 0, "ready").await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    let r = call(&k, "terminal.go", json!({ "id": id, "path": dir })).await;
    assert_eq!(r["moved"], true);
    call(
        &k,
        "terminal.write",
        json!({ "id": id, "data": "touch he''re && echo do''ne\r" }),
    )
    .await;
    let (_, since) = until(&k, id, since, "done").await;
    assert!(dir.join("here").exists());
    let now = call(&k, "terminal.where", json!({ "id": id })).await;
    assert_eq!(
        now["cwd"],
        if cfg!(windows) {
            json!(root)
        } else {
            json!(dir)
        }
    );

    // `cat` has the terminal: the path is only typed.
    call(&k, "terminal.write", json!({ "id": id, "data": "cat\r" })).await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    let r = call(&k, "terminal.go", json!({ "id": id, "path": root })).await;
    assert_eq!(r["moved"], false);
    until(&k, id, since, "' ").await;
    call(&k, "terminal.close", json!({ "id": id })).await;
    k.shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_command_is_typed_and_its_output_read_when_it_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    // The own shell of whoever runs the test, as the window opens it.
    let open = call(
        &k,
        "terminal.open",
        json!({ "cwd": tmp.path(), "cols": 200 }),
    )
    .await;
    let id = open["id"].as_u64().unwrap();
    call(&k, "terminal.said", json!({ "id": id, "wait_ms": 10000 })).await;
    let r = call(
        &k,
        "terminal.run",
        json!({ "id": id, "text": "echo one\nsleep 1; echo t$((1+1))o\u{3}\n" }),
    )
    .await;
    let busy = k
        .handle()
        .plugins()
        .invoke("terminal.run", json!({ "id": id, "text": " \n" }))
        .await;
    assert!(busy.unwrap_err().to_string().contains("no command"));
    let said = call(
        &k,
        "terminal.said",
        json!({ "id": id, "from": r["from"], "wait_ms": 20000 }),
    )
    .await;
    let text = said["text"].as_str().unwrap();
    assert!(text.lines().any(|l| l == "one"), "{text:?}");
    assert!(text.lines().any(|l| l == "t2o"), "{text:?}");
    assert_eq!(said["busy"], false);
    call(&k, "terminal.run", json!({ "id": id, "text": "sleep 30" })).await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    let busy = k
        .handle()
        .plugins()
        .invoke("terminal.run", json!({ "id": id, "text": "ls" }))
        .await;
    assert!(
        busy.unwrap_err()
            .to_string()
            .contains("something else runs")
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn what_runs_is_stopped_with_all_it_started_and_can_still_be_read() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let line = "echo up; sleep 61 & sleep 62; echo never";
    let open = json!({ "cwd": tmp.path(), "program": "/bin/sh", "args": ["-c", line] });
    let id = call(&k, "terminal.open", open).await["id"]
        .as_u64()
        .unwrap();
    until(&k, id, 0, "up").await;
    call(&k, "terminal.stop", json!({ "id": id })).await;
    let t = Instant::now();
    let end = loop {
        let r = call(&k, "terminal.said", json!({ "id": id })).await;
        if r["ended"] == true {
            break r;
        }
        assert!(t.elapsed() < Duration::from_secs(10), "it goes on");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(end["stopped"], true);
    let text = end["text"].as_str().unwrap();
    assert!(text.contains("up") && !text.contains("never"), "{text}");
    k.shutdown().await.unwrap();
}

/// The shell itself says what it knows; none of its files are touched.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_commands_of_the_shell_are_known() {
    let tmp = tempfile::tempdir().unwrap();
    let k = start(tmp.path()).await;
    let t = call(&k, "terminal.open", json!({ "cwd": tmp.path() })).await;
    let id = t["id"].as_u64().unwrap();
    let names = call(&k, "terminal.names", json!({ "id": id })).await;
    let names: Vec<&str> = names["names"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for n in ["ls", "cd", "git", "if"] {
        assert!(names.contains(&n), "no {n} in {}", names.len());
    }
    assert!(!names.contains(&"list"));
    let at = call(&k, "terminal.where", json!({ "id": id })).await;
    assert!(at["waits"].is_boolean() && at["own_shell"] == true, "{at}");
    // A given program has no shell to ask.
    let p = json!({ "cwd": tmp.path(), "program": "/bin/cat" });
    let id = call(&k, "terminal.open", p).await["id"].clone();
    assert!(call(&k, "terminal.names", json!({ "id": id })).await["names"].is_null());
}

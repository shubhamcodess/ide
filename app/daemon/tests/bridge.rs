#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `daemon mcp` as an agent starts it: it speaks MCP on its stdin and stdout
//! and finds the daemon by its home, also when that comes only later.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const DAEMON: &str = env!("CARGO_BIN_EXE_daemon");

struct Bridge {
    child: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
}

impl Bridge {
    fn start(home: &Path, folder: &Path) -> Self {
        let mut child = Command::new(DAEMON)
            .arg("--home")
            .arg(home)
            .arg("mcp")
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let to = child.stdin.take().unwrap();
        let from = BufReader::new(child.stdout.take().unwrap());
        Self { child, to, from }
    }

    fn say(&mut self, m: &Value) {
        writeln!(self.to, "{m}").unwrap();
    }

    fn hear(&mut self) -> Value {
        let mut line = String::new();
        self.from.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn ask(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.say(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let r = self.hear();
        assert_eq!(r["id"], id, "{r}");
        r
    }
}

/// Ends a process with the test, however that ends.
struct Ends(Child);
impl Drop for Ends {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn an_agent_reaches_the_tools() {
    let tmp = tempfile::tempdir().unwrap();
    let (home, folder) = (tmp.path().join("home"), tmp.path().join("work"));
    std::fs::create_dir_all(home.join("settings")).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Order.java"), "class Order {}\n").unwrap();
    std::fs::write(
        home.join("settings").join("user.toml"),
        "[ai.tools]\noutside = true\n",
    )
    .unwrap();

    let mut b = Bridge::start(&home, &folder);
    let hello = json!({ "protocolVersion": "2025-06-18", "capabilities": {} });
    let r = b.ask(1, "initialize", hello);
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
    b.say(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    assert!(b.ask(2, "ping", json!({}))["result"].is_object());
    assert_eq!(b.ask(3, "sing", json!({}))["error"]["code"], -32601);
    // Nobody is there yet: that is an answer, not the end.
    assert!(b.ask(4, "tools/list", json!({}))["error"]["message"].is_string());
    b.to.write_all(b"not json\n").unwrap();
    assert_eq!(b.hear()["error"]["code"], -32700);

    let daemon = Command::new(DAEMON)
        .arg("--home")
        .arg(&home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _daemon = Ends(daemon);
    let began = Instant::now();
    let list = loop {
        let r = b.ask(5, "tools/list", json!({}));
        if r["result"]["tools"].is_array() {
            break r;
        }
        assert!(began.elapsed() < Duration::from_secs(60), "{r}");
        std::thread::sleep(Duration::from_millis(200));
    };
    let tools = list["result"]["tools"].as_array().unwrap();
    let has = |n: &str| tools.iter().any(|t| t["name"] == n);
    assert!(has("git_status") && has("projects"));
    // Without a session there is nobody to ask, so what asks is not offered.
    assert!(!has("run_start") && !has("git_push"));
    assert!(tools.iter().all(|t| t["inputSchema"]["type"] == "object"));

    let find = json!({ "name": "find_files", "arguments": { "name": "Order" } });
    let r = b.ask(6, "tools/call", find);
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Order.java"), "{r}");
    let r = b.ask(7, "tools/call", json!({ "name": "nothing" }));
    assert_eq!(r["result"]["isError"], true, "{r}");

    // The agent closes its side: the bridge ends by itself.
    let Bridge {
        mut child,
        to,
        from,
        ..
    } = b;
    drop(to);
    let began = Instant::now();
    while child.try_wait().unwrap().is_none() {
        assert!(began.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(from);
}

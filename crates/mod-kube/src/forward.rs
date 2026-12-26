//! Ports of the cluster on this computer. A forward ends with the pod it
//! goes to, so it is made anew for a service or a workload.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use plugin_sdk::{ModuleContext, ServiceSpec};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::tool::{MEMORY, Target, kubectl, why};
use crate::{R, fail, lock};

const PLACES: u64 = 20;
const TRIES: u32 = 30;

#[derive(Debug, Clone, Default)]
struct State {
    local: u16,
    /// `on`, `again` while it is made anew, `ended`.
    is: &'static str,
    why: String,
}

#[derive(Debug)]
struct One {
    about: Value,
    state: Arc<Mutex<State>>,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Debug, Default)]
pub(crate) struct Forwards {
    all: Mutex<BTreeMap<u64, One>>,
    /// One is begun at a time: two would take the same place.
    begins: tokio::sync::Mutex<()>,
}

/// The same number on this computer when it is free, else any.
fn same_port(want: u16) -> u16 {
    if want >= 1024 && std::net::TcpListener::bind(("127.0.0.1", want)).is_ok() {
        want
    } else {
        0
    }
}

async fn begin(
    ctx: &ModuleContext,
    t: &Target,
    name: &str,
    to: &str,
    local: u16,
    port: u16,
) -> R<u16> {
    let ports = if local == 0 {
        format!(":{port}")
    } else {
        format!("{local}:{port}")
    };
    let io = ctx
        .spawn_service(ServiceSpec {
            name: name.to_owned(),
            program: kubectl(ctx)?,
            args: t.args(&["port-forward", to, &ports, "--address=127.0.0.1"]),
            cwd: None,
            env: t.env(),
            memory_bytes: Some(MEMORY),
            log_lines: 20,
        })
        .await?;
    drop(io.stdin);
    let mut lines = BufReader::new(io.stdout).lines();
    let said = tokio::time::timeout(Duration::from_secs(30), lines.next_line()).await;
    // `Forwarding from 127.0.0.1:8080 -> 8080`
    let got = match said {
        Ok(Ok(Some(l))) => l
            .strip_prefix("Forwarding from 127.0.0.1:")
            .and_then(|r| r.split(' ').next()?.parse::<u16>().ok()),
        _ => None,
    };
    if let Some(p) = got {
        // It says a line for each connection; nobody else empties the pipe.
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
        return Ok(p);
    }
    let _ = ctx.stop_service(name, 1_000).await;
    Err(fail(why(&ctx.service_logs(name, 20))))
}

impl Forwards {
    pub(crate) async fn start(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        t: Target,
        to: String,
        port: u16,
        local: Option<u16>,
        mut about: Value,
    ) -> R<Value> {
        let _one = self.begins.lock().await;
        // One that is there already is used.
        let known = lock(&self.all).iter().find_map(|(id, o)| {
            let s = lock(&o.state);
            (o.about == about && s.is == "on").then(|| json!({"id": id, "local": s.local}))
        });
        if let Some(k) = known {
            return Ok(k);
        }
        let id = {
            let mut all = lock(&self.all);
            let ended: Vec<u64> = all
                .iter()
                .filter(|(_, o)| o.about == about || lock(&o.state).is == "ended")
                .map(|(id, _)| *id)
                .collect();
            for id in ended {
                if let Some(o) = all.remove(&id) {
                    o.task.abort();
                }
            }
            (1..=PLACES)
                .find(|i| !all.contains_key(i))
                .ok_or_else(|| fail(format!("{PLACES} ports are forwarded; stop one first")))?
        };
        let name = format!("forward-{id}");
        let local = begin(
            ctx,
            &t,
            &name,
            &to,
            local.unwrap_or_else(|| same_port(port)),
            port,
        )
        .await?;
        let state = Arc::new(Mutex::new(State {
            local,
            is: "on",
            why: String::new(),
        }));
        about["port"] = json!(port);
        let task = tokio::spawn(hold(ctx.clone(), t, name, to, port, Arc::clone(&state)));
        lock(&self.all).insert(id, One { about, state, task });
        Ok(json!({"id": id, "local": local}))
    }

    pub(crate) fn list(&self) -> Vec<Value> {
        lock(&self.all)
            .iter()
            .map(|(id, o)| {
                let s = lock(&o.state);
                let mut v = o.about.clone();
                v["id"] = json!(id);
                v["local"] = json!(s.local);
                v["is"] = json!(s.is);
                v["why"] = json!(s.why);
                v
            })
            .collect()
    }

    /// Stops those that fit.
    pub(crate) async fn stop(&self, ctx: &ModuleContext, fits: impl Fn(u64, &Value) -> bool) {
        let gone: Vec<(u64, One)> = {
            let mut all = lock(&self.all);
            let ids: Vec<u64> = all
                .iter()
                .filter(|(id, o)| fits(**id, &o.about))
                .map(|(id, _)| *id)
                .collect();
            ids.into_iter()
                .filter_map(|id| all.remove(&id).map(|o| (id, o)))
                .collect()
        };
        for (id, o) in gone {
            o.task.abort();
            let _ = ctx.stop_service(&format!("forward-{id}"), 0).await;
        }
    }

    pub(crate) fn end(&self) {
        for (_, o) in std::mem::take(&mut *lock(&self.all)) {
            o.task.abort();
        }
    }
}

/// Makes it anew when it ends, on the same port, as long as there is hope.
async fn hold(
    ctx: ModuleContext,
    t: Target,
    name: String,
    to: String,
    port: u16,
    state: Arc<Mutex<State>>,
) {
    let mut tries = 0;
    loop {
        while ctx.service_alive(&name) {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let said = why(&ctx.service_logs(&name, 20));
        let over = to.starts_with("pod/") && said.contains("not found");
        let local = {
            let mut s = lock(&state);
            s.why = said;
            s.is = if over || tries >= TRIES {
                "ended"
            } else {
                "again"
            };
            if s.is == "ended" {
                return;
            }
            s.local
        };
        tries += 1;
        tokio::time::sleep(Duration::from_secs(u64::from(tries.min(10)))).await;
        match begin(&ctx, &t, &name, &to, local, port).await {
            Ok(_) => {
                tries = 0;
                let mut s = lock(&state);
                s.is = "on";
                s.why.clear();
            }
            Err(e) => {
                let gone = to.starts_with("pod/") && e.to_string().contains("not found");
                let mut s = lock(&state);
                s.why = e.to_string();
                if gone {
                    s.is = "ended";
                    return;
                }
            }
        }
    }
}

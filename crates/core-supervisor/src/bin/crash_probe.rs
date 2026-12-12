//! Test helper: behaves like a daemon that starts a process tree under the
//! supervisor and then crashes hard (no cleanup), leaving the tree orphaned.
//! Usage: `supervisor-crash-probe <pid-dir> <log-dir>`. Prints `PGID <n>`.
#![allow(clippy::print_stdout)]

use std::io::Write;
use std::sync::Arc;

use core_events::{BusSink, EventBus};
use core_supervisor::{ProcessSpec, Supervisor, SupervisorConfig};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(pid_dir), Some(log_dir)) = (args.next(), args.next()) else {
        std::process::exit(2);
    };
    let sink = Arc::new(BusSink(EventBus::new(16)));
    let Ok(sup) = Supervisor::new(SupervisorConfig::new(pid_dir.into(), log_dir.into()), sink)
    else {
        std::process::exit(3);
    };
    let spec =
        ProcessSpec::new("probe-tree", "test", "sh").args(["-c", "sleep 600 & sleep 600 & wait"]);
    match sup.start(spec).await {
        Ok(info) => {
            println!("PGID {}", info.pid.unwrap_or(0));
            let _ = std::io::stdout().flush();
        }
        Err(_) => std::process::exit(4),
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    std::process::abort();
}

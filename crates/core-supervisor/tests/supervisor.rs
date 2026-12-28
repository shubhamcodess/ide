#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![cfg(unix)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use core_events::{Emitted, EventSink};
use core_supervisor::{
    IdlePolicy, ProcessSpec, ProcessState, RestartPolicy, Supervisor, SupervisorConfig,
    SupervisorError, process_group_alive,
};

#[derive(Debug, Default)]
struct Recorder(Mutex<Vec<Emitted>>);

impl EventSink for Recorder {
    fn emit(&self, event: Emitted) {
        self.0.lock().unwrap().push(event);
    }
}

impl Recorder {
    fn transitions(&self, id: &str) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.data["id"] == id && e.event_type == "process.state_changed")
            .map(|e| e.data["to"].as_str().unwrap().to_owned())
            .collect()
    }
}

fn setup() -> (tempfile::TempDir, Supervisor, Arc<Recorder>) {
    let dir = tempfile::tempdir().unwrap();
    let rec = Arc::new(Recorder::default());
    let sup = Supervisor::new(
        SupervisorConfig::new(dir.path().join("run/procs"), dir.path().join("logs/procs")),
        rec.clone(),
    )
    .unwrap();
    (dir, sup, rec)
}

fn sh(id: &str, script: &str) -> ProcessSpec {
    let mut spec = ProcessSpec::new(id, "test", "sh").args(["-c", script]);
    spec.stop_grace = Duration::from_millis(500);
    spec
}

async fn eventually(mut f: impl FnMut() -> bool) -> bool {
    for _ in 0..100 {
        if f() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test]
async fn stop_kills_the_whole_tree_and_records_transitions() {
    let (_dir, sup, rec) = setup();
    let info = sup
        .start(sh("tree", "sleep 300 & sleep 300 & wait"))
        .await
        .unwrap();
    let pgid = info.pid.unwrap();
    assert!(eventually(|| process_group_alive(pgid)).await);
    let stopped = sup.stop("tree").await.unwrap();
    assert_eq!(stopped.state, ProcessState::Stopped);
    assert!(
        eventually(|| !process_group_alive(pgid)).await,
        "grandchildren must die too"
    );
    assert_eq!(
        rec.transitions("tree"),
        ["starting", "running", "stopping", "stopped"]
    );
}

#[tokio::test]
async fn stubborn_process_is_killed_after_grace() {
    let (_dir, sup, _rec) = setup();
    let info = sup
        .start(sh(
            "stubborn",
            "trap '' TERM; echo ready; sleep 300 & wait; sleep 300",
        ))
        .await
        .unwrap();
    let pgid = info.pid.unwrap();
    // Before it says so, the signal is not ignored yet.
    assert!(eventually(|| !sup.logs("stubborn", 1).unwrap().is_empty()).await);
    let started = std::time::Instant::now();
    sup.stop("stubborn").await.unwrap();
    assert!(started.elapsed() >= Duration::from_millis(400));
    assert!(eventually(|| !process_group_alive(pgid)).await);
}

#[tokio::test]
async fn logs_are_ring_buffered_and_spilled_to_disk() {
    let (dir, sup, _rec) = setup();
    let mut spec = sh(
        "talker",
        "i=1; while [ $i -le 50 ]; do echo line$i; i=$((i+1)); done; echo oops >&2",
    );
    spec.log_ring_lines = 10;
    sup.start(spec).await.unwrap();
    let done = sup
        .wait_exit("talker", Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(done.state, ProcessState::Stopped);
    assert!(
        eventually(|| sup
            .logs("talker", 100)
            .unwrap()
            .iter()
            .any(|l| l.text == "oops"))
        .await
    );
    let tail = sup.logs("talker", 100).unwrap();
    assert_eq!(tail.len(), 10, "ring is bounded");
    let spill = dir.path().join("logs/procs/talker.log");
    assert!(
        eventually(|| std::fs::read_to_string(&spill)
            .is_ok_and(|s| s.contains("out line1\n") && s.contains("err oops")))
        .await
    );
}

#[tokio::test]
async fn crash_restarts_with_backoff_then_gives_up() {
    let (_dir, sup, rec) = setup();
    let mut spec = sh("flaky", "exit 3");
    spec.restart = RestartPolicy::OnFailure {
        max_restarts: 2,
        backoff: Duration::from_millis(20),
    };
    sup.start(spec).await.unwrap();
    assert!(eventually(|| sup.info("flaky").unwrap().restarts == 2).await);
    let info = sup
        .wait_exit("flaky", Duration::from_secs(5))
        .await
        .unwrap();
    assert!(
        eventually(|| rec
            .transitions("flaky")
            .iter()
            .filter(|s| *s == "crashed")
            .count()
            == 3)
        .await
    );
    assert_eq!(info.last_exit.unwrap().code, Some(3));
    assert_eq!(sup.info("flaky").unwrap().state, ProcessState::Crashed);
}

#[tokio::test]
async fn idle_policies_stop_and_freeze() {
    let (_dir, sup, _rec) = setup();
    // Long enough for two programs to start on a busy computer.
    let after = Duration::from_secs(2);
    let mut stop_spec = sh("idle-stop", "sleep 300");
    stop_spec.idle = IdlePolicy::Stop { after };
    let mut freeze_spec = sh("idle-freeze", "sleep 300");
    freeze_spec.idle = IdlePolicy::Freeze { after };
    sup.start(stop_spec).await.unwrap();
    sup.start(freeze_spec).await.unwrap();

    sup.tick_idle().await;
    assert_eq!(
        sup.info("idle-stop").unwrap().state,
        ProcessState::Running,
        "not idle long enough yet"
    );
    tokio::time::sleep(Duration::from_millis(2100)).await;
    sup.tick_idle().await;
    assert_eq!(sup.info("idle-stop").unwrap().state, ProcessState::Stopped);
    assert_eq!(sup.info("idle-freeze").unwrap().state, ProcessState::Frozen);

    assert_eq!(
        sup.touch("idle-freeze").unwrap().state,
        ProcessState::Running
    );
    sup.stop("idle-freeze").await.unwrap();
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn memory_cap_is_applied_on_linux() {
    let (_dir, sup, _rec) = setup();
    let mut spec = sh("capped", "sleep 300");
    spec.limits = core_supervisor::Limits {
        memory_bytes: Some(512 * 1024 * 1024),
    };
    let pid = sup.start(spec).await.unwrap().pid.unwrap();
    let limits = std::fs::read_to_string(format!("/proc/{pid}/limits")).unwrap();
    let line = limits
        .lines()
        .find(|l| l.starts_with("Max address space"))
        .unwrap();
    assert!(line.contains("536870912"), "{line}");
    sup.stop("capped").await.unwrap();
}

#[tokio::test]
async fn rejects_bad_specs_and_duplicates() {
    let (_dir, sup, _rec) = setup();
    assert!(
        sup.start(ProcessSpec::new("../x", "test", "sh"))
            .await
            .is_err()
    );
    sup.start(sh("dup", "sleep 300")).await.unwrap();
    assert!(sup.start(sh("dup", "sleep 300")).await.is_err());
    assert!(
        sup.start(ProcessSpec::new("missing", "test", "/definitely/not/here"))
            .await
            .is_err()
    );
    assert_eq!(sup.info("missing").unwrap().state, ProcessState::Crashed);
    sup.stop_all().await;
    assert_eq!(sup.info("dup").unwrap().state, ProcessState::Stopped);
    // What starts behind the stop would outlive it.
    let late = sup.start(sh("late", "sleep 30")).await;
    assert!(matches!(late, Err(SupervisorError::Closing(_))), "{late:?}");
}

/// Phase 0 exit criterion: no orphans after a forced daemon crash.
#[tokio::test]
async fn orphans_of_a_crashed_daemon_are_reaped_on_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let pid_dir = dir.path().join("run/procs");
    let log_dir = dir.path().join("logs/procs");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_supervisor-crash-probe"))
        .arg(&pid_dir)
        .arg(&log_dir)
        .output()
        .unwrap();
    assert!(!out.status.success(), "probe must die abnormally");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let pgid: u32 = stdout
        .trim()
        .strip_prefix("PGID ")
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        process_group_alive(pgid),
        "tree survives the crash: it is orphaned"
    );

    let rec = Arc::new(Recorder::default());
    let sup =
        Supervisor::new(SupervisorConfig::new(pid_dir.clone(), log_dir), rec.clone()).unwrap();
    let report = sup.reap_orphans();
    assert_eq!(report.killed, ["probe-tree"]);
    assert!(
        eventually(|| !process_group_alive(pgid)).await,
        "orphaned tree must be gone"
    );
    assert_eq!(
        std::fs::read_dir(&pid_dir).unwrap().count(),
        0,
        "pid files cleaned"
    );
    assert!(
        rec.0
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.event_type == "process.orphan_reaped")
    );
    assert!(sup.reap_orphans().killed.is_empty());
}

#[tokio::test]
async fn attached_process_talks_over_stdio_and_logs_stderr() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (_d, sup, _rec) = setup();
    let spec = sh(
        "echo.attached",
        "echo started >&2; while read line; do echo \"got $line\"; done",
    );
    let (info, pipes) = sup.start_attached(spec).await.unwrap();
    assert_eq!(info.state, ProcessState::Running);
    let mut stdin = pipes.stdin;
    let mut out = BufReader::new(pipes.stdout).lines();
    stdin.write_all(b"hello\n").await.unwrap();
    stdin.flush().await.unwrap();
    let line = tokio::time::timeout(Duration::from_secs(5), out.next_line())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(line.as_deref(), Some("got hello"));
    assert!(
        eventually(|| sup
            .logs("echo.attached", 10)
            .unwrap()
            .iter()
            .any(|l| l.text == "started"))
        .await
    );
    // stdout is the owner's, so it never reaches the log ring.
    assert!(
        !sup.logs("echo.attached", 10)
            .unwrap()
            .iter()
            .any(|l| l.text.starts_with("got"))
    );
    // Closing stdin ends the loop; the process exits cleanly.
    drop(stdin);
    let info = sup
        .wait_exit("echo.attached", Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(info.state, ProcessState::Stopped);

    let mut bad = sh("bad.attached", "true");
    bad.restart = RestartPolicy::OnFailure {
        max_restarts: 1,
        backoff: Duration::from_millis(10),
    };
    assert!(sup.start_attached(bad).await.is_err());
}

/// Services that start while other threads run short programs must not hold
/// the pipes of those: their readers would wait until the service ends.
#[tokio::test(flavor = "multi_thread")]
async fn a_service_holds_no_pipe_of_others() {
    let (_dir, sup, _) = setup();
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let readers: Vec<_> = (0..4)
        .map(|_| {
            let done = Arc::clone(&done);
            std::thread::spawn(move || {
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    std::process::Command::new("true").output().unwrap();
                }
            })
        })
        .collect();
    for i in 0..40 {
        sup.start(sh(&format!("svc.{i}"), "sleep 30"))
            .await
            .unwrap();
    }
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    let all_read = eventually(|| readers.iter().all(std::thread::JoinHandle::is_finished)).await;
    sup.stop_all().await;
    assert!(all_read, "a reader waits for a service");
}

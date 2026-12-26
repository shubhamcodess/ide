//! Runs `kubectl`: which one, for whom, and a few at a time.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use plugin_sdk::{ModuleContext, ServiceSpec};
use tokio::io::AsyncReadExt;
use tokio::sync::Mutex;

use crate::{R, fail};

/// Setting: the `kubectl` to use, when the one on the search path is not the right one.
const TOOL: &str = "kube.kubectl";
/// So many questions run at the same time.
const AT_ONCE: usize = 4;
const MAX_ANSWER: u64 = 96 * 1024 * 1024;
/// No answer of a cluster needs more than this; a runaway is ended.
pub(crate) const MEMORY: u64 = 1024 * 1024 * 1024;

/// Finds an executable on `PATH`.
fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let ends: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd"]
    } else {
        &[""]
    };
    std::env::split_paths(&path)
        .flat_map(|d| ends.iter().map(move |e| d.join(format!("{name}{e}"))))
        .find(|p| p.is_file())
}

pub(crate) fn kubectl(ctx: &ModuleContext) -> R<PathBuf> {
    if let Some(own) = ctx
        .setting(TOOL)
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|s| !s.trim().is_empty())
    {
        let p = PathBuf::from(own.trim());
        return if p.is_file() {
            Ok(p)
        } else {
            Err(fail(format!(
                "kubectl is not at {} (`{TOOL}`)",
                p.display()
            )))
        };
    }
    which("kubectl").ok_or_else(|| fail("kubectl is not installed on this computer"))
}

/// Whom `kubectl` speaks to: the file, the context in it and a namespace.
#[derive(Debug, Clone, Default)]
pub(crate) struct Target {
    /// One file, or several in the way `KUBECONFIG` names them; the usual place when empty.
    pub files: String,
    pub context: String,
    /// One namespace; `*` for all; the one of the context when empty.
    pub namespace: String,
}

impl Target {
    pub(crate) fn env(&self) -> BTreeMap<String, String> {
        let mut env = BTreeMap::new();
        if !self.files.is_empty() {
            env.insert("KUBECONFIG".to_owned(), self.files.clone());
        }
        env
    }

    pub(crate) fn args(&self, own: &[&str]) -> Vec<String> {
        let mut out: Vec<String> = own.iter().map(|s| (*s).to_owned()).collect();
        if !self.context.is_empty() {
            out.push(format!("--context={}", self.context));
        }
        match self.namespace.as_str() {
            "" => {}
            "*" => out.push("--all-namespaces".to_owned()),
            n => out.push(format!("--namespace={n}")),
        }
        out
    }
}

#[derive(Debug, Default)]
pub(crate) struct Said {
    pub out: Vec<u8>,
    pub err: Vec<String>,
    pub ok: bool,
}

impl Said {
    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.out).into_owned()
    }
    /// What went wrong, in `kubectl`'s own words.
    pub(crate) fn why(&self) -> String {
        why(&self.err)
    }
}

/// The lines that say why; warnings and hints around them are left out.
pub(crate) fn why(err: &[String]) -> String {
    let own: Vec<&str> = err
        .iter()
        .map(|l| l.trim())
        // klog: `E1226 12:00:00.000000  123 memcache.go:265] "Unhandled Error" err="…"`
        .filter(|l| {
            !l.is_empty()
                && !(l.starts_with(['E', 'W', 'I']) && l.contains(".go:"))
                && !l.starts_with("Warning:")
        })
        .collect();
    let last: Vec<&str> = own.iter().rev().take(6).rev().copied().collect();
    if last.is_empty() {
        err.last().map_or_else(
            || "kubectl ended without saying why".to_owned(),
            |l| l.trim().to_owned(),
        )
    } else {
        last.join("\n")
    }
}

/// Places for questions: each is one name under the supervisor, used again and again.
#[derive(Debug)]
pub(crate) struct Asks {
    slots: Vec<Arc<Mutex<()>>>,
    next: std::sync::atomic::AtomicUsize,
}

impl Default for Asks {
    fn default() -> Self {
        Self {
            slots: (0..AT_ONCE).map(|_| Arc::default()).collect(),
            next: std::sync::atomic::AtomicUsize::new(0),
        }
    }
}

impl Asks {
    /// A free place, or the next one in turn when all are taken.
    async fn place(&self) -> (usize, tokio::sync::OwnedMutexGuard<()>) {
        for (i, s) in self.slots.iter().enumerate() {
            if let Ok(g) = Arc::clone(s).try_lock_owned() {
                return (i, g);
            }
        }
        let i = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % AT_ONCE;
        let s = self.slots.get(i).cloned().unwrap_or_default();
        (i, s.lock_owned().await)
    }

    /// Runs a program to its end. It goes on when the caller goes away, so
    /// that its place is always given back clean.
    pub(crate) async fn run(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        program: PathBuf,
        args: Vec<String>,
        env: BTreeMap<String, String>,
        wait: Duration,
    ) -> R<Said> {
        let (me, ctx) = (Arc::clone(self), ctx.clone());
        tokio::spawn(async move {
            let (i, _held) = me.place().await;
            run_as(&ctx, &format!("ask-{i}"), program, args, env, wait).await
        })
        .await
        .map_err(|e| fail(format!("kubectl could not be asked: {e}")))?
    }

    /// Asks `kubectl` for `t`; an answer that failed is an error.
    pub(crate) async fn ask(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        t: &Target,
        own: &[&str],
    ) -> R<String> {
        let said = self.try_ask(ctx, t, own).await?;
        if said.ok {
            Ok(said.text())
        } else {
            Err(fail(said.why()))
        }
    }

    pub(crate) async fn try_ask(
        self: &Arc<Self>,
        ctx: &ModuleContext,
        t: &Target,
        own: &[&str],
    ) -> R<Said> {
        let mut args = t.args(own);
        args.push("--request-timeout=20s".to_owned());
        self.run(ctx, kubectl(ctx)?, args, t.env(), Duration::from_secs(60))
            .await
    }
}

async fn run_as(
    ctx: &ModuleContext,
    name: &str,
    program: PathBuf,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    wait: Duration,
) -> R<Said> {
    let io = ctx
        .spawn_service(ServiceSpec {
            name: name.to_owned(),
            program,
            args,
            cwd: None,
            env,
            memory_bytes: Some(MEMORY),
            log_lines: 400,
        })
        .await?;
    drop(io.stdin);
    let mut out = Vec::new();
    let mut from = io.stdout.take(MAX_ANSWER);
    let read = tokio::time::timeout(wait, from.read_to_end(&mut out)).await;
    let late = read.is_err();
    let full = u64::try_from(out.len()).unwrap_or(u64::MAX) >= MAX_ANSWER;
    ctx.stop_service(name, if late || full { 0 } else { 5_000 })
        .await?;
    if late {
        return Err(fail(format!(
            "no answer within {} seconds\n{}",
            wait.as_secs(),
            ctx.service_logs(name, 6).join("\n")
        )));
    }
    if full {
        return Err(fail(
            "the answer is too large; choose one namespace instead of all",
        ));
    }
    Ok(Said {
        out,
        err: ctx.service_logs(name, 400),
        ok: ctx.service_exit(name).is_some_and(|e| e.code == Some(0)),
    })
}

/// A command the person wrote, as their own shell would run it.
pub(crate) fn shell(command: &str) -> (PathBuf, Vec<String>) {
    if cfg!(windows) {
        let sh = std::env::var_os("ComSpec").map_or_else(|| PathBuf::from("cmd.exe"), Into::into);
        (sh, vec!["/D".into(), "/C".into(), command.to_owned()])
    } else {
        let sh = std::env::var_os("SHELL").map_or_else(|| PathBuf::from("/bin/sh"), Into::into);
        (sh, vec!["-lc".into(), command.to_owned()])
    }
}

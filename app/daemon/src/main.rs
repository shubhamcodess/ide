//! The local daemon. Starts the kernel, writes the API endpoint to
//! `<data>/run/api.json` and runs until Ctrl-C or SIGTERM.
//!
//! ```text
//! daemon [--home <dir>] [--port <n>] [--no-api] [--memory-secrets]
//! daemon credential <key> <settings dir> get     (git asks, in a lent terminal)
//! daemon [--home <dir>] mcp [--session <id>]     (an agent, for the tools of the IDE)
//! daemon [--home <dir>] hook --session <id>      (an agent, before it does something)
//! ```
//! Log level comes from the `<PREFIX>_LOG` environment variable
//! (for example `IDE_LOG=debug`), the prefix being the product's.

mod bridge;

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use core_secrets::{KeychainStore, MemoryStore, SecretStore};
use core_settings::{Paths, Settings};
use host_github::borrow::Borrowing;

#[derive(Debug, Default)]
struct Args {
    home: Option<PathBuf>,
    port: Option<u16>,
    no_api: bool,
    /// Secrets are kept in memory only: for tests, which must not touch the keychain.
    memory_secrets: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--home" => args.home = Some(it.next().ok_or("--home needs a directory")?.into()),
            "--port" => {
                let v = it.next().ok_or("--port needs a number")?;
                args.port = Some(v.parse().map_err(|_| format!("invalid port `{v}`"))?);
            }
            "--no-api" => args.no_api = true,
            "--memory-secrets" => args.memory_secrets = true,
            "-h" | "--help" => {
                return Err("usage: daemon [--home <dir>] [--port <n>] [--no-api]".into());
            }
            "-V" | "--version" => {
                return Err(format!(
                    "{} daemon {}",
                    core_product::DISPLAY_NAME,
                    core_product::VERSION
                ));
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    Ok(args)
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_env(core_product::env_var("LOG"))
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
}

async fn wait_for_shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

/// Answers git's question for a key (`credential <key> <settings dir> get`): asked by git
/// itself in a terminal that keys are lent to, and only while the person has
/// that switched on.
fn credential() -> Option<Result<(), String>> {
    let mut it = std::env::args().skip(1);
    if it.next().as_deref() != Some("credential") {
        return None;
    }
    let mut word = || it.next().unwrap_or_default();
    let (key, dir, what) = (word(), word(), word());
    // `store` and `erase`: the key is not git's to change.
    if what != "get" {
        return Some(Ok(()));
    }
    let answer = || {
        let settings = Settings::load(&dir, serde_json::json!({})).map_err(|e| e.to_string())?;
        if settings.get("terminal.lend_keys") != Some(serde_json::json!(true)) {
            return Err("lending keys to git is switched off".to_owned());
        }
        // A sign-in of the GitHub CLI says where it is, the others are ids.
        let at = if key.starts_with("gh/") {
            key.clone()
        } else {
            format!("catalog/{key}")
        };
        let token = Borrowing::new(Arc::new(KeychainStore::default()))
            .get(&at)
            .map_err(|e| e.to_string())?
            .ok_or("no such key")?;
        writeln!(
            std::io::stdout(),
            "username=x-access-token\npassword={}",
            token.expose()
        )
        .map_err(|e| e.to_string())
    };
    Some(answer())
}

async fn run(args: Args) -> Result<(), String> {
    let paths = match args.home {
        Some(home) => Paths::under(home),
        None => Paths::resolve().map_err(|e| e.to_string())?,
    };
    let mut config = KernelConfig::new(paths);
    config.api_enabled = !args.no_api;
    config.api_port = args.port;
    if args.memory_secrets {
        config.secrets = Arc::new(MemoryStore::default());
    }
    config.secrets = Arc::new(Borrowing::new(config.secrets));
    let (module, projectors) = mod_workspaces::WorkspacesModule::bundle();
    config.modules.push(module);
    config.projectors.extend(projectors);
    config.modules.push(mod_index::IndexModule::bundle());
    let (editor, editor_projectors) = mod_editor::EditorModule::bundle();
    config.modules.push(editor);
    config.projectors.extend(editor_projectors);
    config.modules.push(mod_terminal::TerminalModule::bundle());
    config
        .modules
        .push(mod_toolchains::ToolchainsModule::bundle());
    config.modules.push(mod_build::BuildSystemModule::bundle());
    config.modules.push(mod_lsp::LspModule::bundle());
    config.modules.push(mod_tests::TestsModule::bundle());
    config.modules.push(mod_shapes::ShapesModule::bundle());
    config.modules.push(mod_moves::MovesModule::bundle());
    config.modules.push(mod_spring::SpringModule::bundle());
    let (access, access_projectors) = mod_access::AccessModule::bundle();
    config.modules.push(access);
    config.projectors.extend(access_projectors);
    let (pulls, pulls_projectors) = mod_pulls::PullsModule::bundle();
    config.modules.push(pulls);
    config.projectors.extend(pulls_projectors);
    let (git, git_projectors) = mod_git::GitModule::bundle();
    config.modules.push(git);
    config.projectors.extend(git_projectors);
    let (history, history_projectors) = mod_history::HistoryModule::bundle();
    config.modules.push(history);
    config.projectors.extend(history_projectors);
    config
        .modules
        .push(mod_localhistory::LocalHistoryModule::bundle());
    let (run, run_projectors) = mod_run::RunModule::bundle();
    config.modules.push(run);
    config.projectors.extend(run_projectors);
    let (requests, requests_projectors) = mod_requests::RequestsModule::bundle();
    config.modules.push(requests);
    config.projectors.extend(requests_projectors);
    config.modules.push(mod_ai::AiModule::bundle());
    let (kafka, kafka_projectors) = mod_kafka::KafkaModule::bundle();
    config.modules.push(kafka);
    config.projectors.extend(kafka_projectors);
    let (db, db_projectors) = mod_db::DbModule::bundle();
    config.modules.push(db);
    config.projectors.extend(db_projectors);
    let (containers, containers_projectors) = mod_containers::ContainersModule::bundle();
    config.modules.push(containers);
    config.projectors.extend(containers_projectors);
    let (kube, kube_projectors) = mod_kube::KubeModule::bundle();
    config.modules.push(kube);
    config.projectors.extend(kube_projectors);
    let (mcp, mcp_projectors) = mod_mcp::McpModule::bundle();
    config.modules.push(mcp);
    config.projectors.extend(mcp_projectors);
    config.modules.push(mod_voice::VoiceModule::bundle());
    config.modules.push(mod_memory::MemoryModule::bundle());
    let kernel = Kernel::start(config).await.map_err(|e| e.to_string())?;
    if let Some(ep) = kernel.endpoint() {
        tracing::info!(url = %ep.url, file = %kernel.endpoint_path().display(), "API listening");
    }
    tokio::select! {
        () = wait_for_shutdown() => {}
        () = kernel.stop_asked() => {}
    }
    kernel.shutdown().await.map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    match credential() {
        Some(Ok(())) => return ExitCode::SUCCESS,
        Some(Err(e)) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
        None => {}
    }
    if let Some(code) = mod_voice::helper::asked() {
        return code;
    }
    if let Some(code) = bridge::asked() {
        return code;
    }
    let args = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };
    init_tracing();
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("cannot start runtime: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %e, "daemon failed");
            ExitCode::FAILURE
        }
    }
}

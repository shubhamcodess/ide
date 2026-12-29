//! Built-in module that runs language servers (northstar §10.3).
//!
//! * **Java** with Eclipse JDT LS. JDT LS gets an Eclipse project generated
//!   in our cache from the build model and the cached classpath
//!   (`build.classpath`), so it never runs Maven or Gradle itself and never
//!   writes into the repository (ADR-0016).
//! * **Kotlin** with JetBrains kotlin-lsp when it is installed; it imports
//!   the build itself.
//!
//! One server per (worktree, language), started when a file is opened,
//! stopped gracefully after an idle time, restarted warm (its index lives in
//! the cache), with a cap on how many run at once (least recently used is
//! stopped first). Servers run under the process supervisor as stdio
//! services (plugin API 1.3).

pub mod compile;
pub mod dap;
pub mod edit;
pub mod format;
pub mod install;
pub mod java;
pub mod kotlin;
pub mod lombok;
mod module;
pub mod nav;
pub mod servers;
mod style;
pub mod watch;

pub use module::{COMMANDS, LspModule, bare_project, default_heap_mb, find_root, trusted};
pub use servers::{Language, Probe};

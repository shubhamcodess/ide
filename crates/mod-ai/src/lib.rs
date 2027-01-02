//! The built-in AI module (northstar §15).
//!
//! - **Providers** come in two kinds ([`providers`]): completion providers
//!   (inline ghost text) and agent providers (chat, tool use). Org policy
//!   `ai.providers.allowed` limits which ones run.
//! - **Copilot completions** go through GitHub's official Copilot language
//!   server, run as a supervised service ([`copilot`]).
//! - **Agents** speak the Agent Client Protocol ([`acp`]); GitHub Copilot
//!   chat is the official Copilot CLI in its ACP mode, and users can add any
//!   other ACP agent they have signed in to.
//! - **Accounts** of agents ([`kinds`]) are found, got and signed in with the
//!   vendor's own programs (ADR-0093). **Sessions** ([`session`]) are kept in
//!   files, told live, and know what every file was before (ADR-0094).
//! - **Tools of the IDE** are lent to agents over MCP (`tools`, `serve`,
//!   `does`, ADR-0101), and **hooks** act on what agents do (`hooks`,
//!   ADR-0102).
//! - **Instruction files** are layered org → workspace → repository →
//!   session, with org sections that cannot be overridden
//!   ([`instructions`]).
//! - **Commit drafts** fill the git module's commit rules
//!   ([`commit`]); the git agent ([`git_agent`]) proposes a plan, waits for
//!   confirmation and runs it step by step through the git module, every
//!   step in the ledger as `agent:git`.
//!
//! The module never blocks the editor: completions are separate,
//! cancellable requests to a separate process, and a newer request for the
//! same document replaces the older one.

pub mod acp;
mod checks;
pub mod commit;
pub mod copilot;
mod does;
mod files;
mod fills;
pub mod git_agent;
pub mod git_goals;
mod git_tools;
mod guards;
mod handover;
mod hook_book;
mod hook_bring;
mod hooks;
pub mod instructions;
pub mod kinds;
mod kube_tools;
mod line;
mod logs;
mod memory;
mod module;
mod naming;
// Used by an account with the next step (ADR-0148).
#[allow(dead_code)]
mod own;
#[allow(dead_code)]
mod own_use;
#[allow(dead_code)]
mod own_words;
mod panels;
mod past;
mod peer;
mod plugin_found;
mod plugin_lists;
mod plugin_make;
mod plugins;
mod project_tools;
pub mod providers;
mod quick;
pub mod reach;
mod ready;
mod recall;
#[allow(dead_code)]
mod relay;
mod rest;
mod rules;
mod serve;
pub mod session;
mod shell_words;
mod skills;
mod suggest;
mod swarm;
mod terms;
mod tools;
pub mod usage;

pub use module::{AiModule, COMMANDS};

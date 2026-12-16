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
pub mod commit;
pub mod copilot;
pub mod git_agent;
pub mod instructions;
mod module;
mod peer;
pub mod providers;

pub use module::{AiModule, COMMANDS};

# ADR-0027: AI providers: Copilot completions through its language server, agents through ACP

- Status: Accepted
- Date: 2026-12-16
- Principles: lean by default (AI processes only when used); org policy first; every agent action in the ledger

## Context
§15 asks for two provider interfaces (completions and agents), GitHub
Copilot first through its official language server, more agents later
through the Agent Client Protocol (ACP), layered instruction files with
locked org rules, and an org allow-list of providers. Phase 6's exit
criteria include completions with no measurable editor latency regression
and a locked org rule that a repository file cannot override.

## Decision
- **One module, `dev.core.ai`**, with commands under `ai.*`. Providers are
  data, not code: a completion provider (`copilot`, run as
  `copilot-language-server --stdio`) and agent providers (built-in
  `copilot`, run as `copilot --acp --stdio`, plus any `ai.agents.<id> =
  {command, env}` from settings). `ai.providers.allowed` in org policy
  limits which ids may start; others answer `PermissionDenied` naming the
  policy. Commands are overridable (`ai.copilot.command`,
  `ai.copilot.env`) for corporate installs and for tests.
- **Copilot completions** use the documented language-server protocol:
  `initialize` with editor and plugin info, proxy and GitHub Enterprise
  settings by `workspace/didChangeConfiguration`, device-flow sign-in
  (`signIn`, then the returned command; the verification page the server
  asks to open is kept for the UI), `textDocument/inlineCompletion`, and
  the `didShowCompletion`, `didPartiallyAcceptCompletion` and accept
  command telemetry Copilot expects. Documents are opened once and then
  sent as full-text changes only when their hash changes.
- **Latest wins.** A new completion for a file supersedes the one in
  flight: the old request is dropped, which sends `$/cancelRequest`, and
  answers `superseded: true`. Completions never touch the editor's own
  path; the latency test types into a 3,000-line file, 200 keys at a time,
  with a slow server and overlapping requests, and compares `doc.edit` p95
  with and without them (about 20 ms either way in a debug build; of ~200
  requests all but the last were cancelled).
- **Chat goes through ACP, Copilot's included.** The northstar said chat
  through the Copilot language server; that server's chat is not part of
  its documented protocol, while the Copilot CLI speaks ACP officially. So
  every agent, Copilot first, is an ACP agent, and there is one chat path.
  The ACP client (protocol version 1, newline-delimited JSON-RPC) supports
  `session/new`, `session/prompt`, `session/update`, `session/cancel`,
  `authenticate`, `session/request_permission`, `fs/read_text_file` and
  `fs/write_text_file`; no terminal capability yet.
- **Agents are confined.** File reads and writes must be absolute paths
  inside the chat's worktree (no `..`, no links out); writes are atomic and
  recorded as `ai.agent.wrote`. Permission questions wait for the user
  (`ai.chat.questions`, `ai.chat.answer`); read-only chats, such as commit
  drafts, refuse them on their own. Finished and failed tool calls are
  recorded as `ai.agent.tool`, turns as `ai.chat.turn`, all with `actor:
  agent:<id>` and the chat id as `corr` (ADR-0026).
- **Instruction layers** (§15.4): org files `<settings>/instructions/org/*.md`
  (sorted), the workspace's `.ide/instructions.md` (or the nearest one
  above the repository), the repository's `AGENTS.md` (or
  `.ide/agent.md`), then the session text. Sections are split at `##`
  headings and matched by heading, case-insensitively; a later layer
  replaces a section in place. An org heading marked `{locked}` cannot be
  replaced or removed; attempts are listed in `refused`. The marker only
  counts at org level. `ai.instructions` shows the merged text, its
  sources and what was refused; chats send it once, before the first
  prompt.
- **Processes.** Copilot and each agent are stdio services under the
  supervisor (`svc.dev.core.ai.copilot`, `svc.dev.core.ai.agent-<id>`) with
  a memory cap (`ai.memory_mb`, 1.5 GB) and a log ring. They start on first
  use and stop after `ai.idle_minutes` (15; 5 in economy mode) with nothing
  in flight. The governor (ADR-0024) already counts them: it measures the
  daemon's process tree minus the runs, and these are children of the
  daemon. `ai.copilot.stop` and `ai.agent.stop` free them at once.

## Consequences
- Copilot needs the user's own subscription and the official binaries; the
  tests use a stand-in that speaks both documented protocols, so the real
  sign-in and network behaviour are unverified until a real account runs it.
- Chat updates are polled (`ai.chat.updates` with a cursor); live push to
  the UI comes with the UI stage.
- Agents have no IDE tools yet (search, ledger, run, Kafka of §15.3); they
  come through an MCP server the IDE exposes, deferred.

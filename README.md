# IDE (working name)

A lean, local-first IDE for backend developers working across many
repositories and microservices. The product name is not chosen yet; it
lives in one place (`crates/core-product`, see ADR-0002).

Design: [`docs/northstar.md`](docs/northstar.md). Decisions: [`docs/adr`](docs/adr).

## Status

Phase 0 (kernel) and Phase 1 (workspaces and repositories) backend. No UI yet.

| Crate | Role |
|---|---|
| `core-product` | product identity constants (the only place the name lives) |
| `core-ledger` | append-only, checksummed event ledger with segments and snapshots |
| `core-state` | SQLite derived state, projectors, rebuild from the ledger |
| `core-events` | in-process event bus |
| `core-supervisor` | process supervisor: groups/jobs, limits, logs, idle policies, orphan cleanup |
| `core-settings` | data layout, layered settings (defaults, org policy, user) |
| `core-secrets` | OS keychain secrets |
| `plugin-sdk` | module contract (manifest, permissions, `Module` trait) |
| `core-plugin-host` | in-process module host with lazy activation and panic isolation |
| `core-api` | local JSON-RPC 2.0 over WebSocket with session token |
| `core-git` | typed wrapper over the git CLI: partial bare clones, worktrees, status |
| `catalog-github` | GitHub / GitHub Enterprise repository catalog with ETag refresh |
| `mod-workspaces` | built-in module: workspaces, catalog, worktrees, service groups, ghost refs |
| `core-kernel` | boots and wires the services, single writer, API methods |
| `app/daemon` | the daemon binary |

## Build and test

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## Run

```sh
cargo run -p daemon -- --home /tmp/ide-dev
```

The daemon writes its WebSocket URL and session token to
`<home>/run/api.json` (owner-only). Without `--home` it uses the OS data
directory, or `IDE_HOME` if set. Log level: `IDE_LOG=debug`.

Example call (after `session.authenticate` with the token):

```json
{"jsonrpc":"2.0","id":1,"method":"ledger.record","params":{"module":"notes","type":"notes.added","data":{"text":"hi"}}}
```

Methods: `kernel.info`, `ledger.record|query|verify`, `settings.get|set`,
`process.start|stop|list|logs|touch`, `plugin.list|invoke|fire`,
`events.subscribe`.

Workspace and repository commands go through `plugin.invoke`, for example
`{"command":"repo.open","params":{"ws":"payments","repo":"acme/router"}}`:
`workspace.create|list|switch|settings.get|settings.set`,
`catalog.source.add|sync|list|pin|unpin|tag|untag`,
`repo.open|dashboard|estate`, `group.save|list|delete|open`,
`worktree.remove`, `ghost.list|check|restore`.

Requires git 2.31 or newer.

## Platform notes

Linux is tested. macOS and Windows code paths compile in CI, but
Windows Job Object behaviour (tree kill, memory limit) has not been
verified on a real machine yet (ADR-0005).

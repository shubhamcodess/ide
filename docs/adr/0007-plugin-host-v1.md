# ADR-0007: Plugin host v1 (in-process, trusted modules)

- Status: Accepted
- Date: 2026-12-12
- Principles: 4 (modular), 2 (lean), 6 (enterprise-shaped)

## Context
Phase 0 needs the module contract so later features are built as modules
from day one. Sandboxed third-party plugins (WASM) are a later phase.

## Decision
- `plugin-sdk` defines the contract: a TOML manifest (id, version, API
  version, activation triggers, permissions, contributed commands and
  ledger event types) and an async `Module` trait.
- `API_VERSION` is semver; a module declaring an incompatible major is
  refused at registration.
- Modules are registered at start but activated lazily on first command or
  matching trigger (principle 2).
- Every call runs in its own task; a panic disables that module and records
  `plugin.disabled`, the kernel keeps running.
- Host services (secrets, settings, emitting events) are permission-checked
  against the manifest.

## Consequences
v1 modules are trusted Rust code linked into the daemon. A misbehaving
module can still block a thread or use memory; isolation for third-party
code comes with the WASM host (follow-up ADR). Because panics are caught
per task, the release profile must not use `panic = "abort"`.

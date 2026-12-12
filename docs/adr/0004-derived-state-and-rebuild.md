# ADR-0004: Derived state, projectors and rebuild

- Status: Accepted
- Date: 2026-12-12
- Principles: 3 (rebuildable), 4 (modular), 1 (never lose work)

## Context
`state.db` is a cache of the ledger. Deleting it, or the cache directory,
must cost nothing but time.

## Decision
- SQLite (bundled, WAL) holds derived state. Each module contributes a
  `Projector` with a namespace, a version, migrations and an `apply`
  function. Tables must be named `<namespace>_*`; this is checked after
  migrations, so one module cannot write another's tables.
- `_state_meta` stores the cursor (last applied seq) and each projector's
  version. On open: if the db is healthy, versions match and the cursor is
  not ahead of the ledger, catch up incrementally. Otherwise restore the
  newest valid snapshot whose recorded projector versions match, then
  replay the tail. If none fits, replay everything.
- Events are applied in order inside one transaction per batch together with
  the cursor update, so state and cursor never disagree.
- The kernel owns a single writer task: append to ledger, apply to state,
  then publish on the event bus. Subscribers never see an event that is not
  durable.

## Consequences
Changing a projection means bumping its version, which triggers a rebuild
on next start. Projections must be deterministic functions of the event
stream (no clocks, no I/O). Verified by the kernel end-to-end test that
deletes `state.db`, the cache and all snapshots and compares state.

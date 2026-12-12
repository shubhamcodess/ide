# ADR-0003: Ledger storage format

- Status: Accepted
- Date: 2026-12-12
- Principles: 1 (never lose work), 3 (local-first, rebuildable), 7 (fast)

## Context
The ledger is the single source of truth (northstar §5.3, §9). It must be
append-only, verifiable, readable by humans in an emergency, survive power
loss mid-write and replay quickly.

## Decision
- Segments: `ledger/NNNNNN.jsonl`, one JSON object per line, rotated at
  8 MiB (configurable).
- Record: `{"v":1,"seq","ts","ws","actor","module","type","data","corr","sum"}`.
  `seq` is gap-free and starts at 1; `ts` is RFC 3339 UTC with milliseconds.
- `sum` is `crc32c:` plus 8 hex digits over the exact bytes of the line
  without the `sum` field; it is always the last field so it can be checked
  without re-serialising.
- Event types are namespaced: `type` starts with `module.`; payload ≤ 64 KiB.
  Large blobs go to content-addressed files referenced from `data`.
- Durability: `fsync` on every append by default (writes are batched by the
  kernel's single writer, so one fsync covers a batch); `OsBuffered` mode for
  tests and economy profiles.
- Recovery: on open, a torn or corrupt **last** line of the **last**
  segment is truncated (it was never acknowledged). Corruption anywhere else
  is an error that stops start-up, never silently skipped.
- Snapshots: `ledger/snapshots/<seq:020>/` with a payload (a SQLite copy of
  derived state made with `VACUUM INTO`) and a `manifest.json` carrying the
  payload's size and CRC32C. The newest two are kept; damaged ones are
  skipped.

## Consequences
JSONL costs space versus a binary format but stays greppable and
diffable. CRC32C detects corruption, not tampering; signing is a later
enterprise feature. A format change bumps `v` and needs a new ADR plus a
reader for the old version.

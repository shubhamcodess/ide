# ADR-0002: Product identity lives in one swappable crate (rule N1)

- Status: Accepted
- Date: 2026-12-12
- Principles: 4 (modular), 8 (built deliberately)

## Context
The product name is not chosen yet and will change at least once. If it
leaks into crate names, module paths, config keys, environment variables,
data directories or keychain entries, renaming becomes a migration.

## Decision
- Crates and modules use generic, role-based names (`core-ledger`,
  `core-supervisor`, `plugin-sdk`, binary `daemon`).
- Every user-visible or OS-visible identity string comes from
  `crates/core-product`: `DISPLAY_NAME`, `ID` (data directory name),
  `BUNDLE_ID`, `ENV_PREFIX` (so `IDE_HOME`, `IDE_LOG`, `IDE_POLICY_FILE`
  today) and `keychain_service()`.
- Nothing else hard-codes these strings. Tests use `core_product::*`.

## Consequences
A rename is a one-file change plus a data-directory migration step for
existing installs (move the old `ID` directory, re-key keychain entries),
which must be written when the name is chosen. Repository rename is
independent of code.

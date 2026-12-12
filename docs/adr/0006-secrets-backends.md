# ADR-0006: Secrets backends

- Status: Accepted
- Date: 2026-12-12
- Principles: 6 (enterprise-shaped), 3 (local-first)

## Context
Tokens for git hosts, registries and services must never land in the
ledger, settings files or logs.

## Decision
- `SecretStore` trait with `get/set/delete`; values are wrapped in a
  `Secret` type whose `Debug`/`Display` print `***`.
- Default backend: the OS keychain via the `keyring` crate (macOS Keychain,
  Windows Credential Manager, Linux kernel keyutils). Service name comes
  from `core_product::keychain_service()` (ADR-0002).
- `MemoryStore` for tests and for locked-down machines where no keychain is
  available.
- Modules reach secrets only through the plugin host, which checks the
  key against the module's declared `permissions.secrets` globs.

## Consequences
Linux keyutils storage does not survive a reboot. A Secret Service
(GNOME Keyring / KWallet) backend is a follow-up; it needs libdbus, which
was not available on the build machine. Keychain behaviour on Windows and
macOS has not been exercised yet (tests use `MemoryStore`).

# ADR-0017: Per-user tool downloads: checked, contained, switchable

- Status: Accepted
- Date: 2026-12-15
- Principles: no admin rights (D2); honest over clever; enterprise first

## Context
Phase 3 needs JDKs and language servers that a developer may not have.
Asking them to install tools by hand is friction; running vendor
installers needs admin rights and changes the whole machine. Downloading
code is also the most sensitive thing the backend does: a wrong or
tampered archive becomes a program we run.

## Decision
- One crate, `core-fetch`, does every tool download and unpack. Modules
  never open sockets or unpack archives themselves.
- **HTTPS only.** Plain HTTP is accepted for loopback addresses alone
  (tests, a local mirror). The OS trust store and `HTTPS_PROXY` are used,
  so corporate proxies and CAs work.
- **Every redirect hop is checked** against the module's declared network
  targets (`host:port`). A URL set in settings (a mirror) adds its own host:
  a setting is the user's choice, or their organization's when locked.
- **Nothing unverified is unpacked.** A download streams to `<name>.part`,
  is hashed while it arrives and is renamed only when the SHA-256 matches.
  Without a valid SHA-256 there is no request at all.
  - JDKs: the SHA-256 comes from the Adoptium API over HTTPS, the same
    source and channel as the download link.
  - JDT LS: a pinned release (1.40.0) whose SHA-256 is compiled in.
  - kotlin-lsp: no pinned release yet (no checksum we could verify);
    installs only from `lsp.kotlin.download {version, url, sha256}`.
- **Safe unpack.** `.tar.gz` and `.zip` only. Absolute paths, `..`, devices
  and links that leave the archive are refused (checked from the archive and
  again on disk after unpacking); zip links are refused. Size (4 GiB) and
  entry (200,000) caps. Unpacking goes to a staging directory next to the
  destination and is renamed into place in one step, so a tool is either
  fully there or not there. A single top-level directory is dropped.
- **Where tools go:** a new data directory, `<root>/toolchains/`
  (`jdk/temurin-<version>`, `lsp/jdtls-<version>`, `lsp/kotlin-<version>`).
  It is not a cache: deleting it removes installed tools. Detection looks
  there first among scanned places; the language-server module finds
  servers installed there.
- **Off switch:** `toolchains.downloads = false` stops every tool download.
  Org policy can lock it. The error says whether policy or the user's
  settings turned it off.
- **Ledger:** `jdk.installed`, `jdk.removed` and `lsp.installed` record
  what was installed from where, with its SHA-256.
- **Windows registry.** JDKs that MSI installers record only in the
  registry are found by reading (never writing) the vendor keys under
  `HKLM`/`HKCU\SOFTWARE` (and `WOW6432Node`): JavaSoft, Eclipse Adoptium,
  Eclipse Foundation, AdoptOpenJDK, Microsoft, Azul, BellSoft, Amazon
  Corretto, Semeru and SAP. The walk is tested on every OS with a fake
  registry; only a thin adapter (`winreg`) touches the real one.

## API
- `jdk.available` → feature versions, LTS list, recommended (newest LTS),
  this platform, whether downloads are allowed.
- `jdk.install {feature}` → the newest Temurin build of that feature for
  this OS and CPU; idempotent (`installed: false` when already there).
- `jdk.remove {home}` → only JDKs under `toolchains/jdk`.
- `lsp.install {language: java|kotlin}` → as above for servers.
- Settings: `toolchains.downloads`, `toolchains.jdk.api_url` (mirror),
  `lsp.java.download` and `lsp.kotlin.download` (`{version, url, sha256}`).

## Consequences
- Five new dependencies (`sha2`, `flate2`, `tar`, `zip`, `winreg` on
  Windows), each small and widely used; see `docs/dependencies.md`.
- Downloads block a worker thread, not the async runtime.
- Not covered yet: signature checks (Adoptium publishes GPG signatures; we
  rely on HTTPS + SHA-256), resumable downloads, progress events, and
  removing old server versions.

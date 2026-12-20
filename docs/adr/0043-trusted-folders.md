# ADR-0043: Trusted folders

- Status: Accepted
- Date: 2026-12-21
- Decision: D-137 (amends ADR-0040)

## Context

Since ADR-0040 opening a Java file runs the repository's Maven or Gradle
build to find its libraries. A build file can run any code, so opening a
freshly cloned repository could run a stranger's code without a question.

## Decision

The app runs a build by itself only in folders listed in the user setting
`trust.folders`; the check is in the daemon (`mod-lsp`), on real paths, so a
link or a similar name does not pass. Until then the language server starts
without libraries (`detail.untrusted`), names from them are *unresolved*, not
errors, and a bar under the top bar asks: trust the folder, or not now (asked
again next time). Trusting a folder covers everything under it.

## Consequences

- Every folder is asked about once, also those opened before this change.
- What a person starts on purpose (a test, a run, a terminal command) is not
  held back.
- The setting can be locked by organisation policy like any other.

# Working on this repository (for any coding agent)

This repository is a lean, local-first IDE for enterprise backend developers
who work across many repositories and microservices (Java, Kotlin, Kafka,
containers). The product name is not chosen yet. Read this file first, then
`docs/northstar.md`, which is the single reference for why, what, how and in
what order.

## Where things are

- `docs/northstar.md` — principles (§2), hard rules (§3), budgets (§4.3),
  architecture (§5), every module (§6–§17), the phased plan and build status
  (§20), the decision log (§21), and the client plan for the UI stage (§24).
- `docs/ui.md` — the UI design guide: look, tokens, components and the ban list of
  AI markers. Every UI change follows it and its review checklist.
- `docs/adr/` — one Architecture Decision Record per architectural choice,
  numbered, never edited once accepted (superseded instead).
- `docs/dependencies.md` — every third-party dependency with its reason and
  licence (and, for frontend packages, compressed size).
- `crates/` — the kernel (`core-*`), the plugin contract (`plugin-sdk`) and
  the modules (`mod-*`). `app/daemon` wires them into one binary.
- `crates/core-product` — the only place the product name, identifier, data
  directory and environment prefix may appear.

## Rules from the product owner (do not change without their word)

1. **No product name anywhere else.** Crates, modules, types, settings keys,
   environment variables, paths, labels and log targets use generic names
   (`dev.core.<area>` for module ids). Renaming the product must stay a
   one-file change (rule N1).
2. **Git identity.** Commit only as `shubhamcodess <prakashshubham36@gmail.com>`
   and nothing else. Set it per command, do not rely on global config:
   `git -c user.name=shubhamcodess -c user.email=prakashshubham36@gmail.com commit ...`
   Add no `Co-Authored-By` or other attribution trailers.
3. **Local checks only; no GitHub Actions for now.** Run the checks below on
   your own machine. End every commit message with `[skip ci]`. Do not
   edit, dispatch or re-run workflows. Say plainly in your report that macOS
   and Windows were not checked when you could not run them. Only the
   product owner lifts this rule.
4. **One phase at a time, then stop.** Build the phase (or the batch) you
   were given, report, and wait for the product owner's go-ahead before the
   next one.
5. **Usage guard.** If the product owner's weekly plan usage passes 60% (raised from 45% by the product owner on 2026-12-18; on 2026-12-19 the product owner said to keep building past it: report usage, do not stop for it),
   stop work, even mid-phase, and say where you stopped.
6. **UI only in the UI stage.** Screens are built only in phases U0–U8, and
   only after their mocks are agreed with the product owner.
   Since 2026-12-19 a mock is optional when the product owner says so
   (D-128); follow `docs/ui.md` and the parity list in northstar §24.8.
7. **No force-push.** Fix mistakes with new commits.

## Engineering rules (northstar §3, §18)

- No `unwrap()`, `expect()` or `panic!` in production code; errors are typed.
  Tests may opt out with
  `#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]`.
- A feature is done only with unit tests, tests through the kernel at the
  module boundary, and docs.
- Every architectural choice gets an ADR and a row in the decision log.
- Every new dependency gets a row in `docs/dependencies.md` (reason,
  licence; for frontend packages also compressed size).
- Respect the budgets (§4.3, §24.6) and the lean rules (§3.1): nothing starts
  until it is needed, every child process is supervised with a memory cap and
  an idle policy.
- Modules talk through the public plugin contract and events only; each owns
  its namespaced tables (`<namespace>_<table>`).
- Never put secrets in logs, notes, commits or test fixtures meant to be real.

## Local checks (run all before every push)

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast
cargo test --release -p core-index --test perf -- --nocapture   # search budget
```

Optional real-system tests run only when their variable is set:
`JDTLS_HOME` (a JDT LS install), `JAVA_DEBUG_JAR` (the java-debug plugin jar),
`KOTLIN_LSP_HOME` (an unpacked Kotlin server; the debug test also needs
`KOTLIN_JARS`, the jars of a Kotlin compiler as a class path, its library second),
`JACOCO_HOME` (a folder with JaCoCo's `agent.jar` and `cli.jar`), `KAFKA_TEST_HOME` (a Kafka distribution), `KOTLIN_HOME` (a Kotlin compiler), `CONTAINERS_TEST_HOST` (a container
engine socket; read-only calls only), `DATABASE_TEST_URL` and `DATABASE_TEST_USER` (a scratch PostgreSQL without a password,
as a JDBC address; the test makes and drops a table), `VOICE_TEST_HOME` (engines and models as `mod-voice` keeps them, and recordings in `said/`; also the helper's program, see `crates/mod-voice/tests/voice.rs`). Set `CARGO_INCREMENTAL=0` on small
disks and delete `target/release` after release runs.

When the UI exists (phase U0 onwards), also run in `app/ui`:
`npm run lint`, `npm run typecheck`, `npm test`, and the end-to-end tests
against browser mode (`npm run e2e`).

## Starting a phase

1. Read the phase in `docs/northstar.md` §20 (for UI phases, also §24) and
   the ADRs it names.
2. Confirm its entry check is true on `main`. If not, report what is missing
   instead of building around it.
3. Work on `main` unless told to use a branch; keep commits focused.
4. Build the scope, closing the listed backend gaps first.
5. Update the build status in §20 (cross off what is built, add what was
   not verified and what was deferred), add decisions to §21, write ADRs,
   and update `README.md` and `docs/dependencies.md`.
6. Run the local checks, commit with the identity above and `[skip ci]`,
   push.
7. Report: what was built, what was checked and how, what was not checked,
   what is left. Then stop and wait.

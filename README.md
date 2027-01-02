# IDE (working name)

A lean, local-first IDE for backend developers working across many
repositories and microservices. The product name is not chosen yet; it
lives in one place (`crates/core-product`, see ADR-0002).

Design: [`docs/northstar.md`](docs/northstar.md). Decisions: [`docs/adr`](docs/adr).
Agents and contributors: read [`AGENTS.md`](AGENTS.md) first.

## Status

Backend of Phase 0 (kernel), Phase 1 (workspaces and repositories), Phase 2
(syntax, search, navigation, files, diffs, terminals), Phase 3 (JDKs, builds,
language servers, tests), Phase 4 (git, identities, history), Phase 5 (run
manager, debugging), Phase 6 (AI layer), Phase 7 (Kafka) and Phase 8
(containers). No UI yet; the UI stage is planned in northstar §24 as phases
U0–U8.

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
| `mod-workspaces` | built-in module: folders as organisations, workspaces, catalog, worktrees, service groups, ghost refs |
| `core-syntax` | tree-sitter documents: tokens, outline, folding, symbols, imports, references |
| `mod-lang-java`, `mod-lang-kotlin` | grammars and queries for Java and Kotlin |
| `core-index` | cross-repo trigram text index, symbol index, file finder, Tier 0 resolution |
| `mod-index` | built-in module: indexing, search, go-to-definition, file watching |
| `mod-editor` | built-in module: files, open documents, navigation history, diffs, review notes |
| `mod-terminal` | built-in module: terminals created on demand; a command typed into one that waits, and its output as plain text (ADR-0103); the commands a shell knows (ADR-0109) |
| `core-fetch` | checked HTTPS downloads (SHA-256 before use) and safe archive unpacking for tools installed per user |
| `mod-toolchains` | built-in module: installed JDKs (incl. the Windows registry), the JDK each repository asks for, per-user Temurin installs |
| `mod-build` | built-in module: Maven and Gradle project model, help inside their files, links between repositories, cached classpaths, known security holes of libraries when allowed |
| `core-lsp` | small Language Server Protocol client: framing, requests, timeouts, server requests |
| `mod-lsp` | built-in module: JDT LS and JetBrains' Kotlin server started on open, stopped when idle, capped; the two languages of a repository know each other (ADR-0063); Java and Kotlin debugging (breakpoints, stepping, variables, evaluate) through java-debug and the Kotlin server |
| `mod-moves` | built-in module: what follows when files and packages move, are renamed or copied, and who uses what is deleted |
| `mod-lang-config` | built-in module: colours, folds and problems of the files beside the code: JSON, YAML, properties, TOML, Dockerfile, SQL, shell, HTML, CSS, scripts, Groovy, Markdown, CSV and more; keys, values and names of Compose files and Dockerfiles checked and offered while typing; keys and help for Kubernetes manifests, workflows and OpenAPI |
| `mod-shapes` | built-in module: a Java or Kotlin type as sample JSON, a type from JSON, YAML, JSON and properties into one another; XML and YAML laid out; Java as Kotlin |
| `mod-voice` | built-in module: talking to agents and having answers read aloud, both on this computer, with models fetched after a click (ADR-0128) |
| `mod-spring` | built-in module: Spring read from Java, Kotlin and configuration files on demand (beans, injection, endpoints, settings), its checks and completion, endpoints across repositories, files of a new Spring Boot application (ADR-0064); entities, repository methods and JPQL read from sources and turned into SQL (ADR-0083) |
| `mod-tests` | built-in module: JUnit, TestNG, kotlin.test and Kotest tests found from source; runs through Maven or Gradle with a result per test |
| `host-github` | the GitHub API for `.com` and Enterprise Server: one request at a time for changes, limits counted, GitHub App tokens, the accounts of `gh` |
| `mod-access` | built-in module: organisations, their keys, which key a repository uses, what a refusal means and its repairs, gists |
| `mod-pulls` | built-in module: pull requests of the workspace, one with its text and checks, kept for work without a network; threads, comments that wait here, and a review sent as a whole (ADR-0059); opening, merging and closing one, checks run again, a suggestion taken as a commit (ADR-0060); reviewing one in its own folder is `git.review.*` of `mod-git` (ADR-0058) |
| `mod-git` | built-in module: git operations with previews, undo from the ledger, commit identities applied per worktree and the identity guard, commit rules checked before a commit |
| `mod-localhistory` | built-in module: every version of files on this computer, whoever changed them, independent of Git: cut in pieces, compressed, thinned out; labels, actions, deleted files, export and import (ADR-0086) |
| `mod-history` | built-in module: history per workspace, repository and ticket, work notes, daily update from a template |
| `mod-run` | built-in module: run profiles with layered settings and keychain secrets, each value with where it is set and what it replaced (ADR-0071), direct JVM launch with a dev profile, service groups, resource governor, freeze, logs and memory hints; threads, memory and profiles through the JDK's own tools, requests to what runs (ADR-0065); the JVMs of this computer, whoever started them, for the debugger to join (ADR-0072); services that were started in a terminal or by another program (ADR-0108) |
| `mod-requests` | built-in module: HTTP requests a person writes, saved in groups, with environments, secrets in the keychain and a list of what was sent (ADR-0069); requests from `.http` files and OpenAPI descriptions (ADR-0087) |
| `mod-ai` | built-in module: Copilot completions through its language server, coding agents over ACP under several accounts (Claude Code, Codex, Copilot and others), Copilot also with keys and models of one's own over a relay that keeps the key from it (ADR-0148), with sessions that are kept, questions, their changes to keep or undo, words to take back, the tools of the IDE for them over MCP (ADR-0101), hooks (ADR-0102) and those the IDE brings itself, with instructions read from the build (ADR-0133), and commands of an answer in a terminal (ADR-0103), logs of running applications attached to a session and read in parts, without secrets (ADR-0112), past sessions of all agents asked, and a session that goes on with another agent (ADR-0145); settings `ai.*`, layered instructions with locked org sections, commit message drafts, the git agent (one's own words or goals become a plan to confirm and run step by step, ADR-0106), texts of pull requests; commands of agents in terminals of the app, seen as they run and stopped by the person (ADR-0107); plain words in a terminal become one command to look at (ADR-0109, ADR-0110); code ahead of the cursor from any agent (ADR-0111) |
| `mod-memory` | built-in module: one memory for all agents on this computer: notes as Markdown files, each for one project, one organisation or everywhere, one question when that is unclear; what the person corrects twice; notes of other agents brought along and taken out again; notes looked up in the code before they are told, for some files only, or put into the project for the team (ADR-0144) |
| `mod-kafka` | built-in module: Kafka cluster profiles with corporate CA, mTLS, SASL and OAuth, a write guard for non-local and production clusters, topics, consume with filters and export, reads that stop, go on and follow (ADR-0080), produce with templates and collections, Avro through the Schema Registry, lag and guarded offset resets, Streams topologies, topic-to-code links, a supervised local broker |
| `mod-db` | built-in module: databases of the services found from their settings, runs and containers or written by hand; tables, views, routines, triggers and the rest from the catalogue of each engine, pages of rows, queries in a read-only session, exports in the background (ADR-0084), changes as statements in one transaction with a guard for production; one small helper JVM with the project's own JDBC driver, gone when idle (ADR-0082); Flyway and Liquibase files and what of them has run (ADR-0083) |
| `mod-containers` | built-in module: any Docker-API engine (Podman, Docker Engine, Colima, WSL2, remote over mTLS) found or started on demand and stopped when idle, a setup assistant, container profiles with caps and loopback ports, readiness, logs, exec, stats, image pulls with registry logins, a compose subset, containers in run groups |
| `mod-kube` | built-in module: Kubernetes through the person's own `kubectl`, read only: connections kept under a name, workloads and pods live while somebody looks, logs, describe, config, events, ports forwarded to this computer (ADR-0088). Setting `kube.kubectl` for one that is not found by itself |
| `mod-mcp` | built-in module: MCP servers of others for every agent, as programs, over Streamable HTTP or SSE, with sign-in, limits, history and one shared connection (ADR-0104) |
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
`folder.look|home|make`, `project.clone|move`,
`workspace.create|list|switch|remove|settings.get|settings.set`,
`catalog.source.add|sync|list|pin|unpin|tag|untag`,
`repo.open|dashboard|estate`, `group.save|list|delete|open`,
`worktree.remove`, `ghost.list|check|restore`.

Phase 2 commands, also through `plugin.invoke`:
`index.add|refresh|remove|status`, `search.text|symbols|files`,
`nav.resolve`; `file.read|write|create|rename|duplicate|delete|restore|trash|list`,
`doc.open|edit|tokens|outline|folding|issues|symbols|around|ending|save|close|list`,
`nav.push|back|forward|history`, `diff.texts|file|changes`,
`review.note.add|list|resolve|reopen|delete`;
`terminal.open|write|resize|read|list|close`.

Phase 3: `jdk.list|for_repo|available|install|remove`; `build.model`, `build.links`, `build.classpath`;
`lsp.servers|status|open|change|close|diagnostics|definition|references|hover|completion|implementation|type_definition|call_hierarchy|type_hierarchy|signature_help|code_actions|resolve_action|rename|extract|organize_imports|format|apply_edit|stop|configure|install`;
`test.discover|run|status|stop|lenses`.

Phase 4: `git.status|diff|log|show|blame|branches|tags|stashes|submodules|conflicts|state|ops`;
`git.stage|unstage|discard|commit|fetch|pull|push|cherry_pick|revert|merge|rebase|continue|abort|skip|resolve|undo`;
`git.rebase.preview|split`, `git.reopen`, `git.bisect.start|mark|stop`,
`git.branch.create|rename|delete|switch`, `git.reset`, `git.checkout`,
`git.move_commits`, `git.history`, `git.timeline`, `git.web`, `git.reflog`, `git.patch`, `git.containing`, `git.worktrees`, `git.worktree.add|remove`, `git.stash.push|apply|pop|drop`, `git.tag.create|delete`, `git.submodule.update`;
`git.identity.save|remove|list|resolve|apply|check|rewrite`, `git.rule.save|remove|list`;
`history.timeline|notes|note.add|note.delete|daily`.

Git: operations that lose work answer `{confirm_required, ...}` with what would
be lost and run with `confirm: true`; an operation made as the wrong identity
answers `{blocked, fix: {command, params}}`. `git.undo {seq}` takes back an
operation listed by `git.ops` while that is still safe.

Tests: `test.discover {path}` lists the tests of a worktree (add `file` for one
file). `test.run {path, tests: [{module?, class?, method?}]}` starts a run and
returns its id; `test.status {id, wait_ms}` waits for it and returns live output,
then a result per test; `test.stop {id}` stops it.
`test.lenses {path, file}` gives the run lenses of one file (test classes, test
methods and `main` methods).
Coverage: `test.run` with `coverage: true`, then `test.coverage {path}`, `test.coverage.file`,
`test.coverage.tests` (which tests ran a line), `test.coverage.changed` and `test.coverage.export`
(HTML or XML). JaCoCo is fetched by `test.coverage.install` (ADR-0066).

Code changes: `lsp.code_actions`, `lsp.rename`, `lsp.extract {what: variable|method|...}`,
`lsp.organize_imports` and `lsp.format` answer with an edit and never write a file;
`lsp.apply_edit {edit}` shows what the edit would leave. Formatting follows the
repository's `.editorconfig` and, for Java, its Eclipse formatter profile (Spotless
config, `.settings`, or `lsp.java.format_profile`).

Economy mode: `resources.economy = true` keeps one language server (the most recently
used), stops it after 3 idle minutes and caps the JDT LS heap at 768 MB. JDT LS keeps a
class-data archive in the cache, so a restart is faster than the first start.
`cargo test -p daemon --test real_services -- --nocapture` with `REAL_SERVICES_DIR`
set to a folder of checked-out services runs the read-only checks against them.

Tools are installed per user, without admin rights, into `<data>/toolchains/`:
`jdk.install {feature: 21}` fetches Eclipse Temurin, and `lsp.install {language: "java"}`
fetches the pinned Eclipse JDT LS 1.40.0 (it runs on a JDK 21+). Every download is
checked against its SHA-256 before it is unpacked. `toolchains.downloads = false`
turns downloads off (org policy can lock it); `toolchains.jdk.api_url` and
`lsp.java.download` point at a company mirror. `lsp.install {language: "kotlin"}`
fetches the pinned Kotlin server of JetBrains (alpha, 370 MB, 1.2 GB unpacked, with its own
Java); `lsp.kotlin.download` points at a mirror, `lsp.kotlin.command` starts another server,
`lsp.kotlin.heap_mb` sets its memory.

Requires git 2.31 or newer.

## UI and desktop shell (phases UD, U0)

Development (three terminals; `cmake` must be installed for the daemon):

```sh
cargo run -p daemon -- --home .dev-home          # the daemon, with a dev data home
cd app/ui && npm install && npm run dev          # the UI on http://localhost:5174
IDE_HOME=.dev-home cargo run -p shell-tauri      # the desktop window on the dev UI
```

The browser page alone also works against the dev daemon. The design prototype (sample
data, every screen drafted) is the tag `ui-prototype`: check it out separately and run
`npx vite --port 5175` in its `app/ui`. Release: `cd app/ui &&
npm run build`, then `cargo build --release -p daemon -p shell-tauri`; run
`target/release/shell` (it starts the daemon next to it). `SHELL_PERF=1` prints the
cold-start time. Checks: `npm run typecheck`, `npm run lint`, `npm test` (unit), `npm run e2e` (Playwright smoke against browser mode). Design guide:
`docs/ui.md`; tokens in `app/ui/src/kit/tokens.css`; theme formula in
`app/ui/src/kit/theme.ts` (ADR-0032).

### Packages and updates (ADR-0146)

`node app/shell-tauri/release.mjs --notes <file>` makes the packages of the system it runs on
(DMG, Windows installer or AppImage) and signs them, into `target/packages/<version>`. It needs
`UPDATE_ADDRESS` and `UPDATE_KEY` in `core-product`, and the private key by
`TAURI_SIGNING_PRIVATE_KEY_PATH` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. With the files of
each system in that folder, `--list <address of the files> --channel stable|beta` writes the
list that installed apps read. The key is made once by
`app/ui/node_modules/.bin/tauri signer generate -w <file>` and never kept in this repository.

## Platform notes

Linux is tested. macOS and Windows code paths compile in CI, but
Windows Job Object behaviour (tree kill, memory limit) has not been
verified on a real machine yet (ADR-0005).

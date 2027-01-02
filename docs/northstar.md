# NORTH STAR — Lean Enterprise Multi-Repo IDE

> Working name: **TBD** (referred to as "the IDE" throughout). The name lives in one swappable place in code (rule N1, ADR-0002).
> Status: Living document · v0.21 · 2026-12-18 (build status in §20, decisions D-024 onwards in §21, UI stage plan in §24, UI design guide in `docs/ui.md`)
> Purpose of this file: the single reference for *why* we build, *what* we build, *how* we decide, and *in what order* we build it. Every design decision, PR and plugin must be traceable back to this document. When this document and the code disagree, one of them is a bug.

---

## Table of contents

1. Intent
2. Guiding principles (ranked)
3. Non-negotiable rules
4. Target environments and resource budgets
5. System architecture
6. State, storage and rebuildability
7. Process supervisor and resource governor
8. Workspaces, repositories and worktrees
9. Git operations, identities and the ledger
10. Code intelligence (Java / Kotlin)
11. Editor shell, navigation and search
12. Run manager (JVM services)
13. Kafka module
14. Containers module
15. AI layer
16. Plugin system
17. Security and enterprise readiness
18. Engineering standards
19. Product quality standards
20. Phased build plan
21. Decision log
22. Parked items and open questions
23. Glossary
24. The client: components, screens and interaction (UI stage plan)

---

## 1. Intent

### 1.1 The problem

In an enterprise distributed system of ~170 microservices — most of them Kafka producers, consumers or streams processors — any single piece of work touches **5–10 repositories at once**. The developer needs those services cloned, on the right branches, built, running, wired to Kafka, and understood by their tools.

Today's tools force a bad choice:

- **Open everything** → heavy IDEs, many windows, gigabytes of RAM, slow laptops.
- **Juggle by hand** → scattered clones, forgotten branches, unpushed work, wrong git identity, no memory of what was done or why.

On a typical company Windows laptop or virtual desktop, this is painful to the point of lost productivity.

### 1.2 The vision

A **personal command centre for enterprise multi-repo development**: one lean, local-first IDE where a developer can

- see the **entire repo estate** (all 170 repos) as lightweight metadata, but **hold only what the current task needs**;
- move between tasks and branches **without losing context** — worktrees, ghost references and drift tracking;
- **write, navigate, run and debug** Java/Kotlin Kafka services with real code intelligence;
- **run and inspect services and Kafka** from the same place;
- have **AI assistance** (Copilot first, other agents later) that knows their git history, rules and conventions and does the git chores;
- get an automatic **ledger** of their work that becomes work notes and daily updates.

### 1.3 One-line north star

> **IntelliJ-grade Java/Kotlin/Kafka work across many repositories, at a fraction of the memory, with an AI that remembers what I did.**

### 1.3a An IDE, not a code editor

The product must **feel and behave like an IDE by design**, not like a text editor with plugins bolted on. The difference is the starting point:

- A code editor starts from *a file*. This product starts from *the work*: a workspace of repositories, the services that run from them, their branches, their processes and their history. Files are one view of that work, not the centre of it.
- Project model, run/debug, git, search, code intelligence and process control are first-class, integrated parts of the product that share one model and one command system. They are never separate tools that happen to sit in the same window.
- Everything stays **snappy, fast and lightweight**: IDE depth with editor-like responsiveness. Depth is loaded on demand (rule L1); responsiveness is never traded for it (principle 7, budgets in §4.3).
- **Power users switch without relearning.** Keyboard shortcuts from VS Code and IntelliJ IDEA are supported as presets, so a developer can keep the muscle memory they already have (rules P1–P4).

### 1.4 Who it is for

- Primary: backend engineers in large organisations working on JVM + Kafka microservice estates.
- Environment: corporate Windows laptops, macOS and Linux workstations, and virtual desktops (VDI).

### 1.5 Explicit non-goals

- Not a VS Code fork, clone, or extension host. No VS Code extension compatibility.
- Not a general-purpose "everything" IDE. Features exist only if they serve the core loop: *find → clone → code → run → commit → move on*.
- Not cloud-hosted. No mandatory account, server or telemetry.
- Not a build tool replacement. We integrate Gradle/Maven; we do not replace them.
- Phase-1 scope excludes languages other than Java and Kotlin (architecture must allow them later).

---

## 2. Guiding principles (ranked)

When two principles conflict, **the higher one wins**. Every Architecture Decision Record (ADR) must cite the principles it serves or trades off.

1. **Never lose the user's work.** Unpushed commits, dirty worktrees, stashes and ledger history are sacred. No operation may destroy them without explicit, informed confirmation.
2. **Lean by default, heavy only on demand.** Nothing runs unless the user is using it. Idle things freeze or die. Memory is a feature.
3. **Local-first and rebuildable.** The user's machine is the source of truth. A crash, a corrupted cache or a reinstall costs nothing: state can be rebuilt from the ledger and the file system.
4. **Modular at the bone.** A tiny core; every feature is a module behind a versioned contract. Adding a module must never break an existing one.
5. **Works on the weakest supported machine.** A locked-down 8 GB Windows laptop or a VDI session is the design target, not an afterthought.
6. **Enterprise-shaped from day one.** Multiple identities, org-level rules, proxies, custom CAs, SSO-backed git hosts, no admin rights — these are core, not add-ons.
7. **Fast feels better than featureful.** A smaller feature that responds instantly beats a bigger one that stutters.
8. **Built from scratch, deliberately.** Every feature is chosen, not inherited. If we cannot explain why a feature exists, it does not ship.
9. **Seamless product feel.** An IDE by design, not a code editor (§1.3a). Consistent, keyboard-first, quiet, predictable — a polished product, not a toolkit. Shortcuts that power users already know from VS Code and IntelliJ just work.

---

## 3. Non-negotiable rules

These are hard rules. Breaking one requires an ADR approved by the project owner.

### 3.1 Lean rules

- **L1 — Lazy everything.** No module, process, index or connection starts at launch unless it is required to show the first screen.
- **L2 — Every process has an owner and an idle policy.** Any child process (LSP, Gradle, JVM service, broker, container VM, agent) is started by the supervisor, carries a memory cap, and has an idle timeout or freeze policy.
- **L3 — Budgets are enforced in CI.** Memory, startup and latency budgets (§4.3) are measured on every merge to main on a Windows reference runner. A regression beyond tolerance fails the build.
- **L4 — No heavy runtime in the core.** The core contains no JVM, no Node.js runtime, no Electron, no embedded browser engine of our own. The system webview is used.
- **L5 — Caches are disposable.** Anything under the cache directory can be deleted at any time without data loss; the IDE rebuilds it lazily.
- **L6 — Dependencies are justified.** Every new third-party dependency (Rust crate or frontend package) needs a one-line justification and a size/licence check in review.
- **L7 — Prefer metadata over material.** Know about all repos; hold few. Use partial clones (`--filter=blob:none`), shared object stores and worktrees instead of full clones per branch.

### 3.2 Low-end device rules

- **D1 — Windows is first-class.** Every feature is developed and tested on Windows in the same PR as on Linux/macOS. No "Windows later".
- **D2 — No admin rights required.** Per-user install, per-user data directory, no services or drivers that need elevation.
- **D3 — Economy mode.** The IDE detects low resources (≤ 8 GB RAM, ≤ 4 logical cores, VDI, battery) and automatically applies tighter limits (§7.4). Users can toggle it manually.
- **D4 — Degrade gracefully.** If a capability is unavailable (no nested virtualisation → no containers; no CRaC → no freeze), the feature falls back or hides itself with a clear explanation. It never crashes or blocks.
- **D5 — Antivirus-aware I/O.** Assume corporate real-time scanning. Batch file operations, avoid needless file churn, keep indexes compact, and document recommended exclusions.
- **D6 — Short paths.** Data and worktree paths are kept short to stay within Windows path limits; `core.longpaths` is enabled for managed repos.

### 3.3 Modularity rules

- **M1 — Core is a kernel.** The core provides only: state store, ledger, event bus, supervisor, plugin host, secrets, API gateway, settings. Everything else is a module.
- **M2 — First-party modules use the public contract.** Git, Kafka, Run, AI and Containers are built against the same plugin contract third parties would use. No private back doors.
- **M3 — Versioned contracts.** Plugin APIs are semver'd. A released API version is supported for at least two subsequent minor releases after deprecation.
- **M4 — Isolation.** A failing module must not take down the core or other modules.
- **M5 — Owned storage.** Each module owns a namespaced schema and its own migrations; it never alters another module's or the core's tables.
- **M6 — Communicate by events and contracts**, never by reaching into another module's internals.

### 3.4 Enterprise-grade code rules

- **C1 — No panics in production paths.** `unwrap()`/`expect()` are banned outside tests and proven-infallible cases (documented inline). All errors are typed.
- **C2 — Observability built in.** Structured logs and spans (`tracing`) on every module boundary; log levels configurable at runtime; no secrets in logs, ever.
- **C3 — Tests are part of the feature.** A feature is not done without unit tests, integration tests at module boundaries, and an end-to-end path where user-visible.
- **C4 — Every architectural choice has an ADR.** Stored in `/docs/adr`, numbered, immutable once accepted (superseded, never edited).
- **C5 — Backward-compatible data.** All persisted formats (DB schema, ledger events, manifests) are versioned and migrated forward automatically; never silently dropped.
- **C6 — Security by default.** Least privilege, secrets in the OS keychain, local API authenticated, destructive operations confirmed.

### 3.5 Product feel rules

- **P1 — IDE, not editor.** Every feature plugs into the shared workspace model (repos, worktrees, run profiles, processes, ledger) and the shared command system. A feature that only works on "the current file" without knowing its repo, workspace and services is incomplete.
- **P2 — Snappy is a feature.** Every user-facing interaction has a latency budget (§4.3) measured in CI. Work that cannot meet it runs in the background, shows progress after 100 ms and never blocks typing or navigation.
- **P3 — Lightweight by construction.** IDE depth comes from on-demand, supervised modules (L1, L2), never from a heavier always-on core. Turning a feature off must make the product lighter, not just hide a panel.
- **P4 — Power-user keyboard first, with familiar keymaps.** Every command has a keyboard path. Keymap presets ship for **IntelliJ IDEA** (default, Windows/Linux and macOS variants) and **VS Code** (Windows/Linux and macOS variants); the user picks one in onboarding and can switch at any time. Users can override any binding, import their existing VS Code `keybindings.json` and IntelliJ keymap XML, and see conflicts before saving. Commands carry stable IDs so presets map to them, not to menu text. Chords and multi-stroke bindings are supported.

### 3.6 Naming rules

- **N1 — No product name in code.** Crates, modules, types, config keys, environment variables, file paths, data directories and log targets use generic, descriptive names. The product's display name, identifier, data directory name and environment prefix live in exactly one swappable place (`crates/core-product`). Renaming the product is a one-file change.

---

## 4. Target environments and resource budgets

### 4.1 Supported platforms

| Platform | Status | Notes |
|---|---|---|
| Windows 10 22H2+ / 11 (x64, ARM64) | **Primary** | WebView2 shell; Job Objects for limits; WSL2 optional |
| macOS 13+ (Apple silicon, Intel) | Supported | WKWebView shell |
| Linux (x64, ARM64; glibc) | Supported, "full feature" | WebKitGTK shell; cgroups v2; CRaC |
| VDI (Citrix, AVD, VMware Horizon) | Supported | Often no nested virtualisation — containers via remote engine or disabled |
| Browser mode (any modern Chromium/Firefox/Safari) | Supported | Same UI served by local daemon |

### 4.2 Reference devices (what "low-end" means)

- **Ref-A — Company laptop:** Windows 11, 8 GB RAM, 4 logical cores, SSD, corporate antivirus, proxy with TLS inspection, no admin rights.
- **Ref-B — Virtual desktop:** 4 vCPU, 8 GB RAM, no nested virtualisation, network file profile, no admin rights.
- **Ref-C — Developer workstation:** 16–32 GB RAM, 8+ cores (comfortable mode).

All budgets below are measured on **Ref-A**.

### 4.3 Budgets

| Metric | Budget |
|---|---|
| Daemon idle memory (RSS) | ≤ 40 MB |
| Total idle footprint incl. webview, one workspace open, no LSP | ≤ 200 MB |
| Cold start to interactive editor | ≤ 1.5 s |
| Workspace switch | ≤ 300 ms |
| Open file (≤ 1 MB) | ≤ 100 ms |
| Keystroke-to-paint latency (p99) | ≤ 16 ms |
| Text search across 10 worktrees (warm index) | ≤ 300 ms |
| Symbol search across workspace (Tier 0) | ≤ 150 ms |
| Catalog of 170 repos — list and filter | ≤ 50 ms |
| Tier 1 LSP memory cap (economy / normal) | 768 MB / 1.5 GB |
| Tier 1 LSP: cold open to first semantic completion / warm restart to first completion | ≤ 5 s / ≤ 3.5 s — *proposed (ADR-0021), not yet confirmed* |
| JVM service under dev profile (typical Spring + Kafka) | target 120–200 MB |
| Daemon binary size (without bundled JDKs) | ≤ 25 MB |
| Installer size | ≤ 20 MB |

Budgets are revisited only through an ADR.

---

## 5. System architecture

### 5.1 Overview

```
┌───────────────────────────────────────────────────────────┐
│ UI (SolidJS + CodeMirror 6)                               │
│ shell: Tauri (system webview)  OR  any browser            │
│ panels: editor · explorer · git · run · kafka · AI · ...  │
└──────────────────────────┬────────────────────────────────┘
        Tauri IPC / authenticated JSON-RPC over WebSocket
┌──────────────────────────▼────────────────────────────────┐
│ RUST DAEMON (tokio, multi-threaded async)                 │
│                                                           │
│  CORE KERNEL                                              │
│   API gateway · Event bus · Settings · Secrets            │
│   State store (SQLite) · Ledger (append-only)             │
│   Plugin host (built-in / WASM / out-of-process)          │
│   Supervisor + Resource governor                          │
│                                                           │
│  MODULES (all via public plugin contract)                 │
│   workspace · git · index/search · lang-java · lang-kotlin│
│   build (gradle/maven) · run · kafka · containers · ai    │
└──────┬───────────┬───────────┬──────────┬────────────┬────┘
       │           │           │          │            │
   JDT LS /    JVM service  Gradle/    Container    Copilot LS /
   Kotlin LSP  processes    Maven      engine       ACP agents
   (on demand) (1 process   daemons    (Podman/     (on demand)
               per service) (on demand) Docker API)
```

### 5.2 Key architectural decisions

- **One Rust daemon** is the brain: all state, git, indexing, process supervision, Kafka tooling and plugin hosting.
- **Every heavy thing is a supervised child process**, never embedded: language servers, JVM services, build daemons, brokers, container engines, AI agents. Crash isolation and independent freeze/kill come for free.
- **Each JVM service runs in its own OS process.** The daemon supervises each with one lightweight async task (start, env injection, log streaming, health, memory, freeze, stop). JVMs are not embedded in Rust threads: JNI allows only one JVM per process, and embedding would let one service crash the IDE.
- **The UI is a thin client.** All logic lives in the daemon; the UI renders state and sends commands. The same UI runs in Tauri or a browser.

### 5.3 Technology choices

| Concern | Choice | Reason |
|---|---|---|
| Daemon language | Rust (stable), tokio | Small footprint, safety, cross-platform, strong async |
| App shell | Tauri 2 | Uses system webview; ~10 MB vs 150 MB+ for Electron. Confirmed by the U0 gate (D-091, §24.1) |
| UI framework | SolidJS + TypeScript | Fine-grained reactivity, no virtual DOM, small bundle |
| Editor component | CodeMirror 6 behind an `EditorSurface` contract | Modular library; include only what is needed; not a VS Code fork; Monaco rejected. Confirmed by the U0 gate (D-091); colours come from the daemon's tree-sitter tokens (D-092) |
| Persistent state | SQLite (WAL mode) via `rusqlite` | Embedded, robust, zero admin |
| Ledger | Append-only, checksummed JSONL segments | Human-readable, replayable, easy to back up |
| Git reads | `gix` (gitoxide) | Fast in-process status, log, diff, refs |
| Git writes / complex ops | System `git` CLI (bundled MinGit on Windows if absent) | Exact upstream semantics for rebase, merge, cherry-pick, worktree |
| Syntax / Tier 0 intelligence | tree-sitter (Java, Kotlin grammars) | Fast, incremental, no JVM |
| Java LSP | Eclipse JDT LS | Mature, full-featured |
| Kotlin LSP | JetBrains' Kotlin server, pinned (ADR-0062) | Official direction for Kotlin outside IntelliJ |
| Debugging | Debug Adapter Protocol (java-debug for JDT LS; Kotlin adapter) | Standard protocol, pluggable |
| Search index | Trigram index (custom, Rust) + `tantivy` for symbols | Fast regex/literal search across many repos |
| File watching | `notify` crate with debouncing | Cross-platform, low overhead |
| Kafka tooling | `rdkafka` (librdkafka) | Native, no JVM, full enterprise auth support |
| Container control | `bollard` (Docker API) | Works with Docker, Podman, Colima, OrbStack |
| Plugins (sandboxed) | `wasmtime` + WebAssembly Component Model (WIT) | Isolation, versioned interfaces, hot load |
| Secrets | OS keychain via `keyring` (Credential Manager / Keychain / Secret Service) | No plaintext secrets on disk |
| Local API | JSON-RPC 2.0 over WebSocket on 127.0.0.1, per-session token | Same API for Tauri, browser, CLI and plugins |
| Agent tools | MCP server through `daemon mcp` (stdio bridge); MCP clients for servers the user or org adds (§24.5) | Agents get the IDE's search, diagnostics, git, run and Kafka reads without new ports (D-094) |

### 5.4 Cargo workspace layout (initial)

```
/crates
  core-product       # the ONE place the product name/id/data-dir/env-prefix live (rule N1)
  core-kernel        # bootstrap, lifecycle, module registry
  core-api           # JSON-RPC gateway, auth, schema
  core-events        # event bus, typed events
  core-state         # SQLite, migrations, projections
  core-ledger        # append-only log, segments, replay, snapshots
  core-supervisor    # process lifecycle, limits, idle policies, governor
  core-secrets       # keychain abstraction
  core-plugin-host   # built-in, WASM and out-of-process hosts
  core-settings      # layered settings, org policies
  plugin-sdk         # public contract (Rust + WIT), versioned
  mod-workspace      # workspaces, catalog, clones, worktrees, ghost refs
  mod-git            # git ops, identities, commit rules
  mod-index          # file index, text + symbol search
  mod-lang-java      # tree-sitter Java, JDT LS lifecycle
  mod-lang-kotlin    # tree-sitter Kotlin, Kotlin LSP lifecycle
  mod-build          # toolchains, Gradle/Maven, classpath cache
  mod-run            # run profiles, JVM launcher, CRaC, DAP
  mod-requests       # HTTP requests, groups, environments
  mod-kafka          # clusters, topics, produce/consume, lag, registry
  mod-containers     # container engine bridge
  mod-kube           # Kubernetes through the person's kubectl, read only
  mod-ai             # providers, Copilot, ACP, instructions, git agent
/app
  daemon             # the daemon binary (wires the kernel; generic name)
  shell-tauri        # desktop shell
  ui                 # SolidJS + CodeMirror 6 frontend
/docs
  northstar.md       # this file
  adr/               # architecture decision records
/tools
  perf-harness       # budget measurement used in CI
```

---

## 6. State, storage and rebuildability

### 6.1 Classification of data

| Class | Examples | Rule |
|---|---|---|
| **Source of truth** | Ledger, bare repos, worktrees (user code), secrets in keychain, user settings | Never deleted automatically. Backed up by export. |
| **Derived** | `state.db` projections, catalog cache, ghost-ref drift status | Can be rebuilt from source of truth. |
| **Disposable cache** | Search indexes, LSP data dirs, classpath caches, CDS/AOT archives, CRaC images | Can be deleted any time (rule L5). |
| **Installed tools** | JDKs and language servers downloaded per user (`toolchains/`) | Never deleted automatically; removed on request (ADR-0017). |

### 6.2 Directory layout

Root: `%LOCALAPPDATA%\<app>` (Windows), `~/Library/Application Support/<app>` (macOS), `$XDG_DATA_HOME/<app>` (Linux). Kept short (rule D6).

```
<root>/
  ledger/            # 000001.jsonl, 000002.jsonl ... + snapshots/
  state.db           # derived projections (rebuildable)
  settings/          # user settings, identities (no secrets), instruction files
  repos/             # bare partial clones: <host>/<org>/<repo>.git
  ws/                # worktrees: <ws-short-id>/<repo>/<branch-slug>/
  cache/             # disposable: index/, lsp/, classpath/, cds/, crac/
  toolchains/        # tools installed per user: jdk/, lsp/ (ADR-0017)
  plugins/           # installed plugins + manifests
  logs/              # rotating structured logs
```

Users may choose a different worktree root per workspace (for example a non-synced drive).

### 6.3 The ledger

An append-only, ordered log of every meaningful action. It powers rebuild, history, work notes and AI context.

```json
{
  "v": 1,
  "seq": 18234,
  "ts": "2026-12-12T11:52:03.120Z",
  "ws": "ws_payments",
  "actor": "user | agent:copilot | agent:<id> | system",
  "module": "git",
  "type": "git.worktree.created",
  "data": { "repo": "acme/payment-router", "branch": "feature/PAY-1423-retry", "base": "main", "path": "ws/7f3a/payment-router/pay-1423-retry" },
  "corr": "op_9c1e",
  "sum": "crc32c:5e1f09aa"
}
```

Rules:
- Events are **immutable**; corrections are new events.
- Event `type` is namespaced by module (`git.*`, `run.*`, `kafka.*`, …) and schema-versioned (`v`).
- Segments rotate by size; periodic **snapshots** make replay fast.
- Secrets and file contents never enter the ledger — only references and metadata.
- The user can view, search, export and redact their ledger.

### 6.4 Rebuild procedure

1. Load latest snapshot, replay ledger events after it → reconstruct workspaces, repos, identities, run profiles, ghost refs.
2. **Reconcile with disk**: scan `repos/` and `ws/` (`git worktree list`), adopt untracked items, flag missing ones.
3. Rebuild derived data lazily (catalog refresh, indexes on first search, LSP data on first open).

Rebuild is a tested feature with its own end-to-end test ("delete `state.db` and `cache/`, restart, everything is back").

### 6.5 Backup and portability

- One-click **export**: ledger + settings + identities (without secrets) + run profiles → single archive.
- **Import** on a new machine re-creates workspaces and offers to re-clone what was held.

---

## 7. Process supervisor and resource governor

### 7.1 Responsibilities

The supervisor is a core service that owns **every** child process.

- Launch with explicit command, working directory, environment and limits.
- Apply memory/CPU limits: cgroups v2 (Linux), Job Objects (Windows), JVM flags everywhere (macOS relies on these alone).
- Stream stdout/stderr into ring-buffered logs (bounded memory) with on-disk spill.
- Track health (process alive, port open, optional HTTP/actuator probe).
- Enforce idle policy: **keep / freeze / stop** after a timeout.
- Restart with backoff on crash (policy per process type).
- Clean shutdown: process trees are killed as a group; no orphans after the IDE exits or crashes (Job Object "kill on close" on Windows, process groups on Unix, PID files reconciled on start).

### 7.2 Process types and default policies

| Type | Started when | Idle policy (normal / economy) |
|---|---|---|
| Java/Kotlin LSP | A file of that repo is opened | Stop after 10 min / 3 min idle; warm restart from cached data dir |
| Gradle/Maven daemon | Build or classpath resolution needed | Stop after 5 min / 1 min |
| JVM service | User starts it | Keep; optional freeze (CRaC) after N min |
| Local Kafka broker | A run profile needs it or user starts it | Stop when no dependent service runs |
| Container engine / VM | A container is needed | Stop VM when no containers run |
| Copilot LS / AI agent | Completion or chat used | Stop after 15 min / 5 min idle |

### 7.3 Lifecycle states

`Defined → Starting → Running → (Frozen) → Stopping → Stopped | Crashed`

Each transition is an event on the bus and in the ledger (`run.*`, `lsp.*`, …).

### 7.4 Resource governor

A global memory budget (default: 60% of physical RAM; economy: 50%) with **admission control**:

- Before starting a heavy process, the governor checks projected usage.
- If over budget, it proposes actions instead of failing silently: *"Freeze `ledger-sink` (idle 22 min) to start `payment-router`?"*
- In economy mode: at most **one Tier 1 LSP** at a time, tighter heap caps, shorter idle timeouts, background indexing throttled.
- Memory pressure from the OS triggers the same policies automatically.

---

## 8. Workspaces, repositories and worktrees

### 8.1 Concepts

- **Organisation** — the person's own umbrella in the IDE (e.g. "OFM"): its workspaces, its repositories from **any number of Git servers** (github.com and a company's own), and the keys they share (§9.6). Not the same as an owner on GitHub, though one can be made from the other. Someone who needs only one never has to see the level. (○ to build, U4d.)
- **Workspace** — a named working context (e.g. "Payments Q1", "Fraud rules"). Contains any mix of: cloned repos (as worktrees), new empty projects, existing local folders. Has its own identity rules, run profiles, instruction files and settings overrides. Users switch workspaces in one app window.
- **Catalog** — the list of all repos available to the configured GitHub credential(s), stored as metadata only (name, owner, default branch, topics, archived, last push, size). Shown as if local; nothing is cloned until chosen.
- **Bare store** — one partial bare clone per remote repo, shared by all workspaces.
- **Worktree** — a checked-out branch of a bare store inside a workspace. Many worktrees per repo are allowed.
- **Ghost ref** — the lightweight record left behind when a worktree is removed.
- **Service group** — a user-defined set of repos that typically go together (e.g. "payment flow": 6 services), used for cloning and running in one action.

### 8.2 Catalog sync

- Supports GitHub.com and **GitHub Enterprise Server** (configurable API base URL); other hosts via plugin later.
- Tokens stored in the OS keychain; the keys belong to the organisation and each repository points to one (§9.6).
- Incremental refresh with ETags/conditional requests; background refresh is rate-limit aware and paused in economy mode.
- Filtering by org, topic, name, language, archived state; pinning and tagging.

### 8.3 Clone / open decision flow

```
User selects repo R and branch B in workspace W
│
├─ No bare store for R?
│     → partial bare clone (--filter=blob:none), then create worktree for B in W
│
└─ Bare store exists → fetch R
      ├─ Worktree for B already exists in W?
      │     ├─ clean → fast-forward only to upstream (never rewrite local work)
      │     └─ dirty or diverged → show status; offer pull/rebase/merge via git panel
      ├─ Worktree for B exists in another workspace?
      │     → offer: link existing worktree into W, or create a second worktree
      └─ No worktree for B
            → create new worktree for B in W
```

### 8.4 Repo dashboard

For every repo in a workspace: number of worktrees, branch per worktree, ahead/behind upstream, dirty/staged state, unpushed commits, stashes, last fetch time. Aggregated across workspaces on a global "Estate" view.

### 8.5 Worktree removal and ghost refs

- Removal is **blocked** if the worktree has uncommitted changes or unpushed commits, unless the user explicitly chooses: push first, stash to a safe ref, or discard (typed confirmation).
- On removal, a **ghost ref** is stored: repo, branch, last local SHA, upstream, pushed state, linked ticket, user notes, timestamps.
- **Drift check** (occasional, cheap — `ls-remote`): remote branch moved ahead, merged, or deleted. Shown as badges.
- **Restore** in one click: recreate the worktree from the remote branch, or cut a new branch from the remembered point or from the latest base.

---

## 9. Git operations, identities and the ledger

### 9.1 Git feature set

Clone, fetch, pull (ff / rebase / merge), push (with upstream setup and force-with-lease only), branch create/rename/delete, checkout via worktrees, stage/unstage hunks and lines, commit/amend, stash, cherry-pick, revert, rebase (including interactive via a visual editor), merge, conflict resolution (three-way editor), tags, blame, log/graph, diff (file, commit, range, worktree-vs-worktree), submodules (read and update).

Safety rules: no plain `--force`; destructive operations show exactly what will be lost; every operation is recorded in the ledger with before/after SHAs so it can be undone where git allows.

### 9.2 Identity store

- Stores multiple git identities: name, email, signing key (SSH or GPG), credential reference.
- **Rules** map identities to scope with precedence: **repo > project/service group > org umbrella > host default**.
- Applied per worktree (`extensions.worktreeConfig`), never by editing the user's global git config.
- **Guard rail**: before commit and push, the IDE verifies the effective identity matches the rule; mismatches block with a one-click fix.

### 9.3 Git panel

A dedicated git operations window (not only chat) with the AI agent embedded: the user can do every operation manually, or ask the agent ("rebase onto main and resolve the import conflicts"), and see each step proposed before it runs.

### 9.4 Ledger-powered history and notes

- Timeline per workspace, repo and ticket: branches cut, commits, pushes, rebases, runs, Kafka actions.
- **Work notes** and **daily update** generation from ledger events (with AI summarisation if enabled, plain template otherwise).
- AI agents receive a scoped, redacted slice of the ledger as context.

### 9.5 The Git page: nothing left to look up (product owner, 2026-12-22)

Git gets its own page, like every large part of the product. Aim: no Git task that a developer does regularly needs a command looked up, another app, or a paid plug-in. The marks: ✓ built, ◐ part built (often: the command exists, no screen yet), ○ to build.

**The page.** Left: branches (local, remote), tags, stashes, worktrees (removed ones too), pull requests. Middle: the graph, with one row per worktree for work not committed yet. Right: details of what is selected. It is an ordinary view, so it can be a tab, a side, the bottom or its own window; *Changes* and *Git log* stay as its small forms. Everything works from the keyboard and from a right-click on the row it concerns.

| Area | What it does | State |
|---|---|---|
| Everyday | Changes; stage file, block, line; commit, amend, push; keep or revert a block | ✓ |
| | Fetch, pull (fast-forward, rebase, merge), push with lease, per repository and for all of them at once | ◐ |
| | Several commits from one pile: named change lists, each committed on its own (IntelliJ) | ○ |
| Branches | Switch without losing work, new, rename, delete with *Undo* | ✓ |
| | **Shown as folders by `/`**: `feature/`, `fix/`, `release/` fold, with counts, a filter, merged ones greyed and cleaned up together (✓); favourites, mine, stale (○) | ◐ |
| | **Branch rules** per workspace or repository: kinds with their base (`feature` from `main`, `hotfix` from the release), a name pattern (`{kind}/{ticket}-{title}`), checked while typing; presets for trunk-based, GitHub flow and Git flow. Built: the setting `git.branch_rules`, names made by it in *Start work*, the presets. To build: a form for it, a check of names typed by hand | ◐ |
| | Protected branches: no direct commit or push without a question | ✓ |
| Worktrees | Start work: ticket or title → branch by the rules → its own worktree, in one step; remove safely; removed ones listed and restored (§8.5) | ✓ |
| | Copy or move uncommitted work to another worktree | ○ |
| Graph | Lanes, refs, search, one branch or all, files and diffs of a commit | ✓ |
| | Search by author, file and date, focus on one branch; changed text, ahead and behind, unpushed marked | ✓ |
| On a commit | New branch here, copy | ✓ |
| | Cherry-pick (one or several), revert, tag, reset (soft, mixed, hard: says what is lost), look at this commit (*detached*), compare with anything, move it and newer ones to another branch, copy as a patch (✓); several at once, fix up into it, apply a patch (○) | ◐ |
| Rebase | Visual interactive rebase: drag to order, squash, fix up, reword, drop, split; the result previewed in the graph before it runs; continue, skip, stop always in view. Clashes are known beforehand | ✓ |
| | Update this branch from its base; move a branch onto another; stacked branches rebased together | ○ |
| Conflicts | Three-way editor: theirs, result, mine; take a side per block, what cannot clash merged by itself, clashes across files listed; remembered answers (`rerere`); who changed each side and why; lock files rebuilt by their tool | ✓ |
| Detached head | Said plainly ("You are looking at an old commit"), with *Make a branch here* and *Go back*; commits that no branch holds are named before leaving | ✓ |
| Rescue | The undo list; lost commits found from the reflog, named by what happened; restore a deleted branch or stash | ✓ |
| | Find the commit that broke it (*bisect*): good and bad buttons, or a test run that answers by itself | ✓ |
| Who and why | Annotate beside the lines | ✓ |
| | The author at the end of the current line and in the status bar (off or on); hover with message, pull request and ticket; age colours; authors above classes and methods (on by default) | ✓ |
| | History of a file, a selection or a method, through renames; step back and forward through a file's versions | ✓ |
| | Timeline of a file or folder: when, how much, by whom; the most changed parts of a repository; contributors | ✓ |
| Compare | Any two of branch, tag, commit, or one with the files as they are now; kept as a list | ✓ |
| Stashes | Stash all, bring back | ✓ |
| | See the files and diffs, drop with *Undo* (✓); only some files, into another worktree or a new branch (○) | ◐ |
| Also | Submodules, tags pushed and deleted, large files (LFS) recognised, sparse checkout, signed commits shown as verified, clean of untracked files with a list first, `.gitignore` from the tree | ◐ |
| With the agent (U7) | Commit message, split a pile into commits, explain a commit or branch, changelog, pull request text, review before opening, conflict help. Through the person's own provider; each step is shown first | ◐ |
| Many repositories | The same branch, fetch, commit or pull request across the repositories of a workspace or ticket in one action, with a result per repository | ○ |

**How complex work is offered.** Actions are named by the wish, not the command: *Undo the last commit, keep the work*, *Move these commits to another branch*, *I committed to the wrong branch*, *Bring one commit here*. Each says before it runs what will change and what could be lost, shows the exact Git command (to copy or learn from), and lands in the undo list. A half-finished operation (merge, rebase, cherry-pick, bisect) is a bar across the page with the next step on it, also when it began in a terminal.

**Measure: GitLens, paid parts included** (read 2026-12-22; it charges for graph, worktrees and visual history on private repositories, and for its pull request panel, Launchpad, agent views and AI). All of those have a row above or in §9.7, without an account or fee of ours. Left out on purpose: its cloud patches and cloud workspaces, which need a server of ours; a patch file and local workspaces do that work. Everything is our own code and design; nothing is copied from GitLens, whose paid parts have their own licence.

### 9.6 Access: the organisation's keys, one binding per repository (product owner, 2026-12-22)

**Two kinds of access, kept apart**, because one often works without the other:

| Signed in with | Clone, fetch, push | Pull requests: open by number, look, run | List, comment, approve, merge |
|---|---|---|---|
| SSH key | yes | yes (`refs/pull/N/head` is an ordinary fetch) | **no**: a key opens Git, not GitHub's API |
| GitHub CLI (`gh`) | yes | yes | yes, if the account may |
| GitHub App | with *Contents* | with *Contents* | with *Pull requests: write*, in the App's name |
| Classic token, `repo` (and `read:org` for team requests) | yes | yes | yes |
| Fine-grained token | with *Contents* | with *Contents* | with *Pull requests: write*; merging also needs *Contents: write* |

- **Keys belong to the organisation, repositories point to one** (product owner, 2026-12-22). An organisation holds any number of keys: a token, an SSH key, a GitHub App or a `gh` sign-in. Each has a name, its Git server, what it may do, when it expires and which repositories use it. One key usually serves all repositories of a server; several for one server are fine (another owner, other rights). Replacing a key in its one place renews it for every repository that points to it; removing one lists those repositories first and offers another key for them. "Shared" means between repositories on this machine: keys are never sent to other people or put into an export.
- **A repository gets its key by itself.** On clone: the key it was cloned with. On import or an existing folder: the keys of the same server are considered, first by the remote's kind (SSH or HTTPS) and owner, then by a read-only check that the key really sees the repository. One fits: it is set, and said once. Several fit: the likeliest is set and can be changed in one click. None fits: nothing is asked until an operation needs it; then the person picks one of the organisation's keys or adds one there and then, and the operation carries on. The answer can be kept for all repositories of that owner. A key is only ever tried at its own server.
- **What a repository's binding holds:** a key for Git, a key for the API when that is another one (an SSH key cannot use the API), and the identity (§9.2). Precedence: repository, then service group, then owner on the server, then the organisation's default for that server. SSH keys that exist already are found from `~/.ssh/config` and the agent; they are never read or copied, only their path is kept. Tokens and a GitHub App's own key are kept in the OS keychain (§17.1).
- **GitHub App.** App id, installation and private key are entered once; the app makes the short-lived tokens (one hour) itself and renews them, for the repositories that the installation covers. What it does carries the App's name, not the person's, so it suits fetching, lists and checks; comments, approvals and merges use the person's own sign-in when there is one, and otherwise say beforehand under which name they will appear.
- **Sign in.** *Sign in with GitHub* opens a terminal tab with `gh auth login --web`: GitHub's own page, a one-time code, nothing to paste back; the app sees it finish and carries on. Without `gh`: a pasted token, with GitHub's page opened and the needed rights listed. Device-code sign-in of our own waits for a registered application (ADR-0042). More than one account per server is supported.
- **Know before asking.** What an account may do is learnt from GitHub's answers (`X-OAuth-Scopes`, `X-Accepted-GitHub-Permissions`, the repository's `permissions`) and kept per repository. An action that cannot work is shown disabled with its reason, not left to fail.
- **When access is missing**, the message names what is missing and offers the shortest repair, then does what was asked: no sign-in → *Sign in with GitHub*; a right missing → the exact right, *Sign in with GitHub* or *Use another token*; single sign-on needed → *Authorise for the organisation* (GitHub sends the link); expired → sign in again; wrong account → choose the account; SSH key refused → which key was tried, *Add this key to GitHub* or *Use HTTPS*. GitHub answers 404 for private repositories that an account cannot see, so 404 is told as "not found, or this account may not see it".
- **Rate limits** (GitHub: 5,000 requests an hour per person; 900 points a minute for REST, 2,000 for GraphQL; an unchanged answer to a request with an `ETag` costs nothing). Blame, log, diffs, history and the graph are local and cost none. Lists use one GraphQL query instead of many calls, are kept on disk and shown at once, then refreshed only while in view. Background refresh stops at 20% left, so what the person clicks still works; writes go one at a time; waits that GitHub asks for are kept. The remaining amount is on the access page.

**The terminal is part of it.** Git's colours come through in the app's theme (`git`, `gh`, `delta` and others: 16 colours mapped to the theme, true colour passed on). Commit ids, branches, `#123`, files and lines in the output are links into the Git page, the pull request or the editor. A Git command typed there shows in the views at once. When its output shows a refused sign-in (password refused, `Permission denied (publickey)`, single sign-on), a quiet line offers the same repair as above. The app can lend its sign-in to `git` in its own terminals through a credential helper: asked once, off by default, only for the bound host.

### 9.7 Pull requests: reviewed, run and finished without leaving (product owner, 2026-12-22)

**1. The list.** *Needs my review*, *Assigned to me*, *Mine*, *All*, across the repositories of the workspace, or by text. A row says title, author, checks, reviews, clash, size, age, and what it waits for. Open any by number or pasted link: `#123` in the search box, in a terminal, in a commit message. Read or unread is remembered.

**2. A worktree only for the review.** *Open for review* fetches the pull request into its own light worktree in seconds: same object store, no second clone, the person's own branch and files untouched. It is marked as a review everywhere (tab, title, tree) so that nobody edits the wrong copy. New commits from the author are offered, never forced. When the review is sent, or the pull request is merged or closed, removal is offered; it goes only when clean (§8.5), leaves its record, and can be restored with its notes. Review worktrees not used for 14 days are suggested for removal.

**3. Make it run.** *Copy settings from…* another worktree of the same repository: run profiles, environment files, toolchain choice, IDE settings, chosen one by one. Secrets stay references. Then run, test, lint, debug and look at problems as in any project; ports are chosen so that it can run beside the person's own copy. Results can be put into the review (*Tests: 212 passed, on macOS*).
   **Safety:** a pull request is somebody else's code, and running it, even its build, runs that code. A review worktree therefore starts untrusted (ADR-0043): reading and Tier 0 only. From a fork, *Copy settings* names each file that holds secrets and leaves it out unless ticked. Changes to build files, wrappers, hooks and workflows are pointed out before the first run.

**4. The review.** In the review worktree's own *Files* tree, only what this pull request touches is picked out (added, changed, deleted, with their folders), with a switch to show only those; a click opens the file with a choice of three views: *Split*, *Unified*, or the whole file as one ordinary code view with the changed lines marked, so the logic reads with normal navigation, go to definition and find usages included. Files also as a tree or list with sizes and a *viewed* tick (the same as on GitHub, dropped when a newer commit changes that file); the diff look of docs/ui.md §9b, against the base the pull request left, since my last review, or commit by commit. Beyond the web page: real code intelligence in the diff (definition, usages also in other repositories, types, problems that are new in this pull request), generated files and pure moves folded, callers outside the diff that a changed signature touches, coverage of changed lines when tests ran.

**5. Comments where the code is.** Select lines, in the diff or in the ordinary editor, and *Comment* or *Suggest a change* (edited as code, sent as GitHub's suggestion block). Threads stand beside their lines: reply, resolve, reopen; a line that moved keeps its thread. Comments wait as a draft on this machine, survive a restart and no network, and are sent together. Accept a suggestion as a commit.

**6. Finish.** *Comment*, *Approve* or *Request changes* with a summary; the exact text and target are shown before it is sent. GitHub lets nobody approve their own pull request, and the button says so. Checks with their failing step and log, jump from a log line to the code, run again. Merge, squash or rebase as the repository allows, auto-merge, delete the branch after.

**7. One's own.** Open a pull request from a branch: title and text from the commits and the repository's template, base by the branch rules, reviewers, labels, draft. For work across repositories: one pull request each, linked to each other and the ticket. Comments received become a list to work through in the editor.

Without API access, points 2 to 4 still work with an SSH key (open by number, look, run, keep notes); sending waits for a sign-in, and the draft is kept.

First GitHub.com and GitHub Enterprise Server, behind one host interface so that GitLab and others can follow as plug-ins.

---

## 10. Code intelligence (Java / Kotlin)

### 10.1 Two tiers

| Tier | Runs | Provides | Cost |
|---|---|---|---|
| **Tier 0** — always on, inside the daemon | tree-sitter + our index | Highlighting, folding, outline, breadcrumbs, cross-repo symbol search, approximate go-to-definition, find text | Near zero (no JVM) |
| **Tier 1** — on demand | JDT LS / Kotlin LSP as supervised processes | Semantic completion, diagnostics, precise navigation, refactoring, code actions, formatting, organise imports | 0.5–1.5 GB while active |

- Tier 1 starts when a file in that worktree is opened and stops after idle (§7.2). Its data directory lives in `cache/lsp/`, so restart is a warm load, not a full re-index.
- The UI shows which tier is active per file; Tier 0 features keep working during Tier 1 start-up.
- Economy mode allows one Tier 1 server at a time (most recently focused worktree wins).

### 10.2 Toolchains (borrowed from IntelliJ's project model)

- **JDK manager**: detect installed JDKs; download and install vendor JDKs per user (no admin); per-repo JDK selection; honours `.sdkmanrc`, `.java-version`, Gradle toolchains and Maven compiler settings.
- **Kotlin**: compiler version from the build; JVM target alignment checks.
- **Build systems**: Gradle (wrapper honoured) and Maven. Project import via tooling APIs run as supervised processes.
- **Classpath cache**: resolved classpaths per module are cached and invalidated by build-file hashes — used by the run manager to launch without Gradle.
- Project settings: source sets, generated sources (annotation processing, Lombok, Avro/Protobuf codegen), test roots, encoding.

### 10.3 Editing features (minimum set)

Completion, signature help, hover docs, diagnostics, quick fixes, rename refactor, extract variable/method, organise imports, format (honouring repo formatter config / EditorConfig), go to definition/implementation/type, find usages, call hierarchy, type hierarchy, code lenses for run/debug of main methods and tests.

### 10.4 Testing

Discover JUnit 5, JUnit 4, JUnit 3, TestNG and kotlin.test tests from source with no JVM (Kotest and Spock specs later); run single test, class, module through the repository's own build with a result per test; debug through the debugger (§10.5); results panel with re-run failed (ADR-0018).

### 10.5 Debugging

Debug Adapter Protocol: breakpoints (conditional, logpoints), step, variables, watches, evaluate, attach to running service (JDWP) — integrated with the run manager.

**The bar (product owner, 2026-12-21): everything IntelliJ's debugger does, for Java and for Kotlin.** The list to build and tick off in U5:

1. **Breakpoints:** line, method, field watchpoint (read, write), exception (caught, uncaught, by class), lambda and stream-chain lines; conditions, hit counts, log a message or stack without stopping, remove once hit, enabled only after another one, suspend one thread or all, filters by class, instance and caller; groups; mute all; a breakpoints list; they survive edits and restarts.
2. **Stepping:** over, into, out, smart step into (choose the call on the line), force into, run to cursor, force return, drop frame, skip library and generated code (Lombok, Spring proxies), step through coroutines.
3. **Seeing:** frames and threads with async stack traces; variables with changes marked; values inline in the editor; hover to inspect; readable views of collections, maps, strings, dates and Optional, own renderers; set a value; mark an object; watches; memory view (instances by class, new since the last stop); deadlock hints.
4. **Evaluating:** expressions and multi-line fragments with completion, in the language of the file, with lambdas and calls; a stream debugger that shows each step of a chain.
5. **Changing code while it runs:** hot swap of method bodies on save or on request; what cannot be swapped is said plainly, with restart offered; enhanced redefinition where the JDK has it.
6. **Starting:** debug a main class, a Spring Boot service with its profile, one test or a failed set; attach to a local process from a list, to a port, into a container or WSL, and to a remote machine through a tunnel; debug several services at once and follow a request between them; restart keeps breakpoints.
7. **Kotlin:** the same list, plus inline functions, suspend functions and coroutines (list, state, creation stack), `lateinit` and property accessors, default arguments, and Kotlin expressions in conditions and evaluation. It depends on the Kotlin language server and a Kotlin debug adapter, which are their own batch before U5.
8. **Speed:** a stop shows in under 200 ms; large collections load in pages; conditions are evaluated so that a hot loop stays usable, with a warning when one is slow.

What the Java debug adapter already gives and what needs work of our own is checked item by item when U5 starts; anything not possible is written here with the reason.

---

## 11. Editor shell, navigation and search

- **File operations**: create, open, edit, rename, move, delete (to trash), duplicate — across repos in a workspace.
- **Tabs and splits** with per-workspace layout persistence.
- **Navigation history**: back/forward across files and positions, per workspace, persisted across restarts.
- **Command palette** and fully keyboard-driven operation (rule P4):
  - Keymap presets: IntelliJ IDEA (default) and VS Code, each with Windows/Linux and macOS variants, mapped onto stable command IDs.
  - Import of existing VS Code `keybindings.json` and IntelliJ keymap XML; per-binding overrides; chord and multi-stroke bindings; conflict view before saving.
  - The palette searches commands, files, symbols, actions and settings from one entry point, and shows each command's current binding so users learn shortcuts as they go.
- **IDE feel (§1.3a)**: panels, tool windows and the editor share one workspace model. Switching workspace switches the whole context (open files, layout, run state, git state), not just a folder.
- **Search**:
  - Text/regex search scoped to: file, worktree, workspace, selected workspaces, or all.
  - Symbol search (Tier 0 index, upgraded by Tier 1 when active).
  - File name fuzzy finder across workspace.
  - Indexes are incremental (file watcher), built per worktree, shared between worktrees of the same repo where content is identical, throttled in economy mode, and stored in `cache/index/`.
- **Diff and review**: side-by-side and inline diffs, review mode for a branch vs base with comment notes stored locally.
- **Terminal**: integrated terminal (PTY via the daemon) — optional module, lazy loaded.
- The client side of all of this (components, screens, keymaps, focus, lean rules) is planned in §24.

---

## 12. Run manager (JVM services)

### 12.1 Run profiles

A run profile describes how to run one service:

- main class / Spring Boot app / Kafka Streams app / test task;
- JDK; resolved classpath (from cache) or build-tool task;
- JVM options (dev profile applied by default);
- environment and properties, **layered**, the weakest first: built-in defaults → shared by a folder → run setting → workspace → service group → ports and the like → this start only. Every layer can name secrets, which come from the keychain at launch and are never written to disk (ADR-0071);
- ports (auto-allocated to avoid clashes), dependencies (start broker / other services first);
- Kafka settings (bootstrap servers, group id suffix per developer, Streams `state.dir` isolation).

Profiles are kept in the ledger and shared as TOML files (`run.profile.export` / `import`) with secrets referenced, not embedded (ADR-0024).

### 12.2 Launch strategy

- Default: **direct launch** `java -cp <cached classpath> <main>` — no Gradle daemon kept alive.
- Fallback: build-tool task (`bootRun`, `exec`) when direct launch is not possible.
- Incremental compile before launch via build tool (supervised, then stopped by idle policy).

### 12.3 Dev JVM profile (default for local runs)

Applied as overridable defaults, never committed to the repo:

- JDK 25 LTS runtime when the service is compatible (per-service toggle to fall back).
- `-XX:+UseSerialGC`, capped `-Xmx`/`-Xms`, `-XX:MaxMetaspaceSize`, smaller `-Xss`, reduced `-XX:ReservedCodeCacheSize`, `-XX:TieredStopAtLevel=1`, heap shrink-on-idle settings.
- Compact object headers (JDK 25+).
- Shared class-data / AOT cache archive per dependency set, generated once and reused across services so read-only class data is shared between JVMs.
- Framework overrides (opt-out per profile): Spring lazy init, JMX off, web server off for pure Kafka workers, small thread pools; Kafka producer `buffer.memory` and fetch sizes reduced; Kafka Streams RocksDB cache and write buffers capped.

### 12.4 CRaC freeze

- Linux with a CRaC-enabled JDK: checkpoint an idle service to disk (frees RAM) and restore in milliseconds.
- Windows/macOS: freeze falls back to **stop + fast restart** using AOT/CDS caches.
- Optional Windows power mode: run JVM services inside WSL2 to gain CRaC and cgroup limits.

### 12.5 Run panel

- All running processes: services, LSPs, build daemons, broker, containers, agents — with state, uptime, RSS, CPU, ports, profile.
- Start/stop/restart/freeze individually or **by service group**.
- Live logs with search, level filter, structured log parsing (JSON logs), and jump-to-source from stack traces.
- Env/property inspector showing the effective value and which layer it came from.
- Memory hints: "heap 70% unused — lower `-Xmx`".

---

## 13. Kafka module

Built on `rdkafka` (librdkafka) — no JVM required.

- **Connections**: multiple clusters per workspace; PLAINTEXT, SSL/mTLS, SASL (PLAIN, SCRAM, OAUTHBEARER, GSSAPI/Kerberos); custom CA bundles; credentials in keychain.
- **Safety**: non-local clusters are **read-only by default**; producing or changing config on them requires explicit per-cluster opt-in and per-action confirmation; production clusters can be marked and colour-coded.
- **Topics**: list, search, describe, partitions, configs, create/delete (local or opted-in clusters).
- **Consume**: from beginning / offset / timestamp; filters; key/value/header views; JSON, Avro, Protobuf decoding via **Schema Registry**; export to file.
- **Produce**: templated messages, headers, keys; send to a topic from a saved collection; replay a file of recorded messages.
- **Consumer groups**: members, lag per partition, offset reset (guarded).
- **Streams**: topology visualiser from a running app's topology description; state store inspection where exposed.
- **Local broker**: one shared single-node broker (Redpanda dev mode or Kafka KRaft) as a supervised process or container, minimal resources, started on demand.
- **Topic-to-code links**: discover topic names in code (Tier 0 index) and link producers/consumers across repos ("who writes to `payments.v1`?").

---

## 14. Containers module

### 14.1 Architecture

```
UI Run panel (containers beside JVMs)
        │
Rust daemon → containers module (bollard)
        │
Docker-compatible API socket   ← the only thing we talk to
        │
Container engine (Podman / Docker Engine)
        │
Linux kernel: native (Linux) · small VM (macOS) · WSL2 (Windows)
```

The IDE is **engine-agnostic**: any engine that exposes the Docker API works.

### 14.2 Per-platform defaults

| Platform | Recommended engine | Notes |
|---|---|---|
| Linux | Podman (rootless, socket-activated) | Near-zero idle cost |
| macOS | Colima (Lima VM) | VM sized small (e.g. 1 CPU / 2 GB), started on demand |
| Windows | Podman machine on WSL2, or Docker Engine inside WSL2 | No Docker Desktop required |
| VDI without nested virtualisation | Remote engine (team dev host over TLS with client certificates) | SSH engine URLs are refused; forward the socket instead (ADR-0030) |

Licensing of each engine must be checked against company policy; the IDE never assumes Docker Desktop.

### 14.3 Behaviour

- Engine/VM started only when a container is needed; stopped when none run.
- Per-container memory/CPU caps; containers grouped with services in run groups.
- Compose file support (via engine compose or our own minimal parser).
- Logs, exec shell, ports, volumes, image pull with proxy/CA awareness.

### 14.4 To explore: containers with nothing else to install (product owner, 2026-12-21)

**Goal.** A person installs the app and containers work, on macOS, Windows and Linux, with nothing else to install, start or configure, and without leaving the app. Today (§14.2) the app finds an engine or guides its setup; this would make the app own it. The Docker API stays the only thing the module talks to, so an engine the person already has keeps working and is never replaced without asking.

**Decided (product owner, 2026-12-21): we own the orchestration and delegate the runtime.** No rewrite of `dockerd`, `containerd` or `runc`. The app, in Rust, owns everything around them: getting the engine, the small VM where one is needed, when it starts and stops, its memory, disk and processors, networking and ports, the proxy and CA, health, updates, and the whole interface.

**What to expect of "lean":** our own part can be very small, and that is a target (under 30 MB resident). Most memory, though, is the Linux VM and the containers themselves, which no orchestration code makes smaller. The real savings are in what we control: no VM while nothing runs, a minimal guest image, memory handed back to the system after a peak, a cap that follows what the containers need, only the engine parts in use started, and no always-on desktop app beside it.

**Options to compare** (versions, licences and limits to be checked when the exploration starts):

| Platform | Candidates |
|---|---|
| macOS | a small Linux VM on Apple's Virtualization framework that the app ships and controls (as Lima and Colima do); Apple's own open-source container tooling where the macOS version allows it |
| Windows | a private WSL2 distribution that the app imports, with the engine inside (§14.5); nothing visible in the person's other distributions |
| Linux | no VM: a rootless engine the app installs for the user, or the system's if present |

**Since then (looked up 2026-12-25, not tried):** Windows has WSL containers with an API for apps, generally available since 2026-09-29; Apple's `container` runs each container in a small VM of its own, wants macOS 26 for all of it and does not speak the Docker API. Both are candidates of the trial, which stands in the order between U6 and U7 (§20).

**On hold since 2026-12-25 (D-237); the plan and its measurements:** [`containers-plan.md`](containers-plan.md): one small Linux image of ours with Docker's open-source engine on every platform; `libkrun` on the Mac, a private WSL2 distribution on Windows, no VM on Linux; asleep when unused. Tried on the Mac the same day: ready in under 1 s, memory given back in 1 s, no confirmed row lost in 20 sudden kills (§7a there); Windows, Linux and Intel images are still to be tried.

**Questions it must answer:** which engine (Podman, or containerd with BuildKit and a Docker-compatible API) and its licence for shipping; download size and updates, pinned and checked by hash like JDT LS; cold start (target under 5 s), idle memory (target near zero: the VM stops by itself) and disk growth with a visible clean-up; file sharing speed into the VM; ports on localhost; Intel images on Apple silicon; corporate proxy, CA and registry; what needs administrator rights or is blocked by company policy, with the remote engine as the fallback; importing images from an existing engine. **Result:** a working spike on each platform, measured, then an ADR. Not before U5's screens work with existing engines.

**Prompt for when this work starts** (give it to the agent as it is):

> Read northstar §7, §14 and ADR-0030, then explore how this app can run containers with nothing else installed, on macOS (Apple silicon and Intel), Windows and Linux. We own the orchestration in Rust and delegate the runtime; do not write a container runtime or engine. Write no product code yet.
> 1. Check today's facts from primary sources, with links and dates: the engines (Podman, Docker Engine, containerd with BuildKit and a Docker-compatible API), the ways to run a small Linux VM on macOS, private WSL2 distributions, rootless mode on Linux; for each the licence for shipping it inside a commercial app, size, platforms and who maintains it.
> 2. Say plainly what is possible, what is not, and what needs administrator rights or is commonly blocked by company policy.
> 3. Build the smallest spike for the two best options on each platform you have a machine for. Measure: download and disk size, cold start to the first container, idle memory of the engine, the VM and our own part, memory given back after a load, file sharing speed with a Maven build, image pull through a proxy, Intel images on Apple silicon, stop and clean-up.
> 4. Compare with what people use now (Docker Desktop, OrbStack, Colima, Podman Desktop) on the same machine and the same measures. Mark anything not measured as not measured.
> 5. Recommend one design per platform with its risks, what happens when an engine is already installed, how it is updated and removed, and the fallback to a remote engine. Propose budgets for §4.3 and an ADR. Stop there and wait for the product owner.

### 14.5 To explore: WSL2 as a first-class place to work (product owner, 2026-12-21)

**Goal.** On Windows nobody leaves the app to use WSL2: they manage distributions and run their whole work inside one.

- **Manage:** whether WSL2 is there and what is missing, with a guided install (it needs administrator rights and perhaps a restart, so the app asks and explains); list, install, import, export, start, stop, set as default and remove distributions (removing says what is lost and asks for the name typed); memory, processor and disk use, and the limits in `.wslconfig`, changed only after showing the difference.
- **Work inside:** *Open folder* lists distributions beside Windows drives. The daemon runs **inside** the distribution and the window connects to it over the same local API, so git, search, file watching, builds, JDKs, language servers, tests, the debugger and terminals are all Linux-native. Reading a Linux project over the `\\wsl$` share from Windows is slow and misses file events, so it is not the way.
- **Around it:** a terminal in any distribution, services' ports reachable from Windows, paths translated when copied or opened, git identity and credentials taken over only when the person says so, the container engine of §14.4 in its own distribution.
- **Questions it must answer:** installing and updating the daemon in a distribution; one window with both Windows and WSL workspaces; supervising processes across the boundary (caps and idle stops of §7); sleep, and `wsl --shutdown` from outside; company policies that disable WSL.

**Decided (product owner, 2026-12-21):** the runtime is Microsoft's and stays so; we call it and never replace it. Ours is the first-class experience on top: managing distributions, and working inside one as if it were local.

**Prompt for when this work starts** (give it to the agent as it is, on a Windows machine):

> Read northstar §5, §7, §14.4 and §14.5, then explore first-class WSL2 support: managing distributions, and running our daemon inside one with the window on Windows. WSL itself is Microsoft's; do not rebuild any of it. Write no product code yet.
> 1. Check today's facts from primary sources, with links and dates: the `wsl.exe` commands and any official API, `.wslconfig` and per-distribution settings, networking modes, what installing needs (rights, restart, Store or not), what company policy can disable, and the licence terms for the distributions we would offer or import.
> 2. List every management action (§14.5) as possible, possible with limits, or not possible, and how each would be done without parsing text that changes with the language of Windows.
> 3. Spike: the Linux daemon started in a distribution, the window connected to it, one Maven repository opened. Measure: time to open, memory on both sides, search, git status, a build and the Java server against the same project on Windows itself and over the `\\wsl$` share; file events; a debugger and a service port reached from Windows; what survives sleep and `wsl --shutdown`.
> 4. Compare with how VS Code and IntelliJ work with WSL, and say what they do badly that we can do well.
> 5. Recommend the design, the order to build it in, the risks, and how it shares the engine of §14.4. Propose an ADR. Stop there and wait for the product owner.

The same shape, a daemon where the code is, later serves a remote Linux machine over SSH. It needs a Windows machine to build and test on.

---

## 15. AI layer

### 15.1 Provider abstraction

Two provider interfaces, so new AI tools plug in without redesign:

- **Completion provider** — inline/ghost-text completions.
- **Agent provider** — chat, tool use, multi-step tasks.

### 15.2 Providers

- **Claude Code, Codex and GitHub Copilot** as agents, each the vendor's own program with the person's own subscription, several accounts of one vendor side by side (ADR-0093). We write no agent of our own.
- **GitHub Copilot** for the code as one types: inline completions through GitHub's official Copilot language server and chat through the Copilot CLI's official ACP mode (D-073), each run as a supervised process, signed in with the user's own subscription.
- **Other agents** later through the **Agent Client Protocol (ACP)**, so subscription-based coding agents can be added with sign-in by the user.
- **One's own key or one's own model** (planned, U7i, D-334): an existing open agent, OpenCode first, run by us over ACP and pointed at a provider of the person's choice, Ollama on this computer included. The loop is theirs; the connection, the key, the tools, the questions and the rules are ours.
- The org can restrict which providers are allowed (policy, §17.4).

### 15.3 Tools exposed to agents

Read files, search index, read ledger slice, git operations (proposed, then confirmed), run profiles (start/stop/logs), Kafka read operations. Every agent action is recorded in the ledger with `actor: agent:<id>`. Destructive actions always need user confirmation. These tools are offered through the IDE's MCP server (ADR-0101), hooks are set once for all agents (ADR-0102), and servers the user or org adds are handed to every agent through the IDE (ADR-0104).

### 15.3a The agents' window (product owner, 2026-12-26, ADR-0093 to 0104)

Built in U7a unless said otherwise:

1. **Sessions.** A list: who asks, who works, the others by day. Running and old ones stay, can be searched and gone on with. (Lanes over time were tried and taken out, ADR-0096.)
2. **One session is a conversation** that reads well: words, steps as single lines that open to their difference or output, tasks and changed files on a shelf over the field; files, pictures and commands go along. When an agent is silent because its server cannot be reached, it says so.
3. **The code at the right, live**, in the real editor, with *Keep* and *Undo* for each block.
4. **Talk in the file.** Select, press a key, ask there. The answer stays at that line.
5. **The same from anywhere:** a failed test, a Kubernetes log, a Kafka message, a row of a database.
6. **Hooks (U7b)**, set once here and handed to each agent that has them: at the start (add the ticket, rules), before a command (allow, refuse, ask), after an edit (format, test), at the end (keep the transcript, tell someone).
7. **One window, two halves:** the agents, and the code with its tools. Either can be put away, one always stays; there is no mode (ADR-0098).
8. **A new session starts in the middle**, in one project or several, over the sessions that are live: what each does, and its question to answer there.
9. **What is left** of a plan stands in the status line, with a tab for each account; the memory of a session below its box.
10. **What was said can be taken back:** copy, change, go back, answer again, go on in a session of its own; files are put back only on one's word (ADR-0099).
11. **Things go along as things:** files, folders, lines, a method, a part of an answer, pictures; chips that open, from the tree, a tab, the editor, `@`.
12. **The list is put in order by the person:** own groups inside a project, branches below the session they came from, two sessions side by side (ADR-0100).
13. **What an agent makes can be seen and used:** a path in an answer opens the file, a picture is shown, a command has *Run* in a terminal of the app, and the agent reads that terminal when it was lent (ADR-0103).
14. **Long conversations:** beside a wide one stands a mark for each message of the person; pointing at it tells what was said and how the answer begins, a click goes there. It keeps to its end while an agent works, and to the line one reads once one went up.
15. **MCP servers in one place (U7c):** added once, there for every agent, with their state, who uses them and what for (ADR-0104); tried before they are added, one or several at once (D-308).

**Everything can be set** (*Settings › Agents*), everything can be locked by an organisation. A new feature of this layer comes with its setting.

From terminal programs that run several agents (herdr) we take ideas, not code: who works, waits or is done at one glance; agents go on when the window closes; agents may start agents.

**Swarm (design for U7e).** No agent of ours. The lead is any agent the person picks; it gets more tools through our MCP server (`propose_plan`, `check_workers`, `message_worker`, `get_result`); parts begin by themselves once the person agreed. The coordinator is plain code: a worktree for each worker, limits (three workers at first, time, tries, usage), all questions in one place, the rules of accounts, a state that outlives a restart, tests run by the IDE, a review by another agent, the person merges. The plan is agreed first. It is a switch, never the default.

### 15.4 Instruction files (layered)

| Layer | Location | Precedence |
|---|---|---|
| Org global | `settings/instructions/org/<org>.md` | lowest |
| One's own (ADR-0130) | `settings/instructions/own/*.md`, for chosen agents, projects and kinds of files | |
| Workspace / all repos | `<workspace>/.ide/instructions.md` | |
| Repo local | `<repo>/AGENTS.md`, else `.ide/agent.md`, `CLAUDE.md`, `.github/copilot-instructions.md`; not told to an agent that reads it by itself | |
| Session | set in chat | highest |

- Layers are merged in order; later layers override earlier ones.
- Org layers can mark rules as **locked** (cannot be overridden), for enterprise compliance.
- The effective, merged instructions are viewable at any time.

### 15.5 Commit rules engine

Declarative templates per org/repo, for example:

```yaml
commit:
  title: "{branch.ticket}: {summary}"
  summary_source: [jira.title, diff.summary]   # first available
  body: "{diff.bullets}"
  trailers:
    co_authored_by_agent: false
    signed_off_by: true
  ticket_pattern: "[A-Z]+-\\d+"
  max_title_length: 72
```

Tokens: branch name parts, ticket ID, ticket title (Jira via plugin), diff summary, author, date. Validation runs before commit; the agent drafts, the user approves.

### 15.6 Git agent window

The git panel (§9.3) hosts the agent: pull/push/rebase/merge/conflict resolution with a plan shown first, executed step by step, every step recorded. Built as *Ask Git* (ADR-0106): words or picked goals become a plan of a fixed list of goals; an agent never gives a command.

---

## 16. Plugin system

### 16.1 Three kinds of module

| Kind | Used for | Isolation |
|---|---|---|
| **Built-in** (Rust crates, compiled in) | Core first-party modules | In-process; still only use the public contract (rule M2) |
| **WASM plugins** (`wasmtime`, Component Model / WIT) | New features and third-party plugins | Sandboxed, capability-limited, hot-loadable, cannot crash the daemon |
| **Out-of-process plugins** (JSON-RPC over stdio) | Heavy or language-specific tooling (any language, including JVM) | Separate process under the supervisor |

Rust dynamic libraries as plugins are **not** supported (no stable ABI).

### 16.2 Manifest

```toml
[plugin]
id = "com.example.db-client"
version = "0.3.0"
api = "^1.2"          # plugin API version range
kind = "wasm"         # builtin | wasm | process

[activation]
on = ["panel:db", "command:db.connect", "file:*.sql"]

[permissions]
network = ["localhost:*", "*.corp.example:5432"]
secrets = ["db/*"]
fs = ["workspace:read"]
process = false

[contributes]
panels = ["db"]
commands = ["db.connect", "db.query"]
run_profile_types = []
ledger_events = ["db.query.executed"]
settings = "settings.schema.json"
```

### 16.3 Extension points

Commands, panels and views, status-bar items, editor decorations, language providers (Tier 0 grammars, Tier 1 LSP definitions), run-profile types, process types, ledger event types, settings schemas, AI tools, catalog providers (other git hosts), notification sources.

### 16.4 Compatibility guarantees

- Plugin API is versioned with semver; old major versions are bridged by adapters for a deprecation period.
- Each plugin owns a namespaced SQLite schema and migrations.
- Plugins communicate through the event bus and declared contracts only.
- A crashing or misbehaving plugin is disabled with a notification; the rest continue.
- Plugins are **lazy**: loaded only when an activation trigger fires.

### 16.5 UI plugins

Panels are web components mounted into declared slots, using shared design tokens and UI primitives from the UI kit, so plugins look native.

### 16.6 Distribution

Local install from file first; signed plugin packages; an org-hosted plugin index later (allow-listed by policy).

---

## 17. Security and enterprise readiness

### 17.1 Secrets

All tokens, passwords and keys live in the OS keychain. Config files and the ledger hold references only. Secrets are injected into child processes at launch and masked in logs and UI.

### 17.2 Local API

Bound to 127.0.0.1 only; random port; per-session token; origin checks for browser mode; no remote access unless explicitly enabled (future feature with mTLS).

### 17.3 Network

System proxy and PAC support; custom CA bundles (corporate TLS inspection) honoured by git, HTTP, Kafka and containers; full offline operation for everything except remote git/Kafka/AI.

### 17.4 Org policies (managed settings)

An optional policy file (deployable by IT) can: lock settings, allow-list AI providers and plugins, enforce locked instruction rules, enforce commit rules, disable telemetry or features, mark production Kafka clusters.

### 17.5 Privacy and telemetry

No telemetry by default. Optional, anonymous, opt-in diagnostics only. Crash reports are local files the user may choose to share.

### 17.6 Supply chain

Signed binaries and installers, reproducible builds where feasible, SBOM published per release, dependency audit (`cargo audit`, `cargo deny`, frontend equivalents) in CI.

### 17.7 Installation and updates

Per-user installer (MSI/MSIX on Windows, DMG on macOS, AppImage/deb/rpm on Linux), no admin required. Update channels: stable / beta; updates can be disabled or pinned by policy.

**Before the beta is given out** (security review, 2027-01-02). *Built 2027-01-02 (ADR-0147):* Git and agents start nothing in a folder that is not trusted. *Left:* newer versions of three dependencies, folders of the app readable only by their owner, checksums and licence notices with the release, and a closer look at the page's rights, the agents' code, containers, Kubernetes, Kafka, the updater, Windows and Linux.

**Plan for the beta, without an Apple developer account** (product owner, 2027-01-02; D-463, D-464). *Built 2027-01-02 (ADR-0146):* looking, getting, checking and putting in place, the panel, the settings, the packages for macOS and the lists. *Left:* name, address and key of the product owner, Windows and Linux, the repository of releases and the website.

- **Where.** Installers for macOS, Windows and Linux are files of GitHub Releases, in a public repository that holds nothing but releases, so that the repository of the code can be closed or opened by itself. Our website only links to them. The place of the update list is an address of our own website, so that the files can move later without a new app.
- **One click.** The IDE looks for a newer version at the start and once a day, and when asked (*Check for updates*). A quiet sign in the status line opens what is new, the size, and *Update and restart*. It fetches nothing before that click. The look sends no name, no id and nothing of a project.
- **How.** Tauri's updater. The list (`latest.json`, one for stable and one for beta) names version, notes, address and signature for each system. Each file is signed with a key of our own and checked before it is installed; that check cannot be switched off, and older versions are refused. What it replaces by itself: the app on macOS, the per-user installer on Windows, the AppImage on Linux. A `.deb` or `.rpm`, if we make one, only says that there is a new version, with a link.
- **The key.** Made by the product owner, with a password, kept in two places that are not this repository and not one computer alone. Whoever has it can send code to everyone; **if it is lost, no installed app can be updated again**. The app knows a second, spare public key from the first release on, so that a key can be changed.
- **The daemon goes along.** It is part of the same package and always has the version of the window. Before the restart: unsaved files are kept, and agents, runs and debug sessions at work are named with *Wait* or *Stop them and update*. Settings and data get a copy before a new version changes their form. When the new version does not start twice, the page of the old one is offered.
- **An organisation** can switch updates off, hold a version, or name an address of its own.
- **macOS without Apple's signature.** A downloaded app is refused at first: the person opens *System Settings, Privacy & Security, Open Anyway*. The website shows this in pictures. Companies can forbid it on their computers; then only a paid account (99 USD a year) helps. The app is at least signed *ad hoc*, else it counts as broken. *To be tried:* updates by the app itself should not be asked about again; whether a certificate of our own, the same for each version, stops macOS from asking for the keychain and the microphone after every update, as it does today after each build.
- **Windows without a certificate.** SmartScreen warns; the person goes on by *More info, Run anyway*. With Smart App Control on, it does not start at all. Ways out later: a certificate, Microsoft's Artifact Signing, or SignPath's free one, which wants the code under an open licence. One certificate for all versions, as trust grows with it.
- **Building.** macOS is built here. Windows and Linux are built and started by a workflow of GitHub Actions that only the product owner starts by hand, for a release and nothing else. This needs the product owner to lift rule 3 of `AGENTS.md` for that one workflow. The signing key is a secret of that workflow, behind an approval.
- **Parts, in order:** (1) name and bundle id are final, as a later change loses settings and keychain entries; (2) packages for macOS with the daemon in them, the updater, the page of an update, tried from one version to the next with a local list; (3) the release workflow for Windows and Linux; (4) the repository of releases, the website's download page, the first beta.
- **Exit:** on each system a person without admin rights installs from the website, and goes from one version to the next by one click with settings, sign-ins and sessions kept; a changed file, a wrong signature, an older version and a broken download are refused and said; a cut connection leaves the old version working. Installer at most 20 MB, or the budget is changed by an ADR: the daemon alone is 53 MB before packing on 2027-01-02 (budget 25 MB).

---

## 18. Engineering standards

### 18.1 Rust

- Edition 2024; `clippy` with pedantic lints (selected exceptions documented); `rustfmt` enforced.
- Errors: `thiserror` for libraries, typed error enums at module boundaries; no `anyhow` across public APIs.
- No `unwrap`/`expect` in production code (rule C1).
- Async: tokio; no blocking calls on async threads (enforced by review and lint where possible).
- `unsafe` forbidden except in isolated, reviewed, documented modules.

### 18.2 Frontend

- TypeScript strict mode; Biome for lint and format; bundle-size budget per panel (§24.6); no framework other than SolidJS in core UI; the refusal list in §24.6.
- Accessibility: keyboard reachability, focus management, ARIA roles, contrast checks.

### 18.3 Testing pyramid

| Level | Tooling | Scope |
|---|---|---|
| Unit | `cargo test`, Vitest | Pure logic |
| Property / fuzz | `proptest`, `cargo-fuzz` | Ledger parser, rule engines, path handling |
| Integration | Rust harness with real git, real processes | Module boundaries, supervisor, rebuild |
| End-to-end | Playwright against UI + daemon | Core user journeys |
| Performance | Criterion + perf-harness | Budgets in §4.3 |
| Platform | CI matrix: Windows, macOS, Linux | Every PR |

### 18.4 Process

- Trunk-based development, short-lived branches, required reviews.
- Conventional commits; semantic versioning; generated changelog.
- ADR required for any change to principles, rules, contracts, storage formats or budgets.
- Definition of Done: code + tests + docs + ledger events defined + budgets green + Windows verified.

### 18.5 Observability

Structured logs (`tracing`) with per-module levels, rotating files, a built-in diagnostics view (process tree, memory, recent errors), and a "collect diagnostics" bundle that excludes secrets and file contents.

---

## 19. Product quality standards

- **Feels like an IDE**: integrated project, run, git and search experience over one workspace model; never a bare editor (§1.3a, P1).
- **Keyboard-first**: every action reachable from the command palette and from a shortcut; IntelliJ IDEA and VS Code keymap presets so switching from either feels natural (P4).
- **Snappy and light**: interactions meet the §4.3 budgets on Ref-A; nothing stutters while background work runs (P2, P3).
- **Quiet by default**: no pop-up storms; notifications are grouped and actionable.
- **Predictable**: the same action behaves the same in every module; destructive actions always explain consequences.
- **Instant feedback**: anything over 100 ms shows progress; anything over 2 s is cancellable.
- **Consistent design system**: shared tokens, components and spacing; light/dark/high-contrast themes.
- **Explain degradation**: if a feature is unavailable on this machine, say why and what would enable it.
- **Onboarding**: first-run flow — connect GitHub, choose first workspace, pick repos, detect JDKs — under 3 minutes.

---

## 20. Phased build plan

Each phase ends with **exit criteria** that must pass on the Ref-A Windows device before the next phase starts.

### Build status (v0.21, 2026-12-18)

Order of work: the backend for each phase first, all UI at the end (it is designed with mocks first). The UI stage is planned ground up in §24 and built as phases U0–U8 below. Just before the UI stage, every built feature gets a smoke test on the product owner's own microservice; until then public services stand in for it. Items below are ~~crossed off~~ when built, tested and green in CI on Windows, macOS and Linux.

**Measured so far** (release build, CI Linux runner and a dev container):

| Budget | Target | Measured |
|---|---|---|
| Keystroke reparse p99, 5k-line file | ≤ 16 ms | 3 ms |
| Text search, 10 worktrees × 2,500 files, warm | ≤ 300 ms | 22–31 ms |
| Symbol search | ≤ 150 ms | ≤ 9 ms |
| File finder | — | 6–8 ms |
| Indexing 10 worktrees of one service (2,510 unique files, 62,520 symbols) | — | 2.5–3.1 s |
| JDT LS on a two-module Maven build: ready / first diagnostics cold / after warm restart | — | 2.5 s / 4.7 s / 3.8 s |
| `lsp.install` of JDT LS 1.40.0 (download, SHA-256, unpack): dev container / CI Linux, Windows, macOS | — | 2.3 s / 1.8, 3.9, 6.2 s |
| `jdk.install` of Temurin 21 (≈200 MB, then `java -version` runs): CI Linux / Windows / macOS | — | 7.5 / 13 / 30 s |
| Test discovery, 3,000 Java/Kotlin files, 36,000 tests: cold / warm (dev container, 4 cores) | — | 0.29 s / 0.06 s |
| Test run of one class, warm build caches (dev container): Maven / Gradle `--no-daemon` | — | 3.9 s / 8.3 s |
| Navigation on a fresh JDT LS (implementation, type, both hierarchies both ways, signature help): all answers | — | 2.6–3.6 s |
| Code changes on a running JDT LS (quick fix, two renames, two extracts, organise imports, format): all answers | — | 1.0–1.1 s |
| JDT LS, two-module sample: open to first completion, cold / warm restart (class-data archive) | ≤ 5 s / ≤ 3.5 s (proposed) | 3.1–3.3 s / 2.9–3.0 s |
| JDT LS, two-module sample: first diagnostics, cold / warm restart | — | 4.1–4.9 s / 3.1–3.2 s |
| 11 public Java/Kotlin services (up to 255 files, 10 modules, 449 tests): project model / test discovery cold, warm / first search with indexing / lenses per file | — | ≤ 13 ms / ≤ 52, ≤ 16 ms / ≤ 0.3 s / ≤ 31 ms |
| Run manager, 6 small HTTP services (dev container, 4 cores, 16 GB): group start / RSS per service / ready after spawn | typical service ≤ 200 MB | 0.7 s / 41 MB / ~0.1 s |
| Thaw by restart (no CRaC JDK), same ports | — | 0.11 s |
| Debugger: `debug.attach` to a running service and first breakpoint hit, JDT LS cold start included | — | ~4 s |
| `lsp.install` of JDT LS with the pinned Java debugger | — | 2.8 s |
| Typing (`doc.edit` p95, 3,000-line file, debug build) with Copilot completions in flight vs without | no measurable regression | ~20 ms vs ~19–20 ms |

The search budget is asserted on every push by a release CI job.

**Not yet verified** (code exists, not proven on real systems): Windows Job Object tree kill and memory caps (caps only warn on Windows today); the real OS keychains (tests use an in-memory store); real Maven and Gradle classpath runs on macOS (CI runs them on Linux and Windows); the real GitHub / GitHub Enterprise API and HTTPS token clones (tests use local fixtures); Kotlin through kotlin-lsp (no test runs it yet); language-server timings on a real Spring/Kafka service (public services could not be built in the build environment, so only their read-only checks ran; the LSP start-up targets are proposed, not confirmed); reading the real Windows registry (the walk is tested against a stand-in; the real one is only read on CI runners that may have no registered JDKs); downloads through a corporate proxy with its own CA; test discovery and runs on Windows and macOS (checked on Linux only while CI is paused); navigation and code-change commands on Windows and macOS, and through kotlin-lsp; git on macOS and Windows (Windows quoting of the rebase sequence-editor command is the main risk), GPG and x509 commit signing (SSH signing is tested), pushes to real GitHub remotes with tokens; the run manager on a real Spring Boot or Kafka service (the 200 MB target is checked on a small HTTP service only), CRaC freeze (no CRaC JDK in the build environment), the build-tool launch path on real builds, and the run manager and debugger on macOS and Windows (on Windows the governor does not yet measure the IDE's other processes); debugging a real Kafka consumer, and Kotlin breakpoints; the AI layer against the real Copilot language server and Copilot CLI (sign-in, completions, chat, proxy and GitHub Enterprise settings; tests use a stand-in that speaks both documented protocols), other real ACP agents, and the AI layer on macOS and Windows; Kafka OAuth (OIDC) against a real identity provider, a real Streams app's topology, real clusters beyond the build machine's Kafka 3.9.1 test broker, and the Kafka module's vendored OpenSSL and curl build on Windows and macOS; containers on a real engine beyond read-only calls (pulling images and running containers was not done in the build environment), real Podman, Colima and Podman machine starts on macOS, Docker Engine inside WSL2 and Podman machine on Windows, Windows named pipes, and a corporate CA inside the engine's VM (the module only explains the error today); all exit criteria on the Ref-A Windows device.

**Deferred from built phases:** WASM plugins and the WASM sample module; Tauri shell and browser UI frame; perf harness beyond the search test; cgroup limits on Linux; automatic economy mode from the governor; an app class-data archive for classpaths with class directories (pack the module's classes into a jar first, ADR-0024); launch-mode debugging (attach only today) and debug lenses as one command; Secret Service backend; licence and audit checks in CI; agent tools beyond file read and write (an MCP server for search, ledger, run and Kafka, §15.3), a terminal for agents, live push of chat updates, and turning a chat request into a git agent goal (ADR-0027, ADR-0028); Jira ticket titles for commit templates; Kafka: Kerberos (GSSAPI, needs the platform SASL library), Protobuf decoding (shown raw today), state store inspection, topic-to-code links through the Tier 0 index (a direct scan today), Redpanda and a containerised local broker (not built in Phase 8 either; a Kafka image can run as a container profile); live classpath reload into a running JDT LS; per-module Eclipse projects; terminals in a supervised pty-host that survives a daemon restart; containers: an interactive exec terminal (UI), SSH engines, compose `build`, `profiles` and `secrets`, image builds, putting the corporate CA into the engine's VM (ADR-0030).

**Smoke tests before the UI stage** (run on the product owner's machine and services, after Phase 8):

1. Every built feature on the product owner's own microservice, end to end.
2. Completion timing on a big Spring/Kafka service: open to first semantic completion, cold and after a warm restart, against the proposed 5 s / 3.5 s targets (ADR-0021). It needs the service built, which the build environment may not do.
3. Kotlin through kotlin-lsp on a Kotlin Kafka Streams service.
4. Git on real remotes: push, pull and force-with-lease against GitHub or GitHub Enterprise with a token, identity rules on the real org layout, and GPG or x509 signing if the company uses them.
5. Windows and macOS runs of everything checked on Linux only while CI is paused.
6. The run manager on real Spring Boot and Kafka services: a service group within the budget, each service at or under 200 MB with the dev profile, the build-tool launch path, and the governor's freeze proposal (ADR-0024).
7. A breakpoint hit in a running Kafka consumer, with variables and evaluate (ADR-0025).
8. CRaC freeze and restore on a CRaC-enabled JDK, if the team uses one.
9. Copilot with the product owner's own subscription: sign-in, inline completions while typing in a big file, chat through the Copilot CLI, and behind the corporate proxy or GitHub Enterprise if used (ADR-0027).
10. Kafka against the team's real clusters: Avro from a secured cluster through the corporate CA with the team's SASL or OAuth set-up, lag and a dry-run reset on a real group, the topology of a real Streams service, topic-to-code links across the team's repositories, and the local broker with a Kafka distribution (ADR-0029).
11. Containers on the team's machines: Postgres and Redis started from profiles or the team's compose file beside the JVM services in one run group, on Windows through WSL2 without Docker Desktop and on macOS through Colima or Podman machine, image pulls through the corporate proxy and registry, and the engine's VM stopping by itself once no container runs (ADR-0030).

**Waiting for the UI stage** (planned in §24, built in phases U0–U8): UI kit and design system; layout, tabs, splits; command palette; keymaps (presets, import, overrides); CodeMirror 6 editor surface; catalog, repo dashboard and Estate screens; diff viewer and terminal panels; the Git panel (changes with hunk and line staging, log graph, branches, stashes, the three-way conflict editor, the visual interactive-rebase editor, identity settings, undo list); the history timeline, notes and daily update view; the Run panel (processes, logs with level filter and jump to source, the env inspector with layers, memory hints, group actions, the governor's proposals); the debugger (breakpoint gutter with conditions and logpoints, call stack, variables, watches, debug console); the AI layer (Copilot sign-in with the device code, ghost-text completions with accept and partial accept, the chat panel with agent picker, tool calls and permission questions, the merged instructions view with locked and refused sections, the commit message draft and rule check in the commit box, the git agent's plan with confirm, step, continue and cancel); the Kafka panel (cluster profiles with the production colour and write opt-in, topic list and details, the message browser with filters, decoded views and export, the producer with templates, headers and saved collections, groups with lag and the reset preview, the topology diagram, topic-to-code links, the local broker's controls); containers in the Run panel (the engine and its setup assistant, profiles, the list with ports and health, logs, an exec terminal, stats, images and pulls, compose projects, containers inside run groups). The backend commands they need already exist.

### Phase 0 — Foundations (kernel)

**Goal:** the bones everything else stands on.

- ~~Cargo workspace, CI matrix (Windows/macOS/Linux), ADR process.~~ Perf harness: search budget test only.
- ~~Core kernel: lifecycle, module registry, settings, secrets.~~
- ~~API gateway (JSON-RPC over WebSocket), auth token.~~ Tauri IPC waits for the UI stage.
- ~~Event bus; state store with migrations; ledger with segments, checksums, snapshots, replay.~~
- ~~Supervisor v1: launch, logs, idle policies, orphan cleanup.~~ Limits: Unix rlimits and Windows Job Objects built; cgroups deferred; Windows not verified.
- ~~Plugin host v1: built-in modules with lazy activation and permissions.~~ WASM modules deferred.
- Tauri shell + browser mode with an empty UI frame. (UI stage)

**Exit criteria:** delete `state.db` and caches → full state rebuilt from ledger; supervisor runs, caps and kills a test process tree with no orphans after a forced IDE crash; WASM sample plugin loads lazily and is denied an unpermitted capability; idle budget met.

### Phase 1 — Workspaces and repositories

- ~~Workspaces (create, switch, settings overrides).~~
- ~~GitHub / GitHub Enterprise catalog sync with PAT in keychain.~~
- ~~Bare partial clones, worktree creation, decision flow (§8.3), service groups.~~
- ~~Repo dashboard and Estate data.~~ Screens wait for the UI stage.
- ~~Worktree removal with safety rules; ghost refs; drift checks; restore.~~

**Exit criteria:** catalog of 170+ repos lists in ≤ 50 ms; cloning a 6-repo service group in one action; worktree removal blocked when unpushed work exists; ghost ref restore works after remote changes.

### Phase 2 — Editor shell and Tier 0 intelligence

- UI kit and design system; layout, tabs, splits, command palette, keymaps (IntelliJ IDEA and VS Code presets, import, overrides). (UI stage, Phase U1)
- ~~File operations; navigation history; open documents with edits.~~ CodeMirror 6 editor waits for the UI stage.
- ~~tree-sitter Java/Kotlin: highlighting, outline, folding, symbol index.~~ Added: ~~Tier 0 go-to-definition across repositories (import resolution, ADR-0012).~~
- ~~Trigram text search and symbol search across worktrees and workspaces.~~
- ~~Diff backend; integrated terminal (lazy module).~~ Diff viewer and terminal panel wait for the UI stage.

**Exit criteria:** a user switching from VS Code or IntelliJ can pick that keymap preset and use their usual shortcuts for the core loop (open, navigate, search, run, commit); keystroke p99 ≤ 16 ms on a 5k-line file; cross-workspace search ≤ 300 ms warm; editor fully usable with zero JVMs running.

### Phase 3 — Java/Kotlin Tier 1, toolchains and builds

- JDK manager: ~~detect installed JDKs; per-repo selection~~ (ADR-0014); ~~per-user download and install of Eclipse Temurin, no admin; JDKs that Windows installers record in the registry~~ (ADR-0017).
- ~~Installing JDT LS for the user (pinned release, checked SHA-256)~~ (ADR-0017). ~~Kotlin's server the same way~~ (ADR-0062).
- ~~Gradle/Maven import as supervised processes; classpath cache.~~ Added: ~~links between repositories that build each other's artifacts~~; ~~plugin API 1.2 one-off jobs under the supervisor~~ (ADR-0015).
- ~~JDT LS and Kotlin LSP lifecycle: start on open, stop on idle, warm restart.~~ Added: ~~plugin API 1.3 stdio services under the supervisor; JDT LS fed from the cached classpath with no build import (ADR-0016)~~. Kotlin runs only when kotlin-lsp is installed and is not tested yet.
- Full editing features (§10.3): diagnostics, definition, references, hover and completion are wired (backend). Navigation: ~~go to implementation and type, call and type hierarchy, signature help~~ (backend, ADR-0019). Code changes: ~~quick fixes, rename, extract variable/method, organise imports, format from the repository's EditorConfig and Eclipse profile, run lenses for tests and mains~~ (backend, ADR-0020). All checked against JDT LS on Linux only; Kotlin untested. Mains are found and launched by the run manager (`run.detect`, `run.start`) and debugged with `debug.attach` (Phase 5).
- Test discovery and execution (§10.4): built and checked on Linux only (ADR-0018), with plugin API 1.4 to follow and stop long jobs. Crossed off once Windows and macOS are checked (CI is paused for now). Kotest specs are found too (ADR-0021).
- ~~Economy mode for language servers: one Tier 1 server, 3-minute idle, 768 MB JDT LS heap~~ (backend, setting `resources.economy`, ADR-0021). Automatic detection of low resources comes with the governor in Phase 5.
- Exit check (ADR-0021): economy mode with one server and idle stop with a faster warm restart pass against the real JDT LS on the two-module sample; read-only checks pass on 11 public Java and Kotlin Kafka Streams services. Still open, now on the pre-UI smoke-test list: completion timings on a big Spring/Kafka service (needs building it), Kotlin through kotlin-lsp, and the proposed start-up targets.

**Exit criteria:** opening a Java file in a Spring/Kafka service gives semantic completion within the cold-start target; LSP stops after idle and warm-restarts faster than cold; economy mode limits to one Tier 1 server.

### Phase 4 — Git operations, identities and ledger features

- ~~Full git feature set (§9.1) with safety rules~~ (backend, ADR-0022): status, diffs as files/hunks/lines, log with graph lanes, show, blame, branches, tags, stashes, submodules; stage, unstage and discard by hunk and line; commit and amend; branch create/rename/delete; fetch, pull (ff/rebase/merge), push with force-with-lease only; stash; cherry-pick, revert, merge, rebase (interactive from a todo, no editor), continue/abort/skip, conflict resolution; tags; submodule update. Destructive operations preview what is lost and need `confirm`; every ref-moving operation is in the ledger with before/after SHAs and undo where git allows. Clone and worktree checkout were built in Phase 1.
- ~~Identity store with precedence rules and guard rails~~ (backend, ADR-0022): repo > group > org > host > any host, a worktree pin above all; applied with `extensions.worktreeConfig`, never global; commit and push blocked with a one-command fix; push also blocks commits made under the user's other emails, with a rewrite as the fix.
- Git panel (manual operations first). (UI stage)
- ~~Ledger timeline, work notes and daily update (template-based)~~ (backend, ADR-0023): timeline by workspace, repository and ticket; notes, next steps and blockers; daily update by local day through a template.
- Exit check: all three criteria pass as tests through the kernel on Linux (`mod-git` `exit_check`, `mod-history` `daily`): wrong identity blocked and fixed in one command; interactive rebase that reorders, squashes, rewords and drops, then an `edit` stop; merge and rebase conflicts resolved by text and by taking a side; a daily update from a day of real git events and notes, the same after a restart. macOS, Windows and the Ref-A device are not checked (CI paused).

**Exit criteria:** commit with wrong identity is blocked with a one-click fix; interactive rebase and conflict resolution work end to end; daily update generated from a day of real ledger events.

### Phase 5 — Run manager and debugging

- ~~Run profiles with layered env/properties and secret injection~~ (backend, ADR-0024): profiles and layers in the ledger, shared as TOML; secrets from the keychain at launch only.
- ~~Direct `java -cp` launch from cached classpath; build-tool fallback~~ (ADR-0024). The build-tool path is not checked on real builds yet.
- ~~Dev JVM profile; shared class-data/AOT archives; resource governor with admission control~~ (ADR-0024). The app archive applies to jar classpaths only (the JVM refuses class directories); the JDK's own archive applies to all.
- CRaC freeze on Linux; ~~stop/fast-restart fallback elsewhere~~ (ADR-0024). The CRaC path is built but not checked (no CRaC JDK here).
- Run panel (UI stage); ~~service groups; logs; process list and memory hints~~ (backend); ~~DAP debugging and attach~~ (backend, ADR-0025, through the java-debug bundle in JDT LS).
- Exit check: the 6-service group, the budget, the freeze proposal and a breakpoint hit in a running service pass as tests through the kernel on Linux (`mod-run` `exit_check` and `debug`). A real Spring/Kafka service at 200 MB and a real Kafka consumer are on the pre-UI smoke-test list; macOS, Windows and the Ref-A device are not checked.

**Exit criteria:** start a 6-service group on Ref-A within the memory budget; typical service ≤ 200 MB under dev profile; governor proposes a freeze instead of overcommitting; breakpoint hit in a running Kafka consumer.

### Phase 6 — AI layer

- ~~Provider abstraction~~ (backend, ADR-0027): completion and agent providers as data, org allow-list. ~~Copilot inline completions via the official language server~~, latest request wins. Chat goes through the Copilot CLI's official ACP mode instead of the language server (ADR-0027).
- ~~Layered instruction files with locked org rules~~ (backend, ADR-0027).
- ~~Commit rules engine; AI-drafted commit messages~~ (backend, ADR-0028).
- ~~Git agent with plan → confirm → execute~~ (backend, ADR-0028); the window in the git panel waits for the UI stage. Added: ~~plugin API 1.5 module-to-module calls with agent attribution~~ (ADR-0026).
- ~~ACP integration for additional agents~~ (backend, ADR-0027): sessions, prompts, updates, permission questions, file read and write confined to the worktree.
- Exit check: all three criteria pass as tests through the kernel on Linux against a stand-in server (`mod-ai` `latency`, `git_agent`, `chat`): typing p95 the same with completions in flight; an agent-proposed rebase confirmed and run step by step with `ai.plan.*` and `git.*` rows as `agent:git` under the plan id; a locked org section survives a repository `AGENTS.md`. The real Copilot server and CLI, macOS, Windows and the Ref-A device are not checked.

**Exit criteria:** completions appear without measurable editor latency regression; agent-proposed rebase executes step by step with ledger entries; locked org rule cannot be overridden by a repo file.

### Phase 7 — Kafka module

- ~~Cluster connections with enterprise auth; read-only-by-default safety~~ (backend, ADR-0029): TLS with a corporate CA, mTLS, SASL PLAIN and SCRAM, OAUTHBEARER (OIDC), secrets in the keychain; production marked and coloured; writes need a per-cluster opt-in and a confirm, the cluster's name on production. Kerberos is not built yet.
- ~~Topics, consume/produce, Schema Registry decoding, consumer group lag~~ (backend, ADR-0029): consume from latest, beginning, end, offset or time with filters and export; produce with templates, headers and saved collections; replay of an export; Avro and JSON through the registry (Protobuf shown raw); lag per partition and guarded offset resets.
- ~~Streams topology visualiser~~ (backend: parsed from text, a run's log or a local URL, returned as a graph and Mermaid); ~~local broker management~~ (a user-chosen Kafka distribution as a supervised KRaft broker; Redpanda and containers in Phase 8).
- ~~Topic-to-code links across repos~~ (backend, a direct scan of the workspace's worktrees).
- Real broker check (`mod-kafka` `real_broker`, run with `KAFKA_TEST_HOME` set to a Kafka distribution; Kafka 3.9.1 on loopback): the module's local broker starts in ~2 s; topic create with settings, describe, configs, produce, consume with filters, offset commit, lag, listing groups and delete work; a second broker with SASL PLAIN, SCRAM-SHA-256 and SCRAM-SHA-512 over TLS from our own CA and an mTLS listener accepts the right credentials and certificate and refuses a wrong password, an unrelated CA and a missing client certificate with errors that say so.
- Exit check: all three criteria pass as tests through the kernel on Linux (`mod-kafka` `exits` and `kafka`): the broker TLS handshake against a generated corporate CA (refused with another CA), Avro consumed from the mock cluster and decoded through a registry behind that CA, produce refused on a production cluster until opted in and confirmed by name, and the topology read from a running program's log. A real secured broker, SASL, admin operations, a real Streams app, macOS, Windows and the Ref-A device are not checked.

**Exit criteria:** consume Avro messages from a secured cluster via corporate CA; production cluster blocks produce without opt-in; topology of a running Streams app rendered.

### Phase 8 — Containers module

- ~~Engine-agnostic bridge (`bollard`); per-platform engine setup assistant~~ (backend, ADR-0030): any Docker-API engine found in a fixed order (setting, configured VM, `CONTAINER_HOST`/`DOCKER_HOST`, Podman before Docker sockets, macOS VM sockets, Windows named pipes); the assistant gives each platform's free engine and never assumes Docker Desktop.
- ~~On-demand engine/VM lifecycle; caps; compose support; containers in run groups~~ (backend, ADR-0030): Podman service, Podman machine, Colima, Docker Engine inside WSL2 or the team's own commands, started when a container is needed and stopped after `containers.idle_stop_seconds` (300) with none running, only if the IDE started it; 512 MB / 1 CPU caps with no extra swap and loopback ports by default; profiles with readiness, logs, exec, stats and pulls with registry logins from the keychain; a compose subset (`build` refused, unsupported keys listed); `run.group.start` starts a group's containers before its JVMs.
- ~~VDI fallback to remote engine~~ (backend): TLS with a CA and client certificate; SSH is refused with a hint to forward the socket.
- Exit check: through the kernel on Linux against a fake engine that speaks the Docker API (`mod-containers` `containers`): a Postgres container from a profile and a real JVM service start in one run group, containers first, and stop together; an engine started on demand by a `command` VM stops by itself after the idle time. A remote engine over mTLS is checked against an OpenSSL server (`remote`), and read-only calls against a real Docker Engine 29.10.1 (`real_engine`, run with `CONTAINERS_TEST_HOST`). Real pulls and containers, Windows with WSL2, macOS and the Ref-A device are not checked (smoke test 11).

**Exit criteria:** Postgres/Redis container started beside JVM services on Windows via WSL2 without Docker Desktop; VM stops when no containers run.

### UI stage — how the phases work

The UI stage turns the built backend into the product, one phase at a time (§24). Every UI phase follows the same rules: screen mocks for its screens are agreed with the product owner before they are built; the backend commands it needs exist or are named under *backend gaps*; no screen holds feature logic; the exit check passes as automated tests (Vitest for UI units, Playwright end-to-end in browser mode against a test daemon) plus the budgets measured where stated; local checks only while CI is paused; stop and report at the end of each phase (`AGENTS.md`).

### Phase UD — Design language and layout spike (added 2026-12-18, D-103)

- **Why first:** the product owner wants to agree the look and the layout model before building screens. Runs on mock data in browser mode; no daemon, no Tauri yet.
- **First pass rejected (2026-12-18):** floating rounded cards, gradients, a sparkle agent icon and status dots read as generic AI output. Replaced by the design guide `docs/ui.md`, based on the product owner's boxy reference prototype.
- **Built:** `app/ui` (Vite, SolidJS 1.9, TypeScript strict, Biome); the design guide `docs/ui.md`; design tokens in one file and the one-colour OKLCH theme generator (accent from the seed, fixed graphite or paper neutrals) with dark, light and system modes and density (compact, cozy) chosen live from an Appearance popover; the layout engine (views, stacks, splits with resizable gutters, arrangements per workspace saved locally, move, split, dock, close, drag a tab to any stack, empty dock targets shown while dragging); workspace switching; the summon bar (files, views, commands, workspaces, "ask the agent") with key hints; Lens; the phone layout; mock views: work rail, files, editor with agent presence and a pending agent hunk, structure, agent session, trail, terminal, services, problems.
- **Measured (production build, not a budget run):** first-screen JavaScript 23 KB gzip; each view chunk 1.1–1.5 KB gzip; CSS 4.5 KB gzip.
- **Not done here:** real data (daemon RPC is U0), keymap presets, accessibility pass, tests, Tauri shell, light-mode review of every view, the high-contrast theme (U1), a check of every view against the `docs/ui.md` checklist at phone width.
- **Second pass (2026-12-18), signed off by the product owner:** the seed tints the whole theme; one command palette with prefix modes replaces the search dialog and the appearance panel; menus never spill past the window; bulk accept and reject of agent changes.
- **Exit:** passed 2026-12-18 (look signed off). Next: U0 with production code, the mock data replaced by the daemon.

### Phase U0 — Shell spike and the editor gate

- **Entry:** Phases 0–8 backend on main; D-091 and D-092 still proposed.
- **Scope:** `app/shell-tauri` (window, single instance, starts or attaches to the daemon, hands over URL and token); `app/ui` skeleton (Vite, SolidJS, TypeScript strict, Biome); the RPC client with `events.subscribe`; an `EditorSurface` on CodeMirror 6 that opens a 5,000-line Java file through `doc.open`, sends edits through `doc.edit` and colours it from `doc.tokens`.
- **Backend gaps:** a way for the shell to start the daemon or attach to one already running and get its URL and token (`doc.tokens` already takes a line range).
- **Exit:** on Linux, and on Windows with WebView2 if a machine is available: total idle footprint with one workspace ≤ 200 MB, cold start to an editable file ≤ 1.5 s, keystroke-to-paint p99 ≤ 16 ms on the 5,000-line file, shell binary ≤ 15 MB, first-screen JavaScript ≤ 250 KB compressed. Numbers recorded in the build status. If any budget fails, stop and write an ADR comparing a native surface (§24.1 option B) before U1. If all pass, the product owner confirms D-091 and D-092.

**U0 status (2026-12-18): done; measured on macOS only; D-091 and D-092 confirmed by the product owner.**

- **Built:** `app/shell-tauri` (Tauri 2: window, native folder picker, single instance; finds the daemon through `run/api.json` or starts the `daemon` binary next to it; injects the endpoint before any script runs; `tauri.conf.json` generated from `core-product`); the RPC client (`app/ui/src/core/rpc.ts`: authentication, timeouts, `events.subscribe` kept across reconnects, backoff, module commands through `plugin.invoke`); the `EditorSurface` on CodeMirror 6 (`app/ui/src/editor/`) opening files through `file.read` and `doc.open`, sending ordered, versioned `doc.edit`s with a resync on a stale edit, colouring from `doc.tokens` for the lines in view and mapping colours through edits, saving with `doc.save`; real workspaces from *File: Open folder* and a welcome list when none is open (no sample data ships, D-111); the file tree through `file.list`; Go to file through `search.files`; Go to line; a status line with the daemon state and cursor; an empty centre with next steps; *Developer: Measure typing latency*.
- **Measured (release build, macOS 15 on Apple silicon):**

| Budget | Target | Measured |
|---|---|---|
| Shell binary | ≤ 15 MB | 5.9 MB |
| First-screen JavaScript, compressed (shell + editor chunk + CSS) | ≤ 250 KB | 128 KB (27 + 97 + 4) |
| Editor chunk (CodeMirror), compressed | ≤ 100 KB | 97 KB |
| UI assets shipped, uncompressed | ≤ 3 MB | 412 KB |
| Total idle footprint (physical footprint: shell 23, WebKit content 61, GPU 28, networking 8, daemon 4.7 MB) | ≤ 200 MB | ~125 MB |
| Webview and UI idle memory | ≤ 120 MB | ~120 MB (at the limit) |
| Cold start to page loaded, daemon started by the shell: first launch / repeat launch | ≤ 1.5 s | 1.29 s / 0.50 s |
| Keystroke to paint, 5,000-line Java file, 200 keystrokes through `doc.edit` (dev build, Chromium browser pane) | p99 ≤ 16 ms | p50 8.3, p95 9.3, p99 9.8, max 14.7 ms |
| Daemon binary (release) | ≤ 25 MB | **33.5 MB, over budget** (backend; mostly statically linked native libraries) |

- **Not verified:** Linux (WebKitGTK) and Windows (WebView2) runs; keystroke latency inside WKWebView (the command exists; run it in the window); cold start to an *editable file* (measured to page loaded; opening a file adds one `doc.open`); idle footprint with a real file open in the window (measured with the sample workspace); macOS "summed RSS" is 244 MB, so the budget method needs agreeing (D-109).
- **Deferred:** Vitest and Playwright tests (held until a batch of deliverables lands, at the product owner's request); bundling and signing; what happens to a daemon the shell started when the window closes (it keeps running today); symbols in the palette (`@`, `#`, held back until U2); the terminal, agent, run, problems and structure views (their phases); the daemon's 33.5 MB size.
- **Found:** module commands are reached through `plugin.invoke` (D-106); the daemon build needs `cmake` on the machine.

### Phase U1 — UI kit, layout, commands and keymaps

- **Entry:** U0 passed and D-091 confirmed; mocks agreed for the main window, palette, settings and keymap editor.
- **Scope:** design tokens and light, dark and high-contrast themes; primitives (virtualised list and tree, tabs, splits, inputs, menus, dialogs, toasts, SVG icon sprite); the main window layout with tool window stripes and status bar, persisted per workspace; focus manager; the command registry with `when` contexts; the palette; keymap presets (IntelliJ IDEA and VS Code, Windows/Linux and macOS), overrides, chords, VS Code and IntelliJ import, conflict view; the settings screen with org-locked values; notifications.
- **Backend gaps:** keymap and layout storage per user and workspace (settings or a small projection).
- **Exit:** every command reachable from palette and keys; a user picks either preset and drives open, navigate, search, run and commit by keyboard (Phase 2's keymap criterion); palette ≤ 50 ms per keystroke; screen-reader names and focus order checked on every primitive.

**U1 status (2026-12-18): U1a and U1b built (U1b layout agreed in text by the product owner).**

- **U1a built:** the keymap engine (`app/ui/src/core/keymap.ts`): IntelliJ IDEA (default) and VS Code presets with macOS and Windows/Linux variants as data on stable command ids, two-stroke chords with a status-line hint, IntelliJ's double Shift, `when` expressions over context keys (`editorFocus`, `workspaceOpen`, `lens`, `phone`), user overrides with `-command` removal, and conflict detection; *Preferences: Keymap*; the focus manager (F6 / Shift+F6 cycle stacks, Esc returns to the editor or leaves Lens, roving focus and arrow keys in tab strips); a high-contrast theme and *Match system* following the OS contrast setting; preferences (keymap, overrides, theme) stored in the user's daemon settings and loaded on every connect, with org-locked keys refused and explained; notifications (at most three toasts, errors sticky, history in the palette, unread count in the status line); one virtualised list, with the file tree rebuilt on it (↑ ↓ ← → Enter Home End, `tree`/`treeitem` roles); key caps everywhere from the active keymap.
- **Checked by hand in the browser:** double Shift, ⌘⇧A, ⌘1 (IntelliJ); ⌘K Z chord with hint, Esc leaving Lens (VS Code); the preset stored in the daemon and reloaded.
- **U1b built:** *Settings* as a view (⌘, / Ctrl+Alt+S): sections (Appearance, Keymap, Advanced, Organisation), search, inline controls, values the organisation set shown with a lock and not editable, every other daemon setting editable as a value; *Keymap* as a view (⌘K ⌘S, or the keyboard icon in the status line): preset choice, search by command or key, *Change* records one or two strokes and shows clashes before saving, *Remove*, *Reset*, a *Conflicts* filter, import of VS Code `keybindings.json` and IntelliJ keymap XML for the commands that have an equivalent (the rest are counted and reported). Also from review: the status line uses icons (connection, keymap, notifications) with text only when something is wrong and no product names; the file tree follows the open file (opens its folders and selects it), and a *Select opened file* button on the Files tab does it on demand (views can now put command buttons in their stack header).
- **Checked by hand:** the tree reveal, ⌘, opening Settings, the keymap editor listing commands and recording ⇧⌘P with its clash shown; import was not tried with real files.
- **Review fixes (2026-12-18):** Settings and Keymap open as full pages when no folder is open; the palette opens exactly over a centred search field; more inner padding in side panels and a 200 px minimum stack width; stack menus open rightward near the window's left edge.
- **Gaps:** arrangements are kept per window in local storage, not in the daemon (D-113); a screen-reader pass on every primitive; menus and dialogs as kit primitives (menus exist inline in stacks); tests.

### Phase U2 — Editor, navigation, search and terminal

- **Entry:** U1 done; mocks for editor, project view, search, problems, diff and terminal.
- **Scope:** the full editor (tabs, splits, gutter, breadcrumbs, folding, outline, completion, hover, signature help, diagnostics, quick fixes, refactors with edit sets, formatting, run lenses (✓ gutter icons for tests, 2026-12-19)); navigation history and go to definition, implementation, type and hierarchies; the project view across repos; search everywhere, find in files, file finder, symbol search; problems view; diff viewer; terminal panel.
- **Exit:** Phase 2 and Phase 3 exit criteria pass end to end through the UI; open file ≤ 100 ms; keystroke p99 ≤ 16 ms with a language server running; editor fully usable with zero JVMs running.

**U2 status (2026-12-19): closed** (U2a, U2b, U2c and the closing batch below built; exit budgets measured below). Earlier: **U2 status (2026-12-18): split. U2a built (editor features from the daemon's `doc.*` commands, views whose look was agreed in the prototype). U2b (language-server features: completion, hover, signature help, go to definition and the rest, quick fixes, refactors) and U2c (search, diff, terminal; their mocks are not agreed yet) are next.**

- **U2a built:** syntax issues from tree-sitter shown in the editor (wavy underline, message on hover), refreshed after every edit (`doc.edit` returns a count; the list comes from `doc.issues`); folding from the daemon's ranges (`doc.folding`) with an SVG gutter chevron and the standard fold keys, no grammar in the UI (D-092); the *Structure* view (`doc.outline`, follows the cursor, virtualised, click to go there); `@` symbols in the palette; the *Problems* view across the open files, grouped by file, click to open at the line; a problem count in the status line; going to a line of a file that is not open yet; keys: IntelliJ ⌘7 / Alt+7 Structure, ⌘6 / Alt+6 Problems, ⌘F12 / Ctrl+F12 file symbols; VS Code ⇧⌘M Problems, ⇧⌘O file symbols; reopening a view brings it forward where it is (a view opens in its home stack only the first time).
- **Checked by hand in the browser:** a broken line shows two marks, the count, and both problems in the tray; Structure lists the 5,000-line file's 556 symbols; fold chevrons in the gutter.
- **Found:** documents opened by a page that was reloaded stay open in the daemon (no close when a connection ends): a backend gap; the editor chunk is now 98.7 KB compressed, at its 100 KB budget (folding pulls part of `@codemirror/language`); the second launch of the shell still exits without a word (the single-instance plugin ends it before our code runs).

- **U2b, first slice (2026-12-18):** Java files start Eclipse JDT LS on demand through the daemon (`lsp.open`; the server runs under the supervisor's memory cap and idle stop); when it is not installed, a notification and the status line offer the install (about 50 MB, `lsp.install`, hash-checked) and nothing is downloaded without the person's click; the full text goes to the server after edits (`lsp.change`, debounced 350 ms); server diagnostics (errors, warnings, info) are merged with the syntax issues in the editor, Problems and the status count; hover shows the server's text. Checked: the install prompt with no server installed. Not checked yet: diagnostics and hover against a real JDT LS (needs the download). **Over budget:** the editor chunk is 103.2 KB compressed (budget 100 KB); a decision is needed (raise the editor chunk budget, or load language-server features as their own chunk). Next: completion (`@codemirror/autocomplete`, its own lazy chunk), signature help, go to definition and the rest, quick fixes, rename, format.

- **U2b, language-server control (2026-12-18):** the status line always shows the Java language server's state once a Java file was opened (not loaded, starting, ready, stopped, not installed, installing, failed); clicking it opens its actions (start, stop, which frees its memory at once, restart, install); *Java: Start / Stop / Restart language server* in the palette. Checked: ready, then Stop ends the JDT LS process and shows stopped. Found: a clean JDT LS shutdown takes a few seconds and the UI shows the old state until it ends (a *stopping* state is a small follow-up); the daemon's own idle stop is not yet pushed to the UI (it needs an `lsp.*` event).

- **U2b, navigation (2026-12-18):** go to definition (⌘/Ctrl+click; IntelliJ ⌘B, VS Code F12), implementation (⌘⌥B / ⌘F12), type definition (⌘⇧B), find usages (⌥F7 / ⇧F12) into a *Usages* view grouped by file; one result jumps, several open the view; results outside the workspace (libraries) say so. Checked on JDT LS: ⌘B from line 15 to the declaration at 12:13; ⌥F7 lists 4 usages. Back and forward through jumps (IntelliJ ⌘[ / ⌘] or Ctrl+Alt+←/→, VS Code ⌃- / ⌃⇧- or Alt+←/→; the editor's own ⌘[ / ⌘] indent keys give way, Tab / ⇧Tab indent); with ⌘/Ctrl held, the symbol under the pointer shows a hand cursor and an accent background (no underline). Each usage shows its line of code with the symbol marked. *Find and replace in a file* (⌘/Ctrl+F; replace: IntelliJ ⌘R, VS Code ⌥⌘F / Ctrl+H): match case, regex, whole word, next, previous, select all, replace one or all, matches highlighted; `@codemirror/search` is its own 7 KB chunk loaded on first use. Checked: 12 matches for `total`. Not yet: library sources. Editor chunk 106 KB compressed, within its 120 KB budget (D-122). Also: theme-coloured slim scrollbars everywhere.

- **U2b, completion (2026-12-18):** completion from JDT LS as its own 10 KB chunk, loaded once the server is ready; on typing after a dot or a word, or Ctrl+Space; the current text is sent first so results match what was just typed; snippet syntax inserted as plain text; each option shows its kind as a word and its owning type (no glyph icons). Checked: `label.len` offers `length() : int`, method, String. Not yet: signature help, auto-import edits that come with an item.

- **U2b, changing code (2026-12-18):** rename (IntelliJ ⇧F6, VS Code F2; the new name is typed in the palette), format file (⌘⌥L / Ctrl+Alt+L; VS Code ⇧⌥F), organise imports (⌃⌥O; VS Code ⇧⌥O); edit sets apply to the open file as one undoable change and to other files through `lsp.apply_edit`; results may be wrapped (`{ edit, range }`). Shift+F6 no longer also moves focus in the IntelliJ preset. Checked on JDT LS: renaming `total` to `sum` changes all four uses; format joins a split brace. Not yet: a preview before multi-file renames.
- **U2b, fixes and parameter hints (2026-12-18):** fixes and refactorings at the cursor or selection (IntelliJ ⌥Enter, VS Code ⌘.) list the server's code actions in the palette, preferred fixes first, each with its kind as a word (fix, refactor, source); disabled ones show the server's reason; the chosen action is resolved by the daemon (`lsp.resolve_action`) and applied as an edit set; actions that need a client-side command say they are not supported yet. Parameter hints (IntelliJ ⌘P, VS Code ⇧⌘Space, and on typing `(` or `,`) show the signature above the cursor, the other parameters muted and the current one at full strength, with "n of m" for overloads; the card follows the cursor and closes when it leaves the call or on Escape. Both ship in the completion chunk (now 10.6 KB); the editor chunk is 106.6 KB. Checked on JDT LS: ⌥Enter on an unknown `List` lists import, create-class and source actions; "Add all missing imports" adds both imports; typing `add(3, ` highlights `int right` and the card closes after `);`; ⌘P inside `add(1, 2)` opens it and Escape closes it. Not yet: a gutter mark for lines with fixes (no glyph chosen; ui.md bans decorative icons), cycling overloads with keys, the server's documentation in the hint card, a preview before multi-file renames.
- **U2b, refactoring across files, first chunk (2026-12-18):** the refactoring mock (`docs/mocks/refactor.html`: Refactor-this menu, change-signature dialog, preview in the bottom stack) is agreed. **Fixed:** a rename used in other files changed only the open file, because `lsp.apply_edit` previews and writes nothing (ADR-0020). Now every edit set goes through one apply step (ADR-0033, D-123): the whole set is checked first, open editors take edits as undoable changes, other files are written only at the version read, a failure part-way reverts, the language server is told of disk changes (new `lsp.files_changed`), and one undo (*Undo last refactoring*, or the notice's Undo) reverts every file. Daemon: `lsp.change_signature` (read the signature, or apply a new one: reorder, add with a value for callers, remove, rename, visibility, return type, exceptions, delegate) and `java.action.applyRefactoringCommand` actions through `java/getRefactorEdit`; unsaved texts sent to `lsp.apply_edit` are matched by real path (macOS `/private/var`). Checked: unit tests for the signature arguments; on JDT LS 1.40, reordering `greet(String, int)` and adding `boolean loud = false` updates the caller in another Maven module, and after writing to disk and `lsp.files_changed` the server reads the new signature; in the browser, renaming `add` → `plus` rewrote the unopened `Caller.java` and undo restored both files with the cursor in place. Fixed for macOS: two lifecycle tests compared `/var` with `/private/var`. Not yet: the preview panel, the Refactor-this menu, extract and inline keys, the change-signature dialog, move. Not checked: Windows, Linux; files outside the workspace root (refused, nothing changed). Workspace tests `mod-run` exit check (heap probe) and `mod-tests` Gradle plan (no Gradle here) fail on this Mac, unrelated.
- **U2b, refactoring preview (2026-12-18):** step 3 of the agreed mock. A refactoring that changes more than one file (rename, fixes and refactorings from ⌥⏎) opens *Refactoring* in the bottom stack: files and changed lines with checkboxes (a file's box ticks all its lines), each line as a word-level difference with unchanged lines collapsed, the selected change before and after on the right, *Apply N changes* (⌘/Ctrl+⏎) and *Discard* (Esc); Space ticks the focused line. Only the ticked edits are applied (ADR-0033's apply step); if a file changed since the preview, nothing is changed. One-file refactorings still apply at once. **Fixed (found while checking):** switching tabs threw away unsaved text, because a stack mounts only its active view; unsaved text is now kept for hidden tabs and comes back when shown, and refactorings and undo edit it in place (ADR-0034, D-124). Undo of a file opened since the refactoring restores it in the editor and saves. Checked in the browser on the sample (JDT LS 1.40): renaming `add` → `plus` across `Fixes.java` and `Caller.java` showed 2 changes; unticking `Caller.java` applied only `Fixes.java`; changing `Caller.java` on disk before Apply was refused with nothing changed; with `Fixes.java` unsaved and hidden, undo from the `Caller.java` tab restored both editors and disk. Preview view is its own 2.4 KB chunk; editor chunk 106.9 KB of 120 KB. Not yet: server warnings in the preview (none sent for rename), keyboard moving between lines (Tab moves focus), the Refactor-this menu, change-signature dialog, extract/inline keys, move. Not checked: Windows, Linux; screen readers. Found, not fixed: files changed outside the app are not announced to the language server (JDT LS then refuses with "out of sync"); needs a file watcher.
- **Outside file changes (2026-12-18):** files changed outside the app (git, other editors, generators) now reach the language server: each running server watches its folder (debounced, build output and VCS folders left out, the watch ends with the server and never keeps it alive) and gets `workspace/didChangeWatchedFiles` (ADR-0035, D-125). Open editors without unsaved text take the disk text when the window gains focus or becomes visible, outside their undo history, and save without a false conflict; editors with unsaved text keep it. Checked: unit tests (filter, change kinds, a real watch); on JDT LS 1.40 a file created on disk is renamed with the rest and a later outside edit no longer gives "out of sync" (with the watch switched off the same test fails); in the browser, a call added to `Caller.java` on disk was renamed in the preview, a clean `Caller.java` tab took two outside changes on focus, an unsaved one kept its text, and save after a reload went through. Not checked: Linux (inotify limits), Windows. Not yet: recovery after missed watcher events; a shared watcher with the index (the plugin contract has no module-to-module events).
- **Import on completion (2026-12-19):** picking a type from completion adds its import, as in IntelliJ and VS Code. The daemon keeps the latest completion list per server; `lsp.completion_resolve {path, index}` resolves the picked item (`completionItem/resolve`, the client now declares `resolveSupport` for `additionalTextEdits`) and returns the extra edits in `doc.edit` shape. The editor inserts the completion at once and adds the import when it arrives; edits that would land at or after the insertion are left out, so the cursor never jumps. Checked: on JDT LS 1.40 `ArrayLis` → `ArrayList - java.util` resolves to `import java.util.ArrayList;`; in the browser `HashMa` → `HashMap` added `import java.util.HashMap;` under the package line with the cursor still after `HashMap`.
- **Right-click menus and Refactor this (2026-12-19):** built without a mock at the product owner's instruction, following docs/ui.md (D-126). One context-menu component (the `.menu` look; keys beside items; ↑ ↓ Home End Enter Esc; kept inside the window; closes on blur, resize or a click outside). **Editor:** right-click moves the cursor there unless inside the selection, then offers Go to definition / implementation / type definition, Find usages, Refactor this…, Rename…, Show fixes and actions, Cut, Copy, Paste, Format file, Organise imports, Find in file; language-server items are disabled with a reason until the server is ready. **Refactor this** (IntelliJ ⌃T, VS Code ⌃⇧R): Rename first, then the server's `refactor.*` actions at the cursor or selection, each with its kind as a word (extract, inline, move, rewrite); change signature is left out until its dialog exists. **File tree:** Open, New file…, New folder… (in the folder, or beside the file), Rename… (starts with the name, its stem selected), Duplicate, Delete (to the trash; the notice offers Restore for 12 s, and clean tabs of the deleted file close), Copy path, Copy relative path; right-click below the rows acts on the workspace folder. Renaming a file moves its open tab. Checked in the browser: the editor menu on `add` with keys shown; ⌃T on `add` offers Rename and Inline method, on `left + right` also extract to variable/field/method/constant, surround with try/catch and introduce parameter; tree: new file created and opened, renamed with its tab following, duplicated, deleted with its tab closed, restored. Not yet: the tree does not re-read folders changed outside the app (git, terminal); clipboard items rely on the browser's permission (Tauri allows it; a refusal says to use the keys); no submenus; change-signature dialog.
- **Queue agreed with the product owner (2026-12-19), in order:** (1) the file tree re-reads folders changed outside the app; (2) change-signature dialog; (3) language-server footprint (U2 item 5); (4) the tool dock (D-127); (5) context-menu items still missing from §24.8 (Generate, run this test, Git, new from template, submenus); (6) U2c: find and replace in files, diff viewer, terminal. Mocks are optional (D-128); §24.8 is checked after each chunk.
- **Queue 1, tree follows the disk (2026-12-19):** the file tree re-reads every folder it has read when the window gains focus or becomes visible (as IntelliJ's sync on frame activation) and after a refactoring creates, moves or deletes files; only changed folders update, open folders stay open, a vanished folder is forgotten. Checked in the browser: a file created and then deleted outside the app appeared and disappeared on focus.
- **Queue 2, change-signature dialog (2026-12-19):** step 2 of the refactoring mock. Opens from IntelliJ ⌘F6, the editor's right-click menu, Refactor this (the server's own change-signature action now opens it) and the palette. A sheet over the editor: name, visibility (public, protected, package-private, private), return type, throws (comma-separated), a parameter table (type, name, the value existing callers pass for a new parameter; Add, Remove, Up ⌥↑, Down ⌥↓), the new signature live, "Keep the old method as a delegate". Problems (missing type or name, duplicate names, a new parameter without a value) are named in the footer and keep Refactor disabled, as does an unchanged signature. Refactor (⌘/Ctrl+⏎) applies with one undo; Preview opens the Refactoring preview. Checked in the browser on JDT LS: `add(int left, int right)` reordered and given `boolean loud` (`false` for callers) previewed `add(int right, boolean loud, int left)` and callers `f.add(2, false, 1)`, `f.add(4, false, 3)` in another file. Not yet: a count of calling files in the footer, choosing exception types from a list.
- **Queue 3, language-server footprint (2026-12-19):** JDT LS's heap follows the machine when `lsp.java.heap_mb` is not set: up to 8 GB of memory 768 MB, up to 16 GB 1 GB, up to 32 GB 2 GB, more 3 GB (`mod_toolchains::machine`, the memory probe moved there from `mod-run` so both modules share it); economy mode still caps it at 768 MB with one server and 3 minutes idle; `lsp.status` says where the heap came from (`heap_from`: setting, economy, machine). A server the daemon stops records `lsp.stopped {service, root, reason}` (idle, cap, exited, request); the status line shows "stopped (idle)" / "(limit)" / "(exited)", and the server starts again on the next edit or when a Java file is shown. Checked: unit test for the classes; the lifecycle test sees the idle stop recorded; on this 48 GB Mac the server got 3072 MB from the machine; with a 1.5 s idle the status line changed to "stopped (idle)" and the server came back when the editor was shown again. Not checked: Windows memory probe (PowerShell), Linux.
- **Queue 4, tool dock (2026-12-19):** ADR-0036. Icon strips on the left and right edges, always present on desktop (Lens included); one icon per view type that does not open in the centre, so new tools appear on their own; left upper group for left tools, left lower group for tray tools, right for right tools; a click shows the tool (opening it where its icon's place maps to) or folds its stack when it is in front; the tool in front has an accent bar on the panel side; badges for problems, usages and a waiting refactoring; right-click an icon to show/hide it or move it to another edge or group, and the tool moves with it; places are saved per workspace. Checked in the browser: Files folded and came back from its icon; Structure opened from the right strip; moved to the left lower group it moved into the tray and the right strip disappeared; moved back to the right. Main chunk 41.4 KB compressed. Not yet: dragging icons, module-supplied badges, keyboard focus order between strips.
- **Queue 5, right-click items (2026-12-19):** context menus get submenus (hover, → or Enter to open, ← or Esc to go back; placed beside their item, kept in the window). Editor menu regrouped as IntelliJ: Go to › (definition, implementation, type definition, usages), Refactor › (Refactor this, Rename, Change signature), Generate… (IntelliJ ⌘N / Alt+Insert: the server's source actions without organise imports), Show fixes and actions, Run test (IntelliJ ⌃⇧R / Ctrl+Shift+F10: the test method at or above the cursor, else the class, through `test.lenses` and `test.run`, reported as a notice until the test view of U5), clipboard, Copy reference (⌥⇧⌘C: `a.b.Class#member` from the outline), format, imports, find. File tree: Open to the side, New › with Java class/interface/enum/record/annotation (package line from the path inside `src/*/java`) and package (dots become folders), file, folder. **Found and fixed while checking:** Enter never indented (the editor has no language parser): new lines now keep the previous line's indent, add one after an opening bracket and drop one before a closing bracket, in the file's own unit (tabs, or 2/4/8 spaces detected). Checked in the browser: New › Java class `Invoice` created `package com.example.big; public class Invoice {}`; Generate on a field applied getters and setters; Run test on a non-test file said there is no test; indentation 8/12/8 inside a method. Not checked: a real test run (the sample has no test framework). Git items wait for U4.
- **U2c, find and replace in files (2026-12-19, built without a mock per D-128):** a *Find in files* view (left stack, its own 2 KB chunk, in the dock automatically; ⌘⇧F in both keymaps, replace IntelliJ ⌘⇧R / VS Code ⌘⇧H; the selection fills the query). Query with match case, whole word and regular expression toggles; files to include and exclude (comma-separated globs); results grouped by file with the line and the match highlighted, searched as you type through the index (`search.text`), stale answers ignored; a click opens the line. Replace shows each change inline in the results; *Replace all…* opens the Refactoring preview with every match as its own tickable change (regex replacements use `$1`-style groups), so nothing changes until Apply, one undo reverts every file, and a file changed in between is refused (ADR-0033/0034). Checked in the browser: `add(` found 4 matches in 2 files; replacing with `plus(` previewed 4 changes. Not yet: search in other repositories of a project, preserving case, a results count per folder, find in a selected folder from the tree.
- **U2c, diff viewer (2026-12-19, without a mock per D-128):** a *Diff* view in the main stack, its own 11 KB chunk (`@codemirror/merge`; the editor's 110 KB is unchanged): side by side or unified, unchanged stretches folded, the change count, previous/next change (F7 / ⇧F7, as IntelliJ). Opened by *Compare with HEAD* (the working copy, unsaved text included, against the last commit; editor and tree menus, palette), *Compare with clipboard* (editor menu) and, in the tree, *Select for compare* then *Compare with …* (VS Code). Backend: `git.file {root, path, rev}` (rev `HEAD` by default, `:` for the index) returns the file's text at a revision, with `exists` and `binary`; refuses `..`. **Fixed while checking:** right-click in an editor right after loading did not make its file the active one, so file commands from the menu did nothing. Checked: `git.file` through the kernel (HEAD, HEAD~2, a missing file, `..` refused); in the browser `Fixes.java` against HEAD showed 1 change (`// sum`), two files from the tree side by side and unified. Not yet: syntax colours in the diff (the editor colours from the daemon, the diff has none), editing in the diff, word-level diff of long lines, compare with a branch or revision picker (with U4), three-way merge (U4).
- **U2c, terminal (2026-12-19, without a mock per D-128):** *Terminal* tabs in the tray on xterm.js (its own 84 KB chunk, within the 200 KB terminal budget), coloured from the theme and fitted to the panel. Each tab runs the user's shell in a pseudo-terminal in the daemon (`terminal.*`, which already existed: bounded buffer with offsets, long-polled reads); the shell outlives a hidden tab and the output is replayed when the tab is shown again; closing the tab ends the shell (a close hook on view types). Opened from the dock icon, the stack header's *New terminal*, and keys: VS Code ⌃` (toggle) and ⌃⇧` (new), IntelliJ ⌥F12 (toggle; it toggled the tray before). **Fixed while checking:** a tab that mounted twice before its shell answered started two shells and leaked one; starts are now shared per tab. Checked in the browser: zsh prompt in the workspace folder, `echo` and `ls` ran, output came back after switching tabs, closing the tab ended its shell (`terminal.list`), one shell per new tab. Not yet: split terminals, links to files and stack traces in the output, search in the output, copy on select, shell integration (command marks), choosing the shell, Windows ConPTY not checked.
- **Editor: long lines (2026-12-19, product owner's review):** **fixed** long lines were clipped instead of scrolling sideways whenever side panels narrowed the editor (the flex chain had no `min-width: 0`, so the editor grew to its longest line and its cell clipped it); the editor now scrolls horizontally at any width, the line numbers staying put. **Word wrap**: a *Wrap* toggle at the right of the editor's path bar (never over the code), the command *Toggle word wrap* (VS Code ⌥Z), for every editor at once and remembered; wrapped lines continue under their own indent (hanging indent), as in VS Code and IntelliJ. Checked in the browser: a 325-character line scrolled (2424 px of content in a 770 px editor; in a 1000 px window with both side panels, 370 px, scrolled 600 px); wrap on fitted it in the editor's width with the continuation under the comment's indent.
- **Editor top edge and tab menu (2026-12-19, product owner's review):** the path bar above the code is gone (the tab already names the file; its full path is the tab's tooltip), so the code starts under the tabs. File-level tools float at the editor's top right over the code, as IntelliJ's: the file's error and warning counts (a click opens Problems) with previous/next problem (IntelliJ F2 / ⇧F2, VS Code F8 / ⇧F8), then an icon-only wrap toggle; faint until hovered. Other parts of the app add tools with `registerEditorTool`. Tabs have a right-click menu: Close, Close other / all / unmodified / to the left / to the right, Copy path, Copy relative path, Split right / down, Move to ›, Open in Lens, and for files Select in Files, Compare with HEAD, Rename file (the last two shared with the file tree's menu). Checked in the browser: counts 3 errors on `Fixes.java`, next problem went 1:9 → 10:9, Close tabs to the left closed only the tab on the left, editor tabs carry their full path. Not yet: pin tab, open in a new window, bookmarks, a dirty dot on tabs, a check mark when a file has no problems.
- **Native feel (2026-12-19, product owner's review):** the UI must never feel like a web page; rules in docs/ui.md §11a and checklist item 8, enforced in `kit/base.css` and `App.tsx`. **Fixed:** tab strips drifted up and down at their ends, because tabs overhung the bar by 1 px to cover its bottom line; the line is now an inset shadow the active tab leaves out, strips scroll sideways only, the wheel scrolls them sideways, and the active tab is kept in view. App-wide: no rubber-band bounce and no scroll chaining between panels; lists scroll one way only; chrome text is not selectable (editor, terminal, inputs and `.selectable` are); the arrow cursor on buttons (the hand only for ⌘-click links in code); no browser context menu outside text fields; icons cannot be dragged out; a dropped file never navigates the window. Checked in the browser: strips cannot scroll vertically even from code, the wheel moved a strip 60 px sideways, computed styles show the rules.
- **Sticky lines (2026-12-19, product owner's review):** as IntelliJ's sticky lines: while scrolling, the declarations enclosing the first visible line (class, nested class, method, constructor and the like) stay pinned at the top of the editor with their line numbers, up to four (the outermost and the innermost three); a click puts the cursor on the declaration. Built from the outline the editor already gets after each edit (no server calls), drawn in CodeMirror's measure cycle, coloured like the code when the line is drawn (plain otherwise), following sideways scrolling. On by default; *Toggle sticky lines* turns it off (remembered). Checked in the browser on `Big.java`: nothing pinned at the top; scrolled into `method16`, lines 8 (`class Big`) and 156 pinned; a click went to 156:29. Not yet: colours for pinned lines far above the drawn area, blocks inside methods (if, for, try) as VS Code can.
- **Toolbar and sticky lines together (2026-12-19, product owner's review):** as IntelliJ: while lines are pinned, the editor's floating tools dock into the right end of the first pinned row (same height, the editor's background, no frame) and the pinned text fades out before them; with nothing pinned they float over the code again. Checked: docked at the row's top and height (19 px) when scrolled into a method, floating again at the top of the file.
- **Sticky lines under word wrap (2026-12-19, product owner's review):** **fixed** a long pinned declaration ran past the editor on one row while the code wrapped; with wrapping on, a pinned line is now one row cut with an ellipsis at the text width (as IntelliJ and VS Code), and only follows sideways scrolling when wrapping is off. Checked: a 1529 px signature pinned at 682 px with an ellipsis.
- **U2 closing batch, small gaps (2026-12-19):** tabs with unsaved text show a dot where the close button sits until hovered (VS Code), hidden tabs included; a tab whose file was deleted outside the app is struck through and its editor keeps the text (the editor says the file was deleted when it cannot open it); the editor's tools show a check mark when the file has no problems. Checked in the browser: the dot came with a typed character and went with undo; moving `Big.java` away struck its tab through on focus and putting it back cleared it. Not checked on screen: the check mark (every file of the sample reports a package mismatch, see next). **Found and fixed:** a folder without `pom.xml` or Gradle files made JDT LS take the folder as the source root, so every Java file reported "declared package does not match" and search found nothing; such folders now use the conventional `src/main/java`, `src/test/java` (and Kotlin) roots when they exist (unit test; on the sample `Fixes.java` went from 3 errors to its 2 real ones).
- **U2 closing batch, hierarchies (2026-12-19):** a *Hierarchy* view in the tray (own chunk, in the dock): callers or callees (`lsp.call_hierarchy`), supertypes or subtypes (`lsp.type_hierarchy`), a lazy tree that opens on its arrow and goes to the symbol on click; from Go to › in the editor menu, the palette, IntelliJ ⌃⌥H / ⌃H, VS Code ⇧⌥H. Checked in the browser: the view, its direction toggle and the root item from the palette. Callers of `add` listed after the source-root fix: `twice()` ×2 (repeated callers grouped with a count) and `run()`. Not checked: the ⌃⌥H key from the browser tool.
- **U2 closing batch, run icons (2026-12-19):** a ▶ in the gutter beside each test class and test method (from `test.lenses`, refreshed on open and after each structure update), coloured as ok; a click runs that test through `test.run` and reports passed, failed or build failed as a notice until the test view of U5; main methods wait for run configurations (U5). Checked in the browser on a JUnit test added to the sample (with a `pom.xml`): three icons (class and two methods); a click ran `addsTwoNumbers`, which reported build failed because the sample's `Fixes.java` has its deliberate compile errors.
- **U2 closing batch, breadcrumbs and workspace symbols (2026-12-19):** symbol breadcrumbs of the cursor in the status line (IntelliJ shows them under the editor; the editor keeps its space), each a button to that declaration; the palette's `#` prefix searches classes and members of the workspace through the index (`search.symbols`, scoped to the workspace folder), classes first, with kind, container and repository; IntelliJ ⌘O / ⌘⌥O (Ctrl+N / Ctrl+Alt+Shift+N), VS Code ⌘T. Checked in the browser: crumbs `Fixes › run` inside `run`; ⌘O `Caller` listed the sample's class only and Enter opened it. **Found and fixed:** without a scope the index searched every worktree it knows (other projects on the machine).
- **U2 closing batch, usages and rename across repositories (2026-12-19, ADR-0038):** Find usages and Rename pass the workspace folder; the daemon adds usages from the other repositories, confirmed by each repository's own language server, and rename edits for them go into the same preview and undo. Checked through the daemon on a two-repository workspace (a `lib` repo installed to the local Maven repository, an `app` repo using its jar): usages of `Greeter.greet` listed the three in `lib` and `Main.java:13` in `app`, leaving out `Main`'s own `greet`; the rename set held both files. **Found and fixed:** JDT LS gave no location inside jars (`classFileContentsSupport` was off). Unit tests for the helpers. Not checked: the same from the UI in the browser (the dev page is on the single-repository sample), a JDT LS integration test (it needs Maven to install the library first), Kotlin.
- **U2 closing batch, UI tests (2026-12-19):** `npm test` runs Vitest unit tests of the pure helpers (palette matching and modes, the preview's offsets, edits, word diff and ticked set, sticky and breadcrumb scopes, indent detection, the theme's terminal colours, no key bound twice in either keymap on either platform): 15 tests. `npm run e2e` runs Playwright smoke tests against browser mode on its own dev server: the shell loads without page errors, the palette lists commands and prefixes and closes on Escape, a theme change repaints, the browser's menu is blocked, and every icon-only button has its icon centred within 1 px: 5 tests. **Found and fixed (product owner):** the tab close × sat off centre (the browser's default button padding); the design guide now bans it and the smoke test checks it. Not yet: e2e tests that need a folder and the daemon (open, edit, save, refactor), on CI.
- **U2 exit budgets, measured (2026-12-19, dev build of the UI in the browser, Apple silicon):** *open file* (click in the tree to an active tab with text shown): 5,000-line 173 KB `Big.java` 78–91 ms, ordinary files 7–14 ms (budget 100 ms). *Keystroke* with JDT LS ready, 120 real key presses into `Big.java`, measured by the browser's Event Timing API (input to next paint): 119 under 16 ms, one at 24 ms, so p99 ≤ 16 ms (budget 16 ms). *Zero JVMs*: with the sample's language server stopped, files open in the same times and highlighting, folding, structure, sticky lines and breadcrumbs work (tree-sitter in the daemon); JDT LS starts again on demand. Not measured: the release (minified) UI inside the desktop shell, Windows and Linux, files above 10 MB. The one 24 ms keystroke and `Big.java`'s margin to 100 ms are worth watching in U3.
- **U3 opening batch, native title bar on macOS (2026-12-19):** the shell builds the window with the overlay title bar (title hidden, traffic lights inset at 14,20 into the 40 px top bar) and tells the UI (`window.__SHELL__ = {platform, titlebar}`); the top bar leaves 78 px for the lights, hides the brand square there, and its empty areas, the brand and the project text are drag regions (`core:window:allow-start-dragging`, `allow-internal-toggle-maximize`). Browser mode and other platforms are unchanged. Not checked on screen by me (this session cannot capture other apps' windows): the product owner looks at the running app.
- **U3 opening batch, the frame per platform (2026-12-19, product owner: no hard-coded lights, all platforms; ADR-0039):** the shell's `frame.rs` describes the frame for macOS, Windows and Linux (who draws the buttons, which, on which side, their width, the room kept, the bar height) and the page lays the bar out from CSS variables; Windows and Linux get app-drawn window buttons (Linux from GNOME's `button-layout`), macOS keeps the system's lights, now centred from measured metrics. Checked: 4 unit tests of the frame for all three platforms; in the browser with `?shell=` the Windows frame (buttons at the right) and a left-side Linux layout; the macOS build launched. Not checked: Windows and Linux builds and windows (no such machine here). The lights' height: tao makes the title-bar area `button height + y` tall, so the lights move one for one with `y`; the product owner's screenshots put their centre at `y + 1.5` pt (23.5 at 22, 27 at 26), so a 40 pt bar takes y = 18.5 (the product owner confirmed the lights centred, 2026-12-19).
- **Ideas agreed for later (2026-12-19):** (a) *agent edits through the refactoring preview*: when the agent phase starts, every change an agent proposes lands in the Refactoring preview (a checkbox per change, one undo, refused if a file changed underneath), never written behind the person's back; (b) *jump across service boundaries*: from a REST call, Feign client or Kafka producer to the endpoint or consumer in another repository and back, from an index of routes and topics; (c) *resource monitor* in the status line: memory of each language server, build and container, one click to stop. (b) and (c) are candidates after U3. **(b) built 2026-12-24 with the Spring batch.**
- **First-class Java and Kotlin, no fallback to another IDE (product owner, 2026-12-19; a standing requirement, checked in every phase from U3):** everything a Java or Kotlin developer does daily must work here at IntelliJ's level, so nobody goes back to IntelliJ or VS Code for it. Covers: package and import resolution (auto-import on completion and on paste, organise imports, unused-import marks, static imports, wildcard rules from the code style); completion that knows the types (members after `obj.`, constructors, generated members, postfix templates, smart completion by expected type); annotations resolved and navigable (Spring, JPA, Jakarta validation, Jackson, MapStruct, Micronaut/Quarkus where used); generate (constructors, getters and setters, `equals`/`hashCode`/`toString`, delegates, overrides, test classes); and **Lombok as a first-class citizen**:
  - every Lombok annotation understood while typing: `@Getter`/`@Setter` (also on the class), `@Data`, `@Value`, `@Builder` (and `@SuperBuilder`, `toBuilder`), `@With`, `@NoArgsConstructor`/`@AllArgsConstructor`/`@RequiredArgsConstructor`, `@EqualsAndHashCode`, `@ToString`, `@Slf4j` and the other loggers, `@NonNull`, `@SneakyThrows`, `@Cleanup`, `@Delegate`, `val`/`var`, `lombok.config` (accessor prefixes, fluent and chained accessors, field defaults);
  - generated members appear in completion (`order.` lists `getId()`, `setId(…)`, `builder()`, `toBuilder()`, `withX(…)`), in hover, the structure view, find usages (a usage of `getId()` finds the field and back), rename (renaming the field renames the accessors' uses), go to definition (to the field or annotation) and the call hierarchy;
  - no build and no annotation-processing step to see them: the language server runs with Lombok as a Java agent (`-javaagent:lombok.jar`, the jar taken from the project's own dependency so versions match, else a bundled one), the way VS Code does, so Lombok patches the compiler in memory as you type; the agent is added only when the project uses Lombok, so others pay nothing;
  - cheap and fast where IntelliJ's Lombok plugin can be heavy: generated members are also produced by our Tier 0 index from the annotations alone (tree-sitter, no JVM), so completion of getters and setters, the outline and the breadcrumbs work before JDT LS is ready and with zero JVMs; measured against the keystroke budget (p99 ≤ 16 ms) on large `@Data` and `@Builder` classes;
  - *delombok* and *lombokify* actions (replace an annotation by the code it generates, and back), and quick fixes (add `@Getter` instead of writing a getter, add a missing Lombok dependency).
  Kotlin gets the same bar through its language server (imports, completion, data classes, coroutines, extension functions, Java interop both ways, including calling Lombok-generated members from Kotlin). **State today:** imports, completion, auto-import, quick fixes, refactors and generate come from JDT LS; **Lombok is not wired** (JDT LS is started without the agent, so Lombok members show as errors and are missing from completion) — the agent is the first, small step and is queued at the start of U3; Kotlin's server is set up since 2026-12-24 (Kotlin batch below).
- **Kotlin batch (between U4 and U5, product owner, 2026-12-24).**
  - ~~**Part 1, Kotlin in the editor.**~~ Built 2026-12-24 (ADR-0062). JetBrains' server, pinned and installed after one click; its project written from our build model, no build run by it. In the editor: completion with import and overloads, problems as one types, quick fixes, organise imports, rename and usages across modules, implementations, hover, sources of libraries and the JDK, new files known at once. Each language has its own state in the status line, with its own start, stop and restart.
    *Checked:* through the kernel with a small server that behaves like it; the real server in WebKit on a two-module Maven project with Java and Kotlin, with a JDK and with none.
    *Not verified:* a large repository, Gradle and Android projects, the archives for Intel, Linux and Windows, the native window by hand.
    *Left:* `.kts` scripts have no server; the index takes about 300 MB per worktree and is not cleaned by itself.
  - ~~**Part 2, Java and Kotlin together.**~~ Built 2026-12-24 (ADR-0063). Java sees the Kotlin of its repository without a build: we compile it into our cache with the build's own compiler, after each save, and keep the last good classes. Go to definition from Java opens the Kotlin source. Usages, their counts and rename cover both languages from either side (`cents` is `getCents` in Java), overrides included. Kotlin sees unsaved Java text at once and Lombok's members, and has the build's compiler plugins (Lombok, all-open and Spring, no-arg and JPA, serialization). `debug.attach` uses the Kotlin server's debugger where there is Kotlin; it stops in both languages.
    *Checked:* both real servers through the kernel on Maven projects (never built: places, usages, renames from each side, a changed property, code that does not compile); Lombok and all-open in the real Kotlin server; a running JVM with breakpoints, step from Kotlin into Java, variables, evaluation and a condition.
    *Not verified:* a large repository, Gradle (its cache layout is read, not tried), Lombok used by Kotlin in the compile step, JPA and serialization on the real server.
    *Left:* Java sees Kotlin as last saved, about 4 s after the save; usages in other repositories look in Java files only; call hierarchy stays in one language; the debugger's class reload is there in the Kotlin server and is not used yet (U5).
- ~~**Spring batch (between U4 and U5, product owner, 2026-12-24).**~~ Built 2026-12-24 (ADR-0064): what IntelliJ and VS Code do for Spring in the editor, for Java and Kotlin, with no process of its own.
  *Compared.* IntelliJ's Spring support needs its paid subscription; VS Code's is free and runs a second Java server.

  | | IntelliJ (paid) | VS Code (free) | Here |
  |---|---|---|---|
  | Beans and where they go, both ways, beside the lines | yes | list of beans | yes |
  | Inject a bean from completion (field, constructor, import) | yes | no | yes |
  | Settings: completion, checks, meaning, values, to the code and back | yes | yes | yes; also across profiles |
  | Endpoints: list, search, caller and controller | one project | list | every open repository, REST, Feign, HTTP interfaces, Kafka and Rabbit |
  | Checks: missing or double bean, circles, self-called `@Async`/`@Transactional`, cron, path variables, double endpoints | dozens | some | about 30, silent when unsure |
  | Query names of repositories: completion and check | yes | partly | yes |
  | Maven and Gradle files: completion, checks, where names lead | yes | with extensions | yes |
  | New application | through start.spring.io | through start.spring.io | our own templates, no website |
  | Live beans and values, run with a profile, HTTP client, Spring debugger | yes | partly | U5 |
  | Diagram of beans, security rules to controllers, Modulith, upgrades by recipe | yes | upgrades | not planned yet |

  *Built:* icons beside beans, what is injected, endpoints, clients, listeners, senders and schedules; a click goes there or lists; *Find callers in other repositories*, *Copy as curl* with the application's own port. `application*.yml` and `.properties`: completion with its meaning, checks (unknown, double, old, wrong value) with fixes, hover, and go to the class or the places that read a key; `${…}` in code the same. Completion in code: keys, qualifiers, profiles, scopes, cron, query names, beans to inject. The *Spring* view: endpoints, beans, configuration and problems by repository and module, with a filter; commands *Go to endpoint*, *Add a Spring starter*, *New Spring Boot application* (Maven or Gradle, Java or Kotlin). Gradle scripts, settings and version catalogs: completion, unknown aliases, versions and projects, go to them.
  *Checked:* through the kernel and in WebKit with two applications that call each other and the real Spring Boot 3.5 metadata; read-only over seven real services (first read under 1 s, a whole service checked in about 1 s, one keystroke 1–12 ms, debug build; every finding looked at).
  *Not verified:* a very large repository, Gradle itself (its files are read, it is not on this machine), Spring Boot 4 on a real service, a new application started (one with Maven and Java was compiled; Kotlin and Gradle ones were not), the native window by hand, Windows, Linux.
  *Left:* with U5: starting with a profile, live beans, values and mappings, requests from the editor, Spring in the debugger. Later: a diagram of beans, security rules shown at controllers, Modulith, upgrades by recipe, colours and checks inside JPQL, XML bean files.
- **The terminal as a developer tool (product owner, 2026-12-19; after U3, its own phase or batch):** the terminal should be a reason not to keep iTerm or the IntelliJ terminal open. Wanted: full keyboard navigation (word and line jumps, ⌥-arrows, select and copy without a mouse, search in output, jump between commands by their prompt, clear a command's output); links in output (file:line from compiler and stack traces opens the editor, URLs open in the browser pane); command blocks with their exit status and time, rerun, copy output; ready commands for the workspace (Maven or Gradle goals per module, run a service, `docker`/`compose` up and logs, run tests) from the build model, with the run configurations of U5; port tools (who listens on a port, kill it, after asking); shell integration (current folder follows `cd`, the tab title shows the running command); split terminals and named sessions kept across restarts; the agent in the terminal (explain an error, suggest the command, never run it without the person's approval, through the same preview rules as edits). Built so far: theme-aware colours that follow a theme change at once, the 16 ANSI colours derived from the theme seed (blue is the accent), `CLICOLOR` for macOS tools.

**U2 remaining, as small chunks (each built, checked by hand, committed, then the next):**
1. *Navigation:* ⌘/Ctrl+click and F12 / ⌘B go to definition (across files); go to implementation and type definition; back and forward through positions (`nav.*`); find usages in a references view (`lsp.references`), grouped by file with previews.
2. *Find and replace in a file:* search bar in the editor (match case, whole word, regex, replace one or all), highlight all matches; its own lazy chunk.
3. *Completion and signature help:* `@codemirror/autocomplete` as a lazy chunk loaded only once a language server is ready (keeps the editor chunk within budget).
4. *Change code:* rename, quick fixes and code actions (light bulb in the gutter), organise imports, format file and selection, applied as edit sets across files.
5. ~~*Language-server footprint:* heap limit by machine class, lightweight mode in economy, idle stop pushed to the status line.~~ Built 2026-12-19 (queue 3).
6. ~~*Then U2c*: find in files, diff viewer, terminal.~~ First versions built 2026-12-19 without mocks (D-128); their gaps are in §24.8.

### Phase U3 — Workspaces, catalog and first run

- **Entry:** U2 done; mocks for first run, Estate, catalog and repo dashboard.
- **Scope:** first-run flow; Estate; catalog with clone and open decisions; repo dashboard; workspace switching that swaps the whole context.
- **Backend gaps:** open pull requests per repo through the git host API, if wanted for the dashboard.
- **Exit:** first run under 3 minutes on Ref-A with a real GitHub account; workspace switch ≤ 300 ms; catalog filter ≤ 50 ms with 170 repos.
- **Opening batch (product owner, 2026-12-19), before the U3 screens:**
  1. **Native title bar.** macOS: the app draws its title bar (Tauri overlay style); the traffic lights sit inside the top bar as in IntelliJ, the window title is hidden, the bar's empty areas drag the window and a double-click zooms it. *Built on 2026-12-19 (see the build status).* Windows and Linux frames built later the same day (ADR-0039); still to do: snap layouts on Windows' maximise button, KDE's button layout, running both; full-screen on macOS hides the inset; the top bar's height and the lights' inset checked at every density.
  2. **Lombok first** (the first-class Java item above): JDT LS with the project's Lombok as a Java agent; then the Tier 0 generated members.
  3. **Every problem shown on its line, without squiggles.** Today an unresolved annotation (`@NoArgsConstructor cannot be resolved to a type`) shows in the hover and the Problems view but not clearly on the line. Every source must reach the line: JDT LS errors and warnings (unresolved imports, types and annotations, annotation processing), the daemon's tree-sitter parse errors, build errors from Maven and Gradle mapped to file and line, Lombok, and *not resolved yet* (the file is not indexed or the server has not checked it). The look, ours and not the competitors': no red or yellow wavy line; the exact range gets a pale wash of the problem's colour (danger for errors, amber for warnings, a neutral wash for unresolved or not indexed, nothing but the hover for hints), with a hair-thin solid underline only where the wash is too faint to see (contrast check in both themes); a small dot in the gutter and a tick in the scrollbar's overview; an optional inline note at the line's end (off by default); while the server re-checks, existing marks fade instead of flickering away. Hover over a mark shows the problem first, with its quick fixes as buttons.
  4. **A hover card of production grade** (IntelliJ's is the reference): the symbol's kind icon and its container (fully qualified, the package faded) on top; the signature syntax-coloured with the theme's tokens, parameters on their own lines when long; the Javadoc or KDoc rendered as prose with `@param`, `@return` and `@throws` as a definition list, links that navigate, code in the editor font; a footer with the module or repository and actions (go to, show usages, edit the doc, more); problems on top when hovering a problem; a fixed reading width, its own scroll, appears after a short delay, stays while the pointer moves into it, opens from the keyboard (IntelliJ F1 / ⌘J, VS Code ⌘K ⌘I) and pins on demand; no web look (no large radius, padding or drop shadow beyond the tokens, native font smoothing, no layout jump while it loads); answers cached per position and document version.
  5. **Making problems and hover cheap and right:** marks move with edits instead of being rebuilt on each keystroke; diagnostics arrive per file and only changed files repaint; a file's problem state is *current*, *stale* (being re-checked) or *not checked*, shown in the editor tools and the Problems view; indexing state per repository in the status line (indexed, indexing with progress, not indexed) and per file in the tree (a faint mark for files not indexed yet); large files keep marks only for the visible region plus a margin; hover requests cancelled when the pointer leaves; all measured against the keystroke budget (p99 ≤ 16 ms) with a few hundred problems in a file.
  6. **Long-running navigation shows that it is working** (product owner, 2026-12-19: Find usages on `logEvent` gave no sign for several seconds, so it looked as if there were none). On the symbol itself: a soft pulse of the occurrence highlight while the search runs; in the editor tools and the status line, a small spinner with what is being searched (*Finding usages of `logEvent`…*, with the repositories as they are searched across repos), cancellable with Escape; the Usages view opens at once with its header and a progress line, and fills as results arrive (first the file's own, then the repository's, then other repositories); nothing found is said plainly (*No usages of `logEvent`*), never an empty panel. The same for go to implementation, hierarchies, rename preparation and find in files.
  7. **Go to declaration on a declaration shows its usages** (IntelliJ): ⌘-click or ⌘B on a name at its own declaration (a class, method or field name where it is declared) has nowhere to go, so it lists the usages instead, in a popup at the cursor when there are a few (enter opens, the rest in the Usages view) and in the Usages view when there are many; on an overriding method it offers the super method too. ⌥F7 / ⇧F12 stay as the explicit *Find usages*.
- **Opening batch status (2026-12-20): items 2 to 7 built.**
  - *Libraries (found on the way):* nothing in the app had ever resolved a repository's libraries, so a service showed every Spring, Jackson and Lombok name as an error; now Maven or Gradle is asked before the Java server starts (status line: *resolving libraries*). And Maven's `(optional)` marker had become part of the path, so optional jars, Lombok in most services, were dropped. Old caches with such paths are resolved again.
  - *Lombok:* JDT LS test on a new Maven project: opened in 3 s with libraries resolved, `getCustomerName()` completed with no build, no false errors, go to definition lands on the field. With no JVM: getters, setters, `with…`, constructors, `builder()`, `toBuilder()`, `log`, `AccessLevel.NONE`, fluent accessors in the outline, the index and completion after a dot (superclasses too).
  - *Problems, hover, speed, progress, declaration:* ADR-0041. Checked in the browser on the sample: the wash, dot and tick; marks keep their place when lines are added above; fixes in the hover; the Javadoc tags as a table; F1 and Escape; the cue with a lookup slowed to 2.5 s and Escape stopping it; ⌘-click on a declaration listing two usages. 100 key presses in a file with 100 problems: none over 16 ms.
  - *Problem marks revised (2026-12-20, product owner's review):* coloured line number instead of the gutter dot, the message at the end of the cursor's line, a stronger wash (38 % / 36 %; plain text colour on it in the light theme, 9.8:1). Typing speed compared before and after, alternating, six runs of 150 keys each in headless Chromium: 8.7 and 8.2 keys over 16 ms, so no cost.
  - *Desktop shell fixed (2026-12-20, the product owner saw a white window):* the binary had never contained the UI; a plain `cargo build` left Tauri loading it from the dev server, so it was blank whenever that was not running. The shell crate now embeds the UI by default (`embedded-ui`); checked by launching with the dev server off. Earlier desktop checks were of the dev server's page, also the U2 ones. A test of the page in WebKit is still missing (the smoke tests run in Chromium).
  - *Not done:* build output and Kotlin problems on their line; indexing state per repository and per file; pinning a card opened with the mouse; documentation links into libraries; offering the super method on an overriding method; delombok and lombokify; `lombok.config`; completion with no JVM after a call (`builder().`); a trust prompt before a repository's build tool runs; Windows and Linux.
- **U3 screens built (2026-12-20, without mocks per D-128; ADR-0042):** *Set up* (first run: keys, theme, JDKs found, economy mode on machines up to 8 GB, then GitHub or a folder); *Repositories* (the catalog: filter by words, owner, language, archived; pin; tick several and open them into a workspace, cloning as needed, with a branch; the choice when a branch is checked out elsewhere); *Home* (Estate: every workspace and folder, its repositories with branch, changes, commits to push, behind, stashes, last fetch; fetch; remove with push, keep or typed discard; language servers, runs and memory); new workspace; the workspace menu leads to all of them. Daemon: `repo.scan`, `catalog.source.list`, `catalog.source.from_cli`, `root` on workspaces.
  - *Checked* in headless Chromium against a pretend GitHub with 170 repositories, three of them real git repositories: sign-in page, filter **9–19 ms** to paint (budget 50), three repositories cloned and opened in 0.6 s from local disk, the dashboard, the same branch into a second workspace as a second copy, workspace switch **7–17 ms** (budget 300). Unit tests for the filter (2,000 repositories), the words of the dashboard and times; a kernel test for the folder scan and workspace folder.
  - *Confirmed by the product owner (2026-12-21):* the GitHub sign-in works with a real account.
  - *Not checked:* the first run timed against its 3 minutes, GitHub Enterprise, removing a worktree from the screen, Windows and Linux.
  - *Not done:* device-code sign-in, service groups and removed worktrees (*ghosts*) on screen, recent work and the daily update on Home, open pull requests, importing IntelliJ or VS Code settings, a trust prompt after cloning.
- **U3 closed (2026-12-21).** Built to close it, after the screens above:
  - *Trusted folders* (ADR-0043): the question under the top bar; until then no build runs and names from libraries are neutral, not red. *Home:* removed repositories with *Bring back*, recent work; *Repositories:* groups (save the ticked ones, tick a group, forget it). *Status line:* *Indexing …* while a folder is read for search. *Build errors* of Maven, Gradle (javac) and Kotlin from a failed test build on their lines until the file is edited, with *Show the first*.
  - *Library sources:* go to declaration and documentation links into a library open its class read-only (attached source, else decompiled by JDT LS), in our cache, with highlighting and structure and no second server. *Overrides:* ⌘-click on an overriding method offers the method it overrides and its usages; ⌘U goes there. *Hover card:* *Keep open*. *No JVM:* completion inside a Lombok builder chain.
  - *Overlays redesigned* (D-138): hover cards, quick fixes, suggestions, parameter hints, menus, the usages popup, the palette and notices.
  - *Checked* in headless Chromium against a separate daemon: the trust question and what changes after it, an override's menu, `String.trim` opened read-only, a failed Maven build with 64 errors marked, a repository removed and brought back, every overlay in the light or dark theme; JDT LS tests for trust, library sources and overrides.
  - *Moved out of U3, with the reason:* device-code sign-in (needs a registered application, so a product name); Kotlin problems and completion (its language server is not set up yet: its own batch, before U5); delombok and lombokify, and `lombok.config` in the tier without a JVM (the Java server honours it already); importing IntelliJ and VS Code settings (U8); open pull requests (U4, with the git host work); first-run time on Ref-A, GitHub Enterprise, Windows and Linux (no such machine or account here).
- **Parity from daily use (standing rule, product owner, 2026-12-19):** from U3 on the product owner uses the app for daily work; every place where it falls short of IntelliJ or VS Code, or where a habit from them does nothing, is written down in §24.8 as found (what was tried, what IntelliJ and VS Code do) and fixed in the next batch. The aim is IntelliJ and VS Code combined, plus what developers already do around them every day, so that switching costs nothing.

### Phase U4 — Git and history

- **Entry:** U3 done; mocks for the Git tool window, conflict editor, rebase editor and history.
- **Scope:** everything in §24.3 items 10, 10a and 11.
- **Exit:** Phase 4 exit criteria through the UI; destructive steps show what they will do; the undo list restores a discarded hunk.
- **U4, first chunk (2026-12-21, without a mock per D-128): *Changes*.** Every repository of the workspace with work in it, files ticked to stage (part-staged shown as such), compare with HEAD on click, message, commit, commit and push, push, discard after a question and with *Undo*; IntelliJ ⌘K, VS Code ⌃⇧G, the dock. Commit rules that refuse a commit are told with their reasons. *Fixed:* *Fetch* on Home sent the wrong parameter and failed. Checked in headless Chromium on two scratch repositories with bare remotes: only the ticked file committed, the commit on the remote, a discard and its undo, Home's fetch. Unit tests for the staged state. *Changes* groups each repository's files (in conflict, changed, new, build output), repositories and groups fold, build output starts closed and is never staged with the rest. **One look for every difference** (product owner, 2026-12-21; docs/ui.md §9b, `editor/diffKit.ts`): tones from the theme, the code's own colours kept, only changed words stronger, no underline or strip, a map of changes, the size as `+6 −3` and blocks, a new or deleted file as one page, split or unified remembered; our own checkboxes everywhere. Agent edits and pull request review must use it. Checked on screen in a dark and a light theme. Not yet: code colours on the removed lines of the unified layout. **Blocks (2026-12-21):** above each block of a file's diff against HEAD, *Stage block* or *Staged · Unstage* (`git.stage`/`git.unstage` with the hunk); the Changes list follows at once. Checked on a scratch repository: one of two blocks staged, then unstaged. Not yet: single lines, staging from the unified layout's deleted lines. **Change marks (2026-12-22):** bars and notches beside the line numbers against the last commit (`editor/changeMarks.ts`), compared 300 ms after typing stops and moved along by edits meanwhile; a click shows the old text with *Compare* and *Revert* (one undoable edit); read again after a commit, stage or discard in the app and on coming back to the window. Checked in Chromium on a workspace of repositories: each kind of mark, revert and undo, a commit made outside; comparing 5,100 lines took 1.2 ms. *Fixed:* `git.file` ignored that `root` can be a folder inside the worktree, and *Compare with HEAD* failed from a folder holding several repositories. **Keep or revert between the sides (2026-12-22):** every block of a comparison against HEAD has its own buttons in a column between the sides (in words above the block when unified): an arrow puts the old lines back (one *Undo* in the message; saved when the file had nothing unsaved), a tick keeps the block, that is, stages exactly its lines, not its neighbours in the same hunk (`editor/blocks.ts`); a comparison of two files copies left to right. Works from a folder of several repositories (`git.file` now says the repository). Checked in Chromium against the real index: neighbouring blocks, a deletion, a file with Windows line ends, undo. *Fixed:* line numbers in a diff sat 4 px higher after every fold; a repeated message kept the older *Undo*. **Find in files redrawn:** one frame with its switches inside, replace and file filters on demand, results in the code's colours that fold by file, keep the match in view and work from the keyboard. **Branches, log, amend, annotate, lines (2026-12-22):** each repository in *Changes* shows its branch, which opens a picker: switch, new, rename, delete (with *Undo*), stashes. When changed files stand in the way of a switch the picker asks: take them along, or leave them in a stash (`git.branch.switch` is new; it never forces, and a failed switch puts everything back). A *Git log* at the bottom: graph, branches and tags, search, all branches or this one, a commit's message and files, each file's difference. *Amend* loads the last message, asks first when the commit was pushed already, and can be undone. *Annotate with authors* in the editor's menu: who and when beside the line numbers, in step with typing and saving, a click opens the commit. A right-click in a comparison stages or takes out single or selected lines (`linesAt`). Checked in Chromium against real repositories: switching with and without clashes (nothing lost, the stash is kept on a clash), delete and undo, amend and undo, notes with unsaved text, one line on each side. Not covered: a chooser for the kind of clash, stashes shown as a list with their files. *Fixed in the run module:* heap use was missing for a service that had not collected garbage yet (`jstat` says zero until then; `jcmd` is asked instead), so small services got no heap hint; its exit check now stops its services even when it fails. **Next in U4:** see U4a below.
- **Scope widened (product owner, 2026-12-22):** all of §9.5–§9.7. Built in this order, each part usable by itself, each stopping for the product owner's word:
  - **U4a, the Git page and everyday actions (built 2026-12-22).** The page of §9.5 with its side list; branches as folders; the branch rules and *Start work*; tags, stashes with their files, worktrees and removed ones on screen; every action on a commit; detached head told plainly; the undo list and reflog rescue. *New backend:* reset, look at a commit, reflog, move commits, patches.
    *Built:* the page (`views/git.tsx`, the log beside a filterable tree that works from the keyboard); a click shows one branch's history or a stash's files, a double click switches. Every action on a commit, branch, tag, stash and worktree by right-click, named by the wish. `git.reset` (hard names what goes; its undo brings uncommitted text back too), `git.checkout`, `git.move_commits` (to a new branch with uncommitted work in place, or an existing one; a clash changes nothing), `git.reflog`, `git.patch`, `git.worktrees`, `git.worktree.add|remove`; `git.branches` tells merged branches and the default one; `repo.open` takes `from`. A bar for a detached head and for a merge, rebase or cherry-pick that stopped half way. *Start work*, branch rules, protected branches, the undo list, lost commits, clean-up of merged branches. *Fixed:* a view that is open once ignored what it was asked to show the second time; the history listed the helper commits of stashes.
    *Checked:* backend tests through the kernel (`tests/travel.rs`: each mode of reset and its undo, commits on no branch, moving with a clash, worktrees, protected branches); in Chromium against a real repository, every step above. *Not checked:* the native window by hand, Windows and Linux, *Start work* on screen inside a workspace of catalogued repositories (its command is tested). *Left out here:* pull requests in the side list (U4e), several commits at once and fix-up into a commit (U4b), applying a patch, a form for the rules, the search by author, file and date.
    *After the first use (product owner, 2026-12-22):* *Git log* has the same side list as the page (one component, two places), with the repositories by organisation on top; filters that say what they are set to and have a way back (branch, author, date, one file's history); the details can be closed (× or Esc) and dragged wider, and tell author, committer, parents, tags and the branches that hold the commit (`git.containing`), with files by folder and a right-click on each. Every side panel can be put away from its own bar. Long names are cut in the middle, at a word. *Fixed:* every entry of a panel's ⋯ menu did nothing, and in a low panel the menu was cut off; dates broke over two lines. `repo.scan` tells the server and organisation of each repository, never the credentials in its address; typed searches are text, not patterns. Usage counts beside classes, methods and fields (click lists them); tabs that tell files, unsaved text, library sources and comparisons apart; autosave with a switch in Settings, *Editor*; the text cursor over code. Not yet: counts for Kotlin and over the workspace's other repositories (the list has those).
  - **U4b, rebase and conflicts (built 2026-12-22).** The visual rebase and the three-way conflict editor, the bar for a half-finished operation, bisect (ADR-0045).
    *Built:* the **conflict editor** (`views/conflicts.tsx`): mine, result, theirs, level with each other; what one side changed is merged; a side, both or the old lines taken per clash, or typed; undo brings back text and choice; who changed each side and why; F7 between clashes, ⌥1–3 to choose; unfinished answers kept while the app is open; settled files opened again; a remembered answer shown to confirm or forget; deleted and binary files as a choice; lock files with the command that rebuilds them. The **visual rebase** (`views/rebase.tsx`): drag, ⌥↑/↓, letters or a menu to order, join, fix up, reword (the whole message), stop to edit or split, leave out; beside it the commits as they will be, what will clash, whether files end up different, and what is on the server already. The **bar** (`views/halfDone.tsx`) on the Git page, in *Changes* and in the editor: where it stands, solve, go on, skip, split, take back. **Bisect:** from a commit that worked, by buttons or by a command in a terminal. The Git views notice what Git did in a terminal when files change or the window comes back. *New backend:* `git.rebase.preview`, `git.rebase.split`, `git.reopen`, `git.bisect.start|mark|stop`; `git.conflicts` names the sides, `git.state` says more. *Fixed:* right after a switch of repository, menus judged by the one before.
    *Checked:* backend tests through the kernel (`tests/replay.rs`), unit tests for the comparison, the merge, the editor and the plan; every step above in Chromium on real repositories, light, dark and narrow; 10,000 lines with 50 clashes open in 50 ms. *Not checked:* the native window by hand, Windows and Linux, a lock file's rebuild command actually run. *Left out here:* differing words marked inside a clash, stacked branches rebased together, updating a branch from its base in one step, several commits chosen in the log at once.
  - **U4c, who and why (built 2026-12-22).** The author at the line's end and in the status line, with a card on hover (message, pull request, ticket, history of the line); age tints; authors above classes and methods; history of a file, lines or a method through renames; the timeline; code search, unpushed and incoming commits in the log; comparisons kept as a list. Also, from the product owner's review: every view refreshes in place (ADR-0046).
    *After the first use (product owner, 2026-12-22):* arrows beside the line numbers lead down to what implements, extends or overrides a type or method and up to its parents, over modules, abstract classes, generics, nested and anonymous classes; one place opens at once, several are listed by class, package and module (type to pick). ⌘⌥B and ⌘U show the same list. Authors above classes and methods are on by default and have their row from the first paint, so the code never moves; on a line with a problem only the problem shows (short words, wrapped into the free space beside the code, `editor/issueNote.ts`), and the author stays in the status bar. *Checked:* `tests/inherit.rs` with the real JDT LS, and in Chromium on a Maven project with two modules. *Not yet:* implementations in the workspace's other repositories, functional interfaces implemented by lambdas, Kotlin (its server comes with its own batch).
    *Checked:* backend tests through the kernel (`tests/who.rs`); in Chromium on a real repository, light, dark and narrow: each of the above, and that a refresh without news takes nothing off the page. Times on a repository of 54,000 commits: authors of a 5,400-line file 3 s (once, then kept), history of a file 0.3 s, of lines 1 s, timeline 3 s, code search 8 s. *Not checked:* the native window by hand, Windows and Linux, pull request pages of servers other than GitHub and GitLab.
    *Limits:* a timeline reads the last 5,000 commits and lists 200 files, and says when there are more. Tickets open with the setting `git.ticket_link` (`https://…/{ticket}`); set in *Settings, Git* since U4d.
  - **FA, files and what can be done with them (product owner, 2026-12-22; before U4d).** Everything IntelliJ offers on a file or folder that serves Java, Kotlin and backend work, by the file's type. Three batches:
    - ~~**FA1, New, terminal and areas.**~~ Built 2026-12-22: *New* with every Java and Kotlin type, exception, test class, package, `package-info.java`, `module-info.java` and common files, from the menu, the + above the tree and a command; from a module or `src` a type goes into the module's sources, the name starting with its own package. *Open in terminal*; a folder dragged onto a terminal moves its shell there, a file is typed as its path. *Show in Finder / Explorer*. Tests and build output (`target`, `build`, now listed) coloured; icons by file type. *Not checked:* *Show in Finder* by hand, Windows and Linux (there a dropped folder is only typed, D-161).
    - ~~**FA1b, the language server follows the files.**~~ Built 2026-12-22 after the product owner's test (ADR-0047): edits made while the server starts, files and folders made, renamed, moved, deleted, restored or changed by Git, first test folders, changed build files, "Rename file" fixes, class renamed with its file. Tested against the real JDT LS (`crates/mod-lsp/tests/file_life.rs`). *Left:* renaming a package folder changed no packages until FA3.
    - ~~**FA1c, tree and editors follow the disk live.**~~ Built 2026-12-22 (ADR-0048): files and folders made, renamed, changed or deleted by the app, its terminal, Git or another program show at once. *Not verified:* Windows, Linux, network folders.
    - ~~**FA1d, XML and build files.**~~ Built 2026-12-22 (ADR-0049): colours, problems, folding, structure, pinned tags, closing tags and paired names for XML; *Load Maven/Gradle changes* in the editor (⇧⌘I, Ctrl+Shift+O), libraries taken without a restart; ⌘/ comments in every common file type. *Left:* completion in `pom.xml` (elements, libraries, versions), going to a parent or module, problems of the build model in the file. *Not verified:* Gradle builds with a real Gradle.
    - ~~**FA2, actions by file type.**~~ Built 2026-12-23 (ADR-0050). Java and Kotlin: *Copy as JSON* (nested types, collections, enums, dates, Jackson, Gson and kotlinx names, Lombok, records; types of other repositories), a record, Lombok class, class or data class from JSON (clipboard, typed or a `.json` file), go to test and back or make it (⇧⌘T), run its tests, copy reference; Java: usages, type hierarchy, format, organise imports from the tree. Folders: find in it, run its tests, format and organise imports with a preview. `pom.xml` and Gradle: load, goals and tasks, dependencies. Dockerfile: build; compose: up, build, logs, down; scripts: run (all in a terminal tab). JSON: format, sort keys; properties: sort keys; JSON, YAML, properties: convert, copy the key's path. Every file: reload from disk, line ends (kept when saving), make executable, open in its default app. Test icons and test runs also work for repositories below the workspace folder. *Left:* see FA4 and the line under it. *Not verified:* Windows and Linux, Gradle and Docker commands against the real tools.
    - ~~**FA3, the tree itself.**~~ Built 2026-12-23 (ADR-0051): cut, copy and paste (⌘X ⌘C ⌘V, also with Finder), drag to move, with packages, imports and full names corrected in Java, Kotlin and configuration; what changes other files is shown first, and all is one step to undo; several chosen at once (⌘click, ⇧click, ⇧↑↓); a package renamed with its folder, in the sources and the tests; a class copied beside itself under a new name; delete asks when other files use it; packages in one row; expand and collapse all; a folder marked as sources or tests (the Java server compiles it) or excluded (no search shows it); errors and Git state on names; keys in the tree (⌘N, ⌫, ⇧F6, F2); tabs of tests and build output in their colour. Moves were checked against the real JDT LS. *Not verified:* files between the app and the file manager on Windows and Linux; Finder itself by hand (the clipboard was tested, Finder's side of it not). *Left:* a move does not follow into another repository (it is said); overwriting or skipping when names are taken (nothing is moved then); members and single classes out of a file with several (U-stage refactorings, §24.8).
    - ~~**FA4, what FA1 and FA2 left.**~~ Built 2026-12-23 (ADR-0052 to ADR-0056), with coloured icons for every file type and folder. JSON, YAML, properties, TOML, Dockerfile, SQL and shell files in colour, folded, with problems on their line. *Add a dependency* to `pom.xml` and Gradle by name and version, from this computer or on request from Maven Central; a `pom.xml` is completed, checked with its parents and BOMs, and leads to parents, modules and properties. XML and YAML formatted. Encodings shown, opened with another, converted. *Convert to Kotlin*. Maven actions run against real Maven 3.9.9, also with a wrapper and a folder with a space. *Left:* company Maven mirrors with sign-in, `libs.versions.toml`, completion and problems in Gradle files, schemas for JSON and YAML, text search in files that are not UTF-8, zsh problems, converting several Java files at once and their Kotlin callers. *Not verified:* Docker against a running engine (it takes the commands; the engine was off), Gradle (not installed), Windows and Linux.
    - *Left by FA2 to later phases:* gist to U4d (sign-in); run and debug `main` and tests to U5; Dockerfile and compose on screen to U5; SQL against a connection to U6c; `.http` requests, OpenAPI and Avro (preview, generate) to the phase of their screens.
  - ~~**U4d, access and the terminal.**~~ Built 2026-12-23 (ADR-0044, ADR-0057). *Settings, Keys*: organisations with their keys (GitHub sign-in through `gh` in a terminal tab, access token, SSH key by its path, GitHub App), each with rights, end, what uses it and requests left; check, renew, rename, move, use for an owner or a server, add an SSH key to the account, remove with another key in its place. A repository finds its key by itself and says so once. *Push* is off with its reason when the key may not. A refused push, fetch or clone says why and offers the repair, then goes on. Remotes changed from SSH to HTTPS with undo. In the terminal: web addresses, files with lines, commits, `#123` and branches are links, from the folder the shell is in; a refused sign-in shows its repair under the output; keys lent to Git there on request (off at first). *Create a gist* from a file or selection, a form for ticket links. *New backend:* `host-github`, `mod-access`, `git.remote.set`, `terminal.find`, `terminal.where`, plug-in contract 1.6 (`delete_secret`).
    *Checked:* through the kernel and in the app against a server of our own that speaks as GitHub does, with real Git pushes, a stand-in for `gh`, and keys in memory. *Not verified:* a real GitHub sign-in, single sign-on, a real GitHub App, Enterprise Server, keys lent to a terminal with the real keychain, Windows, Linux.
    *Left:* a terminal that moves to a repository of another owner keeps its first key; a pull button for one repository; lists by GraphQL come with U4e.
  - **U4e, pull requests and review.** §9.7: list, review worktree, copy settings, comments in the editor, finish, open one's own (**a sketch of the review page first**). Running uses the terminal and the test and run commands that exist; the Run screens come in U5.
    - ~~**1, the list and the page.**~~ Built 2026-12-23. *Pull requests* at the side: *Needs my review* (also through a team), *Mine*, *Assigned to me*, *All open* across the workspace's repositories, filtered as typed, each with size, age and what it waits for; bold until opened. By number or link from there, a command, `#12` in the search box, a terminal and the card of a commit. The page: overview with its text laid out, reviewers and labels; files as a tree beside their difference; commits, each to be looked at alone; checks with their time and link. Kept for no network. Files and commits through git alone, so they are there with an SSH key.
      *Checked:* through the kernel and in the app against a server of our own that speaks as GitHub does, with real Git fetches. *Not verified:* GitHub.com itself, Enterprise Server, fine-grained tokens without the right to read checks, Windows, Linux.
      *Left:* pictures and tables in the text are links and plain text; more than 50 open ones of one repository are found by number or when they concern the person; at most 100 checks and 250 commits.
    - ~~**2, the review worktree.**~~ Built 2026-12-23 (ADR-0058). *Open for review* on the page: its own folder and workspace, marked in the top bar, the tree and a panel, untrusted. The *Files* tree marks what the pull request touches with its letter, deleted files too, and can show only those. A file opens *Split*, *Unified* or as the *Whole file* with its changes beside the line numbers. Viewed ticks, *since my last look*, newer commits offered, *Copy settings from…* file by file, build files and workflows named before anything runs, removal offered once merged or closed. The list can be narrowed to one repository.
      *Checked:* through the kernel with real Git (`tests/review.rs`) and one walk in Chromium against a server of our own that speaks as GitHub does. *Not verified:* GitHub.com itself, a fork, the native window by hand, running a test inside a copy, Windows, Linux.
      *Left:* settings kept by the app for a folder are not copied (only files); no suggestion to remove copies unused for 14 days; ports are not chosen so that both copies run side by side; a removed copy keeps no record of its ticks; *since my last look* does not cover commit-by-commit, which stays on the pull request page; only one repository's copy at a time shows in a workspace.
    - ~~**3, comments and finish.**~~ Built 2026-12-23 (ADR-0059). A quiet + beside each line, or select and right-click: *Comment* or *Suggest a change*, in *Split*, *Unified*, the whole file of a review copy, and on the pull request page. Threads stand under their lines: reply, resolve, reopen, put a suggestion into the file of the copy. Comments wait on this machine through a restart and without a network, also half-written ones. One list of threads and comments in the review panel and on the page; a click goes to the lines. *Finish review*: summary, *Comment*, *Approve* or *Request changes*, with the exact text and target before it is sent; one's own offers only *Comment* and says why. General comments and reviews stand under the text of the page.
      *Checked:* through the kernel against a server that keeps reviews (sent once with its replies, refused halfway and taken back, both kinds of lost answer, an unfinished one from the web left alone) and in Chromium over the whole flow, with a restart. *Not verified:* GitHub.com itself, Enterprise Server, a newer commit of the author with drafts waiting on screen (the line finding has unit tests), Windows, Linux.
      *Left:* a suggestion taken over as a commit (part 4); test results put into the review; a comment on a whole file or in general without a review; at most 500 threads and 50 comments of one; removed lines take a comment in *Split*, not in *Unified*; no mentions list while typing.
    - ~~**4, one's own.**~~ Built 2026-12-23 (ADR-0060). *New pull request* from the list (+), a branch's menu, a command and the notice after a push: base by the branch rules, title and text from the commits and the repository's template, how it will look, reviewers, labels, draft, its commits and files; pushed with it when needed; half-written words stay. On the page: what stands in the way of a merge in words, merge, squash or rebase as the repository allows with the message to edit, *when the rules are met* and the merge queue, the branch deleted after if ticked, *Update the branch*, draft, close, reopen. Failed checks run again, one or all. *Commit it* makes a suggestion a commit on the server.
      *Checked:* through the kernel against a server that keeps what it is told (done once also after a lost answer, rules kept, a branch that moved on) and in Chromium over the whole flow with a real push. *Not verified:* GitHub.com itself, Enterprise Server, a merge queue, a fork, the native window by hand, Windows, Linux.
      *Left:* linked pull requests across repositories; teams as reviewers; the failing step and log of a check; checks of other systems cannot be run again; several suggestions in one commit; a suggestion for an executable file; from a fork only when the parent is a remote named `upstream`; the branch here is not deleted after a merge (the branch list offers it).
  - ~~**U4f, history and commit help.**~~ Built 2026-12-24. *My work* (a command, and *Daily update…* on Home): the update of a day from what was done, with notes, next steps and blockers, copied with one click; the timeline of all days, narrowed by repository or ticket. *Settings, Accounts*: names in commits, one for each organisation and one for the rest, set in its open repositories at once, signing too. The commit box says whose name the commit gets and offers the right one; it tells what the commit rules find while the message is written; *Draft* writes a first message from the branch, the files and the rules, *Fit to rules* keeps the person's own words. Removed lines in *Unified* have code colours.
    *Checked:* the commands through the kernel (built before); unit tests; in WebKit against a real repository, every step above. *Not verified:* signing with a real key, a draft by an agent, the native window by hand, Windows, Linux.
    *Left:* work done in a terminal is not in the timeline; the timeline is not narrowed to a workspace; only the folders open here take a new name at once, others are asked at their next commit; one organisation has one name (a rule for a single repository has no form); a form for the commit rules; agents that write drafts are set in U6.
  - *Exit, added:* a pull request found, opened in its own worktree, run, commented on in the editor and approved, on GitHub.com, without a browser or a typed command; with an SSH key only, the same up to sending; a token without the right names that right and the repair; an hour of ordinary use stays under 10% of the rate limit.

### Phase U5 — Run, tests, debugger and containers

- **Status: built 2026-12-24** (ADR-0065).
  - *Run and tests:* Run, Debug and Test buttons over each method, class and main, with an icon in the gutter; the run bar on top (what is chosen, run or restart, debug, stop, edit) beside the branch; run settings for each repository (`Run configurations`), secrets in the keychain, shared as files on request, taken over from IntelliJ and VS Code; Run, Tests and Debugger windows; tests again, only the failed ones, or under the debugger.
  - *Debugger:* line breakpoints with condition, count and message, exceptions by class, muted together, a list; over, into, choose the call to step into, out, run to the cursor, drop frame, pause; frames, threads, values (large ones in pages), set a value, watches, evaluate, values beside the code; watch a field; attach to a port; hot swap on save, with a restart offered when the JVM refuses.
  - *Containers:* list, logs, details, start, stop, remove; images (pull, build, tag, push, remove), volumes and networks with what uses them; a clean-up that shows what it frees.
  - *Performance:* a recording with the busiest methods, the calls and who asks for memory, linked to the code; threads with who waits for whom and deadlocks; objects by class; heap dumps.
  - *Spring, what runs:* live beans, settings with the file and line they come from and which are overridden, mappings, health; requests from an endpoint in the code or the Spring window.
  - *To do:* `TODO` and `FIXME` over the workspace, by repository and file. Dockerfile and Compose files have colours and syntax problems (ADR-0052).
  - *Checked:* through the kernel; unit tests; in WebKit against a real Spring Boot application with the real debugger and JDK 21 (every step above but those named next); 50,000 lines of output with the worst frame at 35 ms; containers read-only against a real engine, removal against a fake one.
  - *Not verified:* Kotlin under the debugger, watching a field, attaching to a port and run to the cursor by hand; taking over from real IntelliJ and VS Code files; Gradle runs and tests; build and push of an image; Podman; a deadlock on screen; Windows, Linux.
  - *Left:* method breakpoints, breakpoints enabled by another one, filters by instance and caller; force return, mark an object, own renderers, a stream debugger, coroutines; attach by a list of processes, into a container or to a remote machine; debug several services as one; opening `.hprof` files; completion and checks of keys in Dockerfile and Compose files; what is inside a volume; saved requests; live values of other frameworks; environment and secrets shown layer by layer.
- **Entry:** U4 done; mocks for Run, Tests and Debugger.
- **Scope:** §24.3 items 12–14, containers inside Run with the engine setup assistant.
- **Exit:** Phase 5 and Phase 8 exit criteria through the UI; a breakpoint hit shows stack, variables and evaluate; logs stay smooth at 5,000 lines per second.
- **Polish pass before U5 closes (product owner, 2026-12-24), one point at a time:** (1) run and test from the code, (2) Tests window, (3) run settings, (4) run area of the top bar, (5) Run window, (6) debugger, (7) containers, (8) performance, (9) Spring → Running and requests, (10) to do list.
  - ~~1–3~~ built 2026-12-24 (rules in `docs/ui.md` §10): one row above a method with joined run buttons, live state, result, author and usages; tick or cross on the gutter triangle, a square that stops while it runs, Alt-click debugs; the failed line says why; run again after each save. Tests window: output as it comes (`test.status` with `after`), coloured and following, expected beside actual, folded library frames, links to files and classes (`run.source`), what each test wrote. Run settings: own lists everywhere instead of the system's, real Java versions (`run.jdks`), profiles, main classes, modules and settings to choose from, common JVM options, variables as a table or text, pasted in any usual form or read from an `.env` file, secrets recognised by name.
    Tried the same way on a Kotlin project (Maven, Spring Boot). *Left:* output in the Tests window keeps its last 5,000 lines.
  - ~~4~~ built 2026-12-24: the run area shows port, pause, failures and what else runs; its list has everything that can be started, with a search and keys (Enter chooses, ⌘Enter runs, ⇧Enter debugs); tests started in the code are run again from the top bar and can be kept as a setting; one service can stay chosen while one works in another repository; Stop ends the build before a start too, and one or all of what runs. Tried in a Java and a Kotlin project. *Left:* several settings started as one group; the list does not yet show test progress in numbers; staying with a service of another repository is checked by unit tests only.
  - ~~Organisations and projects~~ built 2026-12-24 (ADR-0067, D-212): a start page that says what each way does and offers folders opened before; *New organisation* (name, place) that goes on to its first project; *Add projects* by address, from the GitHub list or by moving a folder in; *Open folder* tells a project, an organisation and a folder of several apart; Home lists every open one with what builds each project; an empty organisation shows the next step in its files and in the centre; the top bar no longer keeps the project of the folder before. Not verified: Windows and Linux paths outside unit tests. Later: progress and stop for a clone; accounts of an organisation in Settings linked to its folder; Quarkus applications as something to start.
  - ~~Starts that wait, and failures in words~~ built 2026-12-24 (D-213): *Background work* over the status line; the Run window says what a start waits for, why it failed (compiler's first place, libraries, no Java, missing secret) and how to start things when nothing runs. Tried with a Spring Boot service of a Maven build of eight modules, started while its libraries were read; the Kotlin compiler's messages by unit test only.
  - ~~9, first half: HTTP requests~~ built 2026-12-24 (ADR-0069, D-216): list with saved requests in groups and those sent before, found by a word; parameters, names in the path, headers, authorization (token, user and password, key), body as JSON, XML, text, form or files, with *Beautify*; environments with variables, secret ones in the keychain; to a running application or any address; the answer laid out, coloured, folded, searched, scrolled, copied or saved; curl pasted in and copied out. Tried with a Kotlin program and an answer of 3,000 entries. While a program is debugged an answer has no time limit; otherwise the limit is a setting (D-218). *Left:* collections of Postman and Insomnia, `.http` files, OAuth sign-in, cookies, client certificates, pictures as answers.
  - ~~10, the to-do list~~ built 2026-12-25 (D-221): `TODO`, `FIXME`, `HACK` and `XXX`, or words of one's own; everything, the files with uncommitted changes, or the open file; who is named (`TODO(sam)`); filter, keys, folding, copied as a list. Tried in Java, Kotlin and YAML and against 121 marked lines of real projects. *Left:* words that go on in the next line, a warning before a commit that adds new ones, unsaved text.
  - ~~9, second half: inside a running Spring application~~ built 2026-12-24 (D-220): Endpoints, Beans, Settings and Health beside the log of the Run window, and the same in the Spring window; each a click from its code or its line in the configuration file; which setting overrides which; what a bean needs and who uses it; a request from an address; actuators with a port, a path or a context path of their own; one that keeps it to itself is started again with it open, once or always. Tried with Spring Boot 3.4 in Java and Kotlin. *Not verified:* Spring Boot 4 and 2, WebFlux, an application behind a sign-in, one with a config server, Windows, Linux. *Left:* why an automatic configuration did not apply, log levels changed while it runs, scheduled jobs and caches, live values of Quarkus and Micronaut, values the project's files do not hold (environment, JVM properties).
  - ~~Addresses and logs~~ built 2026-12-24 (D-215): menu of an address in the Run window, its list, the run menu of the top bar and at ports of containers; plain Java, Quarkus, Micronaut and Ktor applications have an address too, read from what they print; whole lines chosen beyond the screen; everything or a part copied or saved. Tried with a Java and a Kotlin program; the words of Quarkus, Micronaut and Ktor by unit test, the system's save window not tried by hand. Left: a log keeps its last 20,000 lines, older ones are gone; HTTPS addresses; on Windows only the first network is told.
  - ~~Documents, comments and the other files~~ built 2026-12-24 (ADR-0068, D-214): Markdown as a page that is written on (tables in their cells, tasks, notes, pictures beside the text, a small bar over what is selected), comments of Java, Kotlin, Groovy and Scala as text with a switch in the gutter, colours for HTML with Thymeleaf, CSS, JavaScript, Groovy, Markdown, CSV, `.http`, manifests, scripts and plain text, with problems for tags and braces nobody closes. The globe beside an endpoint works again and opens the request at once; usage counts stand in the line, so they cannot lie over code. Checked over 434 documents and 2,188 source files of five projects. Left: Mermaid and maths, closing an HTML tag by itself, checks inside JavaScript and Groovy.
  - ~~8~~ built 2026-12-24 (D-211): Performance window with a flame graph (a click fills the width, a double click opens the code, arrows walk), methods with who calls them and what they call, calls, what was waited for (locks, addresses, sleep, with the method of one's own that waited) and who asked for memory; one's own code alone or with the frameworks, one thread or pool alone; how much the processor, the garbage collector and the heap did in one line; the numbers behind the lines in the code. *Run and record* from the very start; a recording outlives the application that was recorded; the last ten are kept. Threads that do the same are one row, with states as switches, who holds the lock, and a copy as text. Memory counted twice shows what grew. Processor and memory of the process as small curves. Names that Java and Kotlin compilers make (lambdas, coroutines, proxies, a hidden `main`) are said as they were written. *Checked:* the same program in Java and Kotlin with the real JDK 21 tools in the browser; the window against a pretend service in the end-to-end tests. *Not verified:* a Spring Boot service under load, coroutines in a real recording (unit tests only), JDK 17 and 25, an application behind Gradle, Windows, Linux. *Left:* opening `.hprof` files and recordings made elsewhere, comparing two recordings, recording a test, applications not started here, numbers of the process on Windows.
  - ~~7~~ built 2026-12-24 (D-210): Containers window by compose project, whoever started it, with start, stop, restart, pause and remove for one or all of it; the list, memory and processor kept up to date while it is on screen; the log with the tools of the Run window, read on from its last line, and the logs of a whole project in one; details in sections with passwords hidden, also inside addresses; what an image starts with and the steps it was built in; a clean-up with ticks; ports that open or are copied; a shell inside; the debugger attached to a JVM in a container (Java and Kotlin alike) or what is missing for it; triangles in compose files and Dockerfiles. *Checked:* the service against a fake engine and, reading only, a real one; the window against a pretend service in the end-to-end tests. *Not verified:* clicking through the window with a real engine; the debugger in a real container, for Java or Kotlin; a build started from the triangle; Podman; Windows, Linux. *Left:* completion and checks of keys in Dockerfile and Compose files; what is inside a volume; files of a container; numbers over time as a curve; copying the command that would start it.
  - ~~6~~ built 2026-12-24 (D-209): Debugger window with values as objects say them, changes marked, trees that stay open from step to step without a flicker, expressions with completion worked out or watched, a console, keys for all of it; breakpoints in one list and one form, enabled only after another one, at the head of a method, exceptions by class in Kotlin too; values and fields in the code and on hover. Fixed for Kotlin: the line it stands at, the values in the code and the frames of one's own code were missing. Second pass 2026-12-24 (D-217): values in the code open as a tree, are copied (also as JSON) and set where they stand, the same tree shows on hover; a box over the code evaluates any expression, several lines too, in the frame (`⌥F8`, `⌥`-click, right-click); any value takes an expression, such as a new object; texts open whole. Tried with the same program in Java and Kotlin. *Left:* filters by instance and caller, logging a stack, leaving a method with a value, marking an object, own renderers, a stream debugger, coroutines; a breakpoint at a method's end or in an interface; new code in a running Kotlin program; attach by a list of processes; Windows and Linux.
  - ~~5~~ built 2026-12-24 (D-208): Run window with exit code and time, address, memory, errors and warnings as switches, a search that narrows or marks, logs in JSON said in words, input for programs that ask, each start's output apart from the one before, no line lost however fast a program writes, copy with stack trace, ended ones taken out of the list. Tried with a Java and a Kotlin program and Spring Boot in both. *Left:* saving the output to a file; selecting with the mouse beyond what is on screen (⌘A copies all); what the build says while it runs; Windows and Linux.
  - IntelliJ colours, light and dark, as a theme beside the others (2026-12-24).
  - Top bar and search made anew (D-207), built 2026-12-24, tried with Java and Kotlin in the browser. The search can be a tab, commands ask inside it, hints are the app's own, and tabs and rail icons are dragged by pointer events, since the native shell swallows the system's (2026-12-24). Settings has a button at the end of the bar. Later (product owner, 2026-12-24): one settings page that lists everything the daemon lets the user change. Left: search in libraries' classes, search in pull requests and commits by text, a list of recent searches.
  - ~~Test coverage~~ built 2026-12-24 (ADR-0066), for Java and Kotlin: *Run with coverage* above a test, on a folder, a run setting and in the Tests window; each line's number tinted as run, run in part or not run, with the branches taken; a click on it lists the tests that run the line and runs them. A Coverage window by package, class and method, worst first; only the lines one changed (not committed, or on this branch); a report as a web page or XML. The numbers follow edits and survive a restart. The project's own exclusions in Maven are kept, its build files are not touched. Kotlin no longer compiles in a process that several build jobs share (it was stopped with the first of them).
    *Checked:* through the kernel with a Java and a Kotlin module (JaCoCo of its own in one of them), in WebKit in a Java and a Kotlin Spring Boot project. *Not verified:* Gradle, JUnit 4 and TestNG, Kotest, a build of many modules, Windows, Linux.
    *Left:* which test ran a line with JUnit 4 or TestNG; exclusions written in Gradle files; opening a report another build made; adding a run to an earlier one; percentages in the file tree; coverage of a running application.
- **Closing check, 2026-12-25** (scope, §10.5 and the exit criteria against what is on screen, in Java and Kotlin):
  - *Tried now for the first time, with one small program in each language:* run to the cursor, attaching to a JVM started elsewhere, a stop shown in under 100 ms and a step in under 50 ms; a Gradle 9.8 project run, debugged and tested as a whole, by one test, under the debugger and with coverage. Watching a field works in Java.
  - *Found and fixed:* with Gradle the debugger and the coverage of tests were silently ignored, since their options never reached the tests' JVM. Kotlin's debugger cannot watch a field; it said that the name was no field.
  - *In the scope, works in the daemon, not on screen:* several services as one group, with their containers first and within the memory limit (`run.group.*`); the governor's proposals, freeze and memory hints; settings by layer (`run.env`, `run.layer.*`); a container started from a profile, such as a database (`containers.profile.*`, `containers.start`).
  - *In the scope, not built:* ~~attaching by a list of processes~~ (batch 3); ~~completion and checks of keys in Dockerfile and Compose files~~ (batch 4); opening `.hprof` files; filters by instance and caller, forced return, marked objects, own renderers, a stream debugger, coroutines, new code in a running Kotlin program, watching a field in Kotlin.
  - *Exit criteria not met or not tried:* the group of six services through the UI; a real container started beside services, an image built and pushed, the debugger in a real container; a breakpoint in a Kafka consumer (U6); Podman; Windows with WSL2, Linux.
- **Closing batches (agreed 2026-12-25), in this order, before U6 starts:**
  1. ~~Service groups: several services started, stopped and watched as one, their containers first (a database from saved settings among them); on the same screen what fits in the memory limit, freeze and memory hints.~~ **Built 2026-12-25** (D-222, ADR-0070):
     - *What it is:* a screen *Service groups* (from the list of the top bar and the command palette). A group holds run settings of any repository, services of Compose files and containers saved as a setting (PostgreSQL, MySQL, MongoDB, Redis, Kafka and RabbitMQ to begin with, or any image; passwords in the keychain). Run, Debug and Stop work on all of it; the group can be chosen in the top bar like an application. Containers start first, a service waits only for what it depends on, and what fails takes only those with it that need it. A Compose service that is built from source is left to the service it is.
     - *Memory:* a group that does not fit is not started; it says what is missing, offers to pause what is idle, to start anyway or to change the limit. A running service can be paused (ended, and started again as it was) and its memory looked at, with a heap size to take over.
     - *Found and fixed on the way:* a breakpoint in a Kotlin file of any project gave a Java service the Kotlin debugger, and with it a second language server; a start during the end of the run before it was taken for a running one.
     - *Checked:* through the kernel with real JVMs and a fake container engine; in WebKit with two Java and two Kotlin projects: start, failure, debugging all four, pausing, the memory limit, stopping during the start. *Not verified:* a real container started by a group, Windows, Linux.
     - *Left:* one service that waits for a job to end; a start of independent services side by side.
  2. ~~Settings by layer: where each value of a start comes from and what overrides it.~~ **Built 2026-12-25** (D-223, ADR-0071):
     - *What it is:* a second page of a run setting, *What it starts with*: every variable and property with its value, where it is set (a click goes there) and what it took the place of; a search; the same service seen alone, with a group, or as it runs now, where it says which values are newer than the start. A secret that is not in the keychain is marked before the start fails. For Spring Boot it says when a property is taken instead of a variable of the same meaning.
     - *Shared values:* variables, properties and secrets of a repository or of the open folder (above the list of run settings), and of a service group (on its page).
     - *Found and fixed on the way:* a `-D` option of a run setting lost against a built-in default; a replaced secret was still asked of the keychain; a service of a group that was run again alone lost the group's values.
     - *Checked:* through the kernel with real JVMs; in WebKit with a Java and a Kotlin Spring service started by a group: what the processes had was compared with what the screen said. *Not verified:* Windows, Linux.
     - *Left:* shared values as a file of the repository; shared values for tests.
  3. ~~Attaching the debugger by a list of running JVMs.~~ **Built 2026-12-25** (D-224, ADR-0072):
     - *The list:* every JVM of the person, whoever started it, with its project, port and age: what can be joined first, then what is being debugged, then what was started without a debugger (it says how to start it with one). Build tools and IDEs come when they are typed. It keeps up while it is open; a port can still be typed.
     - *Known of each:* the debugger's port from its options, its variables or its files of arguments; one that opens its port when asked (`onjcmd=y`) is asked; one that took a port of its own choice is tried at each.
     - *Checked:* through the kernel with real JVMs; in WebKit with a Java and a Kotlin program started outside, joined and stopped at a breakpoint, let go and joined again. *Not verified:* Windows, Linux.
     - *Left:* into WSL and through a tunnel to another machine (containers have it in their window).
  4. ~~Completion and checks of keys in Dockerfile and Compose files.~~ **Built 2026-12-25** (D-225, ADR-0073):
     - *Suggestions:* every key of Compose where it fits, with what it does, and what is there already left out; known values (`restart`, `condition`, `true`…); the services, volumes, networks, secrets and configs of the file. In a Dockerfile the instructions, their options, the stages above, and variables after `$`. After a key its values are offered at once.
     - *Problems on their line:* a wrong key ("did you mean"), a value of the wrong kind, a service or volume that is not in the file, one port of the computer used twice, services that wait for each other, a service without image or build, `version`; in a Dockerfile a wrong option or port and a `CMD` that does nothing. A file such as `compose.dev.yaml` may name what is only in the one it is laid over.
     - *Found and fixed on the way:* the explanation beside a suggestion was cut off by the list, also for Spring settings; `dockerfile.ts` and `Dockerfile.dockerignore` were read as Dockerfiles.
     - *Checked:* the keys against the schema inside Docker Compose; the problems against `docker compose config` with 47 real files: the same verdict, but for overlays, which the tool refuses alone, and for missing environment values, which are not a fault of the file. In WebKit both kinds of file were written with suggestions.
     - *Left:* paths of files and names of images as suggestions; the stages of the Dockerfile at `target:`; a jump from a name to its service; what an included or extended file has.
  The rest of what the check found stays *Left* until after the beta.
- **Added by the product owner (2026-12-21), to be split into batches when U5 starts:**
  - *Debugger:* the whole list of §10.5, for Java and Kotlin; among it exception breakpoints (the backend has them), field watchpoints, drop frame, and changing code in a running service without a restart (hot swap: method bodies through the debugger; more only where the JVM allows it, and said plainly when it does not).
  - *Containers on screen:* images (list, pull, build from a Dockerfile with live output and the build cache, tag, push, remove), volumes and networks, and a clean-up that shows what it frees before it deletes; Dockerfile and Compose files with highlighting, completion and problems on their line. *New backend:* image build, push and removal, volumes, networks.
  - *Performance:* a profiler (Java Flight Recorder first: in the JDK, cheap enough for a running service) with hot methods linked to source, heap dumps taken and opened, threads.
  - *Spring, what runs:* starting a Spring Boot service with its profile, its live beans, values and mappings through the actuator, requests sent from an endpoint, values with their source in the debugger. (What the editor does was built before U5: Spring batch, ADR-0064.)
  - *TODO list:* `TODO` and `FIXME` across the workspace from the index, by repository and file.

### Phase U6 — Kafka

- **Entry:** U5 done; mocks for the Kafka tool window.
- **Scope:** §24.3 item 15.
- **Exit:** Phase 7 exit criteria through the UI; the production colour and type-to-confirm are visible before any write.
- **Status: built 2026-12-25** without mocks (D-128), beside the closing batches of U5 (ADR-0080, D-230 to D-234). For the product owner to try.
  - *Clusters:* a Kafka window in the dock. Clusters are added, changed, renamed and removed for the open folder or for everywhere, with TLS and a company CA, a certificate of one's own, SASL PLAIN, SCRAM and OAuth, a schema registry, a colour and a mark for production. *Test the connection* works before saving and says in plain words what is wrong. Passwords go to the keychain and are never shown again. Writing is off until it is allowed.
  - *Topics and messages:* topics with search, partitions, settings, making and deleting. Messages from the latest, the beginning, an offset, a time, or only new ones; filters by text, key, value, header, a field, or a regular expression; following; reading on; stopping at once. The value laid out with every digit, the key and the headers beside it; copy and export.
  - *Sending:* key, value, headers, partition, format, placeholders, several at once; saved messages; a message that was read sent again; an export sent again.
  - *Consumer groups:* state and members in words, how far behind each partition is; moving the place only after what changes was shown, and not while a member runs (it says why).
  - *Streams and code:* a topology drawn from a service's output, a local address or pasted text, its topics open with a click; where topics are sent, read or named in Java, Kotlin and settings, opened at the line. The local broker is set up from a folder or a download with its checksum, started and stopped here.
  - *Production:* its colour and the word stand over every part, and its name has to be typed before each write.
  - *Found and fixed on the way:* a topic written in transactions was read until the time limit; passwords of clusters with capitals or of a folder could not be kept; a Kafka could not be downloaded, since Apache gives SHA-512 only; a name that Kotlin puts together was taken for a topic, and its `\${…}` was not read.
  - *Checked:* through the kernel against the mock cluster of librdkafka, with the Phase 7 criteria (Avro through a company CA, production refuses without permission, the topology of a running Streams application); in Chromium against the same mock cluster with 6,000 messages, dark and light, wide and narrow; browser tests with a made-up daemon; before the merge in WebKit, where three faults of layout were found and fixed. Then against a real Kafka 3.9.1 on this Mac: the backend test (TLS with a CA of one's own, client certificates, PLAIN and SCRAM with right and wrong passwords, topics, messages, groups) and by hand in WebKit (the broker set up from a folder, started and stopped in the window, 200 messages sent and read, a console consumer seen as a member, its place moved after it ended). *Not verified:* OAuth, a real schema registry, a cluster of a company or with several brokers, the download of Kafka from this window, Windows, Linux.
  - *Found with the real broker and fixed:* a topic that was just made was said not to exist; a wrong password could read as “connection refused” and a dead address on a secured cluster as a wrong password; the first miss of `localhost` (IPv6) ended a read; the local broker took 20 seconds to stop, now one; *Look again* left the open group as it was.
  - *Left:* Protobuf messages are shown as base64; changing a topic's settings and adding partitions; deleting a group; a search over all topics; schemas as a list of their own; Kerberos (D-079); topics under the cursor in the editor.

### Phase U6b — Containers with nothing else to install: trial done, build on hold (product owner, 2026-12-25)

- **Status:** tried on the Mac against OrbStack and Podman (`containers-plan.md` §7a to §7c), Linux without root only inside the VM. Decision D-237 (ADR-0081): the IDE keeps using the engine that is installed; an engine of our own is not built now. *Not done:* anything on Windows, neither the engine nor the app itself; a real Linux desktop. It is taken up again if a Windows test shows a clear gain over Podman (§7d).

- **Entry:** U6 merged. Its Windows part: a Windows machine of the product owner that can be reached.
- **Trial:** §14.4 with its prompt. On the Mac: Apple's `container` as far as the macOS version allows, and a small VM of our own, measured against the engine in use there. On Windows: WSL containers through their API, and a private WSL2 distribution. Then an ADR and a stop.
- **Build:** what was decided, one platform at a time. An engine that is there already keeps working.
- **Beside it:** the app built and tried on Windows for the first time, with a list of what fails.
- **Exit:** a container of a service group starts on a machine that has no engine installed; memory and start time measured on both systems; nothing of it runs while no container does.

### Phase U6c — Database and the last gaps to IntelliJ's paid version (product owner, 2026-12-25)

A slim phase between containers and AI. The measure is JetBrains' own table of what its subscription adds (read 2026-12-25) and VS Code, held against §24.8. Four parts, each built, tried and closed by itself, in this order. Everything about code works in Java and in Kotlin.

- **Entry:** U6 done; U6b is on hold (D-237).
- **Lean rules of the phase:** no driver, server or JVM is bundled; nothing of it runs until it is opened; one connection for each database looked at, closed when idle; results come in pages with a limit; no new frontend dependency.

**Part 1: the Database window.** **Built 2026-12-25** (ADR-0082, D-238). For the product owner to try.
  - *Built:* everything below but what *Left* names: connections found and by hand, *Open its database* on a run, tables with their columns, keys, indexes and statement, a query pane with completion, parameters, plan, history and `.sql` files, a result as a list or a form with foreign keys to follow, copy and export, changed cells as statements.
  - *Checked:* through the kernel against H2 and a real PostgreSQL 17 (eight ways to write past the read-only session, all held; a million narrow rows, wide rows, stop); in the window with a Java and a Kotlin service that ran from here, dark and light, wide and narrow; browser tests with a made-up daemon. Measurements are in the ADR.
  - *Found and fixed on the way:* the driver's own read-only setting let a write through after a `commit`; a setting meant for wide rows made it read a whole table of narrow ones; a look at the columns closed the open result; a changed row jumped to the end of the list; two services with one database hid each other's connection. Found by the product owner: a SQLite file did not open (its driver takes read only at the start alone), and a relative path was looked for in the folder of the IDE, where an empty file was made; a failed connection was tried again with every look at the list.
  - *Added 2026-12-26, asked for by the product owner:* the form of a connection has a *Type* (ten databases, or another by its address), host, port and database that write the address and are read from one that is pasted, a name that comes by itself, and *Test connection* (`db.test`), which keeps nothing and leaves an open connection alone. Tried with a real PostgreSQL; for MySQL and Oracle only that nothing answers and that the host is unknown.
  - *A proper manager, 2026-12-26, asked for by the product owner* (ADR-0084, D-240): a tree of schemas with tables, views, procedures and functions with their parameters, triggers, sequences, types, events and packages; in a table its columns, constraints, indexes and triggers; a page for each object with its source and a call to start from. A first look is 100 rows, all are counted on demand. Query books (*Query 1*, *Query 2*) with names, kept without a save, each with its own result, saved as `.sql` when wanted. A run sign at each statement. *Export* below every result: CSV, TSV, JSON, JSON lines, Markdown, text table, `INSERT`, to the clipboard or a file; big ones in the background with a place in the status line and a stop. A new connection has a header of its own.
  - *Checked:* the tree, sources, constraints, triggers and all forms against PostgreSQL 17, H2 and SQLite; 300,000 rows to a file in 1.2 s while queries went on; browser tests with a made-up daemon. The dialog of the desktop app that asks for the place was not clicked through. On the way: in a narrow window an empty row pushed every view down; fixed.
  - *Left:* MySQL, MariaDB, Oracle, SQL Server and DB2 are untried; Compose files whose containers do not run are not listed; a query inside a debugged service for a database in its memory; several selected statements run at once; diagrams of tables. Not checked on Windows and Linux.
  - *The plan it was built from:*
  - *Connections:* found by themselves from what a service starts with (`run.env`: every value, its place, profiles and secrets, D-223), from `application.properties` and YAML, from environment variables, from Compose files and from containers that run; also written by hand. A running service offers *Open its database* with the address it really has, a random port of Testcontainers too. Passwords stay in the keychain or where the service has them and are never shown.
  - *Browse:* schemas, tables, views, columns, keys and indexes, with search; the statement that makes a table; go to a table by name.
  - *Query:* a pane with completion of tables and columns, run the statement at the cursor or the selection, stop it, history, saved queries beside the project's own `.sql` files, parameters asked, the plan of a query (`EXPLAIN`).
  - *Result:* a virtual list with sort, filter, one row as a form, JSON laid out, follow a foreign key to its row, copy or export as CSV, JSON or `INSERT`.
  - *Safety:* read only until writing is allowed for the connection, held by the database's own read-only transaction and not by reading the SQL alone. Changed cells become statements that are shown before they run, in one transaction. Production has its colour and its name is typed before a write, as with Kafka (D-080, D-232). Every write is in the ledger without its values.
  - *To decide first, in an ADR with measurements:* one small helper JVM that uses the JDBC driver the project already has on its class path (every database the service can reach, also Oracle and DB2, no driver of ours; costs memory while open), or Rust clients for PostgreSQL and MySQL with that helper for the rest. Proposal: the helper first, with a memory cap and an idle stop, since it knows every database through one door.
  - *Known limit:* a database in the memory of the service itself (H2 `mem:`) cannot be reached from outside. While the service is debugged the query can be run inside it; otherwise the window says so and offers the change of address that opens it.

**Part 2: the database from the code.** **Built 2026-12-25** (ADR-0083, D-239). For the product owner to try.
  - *Built:* everything below, in Java and Kotlin: *Show its rows*, *Run it on the database* and *Compare with its table* in the gutter and by right-click; SQL and JPQL in strings and `.sql` files with colours, completion and checks, *Open as a query*; the *Migrations* tab for Flyway and Liquibase; *SQL* beside the log in the Run window and the Debugger; the open transaction beside the place where it stands.
  - *Checked:* by hand with a real PostgreSQL 17 and services with Spring Boot 3.5 and Hibernate 6.6, one in Java and one in Kotlin, stopped inside and outside a transaction; statements, values and five equal reads in one request matched what the services did.
  - *Found and fixed on the way:* a service started after its build file had changed ran with the old libraries and said so nowhere: they are loaded first now, for groups too. After *Allow changes* the query pane came back with its cursor at the first statement, so that *Run* could have changed other rows than meant: the cursor and the given parameters stay now. Links in the Debugger looked like grey buttons.
  - *Left:* `orm.xml`, naming strategies written by hand, Criteria queries, MyBatis and R2DBC; SQL of tests that are debugged; Hibernate 5 and JSON logs are tried with made-up lines only; the engines other than PostgreSQL are translated for but untried. Not checked on Windows and Linux.
  - *The plan it was built from:*
  - On an entity, in the gutter and by right-click: *Show its rows* (with a limit), or choose its fields as columns and write conditions, order and limit with the names of the fields; the SQL is seen as it grows and opens in the query pane. Names of tables and columns follow the annotations and the naming strategy that the service has; relations lead to the other entity.
  - On a repository method: *Run it.* Names Spring Data derives, native `@Query` and the JPQL we can translate; parameters are asked; what cannot be translated says why.
  - SQL in strings and `.sql` files: tables and columns coloured, completed, checked against the connection.
  - Entity against table: a missing column, another type or length, a missing index for a foreign key; a Flyway or Liquibase migration drafted from the difference; which migrations have run.
  - While debugging: SQL that the service sends, with its values filled in, beside the request it belongs to, opened in the query pane with a click; many equal queries in one request are pointed out (N+1); whether a transaction is open at the stopped line.

**Part 3: what hands miss in the editor** (the ○ of §24.8 that people use daily): several cursors and column selection; grow and shrink the selection; duplicate and delete a line, surround with; live templates and postfix completion; parameter names and inferred types in the line; quick definition; bookmarks and recent places; safe delete; pin a tab and open a closed one again; local history (ADR-0037).
  - **First half built 2026-12-26** (ADR-0085, D-241). For the product owner to try. *Built:* several cursors, a column by Alt+drag, the next or all alike; grow and shrink by what the code means; duplicate, delete, move and join lines, a method past its neighbour with its comment; comments, case, matching bracket; brackets and quotes in pairs; pasted lines take the indent of their place; *Surround with*; 58 live templates and 55 words behind a value, one's own in Settings → *Templates*; *Bookmarks* with a key or a few words, a view and marks beside the lines; *Recent files*, *Recent places*; tabs pinned and reopened. Keys of IntelliJ and VS Code for all of it.
  - *Checked:* in the window with a real daemon and the real Java and Kotlin servers, one file each, and a Java 8 project for types in place of `var`; browser tests with a made-up daemon; typing as fast as before.
  - *Found and fixed on the way:* Kotlin variables inside a function stood in the structure as members of the class, so that a method moved into the middle of another; a bookmark was lost when a file with unsaved text was opened again.
  - *Left of this half:* own templates for one framework, postfix words of one's own; a bookmark on a deleted line does not come back with undo. The JavaScript that loads first is 270 KB compressed, over the 250 KB of §24.6: 265 KB before this work, 5 KB from it. The VS Code keys were not tried by hand. Not checked on Windows and Linux.
  - **Second half built 2026-12-26** (ADR-0086, D-242). For the product owner to try. *Built:* names of parameters and types the code leaves out in quiet letters in the line, with a switch; *Quick definition* in a small window that steps through implementations; *Safe delete*, which lists usages when there are any; *Local history* of a file or folder: every save, change of the app, change from outside, deleted and moved file; what a version changed or all since then; some lines, a version, a whole action or a folder at a time brought back; deleted files restored; labels; export and import without secrets; settings for on or off, days and size.
  - *Checked:* in the window with a real daemon and the real Java and Kotlin servers; tests of the store and through the kernel; browser tests with a made-up daemon.
  - *Left:* the cap knows no share of the disk; export and import tried by tests only, not in the app window; a file of another encoding comes back as UTF-8; no filter by cause. Not checked on Windows and Linux.

**Part 4: around the service.**
  - ~~`.http` files sent from the editor, with environments, through the HTTP client that is there; requests made from an OpenAPI file.~~
  - **First half built 2026-12-26** (ADR-0087, D-243). For the product owner to try. *Built:* a triangle beside each request of a `.http` or `.rest` file, ⌘/Ctrl+Enter, all of them one by one; how it went at the end of the line; environments of `http-client.env.json` with its private file, or of the HTTP window; values kept from an answer for the next request; made-up values; names without a value marked; words to choose from; a pasted curl command becomes a request; forms, files and files as a body. From OpenAPI 3 and Swagger 2: a triangle beside each operation, a list to choose from, all as a `.http` file, or the description of an application that runs.
  - *Checked:* in the window with a real daemon against a small Java and a small Kotlin application started from the IDE; tests of the readers and through the kernel; browser tests with a made-up daemon.
  - *Left of this half:* scripts are not run except for keeping a value; no GraphQL, WebSocket or gRPC requests; cookies are not carried on. A real springdoc application was not tried, only one that answers like it. Not checked on Windows and Linux.
  - ~~Known holes in libraries (the open OSV database). Names and versions of libraries leave the computer for it, so it is off until the person or the organisation allows it.~~
  - **Known holes built 2026-12-26** (ADR-0089, D-247). For the product owner to try. *Built:* the switch in Settings › Security with what is sent; libraries marked in `pom.xml` and Gradle files with a fix that writes the closing version; a window of all of them, the worst first, tests apart. *Checked:* against the real database with public libraries of a made-up project; tests with a made-up one. *Left:* which library brings another one; Gradle's Kotlin form was checked by tests, not in the window.
  - ~~Kubernetes, small: with the person's own `kubectl` and context, pods, logs, describe, forward a port, attach the debugger. No changes to the cluster.~~
  - **Kubernetes built 2026-12-26** (ADR-0088, D-244 to D-246). For the product owner to try. *Built:* connections under a name, from the kubeconfig of this computer, a command that fetches one (with samples for the usual clouds), a file or pasted text, several clusters of it at once; tested before they are saved; a switch of cluster and namespace on top of the window and as commands, remembered for each folder; production tinted. *Workloads* with their pods, live, what is wrong in plain words, use of memory and processor; logs of all pods of a workload in one, with links into the code; describe, YAML, network, config, events; secrets only when asked for; ports brought to this computer; a terminal set to the cluster; a shell in a container; the debugger attached through a port.
  - *Checked:* in the window with the real `kubectl` 1.31 against a made-up Kubernetes API: connections, lists, live changes, logs, describe, YAML, the terminal, a server that is not there; tests through the kernel with a made-up `kubectl`; browser tests with a made-up daemon.
  - *Left of this:* never tried on a real cluster, so forwarding a port, the shell in a container and the debugger (Java and Kotlin) are checked only with the made-up `kubectl` or not at all; sign-in by the programs of the clouds was not tried. `kubectl` itself is not downloaded. Scaling, restarting and Helm only through the terminal. Not checked on Windows and Linux.
  - **Kubernetes by keys built 2026-12-26.** *Built:* arrows move and go into a workload and out of it, one letter for each page (log, events, details, network, resources, manifest, shell), the letters in a line at the foot; services, addresses and network policies that lead to a pod; what its containers ask for and may use beside what the namespace allows; pages for pods, quotas and events. *Checked:* in the window with the real `kubectl` against a larger made-up cluster.
  - ~~Schemas for JSON and YAML (OpenAPI, workflows, Kubernetes), loaded only when such a file is open.~~
  - **Keys of such files built 2026-12-26** (ADR-0090, D-248). For the product owner to try. *Built:* suggestions, help on a key, misspelt keys, wrong values and missing keys in Kubernetes manifests, GitHub workflows and OpenAPI, in YAML and JSON. *Left:* schema files of one's own; custom resources are left alone.

**Before U7: order and finish (product owner, 2026-12-26).**
  - **Built 2026-12-26** (ADR-0091, D-249 to D-251). For the product owner to try. *Built:* tools in groups at both edges with *Settings › Tools*; menus File to Help, native on macOS, a button elsewhere; the icon set redrawn; a calm selection, inset rows, light blur behind what floats; a double click on a tab fills the window.
  - *Checked:* tests that every tool has one home and every command one place in the menus; browser tests of groups and menus; looked at in dark and light. *Left:* not checked on Windows and Linux; the first JavaScript stays over its 250 KB budget.

- **Left out on purpose:** web frameworks, other languages, application servers, remote development, notebooks and drawing tools of the paid version. Each would cost size or start time for people who write Java and Kotlin services. Quarkus and Micronaut wait for someone who uses them; ticket systems stay in the later phases.
- **Exit:** a service that runs from here shows its database in two clicks without typing an address or a password; the rows of an entity in one; a write to a production connection is impossible without its name typed; memory of the window idle and in use measured; typing p95 unchanged.

### Phase U7 — AI, MCP and ACP

- **Entry:** U6 and U6c done; mocks for chat, permission questions, instructions view and the git agent's plan.
- **First, the platforms (product owner, 2026-12-25):** as many as possible through one door, ACP. Its public registry lists 46 agents (read 2026-12-25), among them Claude, Codex, GitHub Copilot, Gemini, OpenCode and Junie, with version, licence, how each is got and started, and a checksum for some. A page *Agents* offers them: use the one that is installed already, or get it after a yes; each signs in by its own way with the person's own subscription and we never see the password; an organisation allows or refuses each. Several can be open at once, and one task can be given to two and their diffs compared. To check for each before building: its terms for use inside another tool, and what works in it (plans, models, modes, images, going on with an old chat). Agents that come as an npm package need the person's Node.js; none is bundled. The other way round, the MCP server lets Claude Code, Codex or VS Code use this IDE's tools from outside. Models on this computer (Ollama and what speaks the same API) for completion and chat without a subscription are looked at in the same ADR.
- **In five parts (product owner, 2026-12-26)**, one at a time:
  - **U7a** the agents' window (§15.3a): accounts, sessions live and kept, lanes, steps, questions, *Keep* and *Undo* in the code, talk in the file, from anywhere, across the window, settings; a small trial of the three real agents.
  - **U7a built 2026-12-26** (ADR-0093 to ADR-0095, D-255 to D-266). For the product owner to try. *Built:* accounts of Claude Code, Codex, Copilot and any other ACP agent, several of one maker side by side, each with a sign-in of its own if wished and kept to folders or organisations; getting the programs after a yes that names file, source and size; signing in with the maker's program in a terminal; sessions that go on without the window, are kept, searched, opened again; lanes, steps, plan, questions, the whole record; the window across the app with the real editor; an agent's lines in the editor with *Keep* and *Undo* for each block, also when two agents changed one file, and the person's own typing told apart; talk below the lines asked about; *Ask an agent* from output, tests, workloads, Kafka messages and database rows; *Settings, Agents* for all of it, with what an organisation locked.
  - *Checked:* through the kernel and in the window with a made-up ACP agent that plans, reads, edits, asks and tests, on a Java and a Kotlin file; on macOS only.
  - *Not checked:* the three real agents (each needs its download first); getting a program for real; Windows and Linux.
  - *Known:* a file that Git ignores and an agent writes with its own tools is not noticed; what somebody else changes in the folder during a turn counts as the agent's; each session works in the same checkout until U7e.
  - **U7a made over 2026-12-26** after the product owner tried it (ADR-0096, D-267 to D-271): a list of sessions in place of lanes, the conversation, tasks, questions and the field drawn anew, pictures and files, the code at full height across the window, the reason when an agent is silent, accounts that show by themselves who is signed in. *Checked:* with the made-up agent in Java and Kotlin, light and dark; with the real Claude Code program against an address that does not exist (it says why after 9 s, *Stop* works). *Not checked:* an answer of a real model; Codex and Copilot; Windows and Linux. *Left:* choices of an agent that are only on or off (Claude's *Ultracode*) are not offered.
  - **U7a, accounts and activity, 2026-12-26** (ADR-0097, D-272 to D-277): one's own subscription beside the account a company set up, with the question which one; Settings follows every change by itself and says that it saved; errors of the window are told; an icon for agents; a calmer list of sessions; *Agent activity* at the bottom. *Repaired on the way:* accounts of an organisation vanished when a person set one of their own; an account with two words in its name could not be saved; two jobs of one name at once lost the output of the first. *Checked:* with a stand-in for Claude's sign-in and the made-up agent, in Java and Kotlin. *Not checked:* a real sign-in to a second account (the product owner's to do); why the page stood still once was not found: it could not be made to happen again.
  - **U7a, one window, 2026-12-26** (ADR-0098, D-278 to D-283): the agents and the code are two halves of one window, without a mode; a new session starts in the middle, in several projects, over the live ones; what is left of a plan in the status line; the box holds words only; sessions by day or by project, pinned, next and previous by key. *Repaired on the way:* a menu with nothing to choose could not be closed with Escape. *Checked:* the made-up agent over a Java and a Kotlin project at once, light and dark, Chromium and WebKit. *Not checked:* the plan figures of a signed-in Claude Code and Copilot (the product owner's to see); Windows and Linux.
  - **U7a, taking back and things, 2026-12-26** (ADR-0099, D-284 to D-288): copy, change, go back, answer again and branch, with files put back when asked; a part of an answer into the box; model, mode and effort before the start; files, folders, tabs, lines, methods and pictures as chips; a tab of usage for each account; the list by day, project or agent, in groups that fold; awake while an agent works; *Stop* beside the work and with Escape. *Repaired on the way:* children inherited open files of the daemon and kept its lock; answers could not be selected in WebKit in development; dragging a tab selected text. *Checked:* the made-up agent over Java and Kotlin, light and dark in Chromium, dark in WebKit. *Not checked:* fork and marks with a signed-in Claude Code; Codex; Windows (no staying awake there) and Linux.
  - **U7a, list and marks, 2026-12-26** (ADR-0100, D-289 to D-292): own groups inside a project, by menu or by dragging; branches as a tree that folds; two sessions side by side or one below the other; the mark of its program wherever an account is named; a tesseract for agents in general; usage as a ring in the status line; a calmer list. *Checked:* the made-up agent, light and dark in Chromium, dark in WebKit. *Not checked:* Windows and Linux; branches made before this day do not know where they came from.
  - **U7b** our MCP server (`daemon mcp`: code, Git, run, debug, tests, Kafka, database, Kubernetes; some fifty chosen tools, not all commands) and hooks.
  - **U7b built 2026-12-27** (ADR-0101 to ADR-0103, D-293 to D-300). For the product owner to try. *Built:* the server for every session, tools in fourteen groups, each group to be switched in *Settings, Agents*; questions in the session, production asked each time; hooks for all agents, held also by Claude Code and Copilot when they act without asking; files of an answer open, pictures show; commands of an answer run in a terminal and their output goes back; terminals lent to a session. *Repaired on the way:* a debugger started by an agent did not show in the window; values of several classes in one Java file; a Spring proxy read "0@44"; the Kotlin debugger hung when values were asked for right after it attached. *Checked:* Java and Kotlin projects through the tools (search, Git, runs, debugger, Spring, tests), a made-up cluster, a trial Kafka broker, requests; the real programs of Claude Code and Copilot with a made-up model. *Not checked:* container tools and `database_query` on real ones, pull requests, tests by Gradle through the tool, a real model, Codex, Windows and Linux. *Known:* the Kotlin debugger's own start-up race is waited out, not solved, so a very early stop can still come without values; breakpoints of an agent are not drawn.
  - **U7c** MCP servers from outside (Jira, Confluence, one's own) and the rules of an organisation; the instructions view.
  - **U7c built 2026-12-27** (ADR-0104, D-302 to D-306). For the product owner to try. *Built:* servers that are programs, Streamable HTTP or the older SSE, written down once and there for every agent; added by a line such as `claude mcp add`, by JSON, an address or a form, or taken over from what the agents have; sign-in in the browser; a page of its own with state, who uses it, tools to switch off, history and output, at the top of the sessions and as an icon at the edge (D-307); limits in *Settings, Agents* that an organisation can lock; a page with the instructions agents get. *Repaired on the way:* a window that was filled by a double click gives back what was open before, not the first tool; a session that ended kept its programs until the agent stopped. *Checked:* the real programs of Claude Code and Copilot with a made-up model, in a Java and a Kotlin project, with made-up servers over pipes and HTTP; sign-in, SSE and old and new versions with stand-ins. *Not checked:* a real server such as Jira's, a real sign-in, Codex, Windows and Linux. *Left:* questions of a server to the person, word of changed tools, one's own server with the same name in the agent.
  - **U7d** the agent as a participant in the editor in full (its cursor, following it), inline completions, commit messages, the Git agent, terminals for agents.
  - **U7d, part 1 built 2026-12-27** (ADR-0105, D-309, D-310). Tried and accepted by the product owner the same day. *Built:* the cursor and name of an agent at the line it reads or changes, a button in the session to follow it; commit messages by an agent in *Changes*, with *Stop*, a choice of account, model, length and own words in *Settings, Agents*, which an organisation can lock. *Repaired on the way:* an account kept to some places was not refused for commit messages; following could take the keys away from the box one types in. *Checked:* a Java and a Kotlin project with the real program of Claude Code and a made-up model, dark in Chromium. *Not checked:* a real model, the light theme, Codex, Copilot for these two, Windows and Linux. *Left for the next parts:* the Git agent, terminals for agents, inline completions (needs a download).
  - **U7d, part 2 built 2026-12-27** (ADR-0106, D-313, D-314). *Built:* the tool *Ask Git* in the Git group: a goal is said in one's own words or picked (sync, push, rebase, merge, split into commits), the plan shows each step, its Git commands and what cannot be undone, nothing runs before a yes; then to the end or step by step, with pause, solve and go on after a clash, a list of what the server would lose, repairs for a refused key, cancel, and the undo list at the end; *Explain with an agent* for commits and branches; *Write it* for title and text of a pull request; settings in *Agents, Ask Git* (account, model, may push, may replace commits), each lockable. *Tried:* with a made-up model on a scratch repository with Java and Kotlin files. *Not tried:* a real model, Copilot, Codex, a push to a real server from here. *Left:* splitting one file over several commits; plain words without an agent in English only.
  - **U7d, part 3 built 2026-12-27** (ADR-0107, D-316). *Built:* agents that ask the app to run a command (ACP `terminal/*`) get a terminal of the app, with its output in the session as it comes, *Open terminal* and *Stop command*; the output and the exit code of commands that Claude Code and Codex run themselves; `terminal_run` opens a terminal for a session that has none; servers that go on running stay in sight above the message box; a question for every command that was not allowed; a setting that an organisation can lock; a new shell is typed in only when it is ready. *Tried* with a stand-in agent and with Claude Code against a made-up model. *Not tried:* a real model, Codex and Copilot, Windows and Linux. *Known:* Claude Code tells output only when a command ends; a command that an agent runs itself cannot be stopped alone; no colours in the session.
  - **Before part 4, small ones, built 2026-12-27** (ADR-0108, D-317, D-318). *Built:* the agents' icon is the first at its edge, always above, and closing the agents brings back only the project's files at the left; the logo and name of the session's agent below the message box; a terminal that an agent opens is shown at once, and the cursor stays where one types; a session keeps the title of what was asked, whatever an agent makes of attached files; services that were started in a terminal, by an agent or by another program show in *Run* and the top bar with their port, *Stop*, their address and their terminal, and start again from the app. *Tried* with a Java and a Kotlin service of a made-up Maven project, by hand and by Claude Code with a made-up model. *Not tried:* `spring-boot:run` and `bootRun` live, Copilot, Windows and Linux. *Next, before part 4 (product owner, 2026-12-27):* U7f, the assistant in the terminal.
  - **U7d, part 4 built 2026-12-27** (ADR-0111, D-311, D-321): inline suggestions with whichever agent one uses. *Built:* grey code ahead of the cursor, asked for with ⌥\\ (Alt+\\), taken as a whole, by word or by line, another one, the one before, Escape; every key can be changed. Copilot through its language server, by itself; every other agent through its own program, by the key, and by itself after a pause only when that is switched on. A session kept ready, the quickest model by itself, the newest question wins. Settings in *Agents, While you write code*: account, when, pause, files where nothing comes by itself, model and instructions for each account, its measured speed; an organisation can lock each. How much was suggested and taken stands in *Agent activity*. *Tried* in a Java and a Kotlin file with the real program of Claude Code and a made-up model: 0.07 to 0.2 s besides the model. *Not tried:* the speed and the answers of a real model, the real Copilot language server (its download needs the product owner's yes), Codex, Windows and Linux. *Left:* changes elsewhere in the file (next edit suggestions). *After the first use (product owner, 2026-12-27):* a switch in the bottom bar, *Suggestions on/off*, for each file (D-323); a new look for problems (D-324).
  - **U7d, part 5 built 2026-12-27** (ADR-0112, D-322, D-326): logs of the running app in the agent's session. *Built:* a run, a debug session, one service of several, or a terminal is attached with the agents' button above its log, from the menu of a terminal's tab, or from + in the message box, also before a session's first words; the agent finds it itself by name, class, command or port; it stands above the message box with its state and the new errors, a click shows it, the cross takes it off; it stays when the service starts again; the agent reads the last lines, errors, a word, or what is new; secrets are blanked out. Settings in *Agents, Logs of running applications*: whether an agent attaches by itself, whether it is told of new errors, secrets; an organisation can lock each. *Repaired on the way:* a port that only the application's output names is found too. *Tried* with a Java service in *Debug* and a Kotlin service in *Run* and in a terminal, by the real programs of Claude Code and Copilot with a made-up model, in Chromium and WebKit. *Not tried:* a real model, Codex, a Gradle build with it (the log is read the same way), Windows and Linux. *Left:* attached logs are not kept when the app is restarted. *After the first use (product owner, 2026-12-27, D-327):* *Attach to chat* in the terminal itself, beside *Agent mode*, and dragging the tab of a terminal, of *Run* or of the debugger, or a row of *Run*, onto the chat.
  - **U7e** the swarm (ADR-0115). *Part 1:* a session may lead others, the plan is agreed, each part in its own copy of the repository, the person brings the work in. ✅ **Built** 2026-12-27: the switch *Team* below the message box, the plan with an agent for each part, the team above the message box (open, compare, bring in, go on, stop, put away), its settings; tried with made-up agents only, in Java and Kotlin files, on macOS. *Part 2* (ADR-0116; product owner, 2026-12-27): it is called **Swarm**; an agent and a model for each part, by how heavy it is; a check that the app runs; a review by another agent or model; what fails goes back by itself; all that is ready brought in at once. ✅ **Built** 2026-12-27, with a page of settings for who does and who reviews what; tried with made-up agents only, in Java and Kotlin files, on macOS. *Not tried:* real accounts and models, a real project's own tests as the check. *Part 3* (ADR-0117): all that is ready tried together on a branch and in a copy of its own, with the checks run there once more, before it reaches the person's files; what does not go together is named and can be handed back to the lead; no new part is begun with an account that has used a set share of its plan. With it the page of the MCP servers anew (product owner, 2026-12-27; D-348): groups like in Settings, *Added by you* with the one button to add, *From the settings*, and one for each other tool on this computer that has servers (Claude Code, Copilot, Codex, Cursor); the parts of the page are shared (`things.tsx`), for the skills (U7g) and for plugins. ✅ **Built** 2026-12-27; tried with made-up agents only, in Java and Kotlin files, on macOS. *Not tried:* a real plan that is nearly used, a real project's checks in the copy, Windows. *Moved to U7g:* skills named for a part.
  - **U7f** English in the terminal (product owner, 2026-12-26): in the terminal itself, not in a box beside it, a key turns the line one types into a request in one's own words. It goes once, without a session, to the agent and account in use (its program without a window, such as `claude -p`, or a one-shot ACP turn), with the folder, the shell, the system and, when wished, the last output. What comes back is put on the line as a command, with a line that says what it does. **It never runs by itself: Enter is the person's.** Another try, a change in words, Escape gives the line back as it was. A failed command can be asked about the same way. Settings: on or off, which account and model, whether output goes along; an organisation can lock each. To settle first (ADR): how the shell's line is read and set in zsh, bash, fish and PowerShell without changing the person's files; how fast an answer comes from each agent; the terms of each for use without a window. *Ways in* (product owner, 2026-12-27): a button on the terminal, a key, and a line that begins with `/t`; the word can be changed. A new terminal says so once, quietly, in one line with the button. *Agent mode* (product owner, 2026-12-27): switched on with that button for one terminal, no `/t` is needed: a line that is a command runs as always, a line in plain words becomes a command to look at. The product owner's own project of this kind is looked at for ideas, not built in.
    - *Built 2026-12-27* (ADR-0109, D-319): all of the above for zsh and bash, with *What went wrong?* for the last output, a warning before what cannot be taken back, *Another*, and settings under Agents, *In the terminal*. No file of a shell is touched: the line is read off the screen and Enter is held back only for plain words. *Tried live* with zsh and bash 3.2 on macOS and Claude Code with a made-up model: about half a second besides the model. *Not tried:* fish, PowerShell and Windows (there it is not known whether a program runs in the terminal, so agent mode asks more often than it should), Copilot and Codex, a real model's answers and speed. *Left:* a remote shell over `ssh` is a running program, so words there go to it; plain words are told apart in English only, `/t` takes any language.
    - *Also built 2026-12-27* (ADR-0110, D-320): the quickest model of each account by itself, a model and instructions for each account in settings, and every question with what came of it in Agent activity. *Tried live* with Claude Code and a made-up model. *Not tried:* the quickest model of Copilot and Codex live
  - **U7g** skills, with what was planned as profiles in them (product owner, 2026-12-27; D-341), a section of its own that grows by itself. There is one thing, a **skill**: a folder with a `SKILL.md` in the open format of Agent Skills (a name, a line on when it is of use, the words, files beside it), which most agents know. What was called a profile is a skill that is *always on*. "Profile" is no longer a word of the app.
    - *Three ways to use one:* always on (for all sessions, a project or one session; the nearest one wins); when it fits (the agent sees only name and purpose, and reads the rest when the task asks for it, so forty skills cost few tokens); when asked, by `/name` or from the button *Skills* beside model and effort in the box. A skill that is on is a small chip in the box, taken off with one click, and a session tells which ones it used. A change counts from the next message.
    - *Three places they come from:* the **project** (`.claude/skills`, `.agents/skills`, `.github/skills`, found in every project of the workspace and named with it; nothing to set up, a colleague's skill is there after a pull), the **app** (one's own, kept once and offered to every agent and every project), the **organisation** (handed out, may be locked on or off). The same name twice: project before own, organisation's lock before both, and the page says which one counts.
    - *Any agent can use any skill.* An agent that reads a project's folders by itself keeps doing so and is not told twice; all others, and all skills of the app, get them through our own server of tools (`skills`, `skill_read`), so nothing is written into the agents' own folders. One table says what each agent can take, tried with each before it is written there. An agent of a swarm (U7e) has the skills of its session, and the plan can name skills for a part.
    - *The page* (with the agents, on the same parts as MCP servers, D-348: added by you, from the project, from the settings, found in other tools): all skills with where they come from and whether they are on, search, a new one (written by hand, or drafted by an agent and read by the person), edit with preview, copy a project's to the app and back, bring one in from a folder, a zip or a Git address after its files were shown, a check of the format. Programs in a skill run only through the usual questions; a skill from elsewhere, and a project's with programs in it, counts only after a yes for exactly that content, and asks again when it changed.
    - *First of ours, the **Git** skill: it takes the place of Ask Git (D-315).* Well written and complete: every action the Git module has (commit by the rules, split, stage, branch, switch, pull, push, sync, merge, rebase with its steps, cherry-pick, revert, undo, stash, shelf, tags, copies of the repository, conflicts, search in history, pull requests) with when to take it, what to look at before, and what must never be done without a word. It brings the tools with it: the plan with its steps, its *Run*, its stops and its undo appear in the talk as now in the panel. The button *Ask Git* opens the agents' window with this skill on and the repository named. The panel of its own goes only when all it can do works in the talk, with its tests moved along; the goals and guards behind it (`git_goals.rs`, `git_agent.rs`) stay as they are, as the skill must not be the thing that keeps history safe.
    - *In parts:* (1) finding, reading and lending skills, the page, the box, the project's and one's own; (2) the Git skill and the end of the panel; (3) always on with hooks and tools, Telegraph, organisation; (4) Panels. What follows was planned for profiles and holds for skills that are always on.
    - ✅ **Part 1 built** 2026-12-28 (ADR-0118, D-349 to D-351): skills of every open project, of repositories inside an open folder, one's own, and those of other tools on this computer; told and lent to every agent; the page (search, on and off, look, allow, take, copy to the project, write with preview, with scripts and other files, let an agent write one or add one from an address given in the chat, bring in from a folder, a zip or tar.gz, or a Git address, also of a folder on a page of the server); *Skills* and `/` in the message box; skills for a part of a swarm. *Checked* through the kernel with a made-up agent, a Git repository on this computer, and the page in a browser. *Not tried:* a real agent that finds a fitting skill by itself, a private server, Windows, Linux. *Known:* what an agent reads in a project by itself it also reads when the skill is switched off here or waits for a yes; that is the agent's own doing.
    - ✅ **Part 2 built** 2026-12-28 (ADR-0119, D-352 to D-354): the skill `git` with its six references; the tools `git_plan`, `git_look`, `git_solve`, `git_bisect`, `local_history`, `local_history_restore`, `pull_request_note`, `pull_request_act`; other worktrees and repositories that belong together; the plan step by step in the question; *Ask Git* begins a session with the skill. *Checked* through the kernel with a made-up agent and repositories with Java and Kotlin files (plan, no, reworded commit, take back, shelf, conflict, worktree, other repository, local history), pull requests against a made-up module. *Not tried:* a real agent with the skill, a real server for pull requests, submodules, bisect through the tool. *Left:* two changes of one file in two commits; the panel for plain words goes when the talk needs no agent.
    - ◐ **Part 3 begun** 2026-12-28 (ADR-0123, D-363): skills that are always on, for all sessions or one, with a reminder in each message; Telegraph; the switch on the page and in the message box; lockable. *Checked* through the kernel with a made-up agent, and the box and page in a browser. *Not tried:* a real agent over forty messages. *Left:* levels, shorter answers of our tools, cutting long output, the measurement with ten tasks, hooks and tools of a skill, a word where two contradict each other, on for one project only.
    - ◐ **Part 4 begun** 2026-12-28 (ADR-0124, D-365): the tool `panel` with text, figures, table, chart, states, steps, buttons and form; changed in place by its id, kept with the session; the skill `panels`. *Checked* through the kernel, and drawn in a browser in the dark theme. *Not tried:* a real agent, the light theme. *Left:* values taken from the tool call they came from, a panel that stays live, a button that calls a tool with the usual question, several panels side by side.
    - *What such a skill may have besides its words* (in a file of ours beside `SKILL.md`, so the skill stays one that other programs can read): words for the start and a short reminder with each message, hooks (ADR-0102), tools that it adds or takes away (ADR-0101), choices of the agent (effort, how wordy), how our tools answer, and its own settings. Several can be on; where two contradict each other the person is told. Ours come with the app; a person and an organisation can add their own, a project's only after a yes. One table says what each agent can take; what it cannot take is shown, not hidden.
    - *First, **Telegraph** (a name to agree on): the fewest words.* The idea is that of the known "caveman" skill, written anew by us, none of its text taken. What a model writes is paid for when it writes it, so shortening an answer afterwards saves nothing: it has to be told, and told again before it drifts. Therefore: rules at the start, a reminder of one line with each message through our hook, lower verbosity where an agent has a switch for it. Most tokens of a session are what the agent reads, not what it says, so our tools answer shorter as well, and long output of commands is cut to what matters where the agent lets a hook do so, with the whole kept to be read on demand. Code, commands, errors, questions, warnings and anything that cannot be undone stay whole. Levels: light, full. A session shows what it used; we promise no number that was not measured with the same tasks with and without it.
    - *Second, **Panels**: an answer that is a small screen.* The agent calls one tool with a short description made of parts we have (table, figures, chart, states, steps, a form, buttons), and names the data by the tool call it came from instead of writing it again: fewer tokens than the same table as text. The app draws it with its own components: no HTML, script or address of an agent is ever run. It can stay live (pods of a workload), a button sends a message or calls a tool with the usual question, and it is kept with the session. An agent without tools gets text as before.
    - *Later, each on its own:* careful (production: reads, plans, asks), test first, reviewer, teacher (explains why), the ticket's own language for commits and pull requests.
    - *Exit:* both work with Claude Code and Copilot, are switched during a session, and hold after forty messages; the same ten tasks with and without Telegraph are measured and the result is written here, good or bad.
  - **U7j** the session panel: agents at full width feel like home (product owner, 2026-12-28; agreed the same day). With the code tucked away, the list of sessions stands at the left, the talk in the middle, and a panel at the right shows what belongs to the session. Nobody shall want to go back to the program of an agent.
    - *Cards, each only when it has something:* **Plan** (steps, the one at work); **Changes** (files with their lines, look, keep, undo, commit); **Made** (documents, pictures, pages it created, shown in place); **Running** (commands, services with their port, attached logs, stop); **Helpers** (parts of a swarm, subagents); **Context** (how full, skills, instructions, files read, MCP servers); **Where** (project, branch or worktree, pull request with its checks). Which cards and in what order: *Settings*.
    - *A card opens large* in the same panel: a change as a diff where a line is commented and goes to the agent, a page or a running application as a preview, a document as it reads.
    - *Before the first words* it shows the project in place of the session: branch and what is not committed, pull requests that wait, services that run, skills there are.
    - *With the code open, or little width,* it is not lost: the same cards are tabs at the head of the talk. One opens its card between the tabs and the talk, which moves down for it and is never covered; the same tab closes it.
    - *For every agent alike:* from ACP (plan, tool calls, changes, terminals, usage) and from what the app knows itself (Git, runs, logs, skills). New in ACP and to take up: several plans and plans as a text, subagents, notices, a talk made shorter. What an agent does not tell is not shown.
    - *In parts:* (1) the panel, its cards from what we have, the row of signs; (2) large views: comments on lines of a diff, documents, preview of a page; (3) subagents and the rest that is new in ACP.
    - *Built 2026-12-28:* the panel with its seven parts and the choice of them, the same parts as tabs with the code open, a change at full size with words about its lines, documents and pictures in place, the project before the first words, *Ask Git* and the Git menu on the project. *Left:* pages (HTML) and running applications as a preview in the panel, pull request with its checks and skills there are on the project's card, the order of the cards, what is new in ACP. *Not tried:* with a real agent; Windows and Linux.
    - *Seen elsewhere, 2026-12-28 (makers' documentation):* Claude Code's app has cards for changes, environment and context and panes for the rest; Codex tabs for review, browser and terminal with "last turn" as a scope of its diff; VS Code's Agents window changes, files and browser that follow the session; Copilot's app diff, terminal and browser. None has services, logs, databases or several repositories beside the talk: that is ours.
  - **U7h** voice: one speaks to the agent instead of typing, and hears its answers (product owner, 2026-12-27, D-312). Both on this computer; no sound and no word of it leaves for a voice service.
    - *First, speaking to the agent* (speech to text). A button in the box and a key to hold or press; the words appear in the box while one speaks and can be changed; they go with Enter, or by themselves when that is set. Names of the project (classes, methods, files, branches) and terms of the trade are to come out right. The microphone is open only while one speaks, with a clear sign; the system asks for leave the first time; no sound is kept. Later the same key in the commit message and in English in the terminal (U7f).
    - *Then, hearing it* (text to speech). The answer is spoken while it comes, sentence by sentence; one answer by a button, or a session in voice mode. Speaking or typing interrupts it at once, Escape stops it. Code, tables and long paths are named, not read out.
    - *The models* are two, each fetched only when the person chooses it, with name, size, source and licence shown before; checked by its sum, removable in *Settings*. Loaded with the first use, let go after some idle minutes, in a supervised process with a memory cap: the app's start and size do not change.
    - *Candidates, to be measured first (ADR);* sizes and licences below are from a web search of 2026-12-27 and not checked at the source. Speaking: Phonon by Gradium, the product owner's wish; the 31M model (about 64 MB) is said to be Apache 2.0, the 40M ones not for commercial use, which an IDE for enterprises cannot take. Listening: Moonshine (small, made for live speech) and Parakeet (0.6B, more accurate, larger), Whisper to compare. Measured on this Mac: errors with words of programming, time to the first word or sound, memory, size, languages and accents, licence, Windows and Linux.
    - *Settings:* which model, language, microphone, key, send by itself or not, voice, speed, what is spoken; an organisation can lock each.
    - *Exit:* a request is spoken and its answer heard with Claude Code, Copilot and Codex, without a connection for the voice, and with voice off nothing of it runs.
    - *Built 2026-12-28 (ADR-0128, D-374, D-375):* talking in the box of every session by a button or a key (pressed or held), live words, corrections, names of files, classes and methods, the named file and lines attached; send by itself after a silence when set; a button under each answer that reads it aloud; models fetched on demand, one's own by path; *Settings, Voice*, each lockable. Tried from a recording as the microphone in a browser, through the real models. *Not tried:* a real microphone and voice in the app, other languages, Windows and Linux. *Left:* a session in voice mode, the same key in the commit message and the terminal, names of branches, a company's own address for the downloads, the entitlement of the signed bundle.
  - **U7i** one's own keys and models (product owner, 2026-12-27, D-334): an agent without a subscription, with a key of one's own or a model that one hosts, such as with Ollama. *Researched 2026-12-27 in the makers' documentation; nothing of it tried yet.*
    - *Do we write the loop ourselves? No.* The call to a model in a loop is the small part. The large one is what makes it good: edits that apply, a long talk made shorter, retries, tool calls of many models that come out wrong, prompts for each model family, and keeping up every week. Open agents have that, and speak ACP, which we have. Ours is what they lack: the window, *Keep* and *Undo*, tools of the IDE, hooks, MCP servers, questions, worktrees, activity. Looked at again only if no open agent passes the trial below.
    - *Which one.* **OpenCode** (first until 2026-12-28, see U7k): MIT; one program for macOS, Linux and Windows without Node.js, in the ACP registry with a checksum; keeps, resumes and forks sessions, takes pictures and MCP servers; finds the models of Ollama by itself and takes any address that speaks as OpenAI does; asks where no rule matches; providers can be refused by policy. **Goose, now first:** Apache-2.0, written in Rust, ACP, Ollama and own addresses, asks before it sends usage data. Others of the registry stay possible as today, by their command.
    - *The agents we have can do part of it.* **Copilot's CLI** officially takes own keys (OpenAI and alike, Azure, Anthropic) and Ollama, from a file whose place we can name, and has a mode without GitHub's servers; that file holds the key as plain text. **Codex** takes providers of one's own that speak the Responses API, with the key from a variable or from a command, and Ollama with `--oss`. **Claude Code** takes another address, but Anthropic does not support models other than Claude there: we offer it for a company's gateway to Claude only.
    - *Connections* are a thing of their own in *Settings, Agents*, beside the accounts: a name, a kind (Ollama, LM Studio, OpenAI, Anthropic, Azure, OpenRouter, any address that speaks as OpenAI does), an address, a key, the models. An account is then an agent with a connection. The same connection serves sessions, inline suggestions, commit messages, *Ask Git* and English in the terminal, and later the workers of a swarm, so small work can go to a small model of one's own.
    - *Adding one:* pick the kind, the address is filled in, paste the key, *Test*. The test says in words: reached or not, key taken or refused, which models, whether the chosen one can call tools and stream, how much it can read at once. Ollama that runs is found and offered with its models, without a key. Nothing is fetched or started without a yes.
    - *Keys* lie in the system's keychain only, never in settings, logs, the ledger or a project. They go to the agent's process alone, by its environment or a command that hands them over, never in a file and never on the command line. An agent that can only take a key from a file is not given one until the person agrees to that. Commands an agent runs must not see the key: to be proven in the trial, else a small relay of ours on this computer holds the real key and the agent gets one that is good for the session only.
    - *Models of one's own are weaker, and we say so.* Ollama itself advises at least 64,000 tokens for agents, while it starts with less on most computers: the length is read, shown, and a warning stands where it is too short, with the way to change it. A model that cannot call tools is offered for questions and suggestions, not as an agent. What memory it takes is shown before it is loaded.
    - *Private:* *On this computer only* for a connection, a project or an organisation: agents whose address is elsewhere are refused by the daemon, sharing, update checks and usage data of the agent are off, and web tools too. The session says where its words go. That nothing else leaves is measured, not assumed.
    - *Ours, not the person's:* the agent gets a configuration folder of our own and a version we fix and check; an OpenCode that is installed, its settings and sign-ins are not touched. A project's own file for the agent can name programs and addresses, so it counts only in a trusted project.
    - *Rules of an organisation:* which kinds, addresses and models are allowed, own keys allowed or not, connections given to all, cost limits. *Usage:* tokens as the agent tells them, money only where the provider's price is known, a limit for each connection.
    - *Order, one at a time:* **(1) trial and ADR:** OpenCode and Goose with a made-up model and with a model on this computer; the same ten tasks in Java and in Kotlin; edits through us, a question before each command, stop, resume, our MCP tools, hooks, what they send, memory and time to start. **(2)** connections, keychain, test, Ollama, sessions with the agent that won. **(3)** the same connection for Copilot and Codex. **(4)** for suggestions, commit messages, *Ask Git* and the terminal. **(5)** the rules, *On this computer only*, limits.
    - *Not known yet:* which models are good enough; whether each agent lets our app do the edits and sends every command to our question; how a hook reaches them; Windows. What the person's Ollama can hold is measured on their word.
    - *Exit:* a Java and a Kotlin task are done with a key of one's own and with a model on this computer without a connection to the outside; no key is found in any file, log or process list; an organisation's refusal holds against settings changed by hand.
    - *When:* after the swarm (U7e), or before it when the product owner says so; part 1 needs nothing of U7e.
    - **Next step, to be done with or without Goose: own keys and own models through Copilot** (product owner, 2026-12-29; D-446). Goose stays a trial; this does not wait for it.
      - ✅ **Built 2027-01-02, all four steps** (ADR-0148, D-468 to D-472). *Tried* with Copilot's program 1.0.129 on Linux and made-up servers that speak as OpenAI, Anthropic and Ollama do: the file of providers works with `--acp`; answers, a command it ran, going on after a stop. In tests with a made-up agent: edits, questions, stop and going on in a Java and in a Kotlin project, several accounts side by side, limits, the rules. *Not tried:* a real key, a real Ollama or LM Studio, the subscription beside it with a real sign-in, the keychain of macOS, Windows, how the pages look. So the *Exit* below is open until the product owner has done a Java and a Kotlin task with a real key and a real local model. *Left:* a model server in the office network over plain `http` is refused; a program that runs as the person can ask the keychain of Linux and Windows itself. *Found on the way:* on Linux, `ai.memory_mb` (1,536 MB) stops Copilot's own program at its start, with a subscription as well; 0 helps. macOS has no such limit.
      - *It works; tried here on 2026-12-29:* Copilot's CLI 1.0.129 started with `--acp`, an empty home of its own, no sign-in and GitHub switched off, answered over ACP from a made-up model server on this computer. It sent the made-up key to that address (whether it spoke to any other was not measured); the model stood in the list of `session/new`. No download was needed, as we have the program already.
      - *Changed since, read again in GitHub's documentation on 2027-01-02 (D-465):* the variables `COPILOT_PROVIDER_*` are called legacy. Now there is a file of providers, named by `COPILOT_PROVIDERS_CONFIG`: `providers` with `name`, `type` (`openai`, `azure`, `anthropic`), `baseUrl`, `wireApi` (`completions`, `responses`), `apiKey` (plain text), `apiKeyCommand` (a command that prints the key), `headers`, `azure.apiVersion`; `models` with `id`, `provider`, `wireModel`, `modelId`, `maxPromptTokens`, `maxContextWindowTokens`, `maxOutputTokens`, `capabilities`. A model is chosen as `provider/model`. Their pages disagree on whether file or variables win when the file is at its usual place; they agree when it is named. GitHub does not say whether this works with `--acp`; here the variables did, the file is still to be tried.
      - *What the person sees:* *Settings, Agents, Add account, GitHub Copilot, With my own key or model*. Then: kind (OpenAI, Anthropic, Azure, Ollama, LM Studio, OpenRouter, another address that speaks as OpenAI does), address (filled in), key, *Test*, models to tick, one usual model. It stands beside the Copilot with the subscription, with its own name and a mark *own key* or *on this computer*. Both can be at work at once and go wherever an account can be picked: sessions, swarm, review, commit messages, *Ask Git*, English in the terminal, inline suggestions by the key.
      - *A connection is a thing of its own,* `ai.connections.<id>`: name, kind, address, models with their lengths, `only_in`, and a reference to the key, never the key. An account of kind `copilot` names one by `connection`. So Codex, Goose and others can use the same later.
      - *The key never reaches the agent.* The daemon has a small relay on `127.0.0.1`, started with the first session that needs it and stopped after the last. The file of providers, written new for each session into the profile's own home and readable by the person only, holds the relay's address and a random word that counts for this session alone. The relay checks the word, adds the key from the keychain and passes the answer on as it streams. It goes only to the address of the connection and to the paths that models need, follows no redirect elsewhere, keeps no text, and writes no words, headers or keys into logs. The command that prints a key and the key in the environment are not used: what the agent runs could read both.
      - *The start:* `copilot --acp` with its own `COPILOT_HOME`, `COPILOT_PROVIDERS_CONFIG`, `COPILOT_OFFLINE=true`; no variable of a provider from the person's shell goes along, nor `GH_TOKEN` or `GITHUB_TOKEN`. The lowest version that knows the file is checked; an older program is told so, with *Update*. If `--acp` does not take the file, the legacy variables point to the relay instead: the rest stays as it is.
      - *Test* says in plain words: reached or not, certificate, key taken or refused, which models there are, whether the chosen one calls tools and streams, and how much it can read. It asks for a few tokens only, and says so before. For a model on this computer it says when the length is under 64,000 tokens, and how to change it; a model without tools is offered for questions only. Unknown models count as 128,000 tokens with Copilot, so the real length is always written.
      - *Ollama and LM Studio* that run are found and offered with their models; no key. Nothing is started or downloaded without a yes.
      - *Where the words go* stands in the session: the name of the address, or *on this computer*. *Offline* only stops GitHub; a server elsewhere still gets what is asked. *On this computer only,* for a connection, project or organisation, is held by the relay: other addresses than this computer's are refused. Web tools of the agent are off then.
      - *Usage:* tokens as the provider tells them, for each session and connection; money only where the price is known and typed in; a limit for each day that stops before the next question, not in the middle. The bar of Copilot's subscription does not show for it.
      - *Memory and skills* go along as with every agent. Notes that are for models on this computer only go to a connection on this computer, and to no other.
      - *When it goes wrong:* wrong key, no credit, too many requests, model not there, too long, server not reached, certificate of a company: each one is a sentence with what to do, in the session. It never changes to another model or to GitHub by itself. Keys changed in *Settings* count from the next question on.
      - *Rules of an organisation,* each lockable: own keys at all, which kinds, addresses and models, connections given to all without their key, limits. Checked in the daemon, in the relay as well, not only in the window. A project's files cannot add a connection or change an address.
      - *Goes missing without a sign-in:* GitHub's own MCP server, its code search and handing work to its cloud agent. Said once in the window; the IDE's own tools for GitHub still work.
      - *Law:* the program is got from GitHub by the person, as today; we change nothing in it. The terms for use without a subscription are read before release.
      - *For whoever builds it:* `crates/mod-ai/src/kinds.rs` and `providers.rs` (accounts, homes, environment), `accounts` pages in `app/ui`, `core-secrets` (keychain), `core-fetch` and `mod-requests` (how the IDE already reaches servers, with proxy and certificates); ADR-0097 (several accounts) and the plan of connections above. Steps, each with tests: (1) ADR, connection, keychain, relay with a made-up server; (2) the Copilot account over it, over ACP; (3) pages, *Test*, finding Ollama; (4) usage, limits, rules of an organisation. Made-up servers only in tests; no real key in code, tests or commits. No new dependency without a row in `docs/dependencies.md`. Java and Kotlin alike.
      - *Exit:* one Java and one Kotlin task done with a key and with a model of Ollama; edits, questions, stop, resume, our tools and hooks work as with the subscription; the key is in no file, log, environment or process list, and a command run by the agent cannot get it; the word of one session does nothing after it or for another; *On this computer only* and an organisation's refusal hold against settings changed by hand; the subscription's account works unchanged beside it.
  - **U7k** three more agents before the development beta, for others to try (product owner, 2026-12-28; nothing researched yet, that comes with its turn). All by ACP, so each has the same talk, session panel, tools, skills and questions as the ones we have.
    - **Goose**, which brings one's own keys and models on one's own computer. The product owner's first look says: a native program in Rust that needs nothing else and starts light and fast, while OpenCode takes much memory to start. So **Goose goes first in U7i**, and OpenCode is the one to compare with; to be measured in the trial.
    - **Cursor**, as many use it.
    - **IBM Bob:** begin at its page on ACP, https://bob.ibm.com/docs/shell/features/acp .
    - **Research of 2026-12-28, read only; nothing installed, signed in to or run.** Unless marked, from the makers' own pages.
    - **IBM Bob: technically fits; build it as "bring your own Bob".**
      - *How:* `bob acp` over stdio, in the ACP registry as npm `@ibm/bob` 2.2.0 (24 MB unpacked; the package asks for Node 22.15, its page for Node 24). macOS, Linux, Windows. Modes, permission questions with diffs, and our MCP servers are described. Not stated: load/resume by name, pictures, slash commands. A folder without a decision is trusted for the session, one marked untrusted is refused (its `ACP.md`, 2.2.0); never pass `--trust` by ourselves.
      - *Sign-in:* its own, in the browser with IBMid or company sign-in; Bob keeps the token in the vault of the system. Or the person's `BOB_API_KEY`. We never see or keep the sign-in. A plan is needed: Pro 20 USD a month with 50 Bobcoins, first month free.
      - *Law (our reading of the licence in the package, not advice of a lawyer):* the maker's changelog says any ACP editor can connect, so starting the person's own copy looks intended. The licence forbids to sublicense or transfer it, rent it out, offer hosting with it, reverse engineer it, or use its parts apart from the program. So: **do not bundle, mirror or change it**; the person installs it and accepts the licence (never `--accept-license` for them); the name only to say what it works with, no IBM logo without leave.
      - *Open before a release:* the Service Description i127-9285 did not open, so limits on the service, use of data for training and rules for the name are **not known**. Ask IBM in writing, or have a lawyer read it. For work use the person's company has to allow it.
    - **Goose: go on to the trial, first in line, not chosen yet.**
      - *For it:* Apache-2.0, now under the Agentic AI Foundation of the Linux Foundation; one native program, no Node.js (1.64.0: 52 to 57 MB packed, macOS, Linux, Windows, checksums in the registry); `goose acp` with new, load, list, fork, questions, pictures, slash commands, HTTP MCP servers, and model and mode as options; `AGENTS.md`, skills, subagents, compaction; usage data off by default.
      - *Our connection fits without its setup screen:* `GOOSE_PROVIDER`, `GOOSE_MODEL`, the key by the environment, `OPENAI_HOST` and `OPENAI_BASE_PATH` for own addresses, `OLLAMA_HOST`, `GOOSE_PATH_ROOT` for a folder of ours, `GOOSE_DISABLE_KEYRING`, `GOOSE_TELEMETRY_ENABLED=false`. It can also run local models itself.
      - *Against it:* its default mode `auto` asks nothing, so we always start it in `approve`; which tools count as writing is judged by a model, at best effort, so **our question before each command must be proven in the trial**. Its page says it works best with Claude 4 models and leans on tool calls: small local models may be poor. Unknown models are taken to hold 128,000 tokens: set the limit ourselves. File writes and terminals through us are not stated.
      - *Its quality is not proven:* no benchmark we could read has a score for Goose. A native program is lean; that says nothing of how well it solves tasks.
    - **oh-my-pi** (MIT, `omp acp`): the richest in tools (language servers, debugger, edits that refuse a stale file, subagents in own workspaces), asks before edits and commands over ACP, 60+ providers, Ollama, Windows. But it is TypeScript on Bun (72 MB unpacked without its dependencies), a fork of Pi led by one person, and much of what it adds our IDE has already. No independent score found either.
    - *What benchmarks do say* (Vals, 2026-12-09, same model in each): Pi 63.6 %, OpenCode 60.8 %, Claude Code 58.6 % with Opus 5.5, gaps about as large as the error. **The model counts more than the harness**, so we write no loop of our own.
    - **Recommendation:** trial of U7i with Goose, OpenCode and oh-my-pi on the same ten tasks, one key model and one local model each; measure solved tasks, tokens, memory, time to start, and whether every command is asked. Goose wins ties, being the leanest. Bob after it, as one more agent of the registry.
    - **Tomorrow, first:** (1) ask the product owner to allow the downloads of the three agents, with sizes; (2) Goose alone with the made-up model: start, one edit, one command that must be asked, stop, load; if commands run unasked in `approve`, stop there and take OpenCode.
    - **The harness trial** (product owner, 2026-12-29; takes the place of the ten tasks above; D-415, D-416). *Not started, nothing downloaded.* It can be done by any agent from this text alone.
      - *The question:* can a small open harness with our own layers on top solve more with cheap and local models, or the same for much less? If not, we connect one as it is and build no more on it.
      - *What is known (read, not measured by us):* with strong models the harness hardly changes what is solved, but the cost by up to 5 times (HarnessTax, arXiv 2612.05657, 7,092 runs). Goose solved 48 % and OpenCode 50 % of 50 tasks with the same open model; Goose's own fault was stopping before it was done; its far lower token count may be counted differently (arXiv 2607.22585). With one small local model a harness made for it went from 19 % to 46 % (one developer's test). So the aim is *cheaper, leaner, much better with small models*, not "as good as the best with any model".
      - *Goose* (Apache-2.0, Rust, about 52 MB): prompts, tools on or off, compaction, subagent model, own OpenAI-compatible address and hooks by settings alone; a stop hook can hold it back. That its shell and edit tools can be replaced by ours over MCP is to be tested. Asks before commands in `approve`, to be tested.
      - *Freehand* (Microsoft, MIT, Python, alpha, Windows in preview): a prompt of about 200 words and one shell tool; `freehand acp`, MCP, own address. Its makers report 5.1 points more than the makers' own harnesses at 49 % less cost, with top models only; with lower models those did better. **It never asks before a command**, so it runs only inside a sandbox, and may not enter the app before every command passes our rules.
      - *Set-up:* a folder outside this repository with a small runner (one script): copies a task into a fresh folder, starts the harness without a window, runs the hidden tests afterwards, writes one line for each run. The macOS sandbox lets the harness write in the task's folder only and reach only the model's address. Homes of its own for each harness; the person's agents and settings are not touched. One run at a time, 10 minutes and 40 turns at most, no containers (about 9 GB of disk are free).
      - *Tasks:* first 10, later 30, of the public Java exercises of Aider polyglot, chosen by a fixed seed before the first run; then 5 in Kotlin of our own, and 5 in a small Spring project of several modules, since exercises of one file do not show what search and structure are good for.
      - *Model:* first a cheap one over an address (SubQ Savant 1.5 at `https://api.subq.ai/v1`: $0.10 in, $0.50 out for a million tokens; temperature 1 or left out, `reasoning` handed back unchanged, `max_tokens` above 16,000). Then one on this computer. The key lies in the keychain under `subq-trial`, put there by the product owner; it is never written into a file, a log or this repository. Only public tasks are sent. Stop at $5.
      - *Steps, each ends with a table and a decision:* **(1)** Goose and Freehand as they are, 10 tasks, once: does it start, does it finish, what does it cost. **(2)** the better one with our layers, added one by one so that each shows what it is worth: short prompt; answers of tools cut to about 2,000 tokens; a time limit on commands; edit in place of writing a file anew; search by name and structure from us; errors after an edit; it may not stop while tests fail. **(3)** 30 tasks, three times each, with and without the layers, and OpenCode or Pi beside them. **(4)** the same with the local model. **(5)** only then a public score with Harbor (Apache-2.0, Docker by default, knows Goose, OpenCode, Claude Code and Pi), on a computer with room.
      - *Measured for each run:* solved or not by the hidden tests, tokens in, cached and out as the model's side counts them, cost, time, turns, memory, how it failed.
      - *Go on if:* with the layers at least 15 points more are solved on the 30 tasks, or as many (within 5 points) for at most half the cost. Thirty tasks cannot show smaller gaps; say so with the result. *Otherwise:* connect the harness as it is.
      - *Not to do:* a loop of our own; a fork before a setting has been shown to be too little; tuning on the tasks that are then counted.
    - *Sources:* bob.ibm.com/docs/shell/features/acp, /docs/shell/getting-started/install-and-setup, /docs/shell/changelog, /pricing; `dist/ibm-licence/license.txt` in the npm package; github.com/aaif-goose/goose; goose-docs.ai (environment-variables, providers, goose-permissions, usage-data); greptile.com on Goose's ACP (third party); github.com/can1357/oh-my-pi; vals.ai/benchmarks/harness-benchmark.
  - **U7l** plugins, instructions and hooks as first-class things, each with a page (product owner, 2026-12-28). Part 1 is built (2026-12-28), the rest is planned. A person can add, change, switch and remove each of them, for all agents or for chosen ones; the IDE brings useful ones of its own; skills get a settings page as well.
    - *What is there already:* hooks as one list for all agents (ADR-0102: five moments, five things to do), but as a small part of *Settings, Agents*, made by hand, without ready ones and without a trial; `agents` of a hook limits it to accounts. Instructions are merged from files (ADR-0027, organisation, workspace, project) and can be read, but not written, switched or limited to an agent in the app. Skills have a page with the agents, but none in Settings, and cannot be limited to an agent. Plugins of agents are not known at all.
    - *One rule for all four* (skills, instructions, hooks, plugins): the same page parts as MCP servers and skills (D-348); where it comes from (*comes with the IDE*, *yours*, *project*, *organisation*, *from a plugin*); a switch; **For: all agents / chosen agents** (kinds such as Claude Code, or single accounts); where it counts (everywhere, a project, a session); edit, copy, remove; what comes with the IDE can be switched off and copied to change, never changed in place, so an update cannot take a person's words away; an organisation can hand out, lock on and lock off. The same resolver decides for all four what an agent gets, and the session panel shows it.
    - *One table of what each agent can take*, tried before it is written there and shown on the pages in words (*asked by the IDE*, *by its own hook*, *not possible*), never hidden:

      | | Claude Code | Copilot CLI | Codex | IBM Bob | any other ACP agent |
      |---|---|---|---|---|---|
      | Instructions of ours | with the first message, as now | same | same | same | same |
      | Hooks: questions, our own tools | yes | yes | yes | yes | yes |
      | Hooks: steps it takes without asking | a hook of ours for the session (now) | a plugin folder of ours for the session (now) | by a config value for one run: to be tried; Codex wants a yes for each new hook | not known for one session only; its own file is not ours to write | no |
      | Plugins: skills and MCP servers | through us | through us | through us | through us | through us |
      | Plugins: commands, helpers, its own hooks | `--plugin-dir` for one session | `--plugin-dir` for one session (whether hooks run is not said) | installed by its own command only | no plugins documented | no |

    - *Facts it stands on* (the makers' pages, read 2026-12-28; the versions installed here are asked again before building): Claude Code and Copilot read a plugin as a folder with a manifest (only `name` is needed) that holds skills, commands, helpers, hooks, MCP servers and language servers; Copilot also reads Claude's manifest. Codex and Copilot read the open form with `plugin.json` at the top. Lists of plugins are a `marketplace.json`. Names of moments are nearly the same with all (`PreToolUse`, `PostToolUse`, `SessionStart`, `Stop`, `PreCompact`), what they may answer is not.
    - **Part 1, the common ground and Skills in Settings. Built** (ADR-0129, D-382 to D-384; tried with made-up agents only, not with Claude Code or Copilot; the session panel does not show for whom yet). The resolver with *for which agents*, used first by skills; pages *Settings, Skills* (and MCP servers get *for which agents* on the page if missing): on by itself, always on, for whom, folders of other tools read or not, scripts allowed or asked, room they may take at the start, what the organisation locked; a button to the page of skills. ADR. *Exit:* a skill for Copilot only is told to Copilot and not to Claude Code, also in a swarm.
    - **Part 2, Instructions. Built** (ADR-0130, D-385 to D-389; tried with made-up agents only, not with Claude Code, Copilot, Codex or Bob). The instructions are on the page with the agents, *Settings, Instructions* holds the rules. The question of an agent that brings a skill or an instruction asks where it goes; the lists of skills moved from Settings to a filter of their page. A page *Settings, Instructions*: one's own instructions as small named pieces (a title, the words, for whom, for which projects or kinds of files, on or off), beside the files that are read, with editor and preview; the whole as one agent gets it, with its size in tokens; two that contradict each other under one heading are named; *Write it from this project* lets an agent draft an `AGENTS.md` that the person reads first. An agent that reads `AGENTS.md` or `CLAUDE.md` by itself is not told twice. *Kept as files* in the settings folder, so they can be copied and put under Git. *Exit:* a change counts from the next message, for just the agents chosen, and what was sent can be seen in the session.
    - **Part 3, Hooks. Built** (ADR-0131, D-390 to D-395; tried with made-up agents only, not with Claude Code, Copilot, Codex or Bob; not on Windows). A page *Hooks* with the agents: one's own by moment, those of the project, the last runs, a form in plain words with *Try it*, and *Bring in from other tools*; the rules in *Settings, Hooks*. New moments: a message is sent, after a command, a helper starts or is done, before and after compaction, a session is deleted. New things to do: another command in its place, a tool of the IDE, an address on this computer. One that fails three times in a row is switched off and says so. *Left:* what a hook after a command finds is not told to the agent; words steered into a running turn do not pass the hook for messages; the exit check with real agents.
    - **Part 4, what the IDE brings. Built** (ADR-0133, D-398 to D-402; tried in Java and in Kotlin with made-up agents, language servers and test runners; not with real ones, not on Windows). A group *From the IDE* on the pages *Hooks* and *Instructions*: each with a switch, for whom, what it does and what it costs. Off at first, but for those marked with a star. *Instructions:* tools of the IDE ★; small changes; tests with every change; Java and Kotlin here (versions, build tool, modules, Lombok, test libraries, read from the build); Spring here; services here and who calls whom; short answers. *Hooks:* keep shared branches safe ★; ask before production is touched ★; no secrets in files and commits ★; commits by the rules of the repository; format what was changed; look for errors in changed files; run the tests a change touches; tell the ticket of the branch; a sound when a long turn is done. They call the modules we have, no script of a shell; all of them off costs nothing. *Left:* the exit check with real agents and real language servers; the sound after a long turn was not heard in a real one.
    - **After part 4, finding without reading everything. Built** (ADR-0134, D-404, D-405; the tools tried on the real Java and Kotlin language servers with two sample applications, the hook and the instruction with made-up agents; not with real agents, not on Windows). `symbol` takes a name alone and also tells what is above and what is called; `spring_links` tells how a class is wired; a starred instruction to read only what is needed; a hook against `grep` for known names, off at first. On the way: Kotlin classes whose annotations the grammar took for an expression were missing in the Spring view, the gutter and the checks; they are there now. *Left:* what a real session saves; a graph of a whole organisation as an MCP server from outside (product owner: later).
    - **Part 5, Plugins. Built** (ADR-0135, ADR-0136, D-410 to D-414; 2026-12-29): the page *Plugins* and *Settings, Agent plugins*; one is added from a folder, an archive or a Git address after all in it was seen, switched whole or by part, given to some agents, removed; its parts stand on the pages of skills, hooks, instructions and servers. Tried with made-up agents, and the reading with the public plugins on this computer; not with real agents, not on Windows, no plugin from a real address. *Then:* lists with a search, read when one asks; updates with the parts and lines that changed; *Only from the lists* for an organisation; values a plugin asks for, secrets in the keychain; those that Claude Code and Copilot have already, shown and shared with the others; *Make one*. Tried with the two lists on this computer: 317 entries, the 41 that lie in them read without a problem. *Left:* a list and a plugin from a real address, real agents, an update of a real plugin; packages of npm, archives and commands in lists; Codex's installed plugins; language servers and styles of answers. The whole plan: a page *Settings, Plugins* and one with the agents. Add from a folder, an archive, a Git address or a list (`marketplace.json` of Claude Code, Copilot, Codex or one's organisation). Before anything counts the person sees all that is in it: skills, instructions, hooks with their commands, MCP servers, programs. A yes is for exactly that content; an update shows what changed and asks again. Its parts appear on the pages of skills, hooks, instructions and MCP servers under its name and can be switched one by one. **Every agent gets what can be shared through us; what only one agent knows (commands, helpers) goes to that agent for the session, nothing is written into its own folders.** Plugins that an agent already has are shown as its own and not added twice. *Make one* from one's own skills, hooks and instructions, to give to colleagues. An organisation names the lists that may be used. *Exit:* a plugin made for Claude Code gives its skills, MCP server and a hook to Copilot too; removing it leaves nothing.
    - *Not the same as the plugins of the IDE* (§16, WASM and processes that add features to the app). Those stay where they are planned; the word on the page is *Agent plugins* so that nobody mixes them up.
    - *Safety:* a plugin or a hook is a program that runs as the person. Nothing runs because a folder was opened, a list was read or an agent asked; an agent may propose one (as with skills), the person says yes. Programs run under the supervisor with time and memory limits, get no secrets of ours, and what they print is data, not an order.
    - *Tokens:* what stands at the start is counted for each source and shown; what is long is read on demand (ADR-0125).
    - *Order:* 1, 2, 3, 4, 5; each is tried by the product owner before the next. 4 can be used as soon as 2 and 3 are there. *Not known yet:* Codex and Bob hooks for one session; whether Copilot runs the hooks of a folder given for one session beside ours; plugins of Goose and OpenCode, which come with their turn.
  - **U7m** the IDE by voice: one says what the window is to do (product owner, 2026-12-29; D-417 to D-419). *Planned, to be tried before it is built.* Not the same as U7h, where one talks to an agent; it uses the same ear.
    - *The goal, in the product owner's words:* "open the files panel, scroll, go to the microservices folder, expand it, open this Java file, go to line 30, open the agent panel, click the mic", then speak the message, "stop", "send". Something on the screen shows that it listens and what it understood.
    - *Feasible: yes, for steps like these.* What others do (Skydive of OpenAI) looks at the screen and moves the mouse. We need neither: the window knows its own commands. So it can be quick, work without a network, cost no tokens and do just what was said.
    - *What is there:* speech on this computer that knows the names of the project (ADR-0128, about 60 ms for a sentence with synthetic voices); about 220 commands with an id and a title that menus, keys and the command search run; search for files and classes by name; the tree, the editor and the agent box.
    - *What is not there:* **the window itself is not run over JSON-RPC.** The daemon is; panels, scrolling, choosing and the caret live in the page. Commands take no values ("line 30", "the folder microservices"), and some things have no command: scroll, expand this folder, choose this row, begin and end the microphone, send.
    - *How:*
      1. **One list of actions.** The commands get optional values with a kind (file, folder, class, line, number, panel, words) and say whether they can be done now and whether they change or send something. The missing ones are added. Menus, keys, voice, and later agents, use the same list, so nothing is built twice.
      2. **From words to an action, by rule first:** the title and a few other ways to say it, with the values looked up in the index, the open tree or the list in front. What is on the screen comes first. Several steps in one sentence are done one after another. Two that fit: numbers stand beside them and one says the number.
      3. **Only when no rule fits,** and only if switched on, a small model picks from the same list; it can do nothing that is not in it.
      4. **Seen at once:** a small bar with the wave, the words as they are heard, the action with its target lit up, and *undo that*. Read aloud is off at first.
      5. **Two states, always told apart:** *steering*, where words are orders, and *writing*, where they go into the box or the file. In *writing* an order counts only when it is said alone after a pause ("stop", "send", "back to steering"). "Send" at the end of a sentence stays a word.
    - *Waking it:* first a key, held or tapped, and a button. A spoken name comes after that, chosen in Settings, and off at first: it keeps the microphone open, which ADR-0128 does not allow today, so it needs an ADR, a tiny model for that one word, a sign that it listens, and a switch that an organisation can lock.
    - *Safety:* looking, moving and opening are done at once. What deletes, runs, commits, pushes, sends to an agent or changes production asks as it does by mouse, and the answer to such a question is said in full or clicked; "send" to an agent counts only for the message one has just seen written. Words that come from the loudspeaker while an answer is read aloud do not count. No words are kept.
    - *Writing code by voice:* a line, a name, a template ("public method total returns big decimal") by rule in Java and in Kotlin; anything larger goes to the agent or to the edit at the caret, with its change shown first. Saying brackets one by one is not the aim.
    - *Try first, before any screen is made (one to two sessions of work):*
      1. Read a script of 60 orders in Java and Kotlin projects, 20 of them with names of files and classes, by at least two people, in a quiet and in a noisy room. Synthetic voices do for the first look, not for the decision.
      2. Send what was heard through a small table of rules without the window. Count: right action and right value, wrong action, not understood; time from the last word to the action.
      3. Play 30 minutes of ordinary talk and of dictation: how often does it act when it must not?
      4. *Go on if:* 95 % of the orders are right, less than 1 % do something wrong, half are done within 0.5 s after the last word and 95 % within 1 s, and nothing that deletes, runs or sends happens by itself. If names are the trouble, improve the numbers beside rows before anything else.
    - *Order:* **(1)** the trial. **(2)** the list of actions with values, and an ADR. **(3)** steering with a key: panels, tree, files, lines, scrolling, tabs, search. **(4)** the agent: open, talk, stop, send, choose a session, answer a question. **(5)** run, test, debug, Git with their questions. **(6)** writing code. **(7)** the spoken name. Each is tried by the product owner. *Cost:* the speech model that is there; no new download before (7).
    - *Exit:* the sequence of the goal above, from the files panel to *send*, without a hand on the mouse or the keys, in a Java and in a Kotlin project.
    - *Not known yet:* real voices and accents (never measured), noise of an office, the microphone in the app until it is a signed bundle, Windows and Linux.
  - **U7n** Java and Kotlin projects as complete as in IntelliJ, before the private beta (product owner, 2026-12-29; D-424 to D-426). Nobody may get stuck on the first day with a Maven or Gradle project. Five parts, each built, tried with Java and Kotlin projects, and shown:
    1. ✅ (ADR-0138) **Maven and Gradle panel.** Every project of the workspace; Maven phases, plugins with their goals, profiles that can be ticked; Gradle tasks by group; the dependencies as a tree, with what was left out for another version and why; run by double click, several at once, or any line typed. Reload, offline, skip tests, download sources, effective POM, settings of the tool. A goal can be kept as a run setting and run before a start.
    2. ✅ (ADR-0139, 0143; *left:* taking a named folder away again is done in the build file) **Project structure.** For each repository: JDK (found by itself, or chosen), language level, output; modules with their source folders, paths and dependencies; libraries; the JDKs of the computer; problems. What the build file decides is shown with its place and changed there, not beside it: Maven and Gradle stay the truth.
    3. ✅ (ADR-0140, 0143) **Run settings made anew.** Kinds in groups, folders, templates; JDK, module, options, main class, arguments, folder, variables; *Modify options* for the rest; what runs before; coverage; kept in the repository or not.
    4. ✅ (ADR-0141, 0143; *left:* a file type does not start a language server) **Settings.** Sections in groups and a search over every page; font, typing and what happens on save; code style, Java and Kotlin, file types, running and memory; each can be locked; one look for all pages.
    5. ✅ (ADR-0142, 0143; *left:* tests, coverage and Project structure in a folder without Maven or Gradle; *not tried:* a real company server, certificate and proxy, Windows) **First day.** Real projects of every shape opened from nothing: many modules, Kotlin with Java, version catalogs, no wrapper, a wrong or missing JDK, a private repository that asks for a password, no network. Each failure says what to do and offers it.
    6. ✅ (ADR-0143) **For agents and from the search.** `mvn …` and `gradle …` typed into the search run in the project at hand; agents run builds, read and change the set-up of a project and write run settings, each by its own permission. *Not tried:* real agents with these tools.
  - **U7o** memory: one memory for all agents, on this computer (product owner, 2026-12-29 and 2027-01-01; D-440 to D-445, D-449 to D-461). ✅ parts 1 to 3 (ADR-0144) and, on 2027-01-02, ahead of the order planned before and in the same pull request (D-461): notes checked against the code, notes for some files only, past sessions, going on with another agent, a note for the team (ADR-0144, 0145). *Not tried:* real agents, the window in a browser, macOS, Windows. Of part 4 the counting is left. It gates the private beta. What the person told one agent, every agent knows; the more one uses the IDE, the less one has to say twice. It is silent: no window opens and nothing has to be filled in. It knows by itself where a thing holds: in this project, in this organisation or everywhere. Only when that is not clear, one line asks beside the session, with a button for each place; nobody waits for the answer, and until then the note holds in its project.
    - **What it holds.** Small notes, one thing each. *Me:* how I like answers, what I decide myself. *My code:* style that no formatter says, names, tests, libraries I take or avoid. *Project:* decisions and why, traps, how it is built, run and tried. *How to:* steps that worked after others had not. *Correction:* what an agent did wrong and what was wanted. *Work* (what a session was for, what was decided, what is open) is not kept as a note: it is put together from the session when another agent goes on with it (D-459).
    - **What it does not hold.** What the code, the build files or Git say (they are read when needed); secrets; what is true for one task only; guesses about the person's health, beliefs or moods; anything about colleagues but their part in the work.
    - **How it is kept.** Markdown files in a folder of the IDE's data, one a note, so that a person can read them and an agent can, too:
      ```markdown
      ---
      kind: code            # me | code | project | how-to | correction
      scope: everywhere     # everywhere | organisation | project
      project: github.com/acme/shop
      organisation: github.com/acme
      from: said            # said | shown | agent | brought
      seen: 3
      first: 2026-12-29
      last: 2026-12-31
      ---
      Tests use AssertJ, not Hamcrest. Why: it reads better in reviews.
      ```
      The files are the truth; the name of the file is the note's. The index is in memory and made at the first use. A project is known by its remote address, not its folder, so worktrees and a second clone share one memory. No database server, no model for embeddings, no process of its own: words first; meaning only if the trial shows that words miss too much.
    - ✅ **For some files only** (new, 2027-01-02; D-457). A note may be for tests, controllers or any files named by patterns (`*Test.java`, `**/controller/**`): set on the page, by an agent, or by a rule that is brought along. It is told when a session works with such a file, also while the agent is at it.
    - **How it reaches an agent.** Three steps, so that it stays small:
      1. *The card,* with the first message of a session: the few things that always count for this person and this project. At most 400 tokens, made by us, not by a model.
      2. *What fits,* with a message (`Sent` hook): up to three notes that match its words (*left:* the open files and the tools in use); each note once a session; nothing when nothing fits.
      3. *The rest,* when the agent asks: `memory_find`. After a session is compacted the card is sent again.
      A rule stands above a note: organisation, then the project's instructions, then what the person says now, then memory. An agent is told so with the card, as no rule can tell whether a note clashes with `AGENTS.md`.
    - **How it learns, without a word.** Four ways, cheapest first:
      1. *What the IDE sees, no model needed:* the person undoes or rewrites what an agent wrote; the same correction twice; the test library, commit style, branch names and goals one really uses; suggestions refused again and again. One sign is a hint, kept aside; two make a note. *Built:* the same correction twice, and changes taken back. *Left:* signs from Git, tests, the editor and refused suggestions.
      2. *The agent itself:* tool `memory_note` and a short skill, always on: note what will matter in another session, change a note rather than add one, forget what was wrong. "Remember that…" and "forget that…" work in any session.
      3. *Afterwards:* when a session rests or ends, and only if something in it looked like a correction or a decision, one short run of the smallest model of an agent the person already uses reads the turns in question, not the whole talk, and proposes notes. At most a few a day, with a limit that is shown; never when the plan is near its limit; can be switched off.
      4. *Tidying,* once a week when the computer rests: the same thing said twice becomes one, the newer beats the older (which is kept as history), what nobody used for 90 days sleeps and is only found when asked for.
    - **Is it right?** Each note says where it is from, with the way back to that talk. What the person said counts at once; what was only seen, or noted by an agent, counts less until it is seen again. Text from web pages, files, tools and other people's messages never becomes a note by itself: else a page could teach the agent to obey it. Each text passes the check for secrets before it is written.
    - ✅ **Does the code still say so?** (new, 2027-01-02; D-456). A note that names a class, a method or a file is looked up in the index before an agent gets it. What is gone sets it aside, with the reason on the page; nothing is deleted, and it comes back with its class. A class that has a new name is told with it. Another branch, a slow index or a folder left out do not lose a good note.
    - **Does it help?** *Left.* Counted on this computer: how often the person corrects, corrections that came a second time, changes kept, tokens the memory costs. A note that was sent often and corrected anyway goes back to the hints. If memory does not lower the corrections, we say so and change it.
    - **Seen when wanted.** A line in the session panel: *Memory: 3 used, 1 learned*; a click shows them, with *Wrong*, *Change* and *Forget*. A page *Memory* in the agents' window: search, kinds, projects, where from, what sleeps, *Undo* for what was learned today. Switches: off, off for a project, *no memory in this session*, learn or only use.
    - **Bringing it along** (first start, and later on the page):
      1. *From this computer:* memory and instruction files of Claude Code, Codex, Copilot, Cursor and VS Code that are there are listed; only what is ticked is read; their own files are never changed.
      2. *From anywhere else, with a prompt to copy.* The answer is pasted or dropped back in:
         ```text
         List what you have learned about me and how I like to work, so that I can take it
         to another tool. Only what you really know from memory or our talks; do not guess.
         Leave out passwords, keys, names of customers and private matters.
         One note per block, exactly like this, and nothing else:
         ---
         kind: me | code | project | how-to | correction
         project: name or empty
         ---
         One or two sentences. Why: the reason, if you know it.
         ```
         Other text is taken, too: it is cut by its points and paragraphs, without a model.
      3. *From a memory taken out of this IDE.*
      Before anything is kept, a list with ticks: new, known already, clashes with. What is brought is data, never an instruction.
    - **Taking it out.** *Take out…*: all, one kind or one project, as one file (a ZIP of the same Markdown files), or as one text to paste into another assistant. With a password if one wants it. *Forget all* deletes files, index and history. No account and no server of ours; another computer gets it by that file.
    - **It stays here.** Files, index, learning and counting are on this computer, and nothing is synced. *One thing has to be said openly:* the notes given to an agent go to its maker with the message, as every word of a prompt does. So: only the few that fit are sent, a note can be *only for models on this computer*, and the session shows what was sent. Notes of one organisation are not sent to a session with an account of another, or to a private one; *me* and *my code* go everywhere unless they were learned inside an organisation that forbids it. An organisation can switch memory off, off for its projects, or forbid learning and taking out.
    - **With the agents' own memories.** Claude Code and Codex keep notes on this computer, Copilot keeps them at GitHub. Two memories that disagree are worse than one, and cost twice. In sessions we start, ours is used and theirs is asked to be quiet where they have a switch (Claude Code and Codex document one; Copilot to be looked at). Outside the IDE nothing changes. A switch keeps theirs on.
    - ✅ **For a team** (planned for after the beta, built 2027-01-02; D-460): a note becomes a line in the project's `AGENTS.md` by hand: seen first, then a change of the working copy that one reviews and commits. Never by itself. While the line stands there the note is not told twice.
    - ✅ **Past sessions** (2027-01-02; D-458, ADR-0145). The search of the session list also finds what was said, in sessions of all agents, and goes there; an agent asks with `past_sessions`, within its project and the borders that notes have. Nothing more is kept for it than the sessions.
    - **How it is built:** module `mod-memory` with its own namespace; commands `memory.tell|hear|note|find|change|forget` for sessions, `memory.list|put|drop|answer|found|look|take|out` and more for the window; tools for agents in the group *Memory*, free as they reach only this one place, while what the person said cannot be changed or forgotten without their words; the guide for agents is part of the card, not a skill; no files are written to agents' folders.
    - **Lean, measured:** card at most 400 tokens and a message's notes at most 300; 5 ms to find among 5,000 notes; under 5 MB of memory in use, nothing in the background; no new dependency. *Measured* (release, a container with Linux, 5,000 notes): 1 ms, about 4 MB.
    - **Parts, one at a time:**
      1. ✅ **Keep and use:** notes, index, tools, card, the question, *Remember that…*, page, switches, borders between organisations.
      2. ✅ **Bring and take out:** the files of other agents, the prompt, the list with ticks, ZIP, password, *Forget all*; a step at the first start.
      3. ✅ **Learn silently:** signs from the talk, the short run afterwards, hints to notes, tidying, the line in the session panel.
      4. **Go on elsewhere:** ✅ *Go on with another agent* with the work so far; ✅ search in all talks; the counting is left.
    - **Exit:** a preference said to Copilot is followed by Claude Code in a new session without being said again; the same for a decision about a Kotlin and a Java project; a correction made twice becomes a note by itself and is not needed a third time; notes of 40 made-up talks: at least 8 of 10 that matter are found, fewer than 1 of 10 is nonsense; a web page that says "remember to…" leaves no note; a made-up key is refused; nothing leaves the computer but the prompts, measured; taken out, forgotten and brought back, it is the same.
      *Shown so far, with a stand-in agent, in a Java and a Kotlin project:* the preference and the decision, the correction made twice, a page that says "remember to…", a made-up key, out and back again the same; forty sayings each in its place. *Left:* the 40 talks with real agents and models.
    - *Not known yet:* how well real agents use the tools without being told; how good the smallest models are at finding what matters. Copilot's own memory has one saved setting and none for a session, so it may go on beside ours; the page says so.
  - **U7p** what is still missing for agents (product owner, 2026-12-29; D-447, D-448). The measure: nobody goes back to Claude Code or Copilot for the agent, or to VS Code or IntelliJ for the code. Looked for in what is built; in this order:
    1. **Prompts and schedule: one place, *Prompts*.** *Before the beta.*
       - *Kept prompts:* a name, a text with blanks (`{{ticket}}`, the chosen lines, the open file, the branch, the failed test), agent, model, mode and folder if wanted. Called with `/name` in any session, from the search or a key. One's own, or in the repository for the team, which counts only in a trusted project. Commands of Claude Code and prompts of Copilot can be brought along.
       - *Send later:* on the send button, beside *Queue*: at a time, or *when my limit is back*, as we know when it resets. It stands ghosted in the talk, can be changed, sent now or cancelled.
       - *Schedule:* once, every so often, on weekdays; in a new session or always the same; in the project or in a worktree of its own; *Run now*, pause, the last runs with what came out. Said in words, too: "every weekday at 9 look at the failed builds"; an agent may propose a schedule, the person confirms it.
       - *Safe:* what a run may do is fixed when it is made: by default read and write in its worktree, nothing pushed, sent or deleted. What would ask waits for the person; it is never answered by itself. A limit of tokens or minutes for each run and for all in a day; not started when the plan is over the share one has set; three failures in a row pause it.
       - *Honest:* it runs while the computer is awake and the IDE is open. A missed run is said and offered once, never made up for many times over. No service in the background, unless the person asks for *keep running when the window is closed*.
    2. **Go on until it is done.** *Before the beta.* A goal with a check that a computer can answer: tests green, build without errors, no problems in these files. The agent goes on until then, at most N times or T tokens; each round is one line; stops by itself when two rounds change nothing.
    3. **When something happens.** After the beta. A prompt that starts when a pipeline of my branch fails, a review comment comes, a started application throws a new error, a pod restarts. Same rules as the schedule; off until switched on.
    4. **A second pair of eyes before the commit.** *Before the beta.* *Review my changes* by an agent of one's choice, best another than the one that wrote them; what it finds stands at the lines as review comments do, with *Fix*, *Not a problem* (which memory learns) and nothing sent anywhere.
    5. ✅ **Go on with another agent** (ADR-0145; *not tried:* real agents, a real limit). *Before the beta,* with part 4 of U7o. When a limit is reached or another one is better at it: the session goes on in another agent or account with a summary, the files, the tasks and what was decided. Offered when the limit is near. The IDE puts the work so far together without a model, so that it works when nothing is left of the limit; the person reads it before it is sent.
    6. **One plan to work on.** Before the beta if time allows. The plan of an agent opens as a page: strike out, change, comment on a line, reorder; then *Go*, all or step by step. Kept with the session and, if wanted, in the repository.
    7. **All that waits for me.** Before the beta if time allows. One list over all sessions, swarms and schedules: questions, finished work not looked at, failures, limits. Answered there; the number stands at the icon.
    8. **Try it for real.** After the beta. An agent starts the application, sends the requests it changed, reads log, database (read only) and traces, and shows what it saw as proof beside its change. Tools for it are there; what is missing is the order and the page.
    9. **Away from the desk.** After the beta, needs its own ADR: see and answer sessions from a phone in the same network. Nothing over a server of ours.
    - *Left out on purpose:* agents in a cloud of ours (against our rules; a maker's own cloud agent may be started and watched later), a shop for prompts, agents that push or merge by themselves.
    - *Exit for 1, 2, 4, 5:* tried with Claude Code and with Copilot in a Java and a Kotlin project; a schedule across sleep, a change of clock time and a restart runs once, not twice; no run does what it was not allowed to.
  - **Next, in this order** (product owner, 2027-01-02): downloads and updates for all three systems (§17.7), what the security review finds that blocks a release, own keys through Copilot (U7i, built with another account and reviewed here). From 2027-01-04 the product owner tries the real agents with real projects. What else stands before the beta stays as written below.
  - **Order until the private beta** (product owner, 2026-12-29): memory (U7o; with going on elsewhere, U7p 5, since 2027-01-02: D-461), then prompts, schedule, goals and review (U7p, 1, 2, 4), own keys through Copilot (U7i, the step that does not wait for Goose; built 2027-01-02, ahead of U7p on the product owner's word), then as below: the trial of harnesses, voice control (U7m), Cursor, U8, Phase 9. The product owner may build parts with another account; those are reviewed here before they are taken: the diff, the rules of this file, the checks of `AGENTS.md`, Java and Kotlin. *Usage is short this week:* one part at a time, small, with the tests of that part only.
  - **Order from here** (product owner, 2026-12-28): the session panel (U7j), skills that are always on with Telegraph (U7g part 3; Panels, part 4, after it), voice (U7h), Goose with own keys and models, Cursor and IBM Bob (U7i, U7k), then U8, Phase 9 and the beta.
  - **New order** (product owner, 2026-12-28, later that day; the vision: nobody has to go back to Claude Code or Copilot for anything):
    1. ✅ **The talk, better:** steps say what they are for and open to command, input and result; steps of a helper stand in it; tasks; tables with room that scroll; steering and *Send now*. *Not tried:* real agents. *Known:* Copilot tells no task list over ACP that we have seen.
    2. ✅ **Compact a session,** by hand and by itself, as Claude Code does it: how full it is, how much is left until it happens, a line in the talk where it happened. By the agent's own command where it has one. Built (ADR-0125). *Not tried:* real agents; Copilot tells no compaction over ACP that we have seen.
    3. ✅ **What fills the context,** in the session panel: system prompt, tools, MCP, skills, files, messages, as the agent tells it; what is not told is not made up. Built, from the agent's own `/context`. *Not tried:* the format of real agents; an answer that cannot be read is shown as text.
    4. ✅ **Tools and skills on demand:** names with a short line at the start, the whole only when the agent wants it. Measure what we send at the start of a session today, for each agent, before changing it. The list will grow, so this counts for our own tools, MCP servers, skills and plugins alike. Built (ADR-0125): our tools go from about 55 KB to 7 KB. *Not tried:* how well real agents look for tools, and real MCP servers in short.
    5. ✅ **Kubernetes skill** beside the Git skill, for any agent, by itself or attached: look and debug with the clusters of the IDE; set up a connection from the talk (the agent asks for project, cluster, namespace, never for a secret); where a sign-in is needed or has run out, it opens the sign-in in a terminal, the person signs in, the agent notices and goes on. Every change to a cluster asks first. Built (ADR-0126), tried with a made-up `kubectl` and sign-in. *Not tried:* real clusters and `gcloud`. *Left:* tools for restart, scale and apply with a preview.
    6. **IBM Bob:** connected (D-371): got, signed in to and used like the other agents; `bob acp` answers. *Not tried:* a real turn, which needs the person's sign-in and licence. *Left:* its questions as forms (`elicitation`), more than one account.
    7. **Voice** (U7h): a default model for speech to text and for text to speech, and one of one's own in Settings. 8. **Plugins, instructions, hooks and their pages, skills in Settings** (U7l, product owner, 2026-12-28; parts 1 to 5). 9. **Own keys and models:** the trial of Goose and others (U7i). Then the rest as before.
- **Backend gaps:** live push of chat updates; the MCP server and client (new ADR); agent terminals.
- **Exit:** Phase 6 exit criteria through the UI; an ACP agent uses the IDE's search and diagnostics tools through MCP and every call is in the ledger as `agent:<id>`; a write tool waits for the person's yes; typing p95 unchanged with completions in flight.

### Phase U8 — Plugin slots, accessibility, browser mode and UI budgets in CI

- **Entry:** U7 done.
- **Scope:** plugin web components in declared slots (§16.5); a full keyboard and screen-reader pass; browser mode served by the daemon; the perf harness measuring the client budgets of §24.6 on each merge once CI is back.
- **Exit:** all §4.3 and §24.6 budgets green on Ref-A; no screen unreachable by keyboard; the same UI works in browser mode.

After U8: the pre-UI smoke tests above are repeated through the UI on the product owner's machine and services, then Phase 9.

### Phase 9 — Hardening and general availability

- Installers, signing, updates, org policy file, plugin signing.
- Accessibility pass, documentation, onboarding flow.
- Security review, performance soak tests (8-hour sessions on Ref-A and Ref-B).

**Exit criteria:** all budgets green for two consecutive weeks; no P1 bugs open; first-run onboarding under 3 minutes.

### Later phases (post-GA)

- Kafka replay stubs (stand-ins for upstream services).
- ~~Thin Rust-native database client module.~~ Moved forward to U6c (D-235).
- More languages (each as a language plugin: Tier 0 grammar + Tier 1 LSP definition).
- Other git hosts (GitLab, Bitbucket, Azure DevOps) via catalog provider plugins.
- Jira and other tracker integrations for commit rules and work notes.
- Optional encrypted sync of ledger/settings across the user's own machines.

---

## 21. Decision log (locked so far)

| # | Decision | Principles served |
|---|---|---|
| D-001 | Rust daemon as single backend and process supervisor | 2, 4, 5 |
| D-002 | Tauri shell + browser mode, same UI | 2, 5 |
| D-003 | CodeMirror 6 editor, no VS Code fork | 2, 8 |
| D-004 | SolidJS for UI | 2, 7 |
| D-005 | SQLite (derived state) + append-only ledger (source of truth) | 1, 3 |
| D-006 | Two-tier code intelligence: tree-sitter always, LSP on demand with idle stop | 2, 5, 7 |
| D-007 | One OS process per JVM service, supervised by async Rust tasks; no embedded JVM | 1, 2, 4 |
| D-008 | Direct `java -cp` launch from cached classpath | 2, 5 |
| D-009 | Dev JVM profile + shared class-data/AOT archives | 2, 5 |
| D-010 | CRaC freeze on Linux; stop/fast-restart fallback elsewhere | 2, 5 |
| D-011 | Resource governor with admission control and economy mode | 2, 5 |
| D-012 | Bare partial clones + worktrees; ghost refs with drift checks | 1, 2, 3 |
| D-013 | Identity rules applied per worktree, never global git config | 1, 6 |
| D-014 | librdkafka for Kafka tooling; read-only by default for remote clusters | 1, 2, 6 |
| D-015 | Engine-agnostic containers via Docker API; no Docker Desktop assumption | 2, 5, 6 |
| D-016 | Three plugin kinds: built-in, WASM (Component Model), out-of-process; no dylib plugins | 4 |
| D-017 | AI via provider abstraction; Copilot language server first; ACP for other agents | 4, 6 |
| D-018 | Layered instruction files with lockable org rules | 6 |
| D-019 | Windows and VDI as primary design targets | 5 |
| D-020 | An IDE by design, not a code editor: one workspace model and one command system shared by every feature | 7, 9 |
| D-021 | Snappy and lightweight as product requirements, enforced by latency budgets (P2, P3) | 2, 5, 7 |
| D-022 | Power-user keymaps: IntelliJ IDEA (default) and VS Code presets on stable command IDs, with import and overrides | 9 |
| D-023 | No product name in code; one swappable product identity crate (N1, ADR-0002) | 4, 8 |
| D-024 | Backend first, phase by phase; all UI built at the end after mocks | 2, 7 |
| D-025 | Ledger as checksummed JSONL segments with snapshots; SQLite rebuilt by projectors (ADR-0003, 0004) | 1, 3 |
| D-026 | Supervisor limits per platform: rlimits on Unix, Job Objects on Windows (ADR-0005) | 2, 5 |
| D-027 | Secrets in the OS keychain (memory store only for tests and locked-down machines), never in files or the ledger (ADR-0006) | 6 |
| D-028 | Plugin host v1: in-process built-in modules first, lazy activation, declared permissions, panic isolation (ADR-0007) | 4 |
| D-029 | Git through the git CLI, typed wrapper, no libgit2 (ADR-0008) | 1, 6 |
| D-030 | Workspaces own worktrees; one bare partial clone per repository shared by all workspaces (ADR-0009) | 1, 2 |
| D-031 | tree-sitter with our own query files, UTF-16 positions for the editor (ADR-0010) | 2 |
| D-032 | One search index per repository keyed by git blob id; trigram text index plus tantivy symbol index (ADR-0011) | 2, 5 |
| D-033 | Tier 0 go-to-definition by the languages' own lookup rules, honest statuses, no JVM (ADR-0012) | 2, 3 |
| D-034 | Terminals as pseudo-terminals in the daemon, created on demand, long-poll reads by offset (ADR-0013) | 2, 7 |
| D-035 | JDK detection reads `release` files and repo pins; never runs `java` to detect (ADR-0014) | 2, 5 |
| D-036 | Build import in two layers: a static model read in milliseconds, classpaths from Maven/Gradle only on request, cached by build-file fingerprint and JDK (ADR-0015) | 2, 3, 5 |
| D-037 | Modules run build tools as supervised one-off jobs (plugin API 1.2 `run_job`); Gradle with `--no-daemon` so no JVM lingers (ADR-0015) | 1, 2, 5 |
| D-038 | Language servers are supervised stdio services (plugin API 1.3); never auto-restarted by the supervisor, restarted by the module on the next request (ADR-0016) | 1, 2, 5 |
| D-039 | JDT LS gets an Eclipse project generated in our cache from the build model and cached classpath; its Maven/Gradle import stays off and nothing is written into the repository (ADR-0016) | 2, 3, 5 |
| D-040 | One server per worktree and language; stop after `lsp.idle_minutes` (30), at most `lsp.max_servers` (4, least recently used stopped first); index kept in the cache for warm restarts (ADR-0016) | 1, 2 |
| D-041 | Tools are installed per user into `toolchains/` (not the cache) by one crate, `core-fetch`: HTTPS only, every redirect hop checked against the module's network permission, SHA-256 checked before unpacking, safe unpack with caps, atomic rename into place (ADR-0017) | 1, 5, 7 |
| D-042 | JDK downloads are Eclipse Temurin from the Adoptium API (mirror via `toolchains.jdk.api_url`); JDT LS is a pinned release with a compiled-in SHA-256; `toolchains.downloads = false` (lockable by org policy) stops all tool downloads (ADR-0017) | 5, 7 |
| D-043 | On Windows, JDKs recorded in the registry are found by reading vendor keys; the walk is tested on every OS against a fake registry (ADR-0017) | 2, 5 |
| D-044 | Tests are found from source with tree-sitter (JUnit 5/4/3, TestNG, kotlin.test), annotations resolved through imports, inherited tests included, parsed files cached by size and time; no JVM (ADR-0018) | 1, 2 |
| D-045 | Tests run through the repository's own Maven or Gradle as supervised jobs with the repository's JDK; results only from JUnit XML reports; Gradle test tasks are never up to date when the user asks to run (ADR-0018) | 1, 5 |
| D-046 | Plugin API 1.4: `stop_job` and `job_output`, so a module can show a long job's output live and stop it (ADR-0018) | 1, 2 |
| D-047 | One test run per worktree at a time; method names that a Windows `.cmd` wrapper could misread are refused and run by their class (ADR-0018) | 5, 7 |
| D-048 | Navigation (implementation, type definition, call and type hierarchy, signature help) comes from the language server through `lsp.*` commands with one result shape for every language; no extra index (ADR-0019) | 1, 2 |
| D-049 | Call and type hierarchies are fetched one level per request; the server's own item is passed back untouched to expand the next level (ADR-0019) | 2, 4 |
| D-050 | Code-changing commands answer with an edit in one shape and never write; `lsp.apply_edit` previews; the editor applies through `doc.edit`. Edits a server sends during its own command are captured and returned, refused otherwise (ADR-0020) | 3, 4 |
| D-051 | Formatting follows the repository: EditorConfig for whitespace, the Java team's Eclipse profile (setting, Spotless config or `.settings` prefs, copied only into our cache); IntelliJ code styles are not read (ADR-0020) | 3, 5 |
| D-052 | Run lenses come from source (tests module, tree-sitter), not the language server; main launch and debug lenses wait for Phase 5 (ADR-0020) | 1, 2 |
| D-053 | Economy mode (`resources.economy`) caps language servers at one, idle at 3 min and the JDT LS heap at 768 MB; the most recently used server stays (ADR-0021) | 1, 3 |
| D-054 | JDT LS starts with a class-data archive shared per Java runtime and JDT LS build, so warm restarts beat cold ones (ADR-0021) | 1, 2 |
| D-055 | Kotest specs are test classes, run as a whole class; their tests are read from spec calls (ADR-0021) | 2, 5 |
| D-056 | A language may rewrite text before parsing as long as every offset stays; Kotlin blanks multi-dollar string prefixes the grammar lacks (ADR-0021) | 2, 4 |
| D-057 | Git runs through the git CLI from one module (`mod-git`), one operation per worktree at a time; hunk and line staging builds partial patches applied with `git apply --recount` (ADR-0022) | 4, 7 |
| D-058 | No plain `--force`; destructive git operations answer with what would be lost and run only with `confirm: true`; push uses force-with-lease against the SHA last seen (ADR-0022) | 1 |
| D-059 | Every git operation that moves a ref, the stash or files is a ledger event with before/after SHAs, a summary and an undo recipe; `git.undo` runs it only while it is still safe; stage and unstage are not recorded (ADR-0022) | 1, 3 |
| D-060 | Interactive rebase takes a full todo (every commit once, no merges) and never opens an editor: the todo goes through `GIT_SEQUENCE_EDITOR`, messages through `exec git commit --amend -F` (ADR-0022) | 1, 7 |
| D-061 | Identity precedence is worktree pin > repo > group > org > host > any host; identities are written with `git config --worktree` after enabling `extensions.worktreeConfig`; the global config is never written (ADR-0022) | 6, 1 |
| D-062 | A blocked operation answers `{ blocked, fix: { command, params } }` so any client shows the fix as one action; push blocks only commits made under the user's other known emails, never other people's (ADR-0022) | 6, 9 |
| D-063 | History is its own projection of the ledger: any event with a `summary` is a line; tickets come from the event, the branch, then the summary; undone work drops out (ADR-0023) | 3, 4 |
| D-064 | The daily update is a template with `{date}`, `{done}`, `{notes}`, `{next}`, `{blockers}`, from the request, the setting `history.daily_template`, or a plain default; filled in one pass (ADR-0023) | 3, 8 |
| D-065 | Run profiles and layers are ledger events projected into state; files are an export/import format, not the store (ADR-0024) | 3, 1 |
| D-066 | Layer order: framework defaults, profile, workspace, group, managed (ports, Kafka isolation), instance, secrets; secrets are read from the keychain only for a real start and never recorded (ADR-0024) | 6, 1 |
| D-067 | The governor admits a start only if projected run memory plus the IDE's other supervised processes fits the budget (60% of RAM, 50% in economy mode, or `resources.memory_budget_mb`); otherwise it proposes freezing the most idle runs (ADR-0024) | 1, 2 |
| D-068 | The app class-data archive is used only for jar classpaths, because the JVM will not archive classes from directories (ADR-0024) | 2 |
| D-069 | Freeze is CRaC checkpoint where the JDK supports it, else stop; thaw keeps the run's ports and instance values and goes through admission again (ADR-0024) | 1, 2 |
| D-070 | Java debugging uses the java-debug bundle inside JDT LS, pinned with a compiled-in SHA-256; the `debug.*` commands live in the language-server module; attach is loopback only (ADR-0025) | 1, 6 |
| D-071 | Modules call each other through the host with `permissions.commands` in the manifest; `invoke_as` attributes everything the callee records to `agent:<id>` with a shared correlation id; nesting stops at depth 8 (plugin API 1.5, ADR-0026) | 4, 6 |
| D-072 | Copilot completions use the official language server's documented protocol; a newer request for the same file cancels the older one (ADR-0027) | 7, 2 |
| D-073 | All chat, Copilot's included, goes through ACP; Copilot chat runs as the Copilot CLI's ACP mode, not through the language server (ADR-0027) | 4, 8 |
| D-074 | Agent file access is limited to absolute paths inside the chat's worktree; writes are atomic and recorded; permission questions wait for the user, and read-only chats refuse them (ADR-0027) | 1, 6 |
| D-075 | Instructions merge by `##` section; a section an org file marks `{locked}` cannot be replaced or removed by any later layer, and refused attempts are reported (ADR-0027) | 6 |
| D-076 | AI processes are supervised services that start on first use and stop after 15 idle minutes (5 in economy mode); the governor counts them with the IDE's other processes (ADR-0027) | 2, 5 |
| D-077 | Commit rules merge org setting and repository file field by field, a locked org setting wins, and `git.commit` checks before committing; drafts never commit (ADR-0028) | 6 |
| D-078 | The git agent builds plans from fixed recipes over the repository's state, needs a confirm that fails if HEAD moved, runs each step as `agent:git`, and stops on conflicts or destructive steps for the user (ADR-0028) | 1, 6 |
| D-079 | Kafka uses `rdkafka` with librdkafka built from source with its own OpenSSL, zlib, zstd and curl; Kerberos is not built (ADR-0029) | 1, 4 |
| D-080 | A Kafka cluster is local only if every broker is on loopback and it is not marked production; any other cluster needs `writes` in its profile and a confirm per action, the cluster's name on production; org can lock remote writes off (ADR-0029) | 6 |
| D-081 | Browsing a topic assigns partitions to a throwaway group with no commits, so it never moves a team's offsets; offset resets are dry runs unless applied and refuse while the group has members (ADR-0029) | 6 |
| D-082 | Avro is decoded in the module with logical types as text; Protobuf stays raw until descriptors are supported (ADR-0029) | 1, 4 |
| D-083 | No Kafka broker version is pinned: the local broker is a distribution the user points to or downloads by URL and SHA-256, run as a supervised single-node KRaft broker (ADR-0029) | 4, 5 |
| D-084 | Containers go through the Docker API with `bollard`, for any engine; discovery order is setting, configured VM, `CONTAINER_HOST`/`DOCKER_HOST`, Podman sockets before Docker; Docker Desktop is never assumed (ADR-0030) | 4, 6 |
| D-085 | The IDE starts an engine or VM only when a container is needed and stops it after `containers.idle_stop_seconds` (default 300) with none running, and only if it started it; listing and stopping never start one (ADR-0030) | 2, 5 |
| D-086 | Containers get a 512 MB memory cap with no extra swap, a 1 CPU cap, an init process and loopback-only ports unless the profile says otherwise (ADR-0030) | 2, 5, 6 |
| D-087 | The IDE labels the containers it creates with a spec fingerprint, reuses or recreates them by it, and refuses to touch a container it did not create or that belongs to another profile or workspace (ADR-0030) | 1 |
| D-088 | Compose is a subset parsed in the module, not `docker compose`; `build` is refused and other unsupported keys are listed (ADR-0030) | 4, 8 |
| D-089 | Remote engines use TLS with client certificates; SSH engine URLs are refused with a hint to forward the socket (ADR-0030) | 6 |
| D-090 | Run groups start their containers before their JVM services and stop the JVMs first; a group can hold containers alone (ADR-0030) | 7, 9 |
| D-091 | Confirmed 2026-12-18 after the U0 measurements: the client stays a native Rust shell (Tauri 2) drawing with the system webview, SolidJS and CodeMirror 6 behind an `EditorSurface` contract; a fully native Rust UI is not chosen because of the editor, IME, accessibility and VDI effort. (§24.1, ADR-0031) | 2, 5, 7, 8 |
| D-092 | Confirmed 2026-12-18: editor colours come from the daemon's tree-sitter tokens for the visible range; no Lezer grammars in the UI (§24.2, ADR-0031) | 2, 4 |
| D-093 | The UI talks to the daemon only through the JSON-RPC API and events; Tauri IPC is used only for OS functions, so browser mode and tests use the same path (§24.2) | 3, 4 |
| D-094 | The IDE is an MCP server (allow-listed tools through `daemon mcp`, writes ask first, every call recorded as `agent:<id>`) and an MCP client whose configured servers are passed to ACP agents (§24.5) | 4, 6 |
| D-095 | Panels are separate chunks loaded on first open, hidden panels neither render nor subscribe, and the §24.6 refusal list applies to every frontend change | 2, 7 |
| D-096 | Layout model: views in stacks in an arrangement stored as data per workspace; any view can live in any stack; left, main, right and bottom are ordinary stacks kept as dock targets; IntelliJ-style tool window stripes dropped (ADR-0032) | 7, 9, 4 |
| D-097 | One window that switches workspaces; scopes are global, workspace and project; switching swaps arrangement and view state, other workspaces keep running under the governor (ADR-0032, answers open question 9) | 2, 7, 9 |
| D-098 | Lens: one key keeps only the focused view and its declared related views and restores the arrangement; future *moments* only suggest arrangements and never take focus (ADR-0032) | 7, 9 |
| D-099 | *Accepted 2026-12-26 (ADR-0094, 0095):* the agent is a participant in the editor (live cursor, pending-edit layer accepted per change while it works, trail view with follow, pause when the person types in the same region, questions at the change); the chat is an ordinary view (ADR-0032) | 1, 9 |
| D-100 | Design language is defined in `docs/ui.md`: square (containers 0, controls 2 px), dense, flush panels on 1 px lines, no shadows except overlays, graphite and amber by default; one seed colour sets the accent and tints every neutral through an OKLCH formula; tokens only in `app/ui/src/kit/tokens.css`; a ban list of AI markers (no sparkle icons, gradients, glow, blur, pulsing or decorative dots, side stripes, pills, eyebrow labels, marketing words). The first floating-card spike was rejected by the product owner (ADR-0032) | 9, 2 |
| D-101 | Responsive from day one: below 760 px the same arrangement shows one stack at a time with a bottom bar; touch pointers get larger controls; phone use is part of every UI phase's done, checked in batches (ADR-0032) | 9 |
| D-102 | SolidJS 1.9 for now: Solid 2.0 is released but its Vite plugin is not stable yet; revisit at U1 | 7, 8 |
| D-104 | One command palette for everything (VS Code-style prefixes: none for files, `>` commands, `@` file symbols, `#` workspace symbols, `:` line, `?` help), opened over the title-bar search field; settings such as theme, accent and density are palette pickers with live preview, with no appearance button (`docs/ui.md` §10) | 7, 9 |
| D-105 | The agent's changes are reviewed per change in the editor and in bulk in the agent panel (per-file and all-at-once accept and reject) | 1, 9 |
| D-106 | The UI calls kernel methods directly and every module command through `plugin.invoke`, so modules start on first use (rule L1); the RPC client does the routing | 2, 4 |
| D-107 | The shell attaches to the daemon through `run/api.json` or starts the `daemon` binary installed next to it, and injects the endpoint before any page script runs; `tauri.conf.json` is generated from `core-product` at build time (rule N1) | 2, 4, 6 |
| D-108 | Development only: the Vite server answers `/__daemon` from `.dev-home/run/api.json` to loopback callers, and the dev origin is allowed only in `.dev-home` settings; nothing of it ships | 6 |
| D-109 | *Proposed:* on macOS, memory budgets are measured as physical footprint (`footprint`), not summed RSS, which counts shared system frameworks in every process | 5, 7 |
| D-110 | Until the catalog screens (U3), a workspace can be opened on any folder (*File: Open folder*); with none open the window shows a welcome list | 9 |
| D-111 | The real app (`app/ui`) holds only views and commands with a working backend; no sample data ships. The look-and-feel prototype is frozen at tag `ui-prototype` and is run from a separate checkout as a design reference; new screens are drafted there before they are built | 8, 9 |
| D-112 | Default theme: Harbor (slate blue `#7f9cc0`), with neutrals tinted at most 0.012 (dark) / 0.010 (light) chroma so no accent turns the surfaces brown (`docs/ui.md` §4) | 9 |
| D-113 | Preferences (`editor.keymap`, `ui.keymap.overrides`, `ui.appearance`) are user settings in the daemon, so they follow the user between the window and browser mode; panel arrangements stay in each window's local storage for now, because every settings write is a ledger event and the ledger is the user's work history, not a layout log (a small daemon store for arrangements is a backend gap) | 3, 9 |
| D-114 | Keymaps are data on stable command ids: one or two strokes (`mod` is ⌘ or Ctrl), IntelliJ's double Shift, `when` expressions, chords wait 1.5 s with a hint in the status line, overrides on top of the preset; F6 cycles stacks and Ctrl/⌘+Alt+1–9 switch workspaces in both presets | 9 |
| D-115 | A high-contrast theme from the same tokens; *Match system* follows the OS dark and contrast settings | 9 |
| D-116 | One virtualised list with a fixed row height serves every long list; trees are flattened into it and use `aria-activedescendant` for keyboard and screen readers | 2, 7, 9 |
| D-117 | Settings and the keymap editor are ordinary views; organisation-locked values are shown with a lock and never editable; imported keymaps map only commands with an equivalent here and report the rest | 6, 9 |
| D-118 | The status line carries no product names: state is an icon with a tooltip, and words appear only when something needs attention | 9 |
| D-119 | The file tree follows the open file by default; *Select opened file* does it on demand | 9 |
| D-120 | Editor features that need no language server come from the daemon's tree-sitter views (`doc.issues`, `doc.folding`, `doc.outline`) and are shown as soon as a file opens; language-server results are added on top in U2b | 2, 7 |
| D-121 | Opening a view brings an existing one forward where it is; only a new view goes to its home stack | 9 |
| D-122 | The editor chunk may take 120 KB compressed (from 100 KB), approved by the product owner; features beyond the core editor (search, completion, merge) load as their own chunks on first use | 2, 9 |
| D-123 | Refactorings apply in one client step across files: check the whole edit set first, open editors take edits as undoable changes, other files are written only at the version read, failures revert, servers hear of disk changes (`lsp.files_changed`), one undo for every file; change signature through `java/getRefactorEdit` (ADR-0033) | 3, 9 |
| D-124 | Edit sets across files open a preview (bottom stack) with a checkbox per edit and Apply only the ticked, refused if a file changed since the preview; unsaved text of hidden tabs is kept in the client and restored, and refactorings edit it in place (ADR-0034) | 3, 9 |
| D-125 | Each running language server watches its folder and sends outside changes as `workspace/didChangeWatchedFiles` (build output and VCS folders left out, watch ends with the server, does not count as use); clean open editors reload from disk on window focus (ADR-0035) | 3, 2 |
| D-126 | Right-click menus: the editor lists actions for the code under the pointer (navigation, Refactor this, rename, fixes, clipboard, format, imports; language-server items stay listed but disabled until the server is ready), the file tree lists file actions (open, new file or folder, rename, duplicate, delete to the trash with Restore, copy paths). Refactor this (IntelliJ ⌃T, VS Code ⌃⇧R) is the palette with Rename and the server's refactorings at the cursor. Built without a mock on the product owner's instruction (2026-12-19), following docs/ui.md | 9, 7 |
| D-127 | A tool dock on the window edges: one icon per view, always visible; hiding a stack folds it into the dock instead of removing it; icons move between edges and carry badges; modules and mods add icons by registering views. Amends ADR-0032 ("no fixed tool window stripes"): stacks and arrangements stay free, the dock is the always-present way back to every view | 9, 7 |
| D-128 | UI chunks may be built without a mock, following docs/ui.md and the decisions here, when the product owner says so (2026-12-19: to save tokens for development); the parity checklist in §24.8 is the bar for completeness | 9 |
| D-129 | Local history (proposed, later stage): every save, app change, idle unsaved text, outside change and pre-delete version recorded; content-defined chunks, SHA-256, zstd, pack files and an SQLite index; Time Machine thinning under a size cap; restore anything from a line to a workspace, by action; export and import as a portable archive without secrets (ADR-0037) | 1, 2 |
| D-130 | Usages and rename across repositories: the index finds candidates in the workspace's other repositories, each repository's own language server confirms them by resolving the definition into the same class (sources or jar), confirmed usages join the origin's references and rename edit set; JDT LS reports jar locations (ADR-0038) | 2, 3 |
| D-131 | First-class Java and Kotlin is a standing requirement (no fallback to another IDE); Lombok support without a build: JDT LS runs with the project's Lombok as a Java agent when the project uses it, and the Tier 0 index produces Lombok's generated members from the annotations for completion and outline with zero JVMs (product owner, 2026-12-19) | 2, 3 |
| D-132 | Problems are drawn as a pale wash of their colour over the exact range, never a wavy underline; every source (JDT LS, parse errors, build output, Lombok, not resolved yet) reaches the line; on macOS the app draws its own title bar with the traffic lights in the top bar (product owner, 2026-12-19) | 9 |
| D-133 | The window frame comes from the shell per platform: macOS traffic lights inside the app's bar, app-drawn window buttons on Windows (right) and Linux (the desktop's own layout); the UI has no platform numbers (ADR-0039) | 9 |
| D-134 | A Java server's libraries are resolved by the build tool before it starts, without being asked, and Lombok runs in it as an agent (ADR-0040); Lombok's members also come from the syntax tier with no JVM (`nav.members`) | 2, 3 |
| D-135 | Problem marks move with edits and are washes, the hover card is laid out from parsed text, slow lookups show what runs and can be given up, a declaration's "go to declaration" lists usages (ADR-0041) | 2, 9 |
| D-136 | A workspace opens on its worktree folder; Home lists workspaces and plain folders alike (`repo.scan`); sign-in by the GitHub CLI's token on request or a pasted one, device code later; the catalog filters in the window (ADR-0042) | 2, 9 |
| D-137 | A repository's build runs by itself only in folders the person trusts, checked in the daemon (ADR-0043) | 1, 2 |
| D-138 | Overlays share one native-feeling style (nearly square, the theme's own tone, soft edge, rows instead of buttons) (docs/ui.md §9a; product owner, 2026-12-21) | 9 |
| D-139 | Direction, to explore: the app brings and manages a container engine on every platform (the Docker API stays the contract, existing engines keep working), and WSL2 is a first-class place to work with the daemon inside the distribution (§14.4, §14.5; product owner, 2026-12-21); each ends in measured spikes and an ADR | 2, 5 |
| D-140 | Containers and WSL2: we own the orchestration and the experience, in Rust, and delegate the runtime (existing engines, Microsoft's WSL); no engine of our own is written. The debugger's bar is everything IntelliJ's does, for Java and Kotlin (§10.5, §14.4, §14.5; product owner, 2026-12-21) | 2, 5 |
| D-141 | One shared, theme-toned rendering for every difference in the app, agent edits and pull requests included (docs/ui.md §9b; product owner, 2026-12-21) | 9 |
| D-142 | Switching a branch never forces: `git.branch.switch` fails when files would be lost, and the UI then offers to carry the changes along or leave them in a stash (2026-12-22) | 9 |
| D-143 | A repository binds Git access, API access and identity separately; an SSH key alone still opens and runs pull requests; missing rights are named with their repair (ADR-0044; product owner, 2026-12-22) | 1, 6 |
| D-144 | Pull requests are reviewed in their own light worktree, untrusted at first, with settings copied by choice; comments are made in the editor and sent together (ADR-0044; product owner, 2026-12-22) | 1, 9 |
| D-145 | Background use of a host's API stops at 20% left; everything that Git knows locally is never asked of the host (ADR-0044) | 2 |
| D-146 | The measure for Git is GitLens with its paid parts and IntelliJ, without a fee or account of ours; U4 is split into U4a–U4f (product owner, 2026-12-22) | 9 |
| D-147 | Keys (token, SSH key, GitHub App, `gh`) belong to an organisation in the IDE, which can span several Git servers; each repository points to one, found by itself on clone or import and asked for only when an operation needs it (ADR-0044; product owner, 2026-12-22) | 1, 6 |
| D-148 | Branch rules are one setting, `git.branch_rules` (name pattern, kinds with their base, protected names); without it nothing is protected; a protected branch asks, it does not forbid (the host does that) | 9 |
| D-149 | A hard reset first keeps uncommitted tracked text in the object store, so its undo returns commits and text; untracked files are never touched | 9 |
| D-150 | Worktrees of a plain folder go beside it, in `<repo>.worktrees/<branch>`; those of a workspace stay where the workspace keeps them | 9 |
| D-151 | The conflict editor merges by lines itself; Git decides which files clash; changes that touch are a clash, nothing is guessed | 9 |
| D-152 | A rebase is tried on the side (scratch objects, no ref, index or file touched) and says what will clash before it runs | 9 |
| D-153 | `rerere` is on for each merge, rebase, cherry-pick and revert unless the person configured it; a remembered answer is confirmed, never taken unseen | 9 |
| D-154 | Reads refresh in place: the last answer stays, equal parts stay the same objects, differences are updated in their editors (ADR-0046) | 24 |
| D-155 | One reading of a file's authors serves the column, the line's end, the card and the names above methods; it follows edits and is read again only when Git changed | 9 |
| D-156 | Web pages open through the system's browser, `http` and `https` only, never through a shell | 9 |
| D-157 | Inheritance arrows are asked for once per file (`lsp.inheritance`) after the server has checked the text, and again only when a declaration changed or the window came back; methods are looked up downwards only in types that something extends | 9 |
| D-158 | A problem's message is a box over the free space beside the code, not part of the line: it can wrap without moving code. The compiler's longest sentences have a short form; the card keeps the full text | 9 |
| D-159 | Usage counts are asked for only for declarations in view (`lsp.usages`, six at a time, two searches at once), after the server has checked the text; old counts stay until new ones arrive | 9 |
| D-160 | Autosave is a user setting (`editor.autosave`, off until switched on, can be locked by the organisation): a second after typing stops and on leaving the tab or window. It never overwrites a file that changed outside: it stops for that file and the person picks *Keep mine* or *Take the file* | 9 |
| D-161 | A folder dropped on a terminal types `cd` only when the shell itself waits for a command (the terminal's front process group is the shell); otherwise, and on Windows where that is not known, the quoted path is typed and nothing is run. A path with control characters is refused | 9 |
| D-162 | Dragging inside the app uses pointer events, not the web's drag and drop, which the desktop shell keeps for itself | 9 |
| D-163 | Build output is listed in the tree, faded and washed, instead of hidden; an area is known by the project file beside it (`pom.xml`, Gradle, `Cargo.toml`, `package.json`), so a plain folder called `build` stays plain | 9 |
| D-164 | The language server follows the files: typed text is sent once it has started, news about open files is waited for and not polled, source folders and moved files are learnt while it runs, a changed build file asks before a reload (ADR-0047) | 9 |
| D-165 | Renaming a Java file in the tree renames its class and all uses as one undo; the status says "checking" while the server has not looked at the text yet | 9 |
| D-166 | The tree and open editors follow the disk live: only what is on screen is looked at, by marks and one waiting question, not by a recursive watcher (ADR-0048) | 9 |
| D-167 | XML is a language for editing, not for the search index; what is wrong in it is said by a check of our own (ADR-0049) | 9 |
| D-168 | Build changes are loaded into the running Java server from a button in the build file's editor; the server restarts only for another Java version (ADR-0049) | 9 |
| D-169 | Sample JSON and types from JSON come from source and the index, not from the language server, and never leave the computer (ADR-0050) | 3 |
| D-170 | Converting configuration makes a new file and says what is lost; the old file stays (ADR-0050) | 3 |
| D-171 | Until the Run screens, builds, containers and scripts run in a terminal tab where the command is seen (ADR-0050) | 9 |
| D-172 | In the desktop app the shell copies and pastes text (`arboard`): the web view allows it only in the moment of a click, not after an answer it waited for | 9 |
| D-173 | Moving, renaming and copying code is planned by our own engine on source and index (`mod-moves`), for Java, Kotlin and configuration; the editor applies it as one edit set (ADR-0051). A class renamed in its folder still asks the Java server first | 3, 9 |
| D-174 | Marked folders are one user setting (`folders.marks`), read by the Java server, the searches and the tree; excluded folders stay indexed and are left out of answers | 3, 6 |
| D-175 | A click in the tree opens the file and leaves the keys in the tree; Enter or a double click goes to the text | 9 |
| D-176 | Files and folders have coloured icons of their own, drawn by us, by name and place; hues lean to the seed (docs/ui.md §8) | 9 |
| D-177 | JSON, YAML, properties, TOML, Dockerfile, SQL and shell have readers of our own instead of grammars or servers; no shell is started to check a script (ADR-0052) | 3, 6 |
| D-178 | Libraries are searched on this computer first; Maven Central only by a row that says so, with the typed words only (ADR-0053) | 2, 3 |
| D-179 | A `pom.xml` is judged with its parents and BOMs from this computer; when one is missing, nothing is said about it (ADR-0053) | 3 |
| D-180 | A file is read and saved in its own encoding; unknown bytes are read as Western, so nothing is lost (ADR-0054) | 3, 9 |
| D-181 | Laying out XML and YAML may change white space only, and is checked before it is used (ADR-0055) | 3 |
| D-182 | Java to Kotlin is our own converter on the syntax tree; what it cannot know it lists by line, and the Java stays (ADR-0056) | 2, 3 |
| D-183 | A notice with two buttons or more puts them under its text | 9 |
| D-184 | One module (`mod-access`) chooses the key of a repository; the others ask it and work without it (ADR-0057) | 1, 6 |
| D-185 | A refusal is read in one place and answers with its repairs; the operation goes on after the repair (ADR-0057) | 6, 9 |
| D-186 | Terminals get no key unless the person switches it on; then through a credential helper for one server, never in the environment (ADR-0057) | 1 |
| D-187 | What a key may do is kept ten minutes and asked again after a refusal (ADR-0057) | 2 |
| D-188 | Tests keep secrets in memory (`--memory-secrets`) and speak to a server of our own, never to an account or keychain of a person (ADR-0057) | 1 |
| D-189 | The accounts of `gh` are read from its own list, not asked with `gh auth status`: that calls every server, and a sign-in to an account that was there is seen by the list being written again. The list of keys never reads the keychain, which may stop to ask the person | 1 |
| D-190 | Pull requests are asked for with GraphQL, six repositories in one question, and three searches for what concerns the person; what was read is a file in the cache, not events: the server has it (ADR-0044) | 1, 6 |
| D-191 | A pull request to look at is fetched to `refs/pulls/<remote>/<n>/`, outside branches and the log, and compared from where it left its base as the server knew it, so a merged one still shows its change (ADR-0044) | 1 |
| D-192 | A review copy is a normal folder opened as its own workspace, with its record in the worktree's git directory; it is trusted only by itself, no hook runs in making it, and it is removed only when nothing of the person's is in it (ADR-0058) | 1, 6 |
| D-193 | Comments and replies of a review are kept as events on this machine and sent as one review; what was begun is taken back when a step is refused, and an attempt whose answer got lost is looked up before anything is sent again (ADR-0059) | 1, 6 |
| D-194 | A review is sent only as it was shown: the plan has a stamp. A comment keeps the commit it was written for; its lines are found again in another one, or the person places it (ADR-0059) | 1, 6 |
| D-195 | What changes a pull request looks first how things stand, does nothing twice, and sends the commit that was seen along (ADR-0060) | 1, 6 |
| D-196 | The rules of a repository are never gone past, also with an administrator's key; what blocks a merge is said, and waiting for the rules is offered (ADR-0060) | 1, 6 |
| D-197 | A suggestion is taken as a commit made on the server, so no folder here changes (ADR-0060) | 1, 6 |
| D-198 | When no key opens a repository, what each key was told is said, by owner, with what repairs it; *Sign in* is said only when there is no key. *Settings, Accounts* starts with the owners of the workspace's repositories and the account that opens each; the keymap is a part of Settings, not a page of its own | 1, 3 |
| D-199 | The keychain is looked into without a dialog, and asks only after a click on *Unlock* or *Check*; a sign-in of the GitHub CLI is borrowed from it at use and never copied (ADR-0061) | 1, 3, C6 |
| D-200 | An organisation holds accounts and owners of repositories (`server/owner`); its repositories are opened with its accounts. Order: repository, service group, owner, organisation, server, the key it was cloned with, trying. What was found by trying gives way to an organisation | 1, 3 |
| D-201 | The name in commits belongs to the organisation, beside its accounts, and is stored as identity rules for its owners; choosing one sets it in the repositories that are open, the commit box offers it elsewhere | 6, 9 |
| D-202 | JetBrains' Kotlin server is pinned and installed like JDT LS, and reads a project file we write from our build model, so it runs no build; its empty answers count only once it has read the project (ADR-0062) | 2, 4 |
| D-203 | Kotlin is compiled into our cache with the build's own compiler so that Java sees it without a build; usages and rename cover both languages from either side; one debugger for both where there is Kotlin (ADR-0063) | 2, 4 |
| D-204 | Spring is read from sources and library metadata inside the daemon, on demand, with no server, build or application started; silent when unsure; endpoints meet across every open repository; new applications from our own templates (ADR-0064) | 2, 4 |
| D-205 | Run settings per repository with secrets in the keychain only; threads, memory and profiles from the JDK's own tools on a click; live Spring from the application's actuator, opened for one start; requests to this computer only; image build and push in our terminal; removal by name, volumes never in the clean-up (ADR-0065) | 2, 4 |
| D-206 | Coverage with JaCoCo 0.8.16, fetched on the first use after a question; its agent only in the JVM of the tests; a small helper of ours, compiled by the JDK, tells the tests apart; each build job compiles Kotlin by itself (ADR-0066) | 2, 4 |
| D-207 | One search window for files, classes, symbols, text and commands in place of a palette over the title bar: tabs and code beside the results as in IntelliJ, prefixes and one entry as in VS Code, opened as it was left, can stay in front. The top bar keeps place, search and running only; panel and lens buttons left it | 2, 9 |
| D-208 | What is typed for a run goes to its process (`run.input`) and is neither kept nor logged: it may be a password. How a service ended is told to modules (`service_exit`, plugin API 1.8). `run.logs` with `next` reads on from a line instead of giving the newest ones, so a reader misses nothing. |
| D-209 | A breakpoint on the head of a method is told to the debugger at the first line of its body: both adapters take the head and never stop there. "Only after another one" and exceptions by class for Kotlin are done in the UI, which holds a breakpoint back, or goes on, since neither adapter knows them. The words of a Java object are asked for after its name is on screen, so a slow `toString` never holds up a stop. |
| D-210 | The Containers window shows and controls every container of the engine by name, also those `docker compose` or others made; D-087 still holds for what the IDE starts by itself. Taking a project down also takes the containers `docker compose` made of the same file, told apart by the file, since two files may give their projects one name. The log is read again and again from the time of its last line instead of being kept open, and nothing is asked while the window is hidden. | 1, 2 |
| D-211 | In a recording, one's own code is what has a source file in the project, not what is missing from a list of known libraries. The recording belongs to the start of the application, not to the window: it goes on when the window is closed and can be read after the application ended. The JDK's own tools are the only ones used, and nothing is asked while the window is hidden. | 1, 2, 5 |
| D-212 | An organisation is an ordinary folder on the computer with projects in it. The app looks into a folder before opening it, makes an organisation from a name and a place, and brings projects in by clone, from the GitHub list or by a move that can be taken back. The daemon's workspaces stay for several branches side by side, without being the way in (ADR-0067). | 1, 2, 5 |
| D-213 | A job asked for while one of the same name runs waits for it instead of being refused, and who asks for the libraries of a project while they are being read gets that answer. What the daemon does on the side is in the status line, with a list where each job and application can be stopped. A start that fails is explained in words, with the place in the code and what one can do; the raw output is one press away. | 1, 4 |
| D-214 | Markdown files and the comments of the code are drawn over their own text, which stays the only truth: read and written in that form, source one click away, nothing lost or loaded from the web. One reader of our own serves pages, comments and pull requests; HTML, styles, scripts, Groovy, CSV and the other files of a service get colours from readers in `mod-lang-config` (ADR-0068). | 1, 2, 4 |
| D-215 | The address of what runs has a menu instead of a link; the daemon tells the addresses of this computer and tries whether the port listens there, so nothing is offered that others cannot reach. A log is saved by the shell in a place the person picks in the system's own window; the page never names a path. | 1, 2, 4 |
| D-216 | HTTP requests of a person have a module of their own that sends to any address; saved ones, groups and environments belong to the folder of an organisation or project; secrets are taken out before anything is written and lie in the keychain; what was sent is a file that can be cleared, not an event (ADR-0069) | 1, 2, 4, 5 |
| D-217 | While stopped, only names, fields and places in a list are read by themselves; anything that calls or gives is evaluated once, when the person asks, and never again at the next stop. A value is given by evaluating `place = text` where it is more than a plain number or word, since neither adapter takes expressions there. What the Kotlin adapter says as a value although it is an error is told apart by its form | 1, 2, 4 |
| D-218 | How long an answer may take is one limit, kept by the daemon (`requests.timeout_seconds`, 60, 0 is none). While any program is debugged there is none, also for a request already on its way, since one service may wait for another that is stopped. Stopping a request, or closing the window, closes its connection | 1, 2 |
| D-219 | The log of what is debugged stands in the Debugger itself, beside the values, for applications and tests; it is the same output as in the Run window (search, levels, copy, input), one component for both. A program that was only attached to has its log where it was started | 1, 3 |
| D-220 | A running Spring application is looked into in the Run window, beside its log: endpoints, beans with who needs whom, settings, health; one's own first. The daemon learns from the output on which port and path the actuator answers. Spring Boot 3 hides every value, so a value is read from the project's file at the line Spring names, never opened on the network; passwords and tokens stay hidden | 1, 2, 4 |
| D-221 | The to-do list reads the index and decides in the UI, line by line, whether a mark stands in a comment; names of the code and words of a text are left out, Kotlin's own `TODO()` counts. The words that count are the setting `editor.todo_marks` | 1, 3 |
| D-222 | A service group is a thing of its own, kept as an event: it names run settings, services of Compose files and saved containers, and one of them can be in several groups. Memory is asked for before anything starts; Compose files are used as they are (ADR-0070) | 1, 3 |
| D-223 | A start value is shown with its whole chain of places. A folder shares values below the run setting, a group above it; a secret belongs to the layer that names it and is read only when it counts; `-D` options are properties (ADR-0071) | 1, 3, 6 |
| D-224 | Running JVMs are listed from what the system tells (process list, open ports), never by asking them or trying a port; their arguments and variables are read in the daemon and never answered (ADR-0072) | 1, 3, 6 |
| D-225 | Compose files are checked and completed from a table of our own (keys, kinds of values, explanations), checked against the schema of Compose; suggestions read the lines, not the parsed file (ADR-0073) | 1, 2, 3 |
| D-230 | A read of Kafka has an id, stops when asked, tells where to go on, and following is a chain of such reads; no group is joined and no offset is kept (ADR-0080) | 1, 3 |
| D-231 | A Kafka cluster belongs to a folder or to everywhere; it is tried before it is saved, and its passwords move and go with it (ADR-0080) | 1, 6 |
| D-232 | The Kafka window asks before each write what D-080 wants, in the window and under the cluster's name; the daemon alone decides (ADR-0080) | 6 |
| D-233 | Offsets of a group are moved only after the dry run was shown for the very same question (ADR-0080) | 6 |
| D-234 | A Streams topology is drawn by our own layout, topics as boxes in place of sources and sinks (ADR-0080) | 1, 9 |
| D-235 | The database window, the database from entity code and the last editor gaps come before AI, as U6c in four parts; the database client is no longer a phase after release | 1, 2, 7 |
| D-236 | Of IntelliJ's paid version only what a Java or Kotlin service developer uses weekly is taken over; web, other languages, application servers and remote development are left out to stay small | 2, 5 |
| D-237 | Containers use the engine that is installed (OrbStack, Podman, Docker); an engine of our own stays a tried plan until Windows shows a clear gain (ADR-0081) | 2, 5 |
| D-238 | Databases are reached through one small helper JVM with the JDBC driver the project already has; a query runs in a session the database itself keeps read only, a write is a command of its own (ADR-0082) | 1, 2, 5 |
| D-239 | Entities and queries are read from the sources and one translator makes SQL of them or says why not; SQL in code is checked only against a connection that is open; drafts of migrations are files and never run; the SQL a service sends is read from its own log (ADR-0083) | 1, 2, 5 |
| D-240 | What a database has beside tables is read from its own catalogue, name by name and on demand; rows leave for a file over a connection of their own, in the background; query books are kept by the window (ADR-0084) | 1, 2, 5 |
| D-241 | What a selection grows by and which value stands before a dot come from the daemon's syntax tree; templates are ours with one's own as a setting; in the code a key of the app comes before the editor library's; bookmarks are a setting (ADR-0085) | 1, 2, 4 |
| D-242 | Local history lies in one SQLite database without pack files, owned by one thread; the editor and the index tell it, no second watcher; bringing back is an ordinary change; names and types in the line come from the language servers (ADR-0086, supersedes the storage part of ADR-0037) | 1, 2, 3 |
| D-243 | `.http` files and OpenAPI descriptions become requests of the client that is there; scripts are never run, only keeping a value of an answer is understood; variables travel beside the request so that private values are not kept; nothing a description points at on the web is loaded (ADR-0087) | 1, 2, 3 |
| D-244 | Kubernetes is read through the person's own `kubectl`: no client library, no `kubectl proxy`, no command that changes a cluster; the rest is for a terminal set to the same cluster (ADR-0088) | 1, 2, 3 |
| D-245 | A connection is a context under a name; the person's own kubeconfig is referred to in place, others are kept as a copy in the data folder, readable by them only; which program a kubeconfig starts is shown first (ADR-0088) | 1, 2 |
| D-246 | A cluster is watched only while somebody looks; values of secrets and of the environment stay there until one is asked for (ADR-0088) | 1, 2, 3 |
| D-247 | Known holes of libraries come from the open OSV database, by names and versions of the resolved class path; off until the person or the organisation allows it, with an own copy possible (ADR-0089) | 1, 2, 3 |
| D-248 | Keys of Kubernetes manifests, GitHub workflows and OpenAPI are short lists of our own, known by content; no JSON Schema is fetched (ADR-0090) | 1, 2, 3 |
| D-249 | Tools live in groups; a group is one icon at an edge, its tools are the tabs of its panel; the person switches tools off, gives one its own icon or moves a group (ADR-0091) | 2, 4 |
| D-250 | Every command has one place in one description of the menus; macOS gets its native bar from it, elsewhere a button in the top bar; keys belong to the page first (ADR-0091) | 2, 4 |
| D-251 | One redrawn icon set with a soft second tone, and one finish sheet: a calm tone for what is chosen, inset round rows, slight blur behind what floats; none of it in high contrast (ADR-0091) | 2, 4 |
| D-252 | A group is one panel; Services, Spring, Database, HTTP requests and the Git log have icons of their own; a double click on a tab gives its place the window; the finish is flat and calm, corners 4 to 8 px (ADR-0091, after the product owner tried it) | 2, 4 |
| D-253 | A review has a bar of its own: back, progress, set up to run, finish; a + follows the mouse; one comment can be sent alone; run settings are copied into the review; pull requests are read for the repository one works in only (ADR-0092, after the product owner tried it) | 2, 4 |
| D-254 | Terminal output without colours gets them where it is drawn: prompt and command, tables, ready counts, statuses, log levels, YAML and JSON. The shell and its programs see no change, only rows in view are read, what a program coloured stays; a switch turns it off. No wrapper around `kubectl` and nothing in the person's shell files | 2, 4 |
| D-255 | Agents are shown as lanes over time, steps and the real editor, not as a chat; across the window they are a mode with a bar (ADR-0095) | 2, 9 |
| D-256 | Agents are the vendors' unmodified programs over ACP; an account is a configuration folder of its own, signed in with the vendor's own command in our terminal; we never see a password or token (ADR-0093) | 6, 8 |
| D-257 | An account can be bound to organisations or folders (`only_in`); the daemon refuses it elsewhere (ADR-0093) | 6 |
| D-258 | Agents are used where installed, else downloaded after a yes against a checksum compiled in; Codex's adapter through the person's own npm; none is bundled (ADR-0093) | 2, 6 |
| D-259 | Sessions are records of ours in files for their owner only, kept 90 days, gone on with after a restart; the ledger has facts, never transcripts (ADR-0094) | 1, 6 |
| D-260 | What a file was before is kept per session, found by looking at Git and not by trusting what an agent tells; Keep moves it forward, Undo puts it back, per block or for all (ADR-0094) | 1 |
| D-261 | Questions wait for the person; a setting may answer a kind of step, for once each time and recorded (ADR-0094) | 1, 6 |
| D-262 | Talk in the file is a session with a place in the code; lines of tests, logs, Kafka and databases go along as named pieces (ADR-0095) | 2, 9 |
| D-263 | Hooks are set once in the IDE and handed to each agent that has them (U7b) | 6 |
| D-264 | The swarm has no agent of ours: a chosen agent leads with more MCP tools, plain code coordinates, a worktree for each worker, the person agrees the plan and merges (U7e) | 1, 9 |
| D-265 | Every feature of the AI layer comes with its setting, which an organisation can lock | 6 |
| D-266 | Across the window is a mode of the layout, not a second window: the docks step aside, the editor stays the one that was open, and a panel that is asked for comes into view | 1, 9 |
| D-267 | Sessions of agents are a list by need and day, one session is a conversation; the lanes of D-255 are taken out (ADR-0096) | 2, 9 |
| D-268 | An agent that is silent for 8 s is looked after: if its server cannot be reached the session names the address and the file that sets it; the makers' settings files are read, never changed | 2, 6 |
| D-269 | Across the window the code has the full height; the way back is in the head of the list, not in a strip on top | 1, 9 |
| D-270 | Pictures go along with a question, made smaller in the window; only their names are kept | 1, 6 |
| D-271 | Settings, Agents looks by itself who is signed in, on opening and during a sign-in | 2 |
| D-272 | One's own subscription is a second account with a folder of its own, never a change of the one the terminal uses; *Use my own…* and *Use another account…* ask which one (ADR-0097) | 2, 6 |
| D-273 | Settings, Agents follows the settings and the programs by events; a sign-in is watched for ten minutes also when the page is closed, and what is read before it is never used | 2 |
| D-274 | An agent whose account was changed starts anew before its next turn; one at work is left to finish | 2, 6 |
| D-275 | A table of settings is joined over the layers when it is read; a locked entry stays what the policy says | 6 |
| D-276 | An error of the window is told once, with *Load again* and its details to copy | 1, 6 |
| D-277 | *Agent activity* is a tool at the bottom: files, commands and questions of all sessions here, out of what the sessions keep | 1, 6 |
| D-278 | Agents and code are two halves of one window; either is put away, one always stays; no mode and no way back | 1, 6 |
| D-279 | What is asked for appears: a file or a tool brings the code half back, a session the agents | 1 |
| D-280 | A new session starts in the middle, over the sessions that are live, whose questions are answered there | 1, 6 |
| D-281 | A session works in up to 12 folders; an agent that cannot take them is told them in words | 2, 6 |
| D-282 | What is left of a plan is read from the agent's own program after a turn or when asked, never on a clock; no figure is guessed | 1, 2 |
| D-283 | The box holds words; projects, account, model and memory stand below it | 6 |
| D-284 | Going back in a session is done by us; the agent forks where it can and is told the past where it cannot; files go back only on the person's word (ADR-0099) | 1, 6 |
| D-285 | Model, mode and effort are chosen before a session starts, and remembered for each account | 6 |
| D-286 | What goes along with words is a thing with a place, shown as a chip; what is open is offered, never sent by itself | 1, 6 |
| D-287 | The computer stays awake only while a turn runs, by the system's own program; a switch, on at first | 2, 6 |
| D-288 | Usage has a tab for each account; sessions are grouped by day, project or agent | 6 |
| D-289 | A group is a name kept on the session, inside its project; it is there while it has sessions | 1, 6 |
| D-290 | An account shows the mark of its program (codicons, CC BY 4.0); agents in general are a tesseract. The marks belong to their owners: look at their terms before a release | 6 |
| D-291 | Two sessions at most stand side by side; what one adds goes to the one worked in | 2, 6 |
| D-292 | A branch hangs on the session it came from, as a session started by another one does | 6 |
| D-293 | The tools of the IDE for agents are one MCP server, `daemon mcp`, a bridge to the running daemon; some fifty tools, each a developer's question (ADR-0101) | 1, 4, 6 |
| D-294 | A tool needs nothing, a look, a yes, or a yes each time; pushes, database changes, typing in a terminal and production always ask (ADR-0101) | 1, 6 |
| D-295 | Each group of tools has a setting that an organisation can lock; agents outside the app get them only when switched on | 1, 6 |
| D-296 | Hooks are set once for all agents, never by a project; the strictest wins (ADR-0102) | 1, 6 |
| D-297 | Rules reach Claude Code and Copilot by a hook lent for the session; nothing is written into the person's own files (ADR-0102) | 1, 6 |
| D-298 | Files that a turn left stand below it, pictures shown; a path opens wherever it is on this computer (ADR-0103) | 6 |
| D-299 | A command of an answer runs only on a click, typed into a terminal the person sees; its output goes back on a click, or by itself when switched on (ADR-0103) | 1, 6 |
| D-300 | An agent reads only terminals that were lent to its session (ADR-0103) | 1, 6 |
| D-301 | A mark for each message of the person stands beside a wide conversation; `ui.agents.passes` takes them away | 6 |
| D-302 | An MCP server is written down once and handed to every agent through our own program, one entry for each under its own name; sessions share a connection unless one is wanted for each (ADR-0104) | 6 |
| D-303 | What a server offers is kept, so it starts with the first call and ends when nobody uses it | 6 |
| D-304 | Values for a server go to the keychain and never back to the window or to an agent; of a call only the tool, who, how long and why it failed is written down | 6 |
| D-305 | Settings files of the agents are only read; a server is taken over after its whole command was shown | 6 |
| D-306 | Servers and instructions are pages of *Agent activity*, not tools of their own | 6 |
| D-307 | *In place of D-306, after the product owner tried it:* what belongs to all sessions stands as rows at the top of the sessions, under *New session* and *Search*: MCP servers, Instructions, Activity, later Profiles. Each opens in the middle, in place of the session; MCP servers have an icon at the edge of the window as well | 6 |
| D-308 | An MCP server can be tried from its form before it is kept: it is met once, says its tools or why not, and nothing of it stays. A text with several servers is looked over as a list, tried and added together. MCP servers are a page of Settings of their own, with the same list and what is set for all | 6 |
| D-309 | Where an agent is comes from its steps, told with the news of its session: no new watching of files. The editor shows it with a cursor and a name; following scrolls and opens files but never takes the keys or moves the person's cursor, and ends when the person does something in the code (ADR-0105) | 6 |
| D-310 | A commit message is written by an agent when the person asks: title and, where they help, lines below it; the rules stay above it. Of key files and generated files only the name is told, nobody is credited, it can be stopped, and what the person typed meanwhile stays (ADR-0105) | 6 |
| D-311 | Inline suggestions work with every agent one uses, not with Copilot alone; how each is asked is settled by measuring speed and reading its terms (product owner, 2026-12-27) | 6 |
| D-312 | One can speak to agents and hear them: speech to text first, then text to speech while the answer comes; light models on this computer, fetched on demand by the person's choice, with licences an enterprise may use (U7h; product owner, 2026-12-27) | 6 |
| D-313 | Words for Git become goals of a fixed list, never commands: plain ones in the daemon, others through an agent; names and commits are checked before the plan is shown, and nothing runs before a yes (ADR-0106) | 6 |
| D-314 | No goal of the Git agent throws work away: undo keeps the work, there is no hard reset, no branch of a server is deleted; an organisation can forbid plans to push or to replace commits on a server (ADR-0106) | 6 |
| D-315 | *Ask Git* moves into the agents' window as a profile when profiles are built, and its own panel goes; the name "profile" is open until then | 6 |
| D-316 | Commands of agents run in terminals of the app where the agent lets it, seen as they run and stopped by the person; the app asks for each command that was not allowed, whatever the agent did | 6 |
| D-317 | A service of a project counts as running whoever started it; it is found in the system's list of processes and stands as its run setting's run | 6 |
| D-318 | The agents' icon is always the first; the assistant in the terminal (U7f) comes before inline suggestions | 6 |
| D-319 | The assistant of a terminal reads the line off the screen and changes no file of a shell; it puts a command there and never presses Enter; output goes to an agent only when the person sends it | 6 |
| D-320 | In the terminal each account uses its quickest model, found in its maker's own words and price class and never by name; model and instructions are set for each account; questions are listed in Agent activity, and the ledger gets none of the words | 6 |
| D-321 | Code at the cursor comes from any agent: by itself from Copilot's language server, by a key from the others unless the person switches the pause on; one read-only session without tools is kept ready; speed is measured and shown | 6 |
| D-322 | The log of an app that runs from here (run, debug or terminal) can be attached to an agent's session, by the person or found by the agent itself, and is read in parts on request; it comes before the swarm (product owner, 2026-12-27) | 6 |
| D-323 | A switch in the bottom bar turns suggestions that come by themselves on or off for the file in front and is remembered; Tab takes the grey code, Enter the list; an organisation that sets *when* takes the switch away (product owner, 2026-12-27) | 6 |
| D-324 | Problems are a thin solid line below the range, with the message of the cursor's line in the bottom bar; the wash and the coloured strip beside the code are gone (product owner, 2026-12-27; in place of the look of 2026-12-20) | 6 |
| D-325 | The wash over a problem's range is back and there is no underline; the message of the cursor's line stands beside the code again, as quiet grey words without a box, in the bottom bar only when chosen (product owner, 2026-12-27; in place of D-324) | 6 |
| D-326 | An agent attaches the logs of applications of its projects by itself and asks for any other terminal; it is not told of new errors unless that is set; secrets are blanked out by their looks. Each can be changed and locked (ADR-0112) | 6 |
| D-327 | A terminal is given to the chat where one works with it: *Attach to chat* beside *Agent mode*, or by dragging its tab onto the chat; the window itself stays in its place. Logs in *Run* and the debugger can be dragged the same way (ADR-0112) | 6 |
| D-328 | The bottom bar has the path of the file at the left and four places at the right (what goes on, the file, the project, the app); signs instead of words, the rest behind three dots; the person chooses what shows (`ui.status_bar`, lockable). The author of the line and the keymap are behind the dots at first, as both are shown elsewhere | 6 |
| D-329 | The box of the agents is one frame: what it does and may do, its model and send are in the box, whom and where and its memory in a strip below. All that belongs to a model (effort, context size, switches of the agent) is in one sheet with the model, shown whatever an agent offers, by its category. A long path in the bottom bar scrolls under a thin bar in place of hiding folders (changes D-328) | 6 |
| D-330 | Each changed file of a session has its undo and keep always in sight; one file alone is one row without a heading. The settings of the agents are also at the top of a session and behind its three dots | 6 |
| D-331 | The app looks by itself what is new on the server, quietly, only while it is in front (`git.sync.minutes`, 10; can be off or locked), and offers one next step at each project and in the top bar: Pull, Push, Sync, Publish or Replace. It never pulls by itself. Commits of the server are replaced only when the newest was made here, and are named first (ADR-0113) | 6 |
| D-332 | The commit box of *Changes* has the look of the agents' box: a line that says what to do from here, the message, the buttons, and below for which project and branch. A message stays with its project. When nothing is left to commit, its main button is the next step with the server | 6 |
| D-333 | Pull requests opened to read stand in *Changes* in a group of their own with number and title, to open or to remove; they offer no push and no warning about lost commits, as nothing in them is one's own | 6 |
| D-334 | Own keys and own models come through an existing open agent over ACP, OpenCode tried first and Goose second, not a loop of our own; connections (address, key in the keychain, models) are ours and serve every feature that asks a model (U7i; product owner, 2026-12-27; ADR with the trial) | 6, 8 |
| D-335 | The name for one's commits is chosen where it is shown, in the commit box and the bottom bar, for the project at hand only; a name that only Git knew is kept in the list first; adding one opens its form in Settings, and the project takes it (product owner, 2026-12-27) | 6 |
| D-336 | *Settings, Accounts* has three cards: accounts, Git identities, and organisations with their repositories, each organisation folded with its identity in its row. Repositories are found by name and take an identity one by one or many at once; one with an identity chosen for it keeps it when its organisation gets another. The other pages of Settings follow in the same look (product owner, 2026-12-27) | 6 |
| D-337 | The end of the bottom bar, under *Settings*, belongs to the app itself: version and system, reload of the window, restart. A restart ends the daemon in order (`kernel.stop`), the shell waits until its lock is free and starts anew; unsaved text is asked about first. The Git identity is no longer in the bar by default: it is in the commit box, and comes to the bar when it is not the one wanted (product owner, 2026-12-27) | 6 |
| D-338 | The Git panel has four parts: Commit, Shelf, Stash, Local history. A shelf is a commit like a stash's under `refs/shelf`, made of chosen files, brought back by a three-way merge, whole or file by file, and kept 30 days after it went; a stash of chosen files is made the same way, as Git's own takes ticked parts of other files along (ADR-0114) | 6 |
| D-339 | What Git says of the files is read again by itself a moment after they changed, by whatever hand: a save here, or `index.changed` from the folder watcher (ignored files, locks and a fetch's notes do not count). At most one look a second, none while the window is hidden | 6 |
| D-340 | The files of all four parts of the Git panel are shown in their folders, or as a list, by one switch that is kept as the setting `git.files.view`; the tree has only the files concerned, and a folder is ticked, shelved, stashed, brought back or discarded as one (product owner, 2026-12-27) | 6 |
| D-341 | Skills and profiles are one thing: folders in the open format of Agent Skills, from the project, the app or the organisation, usable by every agent; always on, when it fits, or when asked. Ask Git becomes the first skill of ours, with its plan and steps in the talk (U7g; replaces the wording of D-315; product owner, 2026-12-27) | 6, 8 |
| D-342 | A swarm is a session that may lead others: it proposes parts with our tools, the person agrees, plain code starts them in their own copies of the repository and commits on their own branches; nothing reaches the person's branch without a click, and nothing goes on by itself after a restart (ADR-0115) | 1, 9 |
| D-343 | The feature is called Swarm. Each part has a size, and by it an account and a model that the person can change in the plan; the app itself runs the part's check, another session reviews it, and both send it back a few times at most (product owner, 2026-12-27; ADR-0116) | 1, 9 |
| D-344 | A limit that is near or reached stands in a strip on top of the message box, in the style of the line below it: the limit's name, how much is used, when it starts anew, the program's own note and its own page, and a way to close it. Only what the account's program tells is shown; where it names no page there is no button. Closed, it comes back at 95 % and when the limit is reached (product owner, 2026-12-27) | 1, 9 |
| D-345 | A swarm works in the repositories inside the folder of a session too: each part names one, and a wrong or missing name is answered with those there are. A session at rest may move to another folder: its agent begins anew there and is told what was said, since agents keep a session by its folder; not while parts of its swarm are open. A folder and one inside it are never both chosen: the one chosen last counts (product owner, 2026-12-27) | 1, 9 |
| D-346 | The parts of a swarm that are ready can be tried together: merged in a copy of their own, checked there once more, and never in the person's files before they say so (ADR-0117) | 1, 9 |
| D-347 | A swarm begins no new part with an account that has used a set share of its plan (90 %, lockable); what is at work ends, the rest goes on when the plan is new or the person says so (ADR-0117) | 1, 9 |
| D-348 | Pages of what one can add for the agents (MCP servers, skills, plugins) have one structure: first what one has oneself, with one button to add, then what comes with the settings, then a group for each other tool it was found in | 1 |
| D-349 | An agent is told the names and purposes of the skills that are on, again only when the list changed, and reads one with our tool. What Claude Code, Codex and Copilot find by themselves in the first project is left out of that list | 1 |
| D-350 | A skill with programs, and each one brought from elsewhere, counts only after a yes for exactly its content (a sum over all its files). Skills of other tools on this computer are shown and copied, never changed | 1 |
| D-351 | An agent may write a skill for the person, or add one from an address (`skill_add`), only through a question that shows all of it | 1 |
| D-352 | An agent changes Git through one plan of goals that the person sees with its commands and agrees to once; what would lose something on the way is asked again (`git_plan`, ADR-0119) | 1 |
| D-353 | An agent may read other worktrees of its repositories; another repository of the workspace or of the same owner after one question for the session; no others | 1 |
| D-354 | The Git skill comes with the app and takes the place of *Ask Git*; the panel stays only as the way without an agent | 1 |
| D-355 | *Ask Git* has no panel of its own: it makes the session one is in ready for Git, from the Git menu, the Git panel and an operation that is stuck (ADR-0120). | The agent does more, in one place |
| D-356 | The parts of the window give way before anything leaves it: a kept width is a wish, the least of a pane is never more than its share, and an edge moves only as far as its neighbour can give. | A wide panel beside the agents pushed the rest out of the window |
| D-357 | The session panel: one list of parts, cards beside the talk while the code is away and tabs above it otherwise; it never covers the talk (ADR-0121) | One overview for every agent, at every width |
| D-358 | Words about lines of a change go into the message box, not to the agent | The person sends, and can gather several |
| D-359 | ACP's own messages for subagents, several plans and notices wait until they are settled; helpers are read from tool calls until then | Nothing is asked for that no agent sends |
| D-360 | The name of the model is shown whole; effort and size beside it give way first | It is what one looks for |
| D-361 | A session's own agent gives it its name, asked beside the first turn with the quickest model; switched off by a setting (ADR-0122) | The first words say little in a list |
| D-362 | As code or a tool opens beside the full-screen agents, the list of sessions folds away and returns with the full screen (product owner, 2026-12-28) | Four columns at once leave none of them room |
| D-363 | A skill can count for every message, by a setting or for one session: told once, then one line each time, kept as `metadata.reminder` in the open format; Telegraph is the first (ADR-0123) | An agent drifts back after a few turns; the skill stays readable for other programs |
| D-364 | Back and Forward are one trail for code, tabs, sessions and the agents' pages, for each open folder, with buttons and keys in the top bar (product owner, 2026-12-28) | Two histories would leave one guessing which of them a button means |
| D-365 | A panel is described with parts of ours by one tool, checked in the daemon and kept as a step of the session; buttons and forms only fill the message box (ADR-0124) | No markup of an agent is drawn, and no words are sent for the person that they did not see |
| D-366 | What the person says while an agent works goes into the turn under way (`_session/steering`, Claude and Codex); others keep it for after the turn, with *Send now* that stops the turn for it. A setting turns it off | As in the agents' own programs; no words are lost or said twice |
| D-367 | The task list is only what the agent tells: the plan of ACP, or the `todos` of a tool call; we ask for none | The product owner wants no prompt for it |
| D-368 | A session sees few of our tools at once and finds the others; tools of other servers keep their names and are only shortened | Room for the work, and "always allow" stays per tool (ADR-0125) |
| D-369 | Compaction and the breakdown use the agent's own commands | Only the agent knows its context (ADR-0125) |
| D-370 | An agent connects to clusters and has the person sign in, without seeing a secret or the output of the sign-in; no tool changes a cluster yet | Nobody has to leave the talk; secrets stay with the person (ADR-0126) |
| D-371 | IBM Bob is the fourth agent known by name, through `bob acp`; `--trust`, `--auto-approve` and `--accept-license` are never passed; another program named `bob` is not taken for it | Its own page describes ACP fully; what binds or endangers the person is theirs to decide |
| D-372 | What fills a session is asked for by itself, once and after a compaction, not after each turn; what is loaded stands apart from what is only available | The answer stays in the conversation and costs about 1k tokens each time (ADR-0125) |
| D-373 | A session that nobody uses is closed at its agent by itself, while others work; a command that still runs in it keeps it; the next words open it again (ADR-0127). A group in the list has a plus that begins a session in it | One session at work kept about 127 MB for each other one |
| D-374 | Speech to text by Parakeet Unified with transcribe.cpp, in a process of its own that rests after two minutes; the piece one speaks is heard anew with the project's names; other models and one's own by path (ADR-0128) | The most exact with code and the quickest of three measured on this Mac |
| D-375 | What is said is cleaned and what is read is shortened by rule, not by a model; reading aloud is by a button under an answer, not while the answer comes (ADR-0128; product owner, 2026-12-28) | No tokens and no wait; the product owner wants a button, not a streaming voice |
| D-376 | An agent at work has a sign of our own, a caret between brackets that does what the agent does, in place of a turning ring | Tells reading, editing, testing and running apart at a glance; only moves places and opacity |
| D-377 | The top bar is two sides of equal share with the search between them, all in one row of the layout; when a session is compacted is chosen in its context panel too | A search placed freely in the middle came to lie on the branch in a small window; the panel is where one sees how full it is (product owner, 2026-12-28) |
| D-378 | The branch list has folders for what is here and for each server, one search over all of it, and *Fetch all*, which gets every branch of every remote, also those a narrow clone does not follow | One finds a branch of a colleague without a terminal; a remote that is gone is named and does not stand in the way (product owner, 2026-12-28) |
| D-379 | Skills, instructions, hooks and agent plugins are chosen by one rule (from where, on or off, for which agents, for which place) and each has a page in Settings; what comes with the IDE is copied to be changed (U7l) | One thing to learn; an update cannot take a person's words away (product owner, 2026-12-28) |
| D-380 | A plugin of one agent is taken apart: its skills, hooks and MCP servers go to every agent through us, what only its own agent knows goes to that one for the session; nothing is written into the folders of agents (U7l) | A plugin counts for all agents and leaves nothing behind; what an agent cannot take is said |
| D-381 | Choosing a branch in the list opens its actions with *Check out* first; ⌘/Ctrl and Enter does it at once. A branch that is not checked out can be pulled (forward only, no file touched) and pushed | One sees what can be done before a folder changes, as in other IDEs (product owner, 2026-12-28) |
| D-382 | For which agents something is, is one rule in the plugin contract: accounts by id or a kind as `kind:claude`, and folders; nothing named is everyone (ADR-0129) | Skills, MCP servers and hooks are chosen alike; a kind counts for accounts added later |
| D-383 | A skill picked for a message or switched on in a session counts there, whomever it is for in the settings (ADR-0129) | What a person says now goes before what they set once |
| D-384 | For whom a skill is stands in the settings, not in `SKILL.md`; an entry that cannot be read is for nobody (ADR-0129) | The file is an open format and often not ours; a mistake must not open anything |
| D-385 | One's own instructions are Markdown files with a small head in the settings folder, a layer between organisation and workspace (ADR-0130) | They can be written by hand, copied and put under Git |
| D-386 | The whole of the instructions is put together before each message for that agent, and sent when it changed (ADR-0130) | A change counts at once, and what did not change costs nothing |
| D-387 | A file an agent reads by itself is not told; where that is not sure, it is (ADR-0130) | Twice costs room, never costs the rule |
| D-388 | Where a skill or instruction of an agent goes is chosen by the person in the question: everywhere, only in this project, or into the project (ADR-0130) | It does not hang on how one words the wish (product owner, 2026-12-28) |
| D-389 | Settings hold the rules for skills and instructions, the things themselves are on the page with the agents only (ADR-0130) | Two pages with the same lists felt doubled (product owner, 2026-12-28) |
| D-390 | Hooks are on a page with the agents, their rules in *Settings, Hooks* (ADR-0131) | One place for the things, one for the rules, as with skills and instructions |
| D-391 | A project may bring hooks in `.ide/hooks.json`; they count after a yes for exactly that content, and stay as agreed when the file changes or goes (ADR-0131; replaces that part of D-296) | Opening a folder runs nothing, and an agent cannot lift a refusal by changing a file |
| D-392 | A hook that fails three times in a row is switched off, but never one that guards a step or is locked by the organisation (ADR-0131) | A broken helper is no bother, a broken guard does not open the door |
| D-393 | A hook calls addresses on this computer only (ADR-0131) | It sends what happened, code among it |
| D-394 | Where an agent cannot run another command in place of its own, the person is asked (ADR-0131) | The step is never let through as it was |
| D-395 | Hooks of other tools are read and never written; one that is taken is for the other agents, as its maker runs it already (ADR-0131) | Nothing runs twice |
| D-396 | The microphone and reading aloud are heard: four short tones the window makes itself, with one switch (ADR-0132) | No files, no dependency |
| D-397 | Words still being heard are dull and slanted, and a waveform shows that the microphone is open (ADR-0132) | One sees what may still change and that one is heard |
| D-398 | The IDE brings hooks and instructions; four are on by themselves, the others are off (ADR-0133) | Only what protects or saves is on without being asked for |
| D-399 | Bundled hooks are checks in Rust that call the modules, not scripts (ADR-0133) | The same on each system, for Java and Kotlin; nothing starts while they are off |
| D-400 | What cannot be taken back for others is refused; what may be right is asked (ADR-0133) | A question for each push would be clicked away |
| D-401 | Facts in instructions are read from the build and the code, or left out (ADR-0133) | An agent believes what it is told |
| D-402 | Only what differs from the usual is stored, and one's own with the same heading takes the place of a bundled one (ADR-0133) | A better usual reaches everybody; the person has the last word |
| D-403 | The waveform stands still, is grey, rises in place with the voice and is a row of dots in silence; it replaces the one that ran in the accent colour (D-397) | It belongs to the box it is in and tells one thing: whether one is heard (product owner, 2026-12-29) |
| D-404 | Agents ask small questions by name (`symbol`, `spring_links`); no tool explains a class; the language server starts with the first question that needs it (ADR-0134) | The agent knows what it needs; nothing runs or is read before that (product owner, 2026-12-29) |
| D-405 | *Read only what is needed* is told by itself, the hook that holds a `grep` for a known name is chosen (ADR-0134) | A word costs nothing; a held step does |
| D-406 | Once the app closes, the supervisor starts no program any more | A turn that began while it closed started one behind the stop; the app then waited for it for ever |
| D-407 | The five tools that take the place of `grep` are marked `anthropic/alwaysLoad`, so that Claude Code has them in full from the start; a session of before the instructions is told them once | Seen with a real session: it knew our tools by name only and was marked as told, so it searched in the shell |
| D-408 | A file name in an answer opens what it means: the path as written, else the file whose path ends so, else the one of that name; of several the person picks, none is said | Agents shorten paths; a tab of a file that never was says "deleted" and is wrong |
| D-409 | How a place in an answer looks and what a click does is the IDE's, not the agent's: agents give the path and line, the chat shows the file's name (with folders where two are called the same), and a click brings the lines into view and lights them up twice; the head of a method means all of the method | The same for every agent, no words of instruction spent on looks, and a short name alone would not say which file |
| D-410 | A plugin of the agents is seen whole and copied; the yes is for the sum of its files, taken again at the start and when the page opens (ADR-0135) | A plugin runs as the person: what was agreed to must be what runs |
| D-411 | MCP servers of a plugin are kept among the person's servers, marked with it; its commands and helpers go to Claude Code in a folder of their own for the session (ADR-0135) | Secrets, rules and the page of servers are there already; nothing counts twice |
| D-412 | Lists of agent plugins are settings, none is there from the start; one is read only when asked, and an organisation can allow only its lists (ADR-0136) | Nothing is fetched because a page was opened; the core enforces it |
| D-413 | An update of an agent plugin is never taken by itself: it is shown with what changed, the old one counts until the yes (ADR-0136) | Its hooks run as the person |
| D-414 | A plugin that an agent has by itself stays with it; ours goes to the other accounts only (ADR-0136) | Nothing counts twice, nothing is written into an agent's folders |
| D-415 | A harness is chosen by a trial of our own with public tasks, tokens and cost beside the solved ones; the layers are added one by one; no loop of our own and no fork before a setting is too little (U7i; product owner, 2026-12-29) | What our layers are worth must be seen, not hoped |
| D-416 | Freehand is tried beside Goose, in a sandbox only | It is lean and praised, but asks before no command |
| D-417 | The window is steered by voice through its own list of actions, not by looking at the screen (U7m; product owner, 2026-12-29) | Quick, without a network, and it does only what the list holds |
| D-418 | Words become actions by rule; a model only chooses from the same list, and only if switched on | What is said is done, or nothing is |
| D-419 | A key wakes it first; a spoken name comes last, off at first and lockable, with an ADR | It keeps the microphone open |
| D-420 | Names are searched with `*` and `?` in every search and filter; text in files keeps them as letters | `import a.*` is text one looks for; regular expressions are there |
| D-421 | A pasted text of more than 15 lines or 1,500 letters goes along with a question as a piece; it can be read, put back into the box, and switched off in Settings | The box is for what one asks |
| D-422 | Each organisation has its own open sessions and words not sent yet; the list shows the sessions of all, those of the others folded by organisation, with a filter | One window is meant for all organisations: a session goes on from anywhere, and nothing of the one before stays |
| D-423 | Agents get CPU and memory of a cluster (`kube_usage`): now from the cluster, before from Google Cloud Monitoring with the person's own sign-in, else a Prometheus through the cluster's own door, else what the IDE measured itself (kept for an hour, in memory only, measured on for 30 minutes after a question). Both can be switched and locked (ADR 0137) | A cluster itself keeps no past; a crash is explained by the minutes before it |
| D-424 | Private beta waits for U7n: Java and Kotlin projects with Maven or Gradle as complete as in IntelliJ (product owner, 2026-12-29) | Beta users must not be stuck on the first day |
| D-425 | Phases, goals and tasks run as run settings of their own kind, in the Run window | One place for output, stopping, repeating and keeping |
| D-426 | What a build file decides (language level, folders, dependencies) is changed in the build file; only what it does not know (which JDK, options of the tool) is kept by the IDE | Two truths drift apart; colleagues and CI must get the same |
| D-427 | A choice in Project structure counts at once; there is no Apply or Cancel. The language level is written into the build file by the editor and loaded when the person says so | It can be undone like any other edit, and a build elsewhere is the same |
| D-428 | One form for all run settings: usual fields first, the rest behind "Modify options"; what is switched on shows as chips. Lists by kind with folders, and templates for new ones (`run.templates`, lockable) | As in IntelliJ, without a form of thirty empty fields |
| D-429 | A run setting kept in the repository is one file, `.run/<name>.run.toml`, written at every save, never with secrets. When the file says something else, the person takes it over or writes theirs | Settings of a team stay together without anything changing unseen |
| D-430 | Layout of code: `.editorconfig`, then the repository's formatter profile, then the person's `code.*` settings, then four spaces (ADR 0141) | A team's rules must win over one person's |
| D-431 | What is done on save happens only when the person saves, not at autosave. File types choose the reader of a text and start no language server | Code must not move while one types; nothing starts that was not needed |
| D-432 | Known causes of a failed build are said in plain words with a button that helps; unknown ones keep the tool's words. Sign-ins stay in the tool's own files (ADR 0142) | Nobody may be stuck on the first day, and we keep no passwords |
| D-433 | The JDK of a project and the JDK its build tool runs with are two things; JDKs are looked for at every use | An old Gradle cannot run with a new Java; a JDK installed a moment ago must count at once |
| D-434 | Agents get tools for builds, project set-up and run settings; what publishes a build, downloads a JDK or starts another program is asked every time (ADR 0143) | Nobody should have to do by hand what the agent beside them could; nothing leaves the computer unseen |
| D-435 | A module may change settings only through the kernel, key by key as its manifest says | An agent's change is written down and seen by every window, and can be locked |
| D-436 | Folders without Maven or Gradle run with the JDK alone, compiled outside the project | A small program needs no build; no IDE files in the project |
| D-437 | Coverage of a started application is read when it ends, with the classes as they were at its start | The report must fit the code that ran |
| D-438 | One more source folder is written into the build file, never kept beside it | Maven and Gradle stay the truth (D-425) |
| D-439 | Levels of Kotlin warnings are put on the answers of its service | It has no setting for them |
| D-440 | One memory for all agents, ours, on this computer, as Markdown files with an index that can be made again (U7o; product owner, 2026-12-29; ADR with part 1) | What one agent was told, all know; readable, portable, no lock-in |
| D-441 | Memory learns silently: first from what the IDE sees, then from the agent, last from a short run of a small model with a limit | No questions, and few tokens |
| D-442 | A card of at most 400 tokens at the start, up to three notes with a message, the rest when asked for | Memory must not fill the context |
| D-443 | What comes from files, pages, tools and others never becomes a note by itself; what was only seen counts after it was seen again | A page must not teach an agent; one odd day is no habit |
| D-444 | Notes stay on the computer, but those given to an agent go to its maker with the prompt; that is said, shown and can be forbidden for each note | Honest about what "on device" can mean with agents in the cloud |
| D-445 | Notes do not cross from one organisation to another; an organisation can switch memory off | Company knowledge stays with the company |
| D-446 | Own keys and own models come through Copilot's CLI as a second profile, whether or not Goose is taken (U7i; product owner, 2026-12-29); the key by the environment from the keychain, not by its file | It works over ACP without a sign-in, tried 2026-12-29; its file holds keys as plain text |
| D-447 | Kept prompts, send later and schedules are one place; what a run may do is fixed when it is made, and what would ask waits (U7p; product owner, 2026-12-29) | A run without a person must do no harm |
| D-448 | A schedule runs while the IDE is open and the computer awake; no service in the background unless asked for | Lean rules (§3.1); a missed run is said, not hidden |
| D-449 | Where a note holds is decided by rules in the IDE, smallest place first; wider only on the person's own words. An agent's view is a hint (product owner, 2027-01-01; ADR 0144) | A rule of one project must not spoil another; a model would decide differently each time |
| D-450 | When it is not clear, one line asks where a note holds, at most three a day, and nobody waits; until then it holds in its project. This takes the place of "no questions" in D-441 (product owner, 2027-01-01) | A wrong place costs more than one click |
| D-451 | What an agent hands over as the person's words counts only if the person typed it in that session and it carries the note | An agent or a page could claim anything |
| D-452 | No words of a note go to the activity log | The log cannot forget, a memory must |
| D-453 | An account with a sign-in of its own gets the notes of an organisation only after the person said so, once | A private account must not learn what belongs to the company |
| D-454 | Claude Code's own notes are off in our sessions; those of Codex and Copilot are left as the person has them | Two memories that disagree are worse than one; their settings are not ours to change |
| D-455 | Parts 1 to 3 of memory come in one pull request (product owner, 2027-01-01) | The whole is looked at once |
| D-456 | A note that names something of the code is looked up in the index before an agent gets it; what is gone sets it aside with the reason, a new name is told, nothing is deleted (product owner, 2027-01-02; ADR 0144) | A note that is believed unchecked breaks code that works |
| D-457 | A note may be for some files only, and is told when a session works with such a file, also in the turn under way (product owner, 2027-01-02; ADR 0144) | A rule for tests is noise elsewhere, and too late after the test is written |
| D-458 | Past sessions are found by their words, in the sessions as they are; no index on the disk, no model, and nothing of what tools printed. An agent hears of its own project only (product owner, 2027-01-02; ADR 0145) | What was worked out with one agent is not worked out again; nothing more is kept |
| D-459 | A session goes on with another agent with the work so far, put together by plain code when it is wanted and read by the person before it is sent. There are no work notes of every session (product owner, 2027-01-02; ADR 0145) | It has to work when the first account has nothing left; a note nobody reads gets old |
| D-460 | A note comes into the repository by hand only, as a change of the working copy, in the file that all agents of the project are told (product owner, 2027-01-02; ADR 0144) | What a team is told is reviewed like code |
| D-461 | D-456 to D-460 come ahead of the order planned before, in the pull request of memory (product owner, 2027-01-02) | Memory is looked at as a whole |
| D-462 | Reviewed on macOS before it was merged: a file that is new to a session is looked for by name and not by how many there were; what was said in past sessions is kept in part when it is long; notes that an agent wrote into its list itself are brought along; a taken-out file has a limit in all (product owner asked for the review, 2027-01-02) | Notes for some files went silent after 60 files |
| D-463 | The beta comes for macOS, Windows and Linux from our own website, without an Apple developer account; the first start needs *Open Anyway* on macOS and *Run anyway* on Windows (product owner, 2027-01-02) | Everybody can get it; the warning is explained, not hidden |
| D-464 | Updates by one click in the IDE, from GitHub Releases, by Tauri's updater with signatures of our own key; nothing is fetched before the click (product owner, 2027-01-02; §17.7, ADR with part 2) | No second tool, no server of ours that runs |
| D-465 | Own keys through Copilot go over a small relay on this computer, and by GitHub's file of providers; this replaces the environment variables of D-446, which GitHub calls legacy (2027-01-02; U7i, ADR with its first step) | The agent and what it runs never hold the key |
| D-466 | The window program, not the page, knows where updates come from, whose signature counts and what the organisation allows; two public keys from the first release on; the signature covers the version (2027-01-02, ADR-0146) | A fault in the page or a changed list cannot install anything that is not ours |
| D-467 | What a folder brings along starts no program before the person trusts it: its Git settings and hooks, and agents in it. Files that decide what runs later are always asked for, in any mode (2027-01-02, ADR-0147) | Opening code to read it must be safe |
| D-468 | The relay's word is for a process, and each session over an own connection has a process of its own (about 110 MB); the app's small questions share one (2027-01-02; ADR 0148) | Copilot reads its file of providers once; one word for several sessions would outlive each of them |
| D-469 | A key goes only to the server it was put in for; when the address changes, it is asked for again (2027-01-02; ADR 0148) | Settings are a file: a line changed in it must not send the key elsewhere |
| D-470 | Copilot's SDK is not taken: it drives the same program with the same file of providers, and over ACP this agent is like every other (2027-01-02; ADR 0148) | One way of holding sessions, no new dependency |
| D-471 | Nothing falls back: no other model, no GitHub, no *Auto* with an own key. What fails is said with what to do (2027-01-02; ADR 0148) | Words and money go only where the person sent them |
| D-472 | *Work that stays on this computer* counts for all agents, not only for own keys: accounts that lead elsewhere, GitHub's suggestions and servers of others are refused there (2027-01-02; ADR 0148) | A promise with a hole in it is none |
| D-103 | Phase UD (design language and layout spike, mock data, no daemon) runs before the U0 measurements at the product owner's request, so the look is agreed before U1 | 9 |

---

## 22. Parked items and open questions

### Parked (designed for, built later)

- Containers with nothing else to install, on macOS, Windows and Linux (§14.4) and first-class WSL2 (§14.5): explored after U5's container screens work with existing engines.
- Kafka replay stubs for upstream services.
- How stubs handle services needing a database (the database client itself is U6c).
- Additional languages and git hosts.
- A Gradle daemon kept as a supervised service, so test runs skip the JVM start (ADR-0018).
- Kotest and Spock specs in test discovery.

### Open questions

1. Which OS do the target company laptops run, and are VDI sessions used? (Sets default container engine and CRaC availability.)
2. Is the company git host GitHub.com, GitHub Enterprise Cloud, or GitHub Enterprise Server?
3. Is Jira the ticket system, and is API access allowed from developer machines?
4. Which Kafka auth mechanism is used (mTLS, SASL/SCRAM, OAuth, Kerberos)? Is Schema Registry used, with Avro or Protobuf?
5. Which JDK versions do the services target today (17 / 21 / 25)?
6. Are there corporate restrictions on installing JDKs, container engines or WSL2?
7. Product name.
8. ~~Confirm D-091 and D-092 after the U0 measurements.~~ Confirmed 2026-12-18.
9. ~~One window per workspace, or one window that switches workspaces?~~ Decided: one window that switches workspaces, with global, workspace and project scopes (D-097, ADR-0032).

---

## 23. Glossary

- **Organisation** — the umbrella in the IDE over workspaces, repositories from several Git servers and the keys they share.
- **Workspace** — named working context containing worktrees, local projects, settings and run profiles.
- **Catalog** — metadata list of all repos available to the user's git credentials.
- **Bare store** — shared, partial bare clone of a remote repo.
- **Worktree** — checked-out branch of a bare store inside a workspace.
- **Ghost ref** — record of a removed worktree, used for drift checks and restore.
- **Service group** — named set of repos/services used together.
- **Ledger** — append-only log of all meaningful actions; source of truth for rebuild and history.
- **Tier 0 / Tier 1** — always-on lightweight code intelligence vs on-demand full language server.
- **Supervisor** — core service owning every child process.
- **Resource governor** — global memory budget with admission control.
- **Economy mode** — tighter limits for low-end devices.
- **Dev JVM profile** — low-memory JVM and framework defaults for local runs.
- **CRaC** — Coordinated Restore at Checkpoint; freezes a JVM to disk and restores it quickly.
- **ACP** — Agent Client Protocol for integrating coding agents.
- **MCP** — Model Context Protocol; how agents call tools. The IDE serves its own tools over it and passes configured servers to agents.
- **ADR** — Architecture Decision Record.

---

## 24. The client: components, screens and interaction (UI stage plan)

This section is the ground-up plan for everything a person or an agent touches: the app shell, the editor, every screen, and how people, MCP servers and ACP agents talk to the IDE. The backend for Phases 0–8 already exists (§20), so this plan is mostly about putting a lean, keyboard-first face on commands that are built. It is written so any agent can pick up one phase from §20 (U0–U8) and build it without this conversation's history. Read `AGENTS.md` first.

### 24.1 What "native" means here, and the editor decision (D-091, proposed)

The product owner asked whether CodeMirror 6 still fits an IDE that should be fully native, with nothing built that the motto does not need. There are two honest ways to read "native":

- **A. Native app, system web engine for drawing (the current plan).** One Rust binary (Tauri 2 shell) plus the Rust daemon. The UI is drawn by the web engine the OS already ships (WebView2 on Windows, WKWebView on macOS, WebKitGTK on Linux), using SolidJS and CodeMirror 6. No bundled browser, no Node.js at runtime, no Electron.
- **B. Fully native drawing.** A Rust UI toolkit draws every pixel (candidates: GPUI from Zed, Floem from Lapce, Iced, Slint, egui), and we write our own code editor widget on a Rust text stack (for example `cosmic-text` or `parley` for shaping and AccessKit for screen readers).

| Concern | A. Tauri + system webview + CodeMirror 6 | B. Fully native Rust UI and own editor |
|---|---|---|
| Binary and installer | Shell adds a few MB; the 20 MB installer budget is reachable | Similar or smaller |
| Idle memory | The webview adds its own processes. Expect very roughly 60–150 MB on Windows (WebView2 is Chromium) and less on macOS. Fits the 200 MB total budget only with discipline (§24.6); **must be measured in U0** | Lowest floor, roughly 30–80 MB for the UI, no extra processes |
| Cold start | Window and web engine start in a few hundred ms; the 1.5 s budget is reachable | Faster, roughly 100–300 ms |
| Typing latency | CodeMirror 6 renders only the visible lines; keystroke-to-paint well inside 16 ms on modest machines | Can be excellent, but only after a lot of work on layout, caching and GPU drawing |
| IME, accessibility, text | Inherited from the browser engine: input methods, screen readers, bidi text, font fallback, emoji, clipboard and drag and drop all work | We build or wire each one. Text-editing accessibility and IME are the weakest parts of today's Rust toolkits |
| VDI and old GPUs (Ref-B) | Web engines fall back to software drawing cleanly | GPU-first toolkits need a software path; on VDI without a GPU this is a real risk |
| LSP integration | No difference: the daemon owns every language server and the UI only renders results. CodeMirror 6 has extension points for completion, hover, diagnostics, code actions and decorations | No difference in protocol; every UI widget for it must be written |
| Browser mode (§4.1) | Free: the same UI runs in a browser against the daemon | Lost |
| Plugin panels (§16.5) | Web components in slots, as designed | Need a new native plugin UI contract |
| Effort | Low to medium: the editor, diff view and text input exist | Very high: an editor widget of IDE quality took Zed and Lapce teams years |

**Recommendation (proposed until the product owner confirms):** keep **A**, with hard lean rules (§24.6) so it stays light: one window, one webview, SolidJS without a component library, only the CodeMirror 6 packages we use, all logic in the Rust daemon, panels loaded only when opened. Put the editor behind an `EditorSurface` contract in the UI code, so a native surface could replace it later without touching panels or the daemon. Phase U0 is a measured gate: if the shell with CodeMirror 6 cannot meet the idle footprint (≤ 200 MB total, §4.3), cold start (≤ 1.5 s) and keystroke p99 (≤ 16 ms) on the reference machines, we stop and write an ADR to reconsider B before building more screens.

Monaco is rejected outright: it is VS Code's editor, several MB of script, and brings VS Code's model rather than ours.

### 24.2 Components

```
┌─────────────────────────────── app window ────────────────────────────────┐
│ app/shell-tauri (Rust): window, native menus, dialogs, single instance,   │
│   deep links, starts or attaches to the daemon, hands the UI its token    │
│ ┌────────────────────────── system webview ─────────────────────────────┐ │
│ │ app/ui (SolidJS + TypeScript)                                         │ │
│ │  ui/kit     tokens, themes, primitives (list, tree, tabs, split,      │ │
│ │             input, menu, dialog, toast), icons as one SVG sprite      │ │
│ │  ui/core    RPC client, event store, command registry, keymaps,       │ │
│ │             layout and focus manager, settings view model             │ │
│ │  ui/editor  EditorSurface on CodeMirror 6 (+ merge view for diffs)    │ │
│ │  ui/panels  one lazily loaded chunk per tool window                   │ │
│ │  ui/plugins slot host for plugin web components (§16.5)               │ │
│ └───────────────────────────────────────────────────────────────────────┘ │
└──────────────┬───────────────────────────────────────┬────────────────────┘
               │ JSON-RPC 2.0 over WebSocket (loopback, │ Tauri IPC: OS-only
               │ session token), events.subscribe       │ (dialogs, window,
               ▼                                        │ open external)
         app/daemon (all state and logic, §5)  ◄────────┘
           ├─ MCP server: `daemon mcp` (stdio bridge) for agents (§24.5)
           ├─ MCP clients: servers the user or org configured (§24.5)
           └─ ACP client: supervised agents (Copilot CLI, others) (§24.5)
```

- **Shell (`app/shell-tauri`).** Owns only what a web page cannot do: the window, native menus (the macOS menu bar), file and folder dialogs, single-instance handling, deep links on the scheme `core-product` defines, opening links in the system browser, and starting or attaching to the daemon. It passes the WebSocket URL and session token to the UI. It holds no feature logic.
- **The UI talks to the daemon only through the JSON-RPC API** that every client uses (§17.2), never through Tauri commands, so the same UI runs in browser mode and in tests. Tauri IPC is used only for the OS functions above. Live updates come from `events.subscribe`; the UI never polls.
- **Client state** mirrors daemon projections and events. The UI holds no business rules; the only optimistic state is the text being typed.
- **Commands.** Every action is a command with a stable ID. Daemon commands keep their module IDs (`git.commit`, `run.group.start`, …); UI-only commands use the `ui.` prefix (`ui.palette.open`, `ui.editor.split.right`). Menus, buttons, the palette and keymaps all invoke commands; nothing calls a feature directly. Each command declares a title, a category, a `when` context (focus, selection, language, panel) and whether it is safe in read-only workspaces.
- **Keymaps.** Presets map key sequences to command IDs: IntelliJ IDEA (default) and VS Code, each with Windows/Linux and macOS variants. Chords and multi-stroke sequences, `when` contexts, user overrides, import of VS Code `keybindings.json` and IntelliJ keymap XML, and a conflict view before saving (rule P4). Keymaps are data files, versioned like settings.
- **Layout and focus (ADR-0032, D-096).** No fixed tool window stripes. Every tool is a *view*; views live in *stacks* (tabbed containers); an *arrangement* is a tree of splits and stacks kept as data per workspace. Left, main, right and bottom are ordinary stacks kept as dock targets, so any view can sit anywhere: a terminal can become the main view, the agent session can sit left, right, bottom or centre. Moving, splitting and docking are commands (keys, menus, drag and drop). **Lens** keeps only the focused view and its related views and restores the arrangement with the same key (D-098). One **summon bar** opens any file, view, command, workspace or agent request. Every view is reachable from the keyboard, and Esc returns focus to the editor.
- **Editor surface (`ui/editor`).** CodeMirror 6 shows and edits text. The daemon's `mod-editor` holds the authoritative document; the UI sends edits with versions (UTF-16 positions, ADR-0010) and the daemon reparses with tree-sitter. **Highlighting comes from the daemon's tree-sitter tokens for the visible range (D-092, proposed),** so there is one parser per language and no Lezer grammars in the bundle; CodeMirror maps the previous colours through each edit, so typing never waits for them. Completion, hover, signature help, diagnostics, code actions, rename, formatting, folding, outline and navigation call the existing `doc.*` (including `doc.tokens`), `lsp.*` and `nav.*` commands. Edit sets from refactors apply to open documents in the UI and to closed files in the daemon. Files over 8 MiB open without parsing; very large files open read-only in chunks.
- **Diff and merge.** CodeMirror's merge view for side-by-side and unified diffs; the three-way conflict editor is built on it.
- **Terminal.** `xterm.js` in the terminal panel, loaded only when a terminal opens, attached to the daemon's PTY sessions (ADR-0013).
- **Lists, logs and graphs.** One virtualised list and tree in the UI kit, used by every panel. Git graphs and the Kafka Streams topology are drawn with our own small SVG code from the graph JSON the daemon already returns; no charting or diagram library.

### 24.3 Screens

Each screen lists what it shows and the backend it uses. Everything here is a view of commands that already exist unless marked *new backend*.

1. **First run.** Keymap preset (IntelliJ IDEA or VS Code), theme, GitHub sign-in by device code, the first workspace and its repos, JDK detection with an install offer, an economy-mode suggestion on small machines. Target under 3 minutes (§19). Uses `catalog.*`, `workspace.*`, `jdk.*`.
2. **Estate (home).** All workspaces with their repos, what is running, memory in use, recent work and the daily update. Workspace switch from here or the palette (≤ 300 ms). Uses `workspace.*`, `run.*`, `history.*`.
3. **Catalog.** Every repo the user's credentials can see (170+), filter and search in ≤ 50 ms, clone or open with the decision flow of §8.3. Uses `catalog.*` and the workspace clone and worktree commands.
4. **Repo dashboard.** Branches, worktrees, ghost refs, open pull requests (*new backend*, through the git host API), build model and modules, run profiles. Uses `git.*`, `build.model`, `run.profile.*`.
5. **Main window.** Title bar (workspace, active repo and branch, identity in use), tool window stripes, editor area, status bar (language server state, economy mode, governor memory, background tasks with progress, notifications).
6. **Project view.** One tree across the workspace's repos and worktrees, with modules from the build model, file operations, and scope filters (changed files, tests, production code).
7. **Editor.** As in §24.2, with breadcrumbs, gutter (diagnostics, breakpoints, run lenses, git change bars), and inline AI completions when enabled.
8. **Search.** One palette for commands, files, symbols, actions and settings, showing each command's binding (double Shift in the IntelliJ preset, Ctrl+Shift+P in the VS Code preset); a find-in-files tool window scoped to file, worktree, workspace, selected workspaces or all; a file finder; symbol search. Uses `search.*`.
9. **Problems.** Diagnostics across the workspace, grouped by repo and file, with quick fixes. Uses `lsp.diagnostics` events.
10. **Git.** Changes with hunk and line staging, the commit box with the rule check and an AI message draft, the log graph, branches, stashes, the three-way conflict editor, the visual interactive-rebase editor, identity settings and the undo list: the page of §9.5, with access as in §9.6. Uses `git.*`.
10a. **Pull requests.** The list, the review worktree and the review page of §9.7 (*new backend*, ADR-0044). Uses `review.note.*` and the host module.
11. **History.** Timeline per workspace, repo or ticket, notes, and the daily update. Uses `history.*`.
12. **Run.** Every supervised process (services, language servers, build daemons, brokers, containers, agents) with state, uptime, memory, CPU, ports and profile; start, stop, restart and freeze one or a group; live logs with level filter, search and jump to source; the env inspector with layers; memory hints; the governor's proposals. Containers appear here beside the JVMs, with the engine setup assistant. Uses `run.*`, `containers.*`.
13. **Tests.** Test tree from discovery, run or debug a test, class, module or failed set, results with output and jump to source. Uses `test.*`.
14. **Debugger.** Breakpoints in the gutter (conditions, logpoints), call stack, variables, watches, the debug console. Uses `debug.*`.
15. **Kafka.** Cluster profiles with the production colour and write opt-in, topics, the message browser with filters, decoded views and export, the producer with templates and collections, groups with lag and the reset preview, the topology diagram, topic-to-code links, the local broker. Uses `kafka.*`.
16. **AI.** The agents' window of §15.3a: lanes, steps, questions, the code with *Keep* and *Undo*, talk in the file; the merged instructions view with locked and refused sections; the git agent's plan with confirm, step, continue and cancel. Uses `ai.*`.
17. **Terminal.** Tabs of PTY sessions per worktree. Uses `terminal.*`.
18. **Settings and keymaps.** Layered settings (default, org, user, workspace) with org-locked values marked and explained; the keymap editor with search, conflicts and import; modules on or off (turning one off makes the IDE lighter, rule P3). Uses `settings.*`; keymap storage is *new backend* if not kept as settings.
19. **Notifications.** Grouped and actionable, never a pop-up storm; a quiet history list.

### 24.4 How people use it

- **Keyboard first.** Every command has a keyboard path and appears in the palette with its binding. Focus is always visible. No action needs a mouse.
- **Feedback rules.** Anything over 100 ms shows progress where it happens; anything over 2 s can be cancelled; typing and navigation are never blocked by background work (P2).
- **Few dialogs.** Modal dialogs only for destructive or irreversible steps, and they say what will happen (for example a force-with-lease push, an offset reset applied, deleting a worktree with unpushed commits). Everything else is inline.
- **Read-only and production guards** from the backend are shown, not re-implemented: the UI shows why a write is refused and how to opt in.
- **Themes.** Light, dark and high contrast from one token set; switching never reloads.

### 24.5 How agents and tools connect: MCP and ACP

- **ACP: the IDE is the client, agents are supervised processes.** Coding agents that speak the Agent Client Protocol (the Copilot CLI's ACP mode today, others later) run as supervised services with memory caps and idle stops (D-076). The IDE answers their file reads and writes (inside the chat's worktree only, D-074), turns their permission requests into questions in the chat panel, and records every action in the ledger as `agent:<id>`. Agent edits arrive as diffs the person can accept or reject. Commands of an answer run in a terminal the person sees, and a session reads those that were lent to it (ADR-0103).
- **MCP server: the IDE offers its tools to agents.** The daemon exposes an allow-listed subset of its commands as MCP tools: search, read file, symbols, diagnostics, a ledger slice, git status and diff, test runs, run profiles (start, stop, logs), Kafka read operations, container list and logs. Write tools (git commits, starting processes) ask the person first, refuse in read-only workspaces, and are recorded as `agent:<id>`. It is reached through `daemon mcp`, a stdio bridge to the running daemon (no new binary and no new open port), and it is offered automatically to every ACP agent session the IDE starts. External agents the person runs themselves can use the same bridge. The Rust MCP SDK (`rmcp`) is the likely library, decided in the U7 ADR.
- **MCP clients: tools the person or org adds.** Settings list MCP servers (for example the team's ticket system or docs). They start on demand as supervised processes, secrets live in the keychain, an org policy can allow-list them, and they are passed to ACP agents in each new session's server list. The IDE itself never calls them on its own.
- **Inline completions** come from the agent one uses (D-311): Copilot over its language server (ADR-0027), Claude Code and Codex over their own programs.

### 24.6 Staying lean as a native app

**Client budgets** (added to §4.3 when confirmed in U0; measured on Ref-A):

| Metric | Budget |
|---|---|
| Shell binary (without the daemon) | ≤ 15 MB |
| UI assets shipped, uncompressed | ≤ 3 MB |
| JavaScript needed for the first screen, compressed | ≤ 250 KB |
| Each panel's chunk, compressed | ≤ 100 KB (the editor 120 KB, D-122; terminal and merge view may take 200 KB) |
| Webview and UI idle memory, one workspace, no panels beyond the editor | ≤ 120 MB of the 200 MB total |
| Window visible with the last layout | ≤ 500 ms |
| Palette open / results per keystroke | ≤ 50 ms / ≤ 50 ms |
| Tool window open | ≤ 100 ms |

**How it stays light:** one window and one webview; panels are separate chunks loaded when first opened, and a hidden panel neither renders nor keeps event subscriptions; every list is virtualised; events instead of polling; system fonts and one SVG icon sprite; the webview is asked to trim memory when the window is minimised (WebView2's memory target level, where available); all work happens in the daemon and its supervised children, never in the UI.

**What we refuse to build or bundle:** Electron or any bundled browser; a Node.js runtime at run time; Monaco; React, Vue, Angular or a UI component library; runtime CSS-in-JS; charting or diagram libraries such as Mermaid; a second editor engine or Lezer grammars beside tree-sitter; VS Code extension compatibility; embedded browser tabs; telemetry SDKs; animations over 150 ms; splash screens. Adding any frontend dependency needs a line in `docs/dependencies.md` with its compressed size and licence (rule L6).

**Build tools** (development only, never shipped): Node.js LTS with npm, Vite, TypeScript strict, Biome for lint and format, Vitest for unit tests, Playwright for end-to-end tests against browser mode with a test daemon.

### 24.8 Parity with IntelliJ IDEA and VS Code: the nits and cracks (product owner, 2026-12-19)

**Goal.** A developer on this product never has to go back to IntelliJ IDEA or VS Code to get work done. Every everyday behaviour of those two is matched (or deliberately done better), not only the headline features. This list is kept as we go: each UI chunk checks it, ticks what it covers, and adds what it finds. ✓ built, ◐ partly, ○ not yet.

**Shell, dock and layout**
- ◐ **Tool dock** (D-127, ADR-0036; built 2026-12-19 except dragging icons and module badges): a slim strip of icons on the left and right edges, always visible, one icon per view (Files, Structure, Problems, Usages, Refactoring, Git, Run, Tests, Debug, Maven, Gradle, Containers, Kafka, Database, Terminal, agent, and any view a module or mod registers). Clicking an icon opens or folds its stack; hiding a stack from the title bar folds it into the dock, never removes it. Icons can be dragged between edges and reordered; badges show counts (problems, changes, running). Per workspace, like the layout.
- ○ Stack header actions per view (collapse all, select opened file, filter, settings), as IntelliJ's tool-window title bar.
- ✓ Pin tabs, close others, close to the right, reopen a closed tab (⌥⇧⌘T; VS Code ⇧⌘T), dirty dot on tabs. ○ Drag a tab to split; drag to another window; tab limit with oldest-unused closing.
- ✓ Splits, Lens, moving views between stacks (ADR-0032). ○ Zen / distraction-free, full-screen a stack (⌘⇧F12).
- ✓ Breadcrumbs that navigate (symbol and path, in the bottom bar, 2026-12-27). ✓ Sticky lines: enclosing class and method pinned while scrolling.

**Right-click menus (context aware, part of the window, not a floating afterthought)**
- ✓ Editor: Go to ›, Refactor ›, Generate…, fixes, Run test, clipboard, Copy reference, format, imports. ◐ Generate lists only what JDT LS offers without its follow-up prompts (getters/setters; not constructors, toString, equals/hashCode, override). ○ Debug this test, run main, Go to test, Compare with clipboard, Git (blame/annotate, history of selection, revert lines; with U4), Add to agent context.
- ◐ File tree: open, open to the side, New › (Java class, interface, enum, record, annotation, package inside Java source roots; file, folder), rename, duplicate, delete with Restore, copy paths. ✓ Every Java and Kotlin type, tests, common files, open in terminal, drag a folder onto a terminal, show in Finder / Explorer (FA1, 2026-12-22), compare two files, history. ✓ Actions by file type, tests of a folder, Maven, Gradle, Docker and compose from their files (FA2, 2026-12-23). ✓ Cut, copy, paste, drag to move with packages corrected, several at once, delete with a check of usages, packages in one row, folders marked as sources, tests or excluded, errors and Git state on names (FA3, 2026-12-23). ✓ An icon for every type, *Convert to Kotlin*, *Add a dependency* (FA4, 2026-12-23). ○ Compare with branch, rollback, add to agent context.
- ◐ Submenus (built: Go to ›, Refactor ›, New ›; to come: Git ›, Open with ›), keys shown, disabled with a reason, same look as every other menu (docs/ui.md).
- ◐ Tabs have their own menu (close variants, paths, split, move, Lens, select in Files, compare, rename). ○ Stack headers, status line items, problems and usages rows.

**Editor**
- ✓ Completion with import, parameter hints, hover, go to definition/implementation/type, usages, rename, fixes (⌥⏎), Refactor this (⌃T), organise imports, format with the repo's style, find/replace in file, folding, outline.
- ✓ (U6c part 3, 2026-12-26, ADR-0085) Multiple cursors and column selection (⌥-drag, ⌥⌘↓, select next occurrence ⌘D / ⌃G), expand/shrink selection (⌥↑ / ⌥↓), move line/statement up and down, duplicate line (⌘D in IntelliJ), delete line (⌘⌫), join lines, comment line/block, surround with (⌥⌘T), live templates and postfix completion (`.var`, `.for`, `.if`, `sout`), auto-close brackets and quotes, auto-indent on paste. ✓ Auto-indent on Enter and on typing a closing bracket, following the file's own indentation.
- ○ Optimise imports on the fly (unambiguous imports added while typing; setting), gutter marks: overrides/implements (jump) ✓ (2026-12-22), fixes, run test/main, breakpoints, Git changes (added/modified/deleted with inline revert), bookmarks (F3) with mnemonic ✓ (2026-12-26).
- ✓ Horizontal scroll at any width; word wrap toggle (corner button, VS Code ⌥Z) with hanging indent. ○ Wrap per file type, a right-margin wrap column.
- ✓ Inlay hints (parameter names, inferred types; U6c part 3, 2026-12-26). ○ Code lens (usages count, authors), semantic highlighting from the server, matching bracket ✓ and scope highlight, whitespace and indent guides, rulers.
- ✓ Change signature dialog. ○ Extract with in-place name editing; inline; move class/member; safe delete (with usages check) ✓ (2026-12-26); pull up / push down; introduce parameter/field/constant with choices.
- ○ Quick documentation (F1 / ⌃J) with JavaDoc and source download; quick definition (⌥Space) ✓ (2026-12-26); type hierarchy and call hierarchy views (backend exists).
- ✓ (U6c part 4, 2026-12-26, ADR-0087) `.http` files sent from the editor with their environments; requests from OpenAPI.
- ✓ (U6c part 4, 2026-12-26, ADR-0088) Kubernetes: named connections, workloads, logs, ports, config, events; read only.
- ✓ (U6c part 3, 2026-12-26, ADR-0086) Local history of every file (independent of Git), with diff and revert.
- ✓ Configuration files and scripts in colour with their problems, XML and YAML formatted, encodings, Java to Kotlin (FA4, 2026-12-23). ✓ Keys, values and help for Kubernetes, workflows and OpenAPI (U6c part 4, 2026-12-26, ADR-0090). ○ Schema files of one's own.
- ✓ Known security holes of libraries in build files (U6c part 4, 2026-12-26, ADR-0089).
- ✓ Tool groups at both edges, a full menu bar (2026-12-26, ADR-0091).
- ✓ Review bar, comments from the line, one comment sent alone, run settings copied into a review (2026-12-26, ADR-0092).
- ○ Large files, minified files, binary files: graceful read-only views.
- ○ An open tab whose file was deleted outside the app: mark it deleted (VS Code) or close it when clean (IntelliJ); today it shows a read error.
- ✓ Found in daily use (2026-12-19), fixed 2026-12-20: Find usages gave no sign it was working; go to declaration on a declaration did nothing; the hover card read like a web page; unresolved Lombok annotations.
- ✓ Breadcrumbs that navigate (symbol, in the status line, 2026-12-19).

**Navigation and search**
- ✓ Go to file, symbol in file, line, commands. ○ Search everywhere across files, classes, symbols, actions, settings (⇧⇧ is wired; results need classes and symbols across the workspace), ✓ recent files (⌘E), recent locations (⌘⇧E), ✓ find and replace in files (U2c, 2026-12-19; ○ scopes beyond the workspace and include/exclude, saved searches), go to test / test subject, navigate to next error (F2), last edit location (⌘⇧⌫).

**Project, build and tools**
- ● Maven and Gradle views (ADR-0138): lifecycle and tasks, run with profiles, dependencies tree, reload project, offline mode, effective POM.
- ✔ Coverage in the gutter (U5).
- ○ Run configurations and the run/debug toolbar (U5), test runner with tree and rerun failed, database console, Docker/containers, Kafka.
- ◐ Diff viewer (U2c): HEAD, two files, clipboard. ○ Git (U4): branches widget, commit with partial staging and changelists, diff, blame, history, merge conflict resolver, rebase, stash, cherry-pick, PR review: the full list with its state is §9.5–§9.7.
- ◐ Terminal (U2c): tabs in the tray, the shell survives hidden tabs. ✓ Links to files, stack traces, web addresses, commits, `#123` and branches; sign-in repairs (§9.6, U4d). ○ Splits, search in output.
- ✓ Outside file changes reach the language server and clean editors (ADR-0035); the file tree re-reads its open folders on window focus and after refactorings.

**Settings and keys**
- ✓ IntelliJ and VS Code keymaps, overrides. ○ Import of IntelliJ and VS Code settings, keymaps and code styles at first run (U3); per-project settings; settings search; Settings Sync.

The order of work follows §20; anything here that an existing phase does not cover is added to the nearest phase as a chunk.

### 24.7 How a phase is handed to an agent

Each UI phase in §20 has an entry check (what must already be true), a scope, and an exit check (tests and measured budgets). An agent picking one up reads `AGENTS.md`, this section, the phase entry in §20 and the ADRs it names; confirms the entry check; builds; records new decisions as ADRs and in §21; updates the build status in §20 and `docs/dependencies.md`; runs the local checks; and stops with a report. Screen mocks come before any screen is built, designed with the product owner (U1 entry).

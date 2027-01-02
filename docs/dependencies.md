# Third-party dependencies (rule L6)

Each runtime dependency, why it is here, and its licence. Dev-only crates
are marked. Licences as declared in each crate's metadata (`cargo metadata`, 2026-12-12).

`cargo deny check` (settings in `deny.toml`) looks for known holes, withdrawn versions, licences
that are not on the list and packages from elsewhere. Run it when a dependency changes and before
a release. Last run 2027-01-02: nothing found.

| Crate | Why | Licence |
|---|---|---|
| tokio | async runtime, process spawning, signals, timers | MIT |
| serde, serde_json | ledger records, API messages, settings | MIT/Apache-2.0 |
| thiserror | typed errors without boilerplate | MIT/Apache-2.0 |
| tracing, tracing-subscriber | structured logs (rule: no println) | MIT |
| rusqlite (bundled, fallible_uint) | derived state store; bundled SQLite avoids system lib drift; `fallible_uint` keeps sizes as plain numbers, refused when too large | MIT |
| crc32c | fast hardware-accelerated record checksums | MIT/Apache-2.0 |
| time | UTC clock for ledger timestamps; local-day windows for the daily update (`macros` feature in `mod-history`); the `date` token in commit templates; when the limit of a plan begins anew (`mod-ai`) | MIT/Apache-2.0 |
| toml | settings, policy and plugin manifests; run profiles shared as files (`run.profile.export`); a repository's `.ide/commit.toml`; problems in TOML files; Gradle version catalogs | MIT/Apache-2.0 |
| dirs | per-OS data directory | MIT/Apache-2.0 |
| semver | plugin API compatibility | MIT/Apache-2.0 |
| async-trait | object-safe async `Module` trait | MIT/Apache-2.0 |
| getrandom | API session token, made-up values in requests, PKCE of a sign-in to an MCP server, salt of a locked file of notes (ADR-0144) | MIT/Apache-2.0 |
| tokio-tungstenite | local WebSocket API; `daemon mcp` and `daemon hook` speak to the running daemon with it | MIT |
| futures-util | stream/sink helpers for the WebSocket API, in the server and in the bridge | MIT/Apache-2.0 |
| keyring | OS keychain access | MIT/Apache-2.0 |
| security-framework | macOS keychain without its dialogs (ADR-0061); keyring brings it already | MIT/Apache-2.0 |
| ring 0.17 | signs the short-lived token of a GitHub App (RS256) in `host-github`; a picture beside a document as data in `mod-editor`; a file of notes with a password (ADR-0144); already in the build through rustls | Apache-2.0 AND ISC |
| base64 0.23 | encodes that token and reads the App's key file; hands a file to GitHub for a commit in `mod-pulls`; a file of notes to and from the window; already in the build | MIT/Apache-2.0 |
| nix (Unix) | signals to process groups (also what runs in a terminal), setpgid; the addresses of this computer (`net`, for sharing the address of an application); closing inherited files in children (`fs`) | MIT |
| rlimit (Unix) | per-process memory cap | MIT |
| win32job (Windows) | Job Objects for tree kill and memory caps | MIT |
| ureq (native-tls, gzip) | small blocking HTTP client for the GitHub catalog, tool downloads, the Schema Registry HTTP requests to applications or any address, and MCP servers over HTTP; OS TLS for corporate CAs | MIT/Apache-2.0 |
| sha2 | SHA-256 of downloaded JDKs, language servers and the Java debugger (ADR-0017, ADR-0025); class-data archive names per classpath (ADR-0024) | MIT/Apache-2.0 |
| flate2 (zlib-rs) | gzip for `.tar.gz` tool archives; pure-Rust backend, shared with zip | MIT/Apache-2.0 |
| zstd (no default features) | pieces of local history compressed (ADR-0086); its C library is built for rdkafka already | MIT (library: BSD-3-Clause) |
| tar | archives of local history (ADR-0086); unpacking `.tar.gz` JDK and JDT LS archives (links checked by us) | MIT/Apache-2.0 |
| zip (deflate only) | unpacking Windows JDK and Kotlin server archives (links checked by us); reading the goals of Maven plugins from their jars; notes taken out and brought back (ADR-0144) | MIT |
| winreg (Windows) | reading JDK install paths from the registry, read-only | MIT |
| tree-sitter | incremental parsing for Tier 0 syntax (C core compiled with `cc`) | MIT |
| tree-sitter-java | Java grammar | MIT |
| tree-sitter-kotlin-ng | Kotlin grammar (tree-sitter-grammars org; builds against current tree-sitter) | MIT |
| tree-sitter-xml | XML grammar (tree-sitter-grammars org) for `pom.xml` and configuration files | MIT |
| tantivy (mmap, lz4) | symbol index: prefix grams, exact lookups by qualified name | MIT |
| regex, regex-syntax | text search; the parsed pattern drives the trigram plan; ticket patterns in commit rules (ADR-0028); Kafka message filters and topic-to-code patterns (ADR-0029); secrets in logs (ADR-0112); what looks like a secret in code and notes, in `core-secrets` | MIT/Apache-2.0 |
| sha1_smol | git blob ids for modified and untracked files; pool keys | BSD-3-Clause |
| notify, notify-debouncer-mini | file watching that keeps indexes current and tells language servers about outside changes (FSEvents, inotify, ReadDirectoryChanges) | MIT/Apache-2.0, CC0-1.0 |
| similar (inline) | line diffs (patience, with a deadline) and word emphasis | Apache-2.0 |
| portable-pty | pseudo-terminals for the integrated terminal (openpty, ConPTY) | MIT |
| roxmltree | reading `pom.xml` files for the static build model, and checking XML that was laid out again; reading run settings of another IDE | MIT/Apache-2.0 |
| rdkafka (cmake-build, ssl-vendored, libz-static, zstd, curl-static) | Kafka client (ADR-0029); librdkafka 2.16 built from source with its own OpenSSL 3, zlib, zstd and curl, so no system libraries | MIT (librdkafka BSD-2-Clause, OpenSSL Apache-2.0, curl curl licence, zstd BSD) |
| bollard (http, pipe, ssl) | container engine client over the Docker API (ADR-0030): Unix sockets, Windows named pipes, TCP with TLS through rustls and ring (no system OpenSSL) | Apache-2.0 (bollard-stubs Apache-2.0; hyper, hyper-util MIT; rustls, tokio-rustls Apache-2.0/ISC/MIT; ring Apache-2.0 AND ISC; webpki ISC) |
| encoding_rs | reading and saving files that are not UTF-8 | (Apache-2.0 OR MIT) AND BSD-3-Clause |
| yaml-rust2 | reading compose files, YAML that is converted to JSON or properties, problems in YAML files, OpenAPI descriptions, kubeconfig files, the account list of `gh`, the head of a `SKILL.md`, and the head of a note (pure Rust) | MIT/Apache-2.0 |
| libloading 0.8 | loads the speech engine at run time, in the helper process only (ADR-0128); in the lock file through other crates | ISC |
| tempfile (dev) | isolated test directories | MIT/Apache-2.0 |

External programs the user installs (not bundled, not downloaded by the IDE): GitHub's
Copilot language server (`copilot-language-server`) and the Copilot CLI (`copilot`,
used in its ACP mode), both under GitHub's own terms and the user's own subscription;
any other ACP agent an org or user configures (ADR-0027). Suggestions at the cursor
use these same programs (ADR-0111).

Planned in CI: `cargo deny` for licences and advisories, `cargo audit`.

## Tools downloaded after a click (not shipped)

| Tool | Why | Licence |
|---|---|---|
| Eclipse JDT LS 1.40.0, java-debug | Java code intelligence and debugging (ADR-0017, ADR-0025) | EPL-2.0, EPL-1.0 |
| JaCoCo 0.8.16 (`org.jacoco.agent` runtime, `org.jacoco.cli` nodeps) | which lines the tests run, in Java and Kotlin (ADR-0066); 0.9 MB from Maven Central on the first use, checked by SHA-256 | EPL-2.0 (the CLI jar also holds ASM, BSD-3-Clause, and args4j, MIT) |
| Kotlin server 271.4960.0 (JetBrains, alpha) | Kotlin code intelligence (ADR-0062); 370 MB from download.jetbrains.com, checked by SHA-256, run as published | repository Apache-2.0; parts are closed source, the archive names no licence of its own |
| claude-agent-acp 0.119.2 (github.com/agentclientprotocol, holds Anthropic's own CLI) | Claude Code as an agent (ADR-0093); 226 MB, checked by SHA-256, run as published, the person signs in to it | adapter Apache-2.0; the CLI under Anthropic's commercial terms |
| codex-acp 2.18.0 (npm, `--ignore-scripts`) | Codex as an agent; uses the Codex that is installed when it is new enough | Apache-2.0 |
| IBM Bob Shell 2.2.0 (npm `@ibm/bob`, `--ignore-scripts`) | IBM Bob as an agent; 6.9 MB, 29 MB unpacked with its own optional packages (`node-pty`, `keyring`, `ripgrep`, MIT); checked by npm; never shipped or changed by us | IBM's licence, accepted by the person in Bob |
| GitHub Copilot CLI 1.0.129 | Copilot as an agent; 173 MB, checked by SHA-256 | GitHub Copilot CLI licence |
| transcribe.cpp 0.6.0 (github.com/handy-computer) | hears speech (ADR-0128); 2 to 23 MB by system, checked by SHA-256, run as published in a process of its own | MIT |
| Parakeet Unified EN 0.6b, Q4_K_M (huggingface.co/handy-computer) | the usual model for talking; 477 MB, pinned revision and SHA-256 | NVIDIA Open Model License |
| Moonshine streaming medium, Q8 (same place) | a choice: English, smaller; 296 MB | MIT |
| Nemotron 3.5 ASR streaming 0.6b, Q4_K_M (same place) | a choice: 32 languages; 496 MB | OpenMDW 1.1 |
| ptts 0.10.2 (github.com/gradium-ai/xn-ptts) | reads aloud; about 9 MB, checked by SHA-256 | Apache-2.0 OR MIT |
| Phonon 31M and four voices (huggingface.co/gradium) | the voice; 66 MB, pinned revision and SHA-256 | Apache-2.0 |
| `kotlin-compiler-embeddable` (the project's own, never fetched by us) | compiles the Kotlin of mixed repositories for the Java server (ADR-0063); run from the local Maven repository or Gradle cache | Apache-2.0 |

## Frontend packages (`app/ui`)

Compressed sizes are what ships in the production build (gzip). Dev-only packages never ship.

| Package | Why | Licence | Shipped size |
|---|---|---|---|
| solid-js 1.9 | UI framework: fine-grained reactivity, no virtual DOM (§5.3, D-102) | MIT | in the first-screen bundle |
| @codemirror/state, @codemirror/view | the editor surface (ADR-0031); text model, rendering, selection, IME | MIT | editor chunk, see U0 build status |
| @codemirror/commands | standard editing keys and undo history | MIT | editor chunk |
| @codemirror/autocomplete | the completion list for language-server results; loaded as its own chunk once a server is ready | MIT | 10 KB compressed, lazy |
| @codemirror/search | find and replace in a file; loaded on first use as its own chunk | MIT | 7 KB compressed, lazy |
| @codemirror/merge | the diff viewer (side by side and unified, unchanged lines folded); loaded when a diff opens | MIT | 11 KB compressed, lazy (the diff chunk) |
| @xterm/xterm | the terminal view (the emulator VS Code uses); loaded when a terminal opens | MIT | with the fit addon, the terminal chunk is 84 KB compressed, lazy (budget 200 KB) |
| @xterm/addon-fit | sizes the terminal to its panel | MIT | in the terminal chunk |
| @codemirror/language | folding (`foldService` fed by the daemon's ranges, gutter, fold keys); no grammars ship (D-092) | MIT | editor chunk: 98.7 KB compressed in all, at the 100 KB budget |
| vite (dev) | dev server and bundler | MIT | — |
| vite-plugin-solid (dev) | compiles Solid JSX | MIT | — |
| typescript (dev) | strict type checking | Apache-2.0 | — |
| @biomejs/biome (dev) | lint and format | MIT | — |
| vitest (dev) | unit tests of the UI's pure helpers (`npm test`) | MIT | — |
| jsdom (dev) | browser globals for those tests | MIT | — |
| @playwright/test (dev) | end-to-end smoke tests against browser mode (`npm run e2e`; downloads Chromium once) | Apache-2.0 | — |
| @tauri-apps/cli 2.13 (dev) | packages the app and signs updates (`app/shell-tauri/release.mjs`); not shipped | MIT/Apache-2.0 | — |

Drawings taken over, not a package: the marks of Claude, OpenAI (Codex) and GitHub Copilot in
`src/kit/agentMarks.tsx`, from `microsoft/vscode-codicons` (CC BY 4.0). The marks are trademarks of
their owners and only name their programs; their terms are to be read before a release.

## Desktop shell crates (`app/shell-tauri`)

| Crate | Why | Licence |
|---|---|---|
| tauri 2 | native window on the system web engine (WebView2, WKWebView, WebKitGTK) (ADR-0031) | MIT/Apache-2.0 |
| arboard 3 (without pictures) | copying and pasting text through the system clipboard (OS function only, D-172) | MIT/Apache-2.0 |
| tauri-build 2 (build) | generates the shell's context from `tauri.conf.json`, itself written from `core-product` | MIT/Apache-2.0 |
| tauri-plugin-dialog 2 | native folder picker (OS function only, D-093) | MIT/Apache-2.0 |
| tauri-plugin-updater 2.14 (native-tls, zip) | gets, checks and puts in place a new version of the app (ADR-0146); brings minisign-verify (MIT), osakit and objc2-osa-kit (macOS, asks for the administrator where the app's folder needs one), hyper-tls, tokio-native-tls, xattr | MIT/Apache-2.0 |
| rfd 0.17 | says in a window of the system why the app did not start; already there through tauri-plugin-dialog | MIT |
| base64, semver (in the shell) | the number of the key in a signature, and which of two versions is newer; already in the workspace | MIT/Apache-2.0 |
| serde 1 | reads the description of the menus that the page sends (D-250); in the lock file already | MIT/Apache-2.0 |
| tauri-plugin-single-instance 2 | a second launch focuses the running window (§24.2) | MIT/Apache-2.0 |

Build tool needed on the machine: `cmake` (librdkafka in `mod-kafka`).

## Services on the internet

| Service | Why | Terms |
|---|---|---|
| api.osv.dev | known security holes of libraries, only when switched on; names and versions of libraries are sent (ADR-0089) | open data, CC-BY 4.0 for most sources |

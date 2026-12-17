# ADR-0031: Client shell and editor surface

- Status: Accepted (2026-12-18, after the Phase U0 measurements; see northstar §20, U0 status)
- Date: 2026-12-17
- Principles: 2 lean by default; 5 weakest machine; 7 fast feels better; 8 built deliberately; trades some of 2 (a web engine's memory) for 5 and 8 (IME, accessibility, VDI, effort)

## Context
The backend is built through Phase 8. Before any screen is built, the
product owner asked whether CodeMirror 6 still fits an IDE that should be
fully native and free of bloat. The choice is between a native Rust shell
that draws with the OS's own web engine (Tauri 2, SolidJS, CodeMirror 6),
and a fully native Rust UI with our own editor widget (GPUI, Floem, Iced,
Slint or egui on a Rust text stack). The full comparison is in northstar
§24.1: footprint, start-up, typing latency, IME and accessibility, VDI
without a GPU, LSP integration, browser mode, plugin panels and effort.

## Decision
- Keep the native Rust shell with the system webview, SolidJS and
  CodeMirror 6 (D-091). No bundled browser, no Node.js at run time, no
  component library, no Monaco.
- The editor sits behind an `EditorSurface` contract in the UI, so a native
  surface could replace it without touching panels or the daemon.
- Colours come from the daemon's tree-sitter tokens for the visible lines
  (`doc.tokens` with a line range); the UI ships no Lezer grammars (D-092).
- The UI reaches the daemon only through the JSON-RPC API and events; Tauri
  IPC is used for OS functions only (D-093).
- Phase U0 measures the shell with CodeMirror 6 on Linux and, where a
  machine is available, Windows: total idle footprint ≤ 200 MB, cold start
  ≤ 1.5 s, keystroke p99 ≤ 16 ms on a 5,000-line file, shell ≤ 15 MB,
  first-screen JavaScript ≤ 250 KB compressed. If all pass, the product
  owner confirms this ADR. If any fails, a new ADR compares a native surface
  before more screens are built.

## Consequences
- IME, screen readers, bidi text, font fallback, clipboard and software
  drawing on VDI come from the platform's web engine instead of our code.
- The webview's memory is the largest cost and the biggest risk on Windows,
  so the lean rules in northstar §24.6 are binding for every frontend change.
- Browser mode and plugin web components (§16.5) keep working as designed.
- Follow-up: a U0 report with the measured numbers; this ADR moves to
  Accepted or is superseded.

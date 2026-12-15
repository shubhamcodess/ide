# ADR-0019: Code navigation through the language server

- Status: Accepted
- Date: 2026-12-15
- Principles: lean (no second index for semantics); honest over clever; one shape for every language

## Context
Phase 3 lists go to implementation, go to type, call hierarchy, type
hierarchy and signature help (§10.3). The language servers started under
ADR-0016 already answer these; the question is how much of their shape
leaks into our API, and how deep hierarchies are fetched.

## Decision
- **Five commands on `dev.core.lsp`**, each taking `{path, line, character}`
  (0-based, UTF-16 columns like the rest of the LSP commands):
  - `lsp.implementation` and `lsp.type_definition` return
    `{locations, total}` in the same shape as `lsp.definition`
    (`Location` and `LocationLink` both normalised), capped by `limit`
    (default 500).
  - `lsp.call_hierarchy` (`direction`: `incoming` default, or `outgoing`)
    and `lsp.type_hierarchy` (`supertypes` default, or `subtypes`) return
    `{items, of, direction, results}`. Each entry carries a name, a
    readable kind (`class`, `method`, ...), detail, path, range and
    selection range, plus the server's own `item` unchanged.
  - `lsp.signature_help` returns the signatures with each parameter's
    label, its `[start, end]` span inside the signature label when the
    server gives one, and the active signature and parameter.
- **Hierarchies are fetched one level at a time.** A call with a position
  prepares the item and returns its first level; passing any returned
  `item` back expands the next level. Nothing walks the whole tree, so a
  hot method in a large service costs one request, not thousands.
- **The server's item is passed back untouched.** Servers keep private
  data in it; rebuilding it from our fields would break expansion.
- Kotlin uses the same commands through kotlin-lsp where that server
  supports them. Missing support comes back as the server's error.

## Consequences
- No new process, cache or index: the features cost nothing until used.
- Checked against JDT LS 1.40.0 on a two-module Maven build (all five
  answers in about 2.6 s on first use, mostly the server finishing its
  index) and against a stand-in server in every test run.
- Not yet checked: kotlin-lsp, Windows and macOS.

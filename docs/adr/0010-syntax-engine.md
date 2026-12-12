# ADR-0010: Syntax engine on tree-sitter, languages as data

- Status: Accepted
- Date: 2026-12-12
- Principles: snappy over complete; lean core; no JVM on the hot path

## Context
Highlighting, outline, folding and "what is under the cursor" must work the
moment a file opens and on every keystroke, before any language server is
ready (Tier 0, northstar §10.1). Java and Kotlin come first; more languages
must not change the engine.

## Decision
- `core-syntax` wraps tree-sitter 0.27: one `Document` per open file, edited
  incrementally (one reparse per edit batch), positions in UTF-16 columns
  so the UI and LSP agree.
- A language is data: grammar plus four query files (highlights, symbols,
  folds, imports) and a few node names, in a `mod-lang-*` crate. Capture
  names are validated when the language is compiled, so a bad query fails
  at start-up, not at runtime.
- Java uses `tree-sitter-java`; Kotlin uses `tree-sitter-kotlin-ng` (the
  older grammar does not build with current tree-sitter). Queries are ours.
- Files over 8 MiB are not parsed.

## Consequences
- Measured on a 5,000-line Java file (release): open 28 ms, keystroke p99
  3.3 ms. The perf test guards this.
- Known Kotlin grammar gaps: a one-line `interface X { fun go() }` parses
  with an error node; `$name` string templates are not split out. Both
  only affect colours.
- Adding a language means a grammar crate and four queries.

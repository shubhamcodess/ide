# 0141 — Settings of code: the repository first, then the person

Date: 2026-12-29. Status: accepted.

## Context

Held against IntelliJ, the settings had no code style, nothing for Java and Kotlin, no
file types, no font, and nothing could be done on save. The list of sections was flat and
the search did not find what stood on pages of their own.

## Decision

- Order for the layout of code: `.editorconfig`, the formatter profile of the repository,
  the person's settings (`code.*`), then four spaces. A formatter file is whole: nothing is
  mixed into it. `lsp.indent` says the result for a file without code and starts no server.
- `code.java.*` (imports, suggestions, warnings) goes into the Java server's settings and
  the compiler keys of its shadow project. It counts from the server's next start; the page
  offers that start. The names of the warnings are ours, in one table in `style.rs`; a test
  holds the page and the table together.
- Kotlin takes indentation from the same settings. Its warnings are decided by its compiler.
- What is done on save (`editor.save.*`) happens only when the person saves, never when a
  file is saved by itself: code must not move while one types.
- `files.types` chooses the reader of a text by a pattern. It does not start a language
  server for that name. `files.hidden` leaves entries out of the Files tree only.
- Every key is an ordinary setting, so an organisation can set and lock it.

## Consequences

A setting with a page of its own is no longer listed under Advanced, unless it is locked.

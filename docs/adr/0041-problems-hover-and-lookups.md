# ADR-0041: How problems, hover and slow lookups are shown

- Status: Accepted
- Date: 2026-12-20
- Decision: D-135 (carries out D-132)

## Context

Problems were wavy underlines, redrawn after every edit at the line numbers
the server had reported before it, so they jumped. The hover card printed the
server's Markdown almost as it came. A slow *Find usages* gave no sign of work.

## Decision

- **Problems** (`editor/issues.ts`): the syntax check and the language server
  each own a set of marks. Marks move with edits; only the set that changed is
  replaced; the Problems view reads positions from the marks. A mark is a pale
  wash of its colour over the exact range, with a hair-thin line only for one or
  two characters and in the contrast theme; the line's number in the same colour, bold
  for errors (a dot in the gutter reads as a breakpoint; product owner,
  2026-12-20), and a click on it opens the problem with its fixes; a tick in an
  overview at the right edge (one per 3 px); the message after the cursor's line,
  one at a time and hidden while typing. A file is *current*, *stale* (the
  wash fades while it is checked again) or *unchecked*. When a repository's
  libraries are unknown, names that cannot be resolved are *unresolved*
  (neutral), not errors.
- **Hover** (`editor/hoverText.ts`, `hover.ts`, `HoverCard.tsx`): the answer is
  parsed into a signature and documentation blocks and laid out by the app;
  nothing from the server becomes HTML. Answers are kept per word and document.
  Problems come first, with up to three quick fixes. F1, ⌘J / Ctrl+Q and
  VS Code ⌘K ⌘I open the same card at the cursor.
- **Lookups** (`withWork` in `editor/state.ts`): after 250 ms the status line
  and the editor's tools say what runs, the symbol pulses, and Escape gives up
  (the server may still finish; its answer is dropped). Usages are asked in two
  steps, this repository and then the others (`others_only`), so the first
  results do not wait for the rest. The declaration is no longer counted.
- **Going to the declaration on a declaration** shows its usages: up to eight
  in a popup at the cursor, more in the Usages view.

## Consequences

- The server reports at most 100 problems per file (a JDT LS limit).
- Type kinds (class, interface) are shown as *type*: the hover text does not
  tell them apart.

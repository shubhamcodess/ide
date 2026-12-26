# ADR-0091: Tools live in groups, every command has a menu, and the finish

Status: accepted (2026-12-26). Changes the dock of ADR-0032 and parts of the look
of `docs/ui.md`, at the product owner's word.

## Context

Each tool had an icon of its own at the edge; with eighteen of them the strip was
full and said nothing. There was no menu to look through for what can be done.
The look was called plain beside other IDEs.

## Decision

1. **A group is one icon** and its tools are the tabs of its panel: Project and
   Git (left, above); Run and test, Services (containers, Kubernetes, Kafka), Git
   log, Problems, Terminal (left, below: they open at the bottom); Structure
   (right, above); Spring, Database, HTTP requests (right, below). A group has one
   panel: tools that need another place are another group. A new tool joins a
   group and needs no room at the edge.
2. **Tools without content stay away** (usages, refactorings, coverage) until
   there is something in them. A group remembers which of its tools was in front.
3. **The person decides**: a tool can be switched off, get an icon of its own, or
   a group moved to another edge: by its right-click menu, by dragging, or in
   Settings › Tools. Kept for all windows (`ui.tools`).
4. **One description of the menus** (`core/menus.ts`) made of commands that exist;
   a test fails when a command is in no menu or in two. On macOS the shell makes
   the system's menu bar of it; elsewhere, and in the browser, it is a button at
   the left of the top bar. Keys shown are those of the chosen keymap.
5. **A key belongs to the page first.** The web view gives it to the page, and only
   an unused one reaches the native menu; the page ignores a menu command that
   follows a handled key.
6. **One icon set, redrawn**: 24 grid, round ends and corners, a soft second tone
   inside from 14 px on. No product logos, no icon font, no package.
7. **The finish** is one style sheet loaded last (`kit/finish.css`): what is chosen
   is one flat, calm tone of grey and accent, rows are inset and round, what floats lets
   the window behind it through a little. High contrast and *reduce transparency*
   have none of it. A place can have the window
   to itself: a double click on its tab, again to share it. The bans on gradients, blur and corners in `docs/ui.md` make
   way for exactly this, and nowhere else.

## Consequences

- Where a tool was put before this is forgotten once.
- The blur costs drawing time only while something floats.
- On Windows and Linux there is no native menu bar.

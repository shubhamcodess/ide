# ADR-0032: Layout model (views, stacks, arrangements), Lens, agent presence and the design language

- Status: Accepted (layout model, scopes, design tokens); Proposed (agent presence backend, until U7)
- Date: 2026-12-18
- Principles: 7 (fast feels better than featureful), 9 (seamless product feel), 2 (lean by default), 4 (modular at the bone)

## Context

§24.2 planned "IntelliJ-style tool window stripes". The product owner wants the depth of
an IDE (editor in the centre, project and build trees, structure, terminal at the bottom)
but not a VS Code or IntelliJ look-alike, and not a layout fixed in code: any tool must be
movable anywhere, a terminal must be able to become the main view, the layout must adapt
to the task, and a phone must be a first-class screen. People today keep ten IDE windows
open to juggle workspaces. AI agents edit many files at once, so a chat sidebar that ends
with one big diff does not feel like pair programming.

## Decision

1. **Views, stacks, arrangements.** Every tool is a *view* type registered through one
   contract (`app/ui/src/views/registry.ts`: title, icon, home stack, singleton, related
   views, lazily loaded component). A *stack* is a tabbed container; left, main, right and
   bottom are all ordinary stacks kept as dock targets, and any view can sit in any stack.
   An *arrangement* is a tree of splits and stacks stored as data per workspace. Moving,
   splitting, docking and closing are commands (`app/ui/src/core/layout.ts`), so keys, menus,
   drag and drop and mods all use the same path. A view only shows state; moving or hiding
   it never stops the work behind it (a terminal keeps its daemon PTY). Hidden views are
   unmounted (D-095).
2. **One window, three scopes.** Global (summon bar, notifications, settings, governor,
   workspace list), workspace (arrangement, open views, terminals, run state, agent
   sessions, history) and project (a filter inside the workspace). Switching workspace
   swaps the arrangement and view state in one step; other workspaces' processes keep
   running under the governor. This answers open question 9.
3. **Lens** (the focus mode, deliberately not called "zen"). One key keeps only the focused
   view and the views it declares as related, and the same key restores the arrangement.
   Later, *moments* (a breakpoint hit, a failing test, an agent starting) may *suggest* an
   arrangement with a one-key prompt; they never take focus.
4. **Summon bar.** One entry point for files, views, commands, workspaces and an "ask the
   agent" line, showing each command's binding.
5. **The agent is a participant, not a panel.** Its cursor and name show live in the file it
   edits; its edits stream into a pending layer that the person accepts or rejects per
   change while it works; a *trail* view lists the files it touched and is touching, with a
   *follow* toggle; typing where the agent is editing pauses it on that file; permission
   questions appear at the change or in its terminal. The conversation is an ordinary view.
   *Backend gaps for U7:* a pending-edit layer in `mod-editor` for ACP writes, agent
   presence events, live chat push.
6. **Design language** is defined in `docs/ui.md` (the source of truth for the look):
   square and dense, flush stacks on 1 px lines, no shadows except overlays, graphite and
   amber by default, one seed colour for the accent through an OKLCH formula
   (`app/ui/src/kit/theme.ts`), every shape, size, type and motion value in
   `app/ui/src/kit/tokens.css`, and a ban list of AI markers. A first pass with floating
   rounded cards, gradients and a sparkle agent icon was rejected by the product owner.
7. **Responsive from day one.** Below 760 px the same arrangement is shown one stack at a
   time with a bottom bar (Work, Code, Agent, Tray); coarse pointers get larger hit sizes.

## Consequences

- New tools are new view types; the shell does not change. Plugin web components (§16.5)
  become view types too.
- Arrangement storage per workspace is needed from the daemon (already a U1 backend gap);
  the spike keeps it in local storage.
- Every component must work at phone width and with touch; this is part of each phase's
  definition of done, checked in batches rather than per change.
- Agent presence needs the U7 backend gaps above and its own follow-up ADR on conflict rules.
- Keymap presets must map onto the layout commands (`ui.view.toMain`, `ui.lens.toggle`, …).

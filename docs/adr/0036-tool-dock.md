# ADR-0036: The tool dock

- Status: Accepted
- Date: 2026-12-19
- Principles: 9 (seamless product feel), 7 (fast feels better than featureful), 4 (modular at the bone)
- Amends: ADR-0032 ("no fixed tool window stripes"); decision D-127

## Context

ADR-0032 made every tool a view in free stacks, with no fixed tool-window stripes.
Hiding a stack from the title bar then removed every way back to its tools except the
palette. The product owner asked for what IntelliJ and VS Code give: an always-present
strip of tool icons that survives hiding panels, and that grows as tools and plugins
are added.

## Decision

- **A dock strip on the left and right window edges**, 36 px, always shown on desktop
  (also in Lens; not on phones, which have their own stack bar). An edge with no tools
  shows no strip.
- **One icon per registered view type that does not open in the centre**: tools added
  by modules or mods get an icon by registering their view; nothing else to wire.
- **Two groups per edge.** By default a tool sits by its home stack: left-side tools in
  the left upper group, tray tools in the left lower group (as IntelliJ), right-side
  tools on the right.
- **Click** shows the tool (opening it if needed, in the stack its place maps to: the
  lower group opens in the tray, the upper group in its side's stack); clicking the
  tool that is in front folds its stack. Folding never removes the icon.
- **The tool in front** gets an accent background and a 2 px accent bar on the edge
  facing the panel; open but hidden tools are a shade brighter than closed ones.
- **Badges**: problems count, usages count, a dot while a refactoring preview waits.
- **Right-click an icon**: show or hide it, and move it to another edge or group; the
  tool moves with its icon (IntelliJ). Places are saved per workspace with the layout.

## Consequences

- Stacks and arrangements stay free (ADR-0032); the dock is only the way back.
- Dragging icons between edges is not built yet; the icon menu moves them.
- Badges are computed in the shell; a registry hook for modules to supply their own
  badges comes with the first module tool that needs one.

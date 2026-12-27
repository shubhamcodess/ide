# 0124. Panels: an answer that is a small screen

Status: accepted, 2026-12-28. Builds on ADR-0101 (our tools) and ADR-0123 (skills that last).

## Why

A table of pods or a choice of what to do is hard to read as text (northstar, U7g part 4).

## What

- One tool, `panel`, takes a title and parts: text, figures, table, chart, states, steps, buttons, form. Every
  agent that takes our tools can use it; others go on answering in text.
- The daemon reads the parts strictly and within bounds, says what is wrong so that the agent puts it right,
  and keeps the panel as a step of the session. Its number is its id: a second call with it changes it in place.
- Nothing that an agent sends is drawn as HTML or run, and no address is loaded.
- Buttons and forms put words into the person's message box. They are never sent by themselves, since the
  label may say something else than the words.
- The skill `panels` says when a panel is better than text; switched on for a session it reminds of it.
- The group `panels` can be switched off, and locked, as any group of tools.

## Costs

The tool's description goes to each agent, about 350 tokens.

## Left

Values by reference to a tool call instead of written again, live panels, buttons that call a tool.

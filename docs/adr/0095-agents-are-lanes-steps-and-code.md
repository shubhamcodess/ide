# ADR-0095: Agents are lanes, steps and the code, not a chat

- Status: accepted
- Date: 2026-12-26
- Builds on ADR-0032 (views and stacks), ADR-0091 (groups), ADR-0092 (a mode has a bar)

## Context

The product owner does not want one more chat beside the code. Work of agents is
long, runs side by side, and what counts is where each stands, what it changed
and what it asks.

## Decision

- **Lanes**: every session is a line over time, coloured by what it did (read,
  edit, run, test, asks you), with its state in words. Old ones stay and open again.
- **Steps**: one row for each thing done; a row opens to its difference or output.
  What was said stands between them as text. No bubbles, no avatars.
- **The code is the real editor.** The agent's lines are tinted in it as they
  come, each block with *Keep* and *Undo*; the old lines on a click.
- **Talk in the file**: a selection and a key open a box under the lines. It is a
  session with a place; its answer stays there with *Keep*, *Undo* and *Reply*.
- **From anywhere**: a failed test, lines of a log, a Kafka message, rows of a
  database go along as named pieces.
- **Agents across the window** is a mode with a bar: lanes on top, steps at the
  left, the editor at the right, the other panels put away until it is left.
- Every part has a setting; what it is called is in *Settings › Agents*.

## Consequences

- One view (`agents`) serves the panel and the mode. Nothing of it is loaded
  before it is opened, apart from its commands.
- Two editors of one file are avoided: the mode uses the centre as it is.

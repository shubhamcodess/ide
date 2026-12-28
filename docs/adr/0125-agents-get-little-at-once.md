# 0125. Agents get little at once, and a session makes room for itself

Status: accepted, 2026-12-28. Builds on ADR-0101 (our tools), ADR-0123 (skills that last).

## Why

All of our tools were told to each session: about 55 KB before the first word. MCP servers, skills and
plugins add to it and will grow. A full session also needs a way on, as people know it from Claude Code.

## What

- **Our tools.** A session of the IDE sees those used nearly always, and two more: `tool_find` names the
  others and tells one in full; `tool_use` calls it. The daemon takes the call apart at once, so questions,
  rules, "allow for this session" and the ledger go by the real tool, and a group that is off stays off.
  About 7 KB. Agents outside the IDE get the full list, as there is no session to look things up for.
- **Servers of others.** Every tool keeps its name, since the agents' own permissions go by it. A list above
  8 KB is told in short: the first line of each description and the shape of the arguments. `tool_help`,
  answered by our bridge, gives one in full.
- **Skills** go as a name and up to 200 letters; the agent reads the rest. One that the agent lists among
  its own commands, with the same first words, is not told again.
- `ai.tools.on_demand` switches the first two off, for new sessions.
- **Making room.** `ai.chat.compact` has the agent compact by its own command; `ai.sessions.compact_at` does it
  by itself before a message. Rules and lasting skills are told again afterwards. What fills the session is
  read from the agent's own answer; what cannot be read is shown as the agent wrote it. Claude keeps that
  answer in the conversation, about 1k tokens, so it is asked once, when the panel is open, and again after a
  compaction. In between the messages grow by what the total grows. An agent that does not run is not started.
- **Words into a turn under way** wait where the person sees them, for `ai.sessions.steer_after` seconds, and
  go in by steering where the agent takes it, else after the turn.

## Not chosen

One `tool_use` for the servers of others: "always allow" in an agent would then cover a whole server.

## Costs

One more call before a rare tool is used. A model that does not look for tools may use its shell instead.

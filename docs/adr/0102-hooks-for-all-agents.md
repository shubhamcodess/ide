# ADR-0102: Hooks, set once for all agents

- Status: accepted
- Date: 2026-12-26
- Builds on ADR-0093 to ADR-0101.

## Context

Claude Code and Copilot each have hooks of their own, in their own files and with
their own words; others have none. A person or an organisation wants to say once:
never force a push, compile after each change, tell each session its ticket.

## Decision

- **One list, `ai.hooks`**, in the settings, by the person or their organisation,
  which can lock it. A project cannot bring hooks: opening a folder must not run
  anything.
- **Five moments:** a session starts, an agent is about to act (a command, a file, a
  tool), files were changed, a turn ends, a question waits.
- **Five things to do:** run a program, say something to the agent, refuse, ask the
  person, allow. The strictest wins: refuse, then ask, then allow.
- **Commands are read in parts:** `a && b` is two. A refusal needs one part that
  fits; an allowance needs all of them, and never covers a line that hides more
  (substitution, redirection).
- **Where it is enforced:** at the questions of every agent and at our own tools
  (ADR-0101). Claude Code and Copilot can act without asking us; they get a hook of
  ours for the length of the session (`daemon hook`), handed over at the start and
  written into none of the person's own files.
- An allowance never answers what is asked each time (ADR-0101).
- A program gets what happened as JSON, runs supervised with a limit of time, and
  what it says goes to the agent when it fails: at most two rounds in a turn.

## Consequences

- An agent that neither asks nor takes a hook is held only by its own settings; the
  code it changes can still be undone.
- Claude Code reads the rules at the start of a session: rules added later hold at
  questions at once, and for commands it runs without asking from the next session.

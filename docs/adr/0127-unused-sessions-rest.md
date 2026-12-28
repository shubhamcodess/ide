# 0127. Sessions that nobody uses are put to rest one by one

Status: accepted, 2026-12-28. Builds on ADR-0027 (one process for each agent).

## Context
An agent runs as one process per account (ADR-0027) and was stopped as a whole when nothing happened in
any of its sessions for `ai.idle_minutes`. Claude's adapter starts a program of its own for each open
session: measured on macOS with version 0.119.2, about 127 MB each before anything is said, beside about
90 MB for the adapter. One session at work kept the programs of all others, up to the memory cap of the
agent.

## Decision
- A session in which nothing happened for `ai.idle_minutes` (15; 5 in economy mode) is closed at the agent
  with `session/close`, also while others work. It stays in the list with everything said in it; to open
  and read it starts nothing. The next words open it again with `session/resume` or `session/load`; where
  the agent forgot it, it is told what was said.
- It stays while it works, while a message waits, and while a command still runs in it. Commands that the
  agent runs behind its answers are not told in version 1 of ACP: they are found as a shell below the
  program that has the session's id among its arguments. The agent as a whole stays for such a command
  as well.
- Agents that cannot close and open single sessions are only stopped as a whole, as before.

## Consequences
- What one has open costs memory only for as long as it is used. The first words after a rest wait until
  the agent has read the session again.
- On Windows the running programs are not looked up yet, so single sessions are not put to rest there; the
  agent as a whole is stopped as before.

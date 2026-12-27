# ADR-0112: Logs of what runs here, in an agent's session

- Status: accepted
- Date: 2026-12-27
- Takes the place of the part of ADR-0103 on lending terminals; the rest of it stands
- Builds on ADR-0101 (tools of the app for agents), ADR-0107 and ADR-0108 (terminals, services started outside of *Run*)

## Context

While one works on a service with an agent, the service runs from this app: in
*Run*, in *Debug*, in a group or in a terminal. The agent should see its output
and its errors without anyone copying them. A log is long, costs tokens, can hold
secrets, and a terminal can show things that are nobody's business.

## Decision

**Attached.** A log is attached to a session: that of a run setting, or a
terminal. It stands above the message box with its state and the number of new
errors, and one click takes it off. It is told by its run setting, not by the
process, so it stays when the service starts again. Twelve for a session at most.

**Three ways in.** The person attaches from the log's window, from the menu of a
terminal's tab, or from the message box. The agent has a tool, `log_attach`, that
finds one by name, class, command or port among what runs from this app in the
folders of its session; what several fit is asked back, not guessed. Reading a
log with `run_logs` attaches it as well, so that the person always sees what is read.

**Read in parts.** The whole log is never sent. `run_logs` and `terminal_read`
give the last lines, only errors, lines with a word, or what is new since the
agent looked last. With the next message the agent is told once that a log is
attached and how to read it.

**Who may attach** (`ai.logs.attach`): at first an agent attaches applications of
its session's projects by itself, as it could read their logs before, and asks for
any other terminal. It can be set to ask each time or to leave it to the person.

**New errors** are counted from the output every two seconds, only while something
is attached. A line that carries the level, or begins a trace, counts; the lines of
the trace do not. Whether the agent is told (`ai.logs.tell`) is off at first: it can
go with the person's next message, or the agent is asked by itself to look for the
cause and change nothing. By itself it is told once, then not before the person
speaks, so that an application that fails in a loop does not use up the plan.

**Secrets** (`ai.logs.hide`, on): what looks like a password, token, key, sign-in
in an address or private key is blanked out before the agent gets it. This goes by
looks. It can miss some, and it can hide something harmless.

An organisation can lock each of the three.

## Consequences

- What is attached is kept in memory. After the app was restarted it is attached
  again by a click, or by the agent when it reads.
- An application started outside of this app has no output that could be read; the
  agent is told so, and that it can be started from here.
- `ai.terminal.lend` stays as another name of the same for clients that use it.
- One loop reads the logs of all sessions; nothing runs while none is attached.
- The module starts no process and has no new dependency from outside for this;
  `regex` was in the workspace.

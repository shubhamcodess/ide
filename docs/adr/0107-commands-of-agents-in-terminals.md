# ADR-0107: Commands of agents in terminals of the app

- Status: accepted
- Date: 2026-12-27
- Builds on ADR-0096 (sessions), ADR-0102 (tools for agents) and ADR-0103
  (terminals lent to a session).

## Context

A person wants to see what an agent runs while it runs, and to stop it. The Agent
Client Protocol has `terminal/*` for that: the client runs the command. The agents
in use differ. Claude Code and Codex run commands themselves and only tell the
output beside the step (`_meta.terminal_output`, `terminal_output_delta`,
`terminal_exit`), and only to a client that says it shows it. Codex tells it as it
comes, Claude Code when the command has ended.

## Decision

Three ways, one look:

1. **`terminal/create`, `output`, `wait_for_exit`, `kill` and `release` are served.**
   Each command gets a terminal of the terminal module, in a folder of the session.
   The session shows its last lines as they come. It can be opened as a terminal and
   stopped; the agent is told that the person did it. A tab that is closed does not
   end the command. Stopping the turn ends the commands that the agent waits for;
   others, such as a server, stay above the message box until they end. All end with
   the session. Eight that ended can still be opened.
2. **Output that agents tell beside a step** is shown in the same place, with how the
   command ended. We cannot stop such a command alone, so no button says so.
3. **The tool `terminal_run` opens a terminal** when none is lent, or when a new one
   is asked for. This is how Claude Code and Codex start something that goes on
   running where the person sees it. It is asked for each time.

**Nothing runs unasked.** ACP leaves it to the agent to ask before `terminal/create`.
We do not rely on that: a command runs without a question of ours only when the very
same command was allowed in this turn, or a rule, a setting or "all commands in this
session" allows it. Rules about commands now hold for `terminal_run` as well.

A command that is stopped gets SIGTERM with all it started, and SIGKILL after four
seconds. On Windows only the program itself is ended.

A shell that has just started is typed in once it takes commands, which most tell by
switching on bracketed paste; otherwise once it is quiet.

`ai.sessions.terminals` switches 1 and 2, and opening terminals in 3, off; an
organisation can lock it.

## Consequences

- At most 64 KB of the end of an output are kept with a session.
- Output in the session is without colours; the terminal has them.
- An agent that never asks makes us ask for each command until one allows all.

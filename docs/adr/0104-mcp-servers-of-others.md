# ADR-0104: MCP servers of others, once for all agents

- Status: accepted
- Date: 2026-12-27
- Builds on ADR-0101 (the tools of the IDE for agents) and ADR-0102 (hooks).

## Context

Each agent keeps its own list of MCP servers, in a file of its own, often with
tokens in plain text. Not every agent speaks every kind: a program over its pipes,
Streamable HTTP, the older SSE. With three agents and five servers a person writes
the same thing fifteen times, starts each program again for each session, and
nowhere sees what runs, who uses it and what for. An organisation can allow or
refuse servers only agent by agent.

## Decision

**A server is written down once, in the module `mod-mcp`, and handed to every agent.**

- An agent gets one entry for each server, under the server's own name, and that
  entry is always our own program: `daemon mcp --session … --agent … --server …`.
  It passes what the agent asks to the daemon, which holds the one connection.
  So tool names stay as they are known, the agent asks for leave as it always does
  and the hooks hold, and an agent that speaks only pipes gets HTTP and SSE as well.
- Sessions share a connection. A server that remembers something, such as one that
  drives a browser, can have a process for each session.
- What a server offers is kept in a cache. An agent gets its list from there, and
  the server starts with the first call. It ends after ten minutes without one.
- Spoken are the version of 2026-07-28 and those before it that begin with
  `initialize`; the kind is found out by asking.
- Sessions that only read (summaries, commit messages) get none.

**Adding.** A line for `claude mcp add`, `copilot mcp add` or `codex mcp add`, JSON of
a settings file, a command or an address is read and shown as a form. Nothing of it
runs before the person adds it. Servers in the files of Claude Code, Copilot, Codex,
Cursor and Gemini and of the project are listed; one is taken over after its whole
command was shown. Those files are only read.

**Secrets.** Values of variables and headers, and words of a command or address that
look like a secret, go to the keychain; what is written down has their names only.
They are never sent to the window again. In messages of a server that reach the
window, the history or an agent they are replaced by `•••`. A sign-in is OAuth in the
person's own browser with PKCE; the tokens stay with us, no agent gets them.

**What is written down of a call:** server, tool, agent, session, how long, whether it
failed and why. Not what was asked and answered.

**An organisation** can lock each setting: `mcp.enabled`, `mcp.allowed` and
`mcp.denied` (by address or command; what is denied wins), `mcp.servers` (given, not
to be changed here), `mcp.plain_http`, `mcp.idle_minutes`, `mcp.call_seconds`,
`mcp.memory_mb`. They hold when a server is added, handed over and called.

**Where one sees it:** *Agent activity* has a second page with all servers, how each
does, which sessions use it, its tools to switch off one by one, its history and
output; and a third with the instructions every agent gets, where each part comes
from and what is locked.

## Consequences

- Each session has a small process of ours for each server (about 11 MB). It ends
  with the session.
- A session gets the servers that were there when it was opened.
- A server that an agent has by itself and one of ours with the same name: we expect
  ours to win, as it is given with the session; this was not tried with each agent.
- What a program prints as errors is in the log file of processes, as with every
  program we run, and as it is: a server that prints its own token there writes it
  to that file, on this computer.
- Not there yet: questions of a server to the person (elicitation), sampling, roots,
  word that its list of tools changed, WebSocket.

## Not chosen

- *Write into each agent's own settings:* files of others, tokens in plain text, and
  no place where all of it can be seen.
- *Hand the servers over as they are:* each session starts each program again, tokens
  go to each agent, and kinds an agent does not know are lost.
- *One server of ours that holds the tools of all others:* the agent sees one name
  for everything, and rules by server do not work.

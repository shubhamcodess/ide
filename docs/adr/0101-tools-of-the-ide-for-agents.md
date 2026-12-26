# ADR-0101: The tools of the IDE for agents

- Status: accepted
- Date: 2026-12-26
- Builds on ADR-0026 (calls under an agent's name), ADR-0027 (agents) and
  ADR-0093 to ADR-0100 (the agents' window). Fills in D-094.

## Context

An agent reads files and runs commands by itself. What the IDE knows, it does
not: the index, the language servers, the runs and their logs, the debugger, the
connections to clusters, databases and Kafka. Without them it guesses, or asks
for a password. The IDE should lend what it knows, and nothing more than the
person means to lend.

## Decision

- **One server over MCP, called `workbench`.** The agent starts
  `daemon mcp --session <id>`: a bridge that reads JSON-RPC lines and passes them
  to the daemon that runs already, over its loopback connection. No second
  daemon, no new port, no new program. The protocol is small and is written here,
  as the ones for agents and language servers are. (`ide` is a name that Claude
  Code keeps for something else.)
- **It is handed to every session** the IDE starts, in `mcpServers` of ACP. Not to
  sessions that only read (commit messages) and not to probes.
- **Some fifty tools in fourteen groups**, each a question a developer has, not a
  command of ours: code, Git, pull requests, runs, debugger, tests and build,
  Spring, terminals (ADR-0103), requests, Kafka, containers, databases, Kubernetes
  and history. The table with
  names, words, parameters and needs is in one file, `tools.rs`; what each does is
  in `does.rs`. Answers are short: no empty fields, paths below the project, at
  most 40,000 characters, and it says when something was left out.
- **A tool needs one of four things:**
  - *nothing*: it reads the code and what the IDE knows of the project;
  - *a look*: it reads a connected system (cluster, database, Kafka, container,
    pull requests, a GET). Asked once, *for once* or *for this session*, for each
    connection;
  - *a yes*: it starts or changes something. Asked the same way;
  - *a yes each time*: it pushes, changes a database, or changes something marked
    as production. No setting and no earlier yes answers this.
- **Each group has a setting**, `ai.tools.<group>`: `off`, `ask` (as above, the
  default), `look` (looking is not asked) or `allow` (only the last kind asks).
  `ai.tools.enabled` switches all off. An organisation can lock each of them.
- **The rules of the connection stay on top:** a database that is read only, a
  cluster of others without writes, protected branches. A yes here does not
  loosen them. The value of a secret is never given: not of a Kubernetes secret,
  not of a property that looks like one.
- **The question stands in the session**, with the others, and ends with its turn.
  The vendor's own question for the same call is not asked as well, where the
  vendor's program has a way to say so (Claude Code, Copilot).
- **Only the folders of the session.** A path outside is refused; a run, a test or
  a debugger outside is not seen.
- **Every call is in the ledger** as `ai.tool.called` by `agent:<id>` with the
  session, the tool and what it was about, and what the modules record on the way
  carries the same name.
- **Agents that the person starts themself** (in a terminal, in another editor)
  can use the same bridge without `--session`, from a folder. It is off until
  `ai.tools.outside` is switched on. There is no session to ask in: they get what
  needs nothing, and looks where the setting does not ask.

## What it is not

The bridge says which session it speaks for, and the daemon believes it: both run
as the same person, who could read the token anyway. The boundary is the
question, not the process.

## Consequences

- One place decides for all agents, whatever each can do itself.
- Fifty tools cost an agent some memory. Those that load tools when needed
  (Claude Code) do not feel it; for the others a group can be switched off.
- A debugger that an agent starts shows in the Debugger of the window with its
  stops and values. Breakpoints it sets belong to that session, beside the
  person's; they are not drawn in the editor until U7d.
- Servers from outside come with U7c, tools for the swarm with U7e, on the same
  server.

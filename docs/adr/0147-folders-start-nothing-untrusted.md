# 0147 — A folder starts no program before it is trusted

Date: 2027-01-02. Status: accepted. Widens ADR-0043, which spoke of builds only.

## Context

A folder can bring programs along besides its build. Git reads settings and hooks inside the
repository, and several of them name programs. Agents read files of the project that name
hooks and servers. Opening a folder, or looking at its changes, must not start any of it.

## Decision

- **One question.** `trust.folders` decides for the build, for Git and for agents. The daemon
  checks it. The page only asks and tries again.
- **All Git goes through `core-git`**, which looks at the folder's own settings, hooks and
  submodules before each command. In a folder that is not trusted:
  - what only speeds Git up, and hooks that reading would run, are switched off for that command;
  - a command that would start a program named there, or run the folder's hooks, is refused with
    `trust the folder first` and the name of the setting.
  A caller has to say that a folder is trusted; saying nothing means it is not.
- **Settings and hooks of the person or the company are never touched.** They lie outside of the
  folder, and a company's check before a commit has to run.
- **Agents start only in trusted folders**: a session, its next message, what it offers, a quick
  question, suggestions, a swarm. Each folder of a session counts.
- **Files that decide what runs later** (`.git`, the folders of agents and of this app, hooks,
  lists of MCP servers, `.mvn`) are changed by an agent only after a yes, in any mode of asking.
- **A linked worktree of a trusted repository is trusted** when that repository knows it. The
  copy of a pull request is not: it is somebody else's code and is asked for by itself (ADR-0058).
- **The index still reads such a folder**, without Git where Git is held back.

## Consequences

- People with hooks or a large-file filter in a repository see the question once.
- The look at the settings is kept until they change, so that reading stays fast.
- A terminal is the person's own: what is typed there is not checked.

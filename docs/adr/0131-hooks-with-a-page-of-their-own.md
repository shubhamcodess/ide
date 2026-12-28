# 0131. Hooks with a page of their own, tried before they count

Status: accepted, 2026-12-28. Builds on ADR-0102 (hooks set once) and ADR-0129 (for whom). It replaces one point of
ADR-0102: a project may now bring hooks, after a yes.

## Why

Hooks were a small part of *Settings, Agents*: five moments, no trial, no sign of whether one ran. A hook that failed
kept failing, and what a person already had in Claude Code or Copilot had to be written again.

## What

- **Moments:** a session starts, a message is sent, before and after a command or change, files were changed, a helper
  starts or is done, before and after compaction, an agent waits, is done, a session is deleted.
- **What it does:** run a program, use a tool of the app (with the same questions as for the agent), call an address
  on this computer, tell the agent, refuse, ask, allow, or run another command in its place. The strictest still wins.
- **Another command in its place** goes to Claude Code and Copilot in their own answers. Where an agent has no such
  answer the person is asked and told what it should be; the step is never let through as it was. The new command is
  held against the refusals too.
- **Addresses** are `http://` on this computer only. A hook sends what happened, so another computer would be a way
  out for code. A program can still do that, but then it is there to read.
- **Try it** uses the hook as it stands in the form with a made-up step and shows what it got, what it said, how long
  it took. A program really runs, and the form says so.
- **The last 100 runs** are kept with a cut output in the data folder, readable by the person only.
- **Switched off after three failures in a row** (a setting), with a word about it. Two kinds stay on: a hook that
  guards a step, which asks when it fails, because switching it off would open what it guards; and one that the
  organisation locked.
- **A project's hooks** are in `.ide/hooks.json`. They do nothing until the person saw the file and said yes to
  exactly that content. When the file changes or goes, those agreed to still count, so that an agent cannot lift a
  refusal by changing the file.
- **Bring in** reads the hooks of Claude Code, Copilot, Codex and Bob, in the home and in the project, and shows them
  with those that cannot be brought and why. Nothing is written there. As their maker runs them itself, one that is
  taken is for the other agents. Its program gets the words of the agent it was made for (`like`).
- *Settings, Hooks* holds the rules: whether one's own and those of projects count, addresses, seconds, when one is
  switched off. An organisation can lock each. The hooks are on the page with the agents.

## Limits

A step that Codex, Bob or another agent takes without asking is not held; changed files can be undone. Words steered
into a running turn do not pass the hook for a sent message. What a hook after a command finds is shown, not told to
the agent. A new rule for steps taken without asking holds from the next session. The other command with a real
Copilot, and all of it with real agents, is untried.

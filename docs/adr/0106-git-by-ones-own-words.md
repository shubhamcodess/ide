# ADR-0106: Git by one's own words

- Status: accepted
- Date: 2026-12-27
- Builds on ADR-0028 (the Git agent: plan, confirm, step) and ADR-0105
  (questions to an agent in a session that only reads).

## Context

ADR-0028 has plans for four goals that a program had to name exactly. A person
wants to say what is to happen, or to pick it, see what will run, and have it stop
where it needs them. An agent reads commit titles, branch names and changes, any of
which may hold words meant to mislead it, so what it answers must never be run.

## Decision

**Goals are a short list**: fetch, sync, push, rebase, merge, switch, branch, delete
a branch here, commit, split, stash, unstash, cherry-pick, revert, undo and squash.
None throws work away: undo keeps it, there is no hard reset, and no branch of a
server is deleted. Several goals make one plan; each is checked against the
repository as the ones before it leave it (after a rebase the push replaces commits,
one fetch serves all).

**Words become goals in two ways.** Plain English ones ("rebase onto main and push")
are understood in the daemon, at once and without an agent. For others the agent of the
settings is asked once; it may answer with goals of the list, or a sentence when it
is not clear. It never gives a command. Names are looked up in the repository and
commits are resolved to their full id before the plan is shown, so what is shown is
what runs.

**Commits from what changed.** `split`, and a commit without a message, show the agent
the change (48 KB at most, of new files the beginning, of keys and passwords only the
name). It sorts whole files into commits; each file goes into one, those it left out are
named. Messages pass the commit rules. All of it is seen before the yes. Splitting
one file over several commits is not done here.

**Running.** The window runs one step at a time, so it can show the step, pause after
it, and stop at a question. A plan belongs to its repository and goes on when the
window's tab is closed. New reasons to stop: a push the server refused (it used to
count as done) and a stash that clashes. A step that failed can be tried again. A
rebase finished or aborted in the conflict editor is recognised. A yes to a protected
branch is not a yes to losing commits.

**The text of a pull request** (`ai.pull.draft`) is asked for in the same way, from the
commits, the change and the template of the repository. It fills the form; nothing is sent.

Settings, each lockable: `ai.git.agent` (an account, empty for the usual one, `rules`
for none), `ai.git.model`, `ai.git.push` and `ai.git.force` (whether a plan may push,
and whether it may replace commits on a server; checked when the plan is made).

## Consequences

- Something outside of the list cannot be done here; the agent says so.
- The names and the change go to the provider of the chosen account, as with commit
  messages, and the same organisation rules decide whether it may be asked there.

# ADR-0099: What was said can be taken back, and things go along as things

- Status: accepted
- Date: 2026-12-26
- Adds to ADR-0096 (sessions) and ADR-0098 (one window).

## Context

A session could only go forward. Words with a mistake, or an answer in the wrong
direction, meant a new session. Model and effort could be chosen only once a
session ran. A file that went along was a path in the words. A laptop fell asleep
while an agent worked.

## Decision

- **Going back is ours, not the agent's.** We keep the steps and what files were
  before each change. Going back to before some words takes the steps after them
  away and puts the words, files and pictures in the box again. When files changed
  since, the person is asked: put them back, leave them, or cancel. Changing one's
  words and *answer again* are the same thing with the words said at once.
- **The agent forgets as well, where it can.** An agent that marks its turns
  (`session.cursors`, `cursor_update`) and can fork (`session/fork`) goes on from
  that mark. Any other gets a new session and is told what was said until there.
  A branch is the same without taking anything away.
- **Choices before the start.** `ai.options` tells what an account offers: at once
  from the last time, and from the program itself only when the person is about to
  begin. What is chosen is remembered for each account in this window and given
  with the start.
- **Things go along as things.** A piece has a place (`file`, `folder`, `lines`,
  `method`, `answer`; path; lines). It is a chip with the icon of its kind in the
  box and in the conversation, and opens on a click. The agent gets text and place.
  Files come from the tree, from an editor tab, from outside, from `@`, from the
  menu of the editor. Nothing goes along by itself: what is open is offered.
- **Awake while an agent works.** `ai.sessions.awake` (on at first) holds the
  computer awake with the system's own program (`caffeinate`, `systemd-inhibit`)
  only while a turn runs. The screen may go dark. A closed lid still sleeps.

## Consequences

- Going back changes files only on the person's word. A change by hand in the same
  file since is part of what is asked about.
- An agent that is told the past in words knows it less exactly than one that forks.
- Commands an agent ran are not undone; only files are.
- Windows has no way to stay awake yet.
- `nix` gets its feature `fs`: children do not inherit our open files, which had
  kept locks and pipes alive after a stop.

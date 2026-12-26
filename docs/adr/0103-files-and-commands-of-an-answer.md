# ADR-0103: Files and commands of an answer, and terminals an agent may read

- Status: accepted
- Date: 2026-12-27
- Builds on ADR-0096 (the conversation), ADR-0099 (things go along as things) and
  ADR-0101 (the tools of the IDE for agents).

## Context

An agent makes a picture or a report and names its path; the path led nowhere when
the file was not in an open project. It proposes a command; one copied it, ran it
in a terminal and copied the output back.

## Decision

**Files**

- A path in an answer opens the file wherever it is on this computer: text and
  pictures in a tab, documents in the app the system has for them, a folder in the
  file manager. Pictures have a tab of their own.
- Below a turn stand the files it left to look at (pictures, pages, documents,
  tables): those that it named or wrote and that are new since its start, and
  pictures that it speaks of. Pictures are shown at once. Nothing is executed; a
  page opens in the browser only on a click.
- The daemon says of whole paths only what stands there (`file.here`: size and time).
  Programs of the same person can read those files anyway; the window asks only for
  what an answer names.

**Commands**

- A block that is a command has *Run*: a shell language, or no language and a first
  word that is a known program. Of a transcript only the typed lines are taken.
  Nothing runs without the person's click.
- It runs in a terminal of the app, in the folder of the session: in the one the
  session used last when it is free, in a new one, or in one the person picks. It is
  typed there, so it is their shell, their history, and they can stop it.
- The daemon types it (`terminal.run`): control characters are taken out, so that a
  text cannot press keys; several lines go as one paste where the shell takes one;
  it refuses while something else runs there.
- When the shell waits again, the output can be given to the agent with one click,
  or by itself (`ui.agents.output`, off at first). It goes as a message of the person
  that they can see. *Run* as a whole is `ui.agents.run`.

**Terminals an agent may read**

- A session reads only terminals that were lent to it: by running a command of its
  answer there, or from the menu of a terminal's tab, where it is taken back too.
  This is kept while the daemon runs and is gone with the session.
- Three tools in the group `terminal` of ADR-0101: list them, read the newest output
  as plain text, type a command. Typing asks each time; no setting answers that,
  as a command can be anything and runs with all the person's rights.

## Consequences

- What a terminal shows goes to the maker of the agent's model once it is read:
  that is why it is lent and never found.
- Whether a command failed is not known, only what it printed.
- On Windows the daemon does not know whether a shell waits: a command is typed
  without that check, and its end is not noticed by itself.
- Terminals outside the app cannot be read.

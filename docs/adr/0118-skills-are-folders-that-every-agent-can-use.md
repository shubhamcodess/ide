# ADR-0118: Skills are folders that every agent can use

- Status: accepted
- Date: 2026-12-28
- Builds on: ADR-0101 (the tools of the IDE for agents), ADR-0115 (several agents on one task)

## Context

How a team does a kind of work is told to agents again and again. Most agents
know skills: a folder with a `SKILL.md`, a name, a line on when it is of use,
the words, and files beside it. But each looks in its own folders, so a skill
written for one is not there for the next.

## Decision

1. We take the open format as it is and add nothing to the file. The name and
   the description are checked; what is wrong is said on the page.
2. **Places:** `.claude/skills`, `.agents/skills` and `.github/skills` of the
   projects of a session, then one's own in the settings folder of the app.
   The same name twice: the project's counts, the page says so. Folders of
   other tools in the home folder are shown on the page and can be copied.
   Nothing is written into them.
3. **Told, not sent.** An agent gets a list of names and purposes with the
   first message, and anew when the list changed. It reads one with our tool
   `skill_read`; `skills` lists all. What Claude Code, Codex and Copilot find
   by themselves in the project they were started in is left out of the list.
4. **Picked by the person** with *Skills* in the message box or `/name`: its
   words go along with that message, to any agent. A command of the agent with
   the same name goes first.
5. **A yes for exactly this.** A skill with files that can be run counts only
   when the person agreed to the sum over all its files; one more byte, and it
   asks again. One from a folder, an archive or a Git address is only looked
   at until it is taken. Whether a program then runs is still asked as for
   every command.
6. An agent can write a skill (`skill_write`) with its scripts and other files
   only through a question that shows all of it. The person does the same by
   hand on the page: a new file, or a copy of one of this computer. A skill is
   built beside its place and put there whole; names that lead out of its
   folder are refused. What the person wrote or was shown needs no second yes.
   It can add one from an address (`skill_add`): the app fetches it, the
   question says what it is for and where it goes, and has all its files to
   read, programs first; only the yes adds it, for exactly these bytes. (All
   programs in the words of the question was tried first: a real skill is too
   long for that.) It cannot be agreed to where its files are not shown. An
   address the person did not type in that session is asked about before it is
   fetched, since an address can carry words away.
   A skill from an address goes to the person's own; into the project only when
   they name it. Copilot, asked in words to install one, copied it into the
   project by a terminal command: so a message with an address and the word
   skill carries a line that tells the agent of `skill_add`. It is a hint, no
   lock: an agent with a terminal can still copy files, after its own question.
7. The plan of a swarm can name skills for a part.
8. `git.clone` is new in the Git module, with the person's access to that
   server; addresses that run programs (`ext::`) are refused.

## Consequences

- Forty skills cost a line each, not their text.
- Links are not followed inside a skill, and a project's folder that leads out
  of the project is passed over.
- Switching a project's skill off here does not keep an agent from reading it
  if it looks in that folder by itself.
- Always on, for a project or a session, hooks and tools of a skill, and
  skills of an organisation come with parts 2 and 3 of U7g.

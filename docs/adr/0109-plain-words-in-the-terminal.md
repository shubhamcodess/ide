# ADR-0109: Plain words in the terminal

- Status: accepted
- Date: 2026-12-27
- Builds on ADR-0103 (terminals), ADR-0106 (one question to an agent, without a session)

## Context

A person wants to say in the terminal what is to happen and get the command, on
the line they type on. A terminal is a stream of bytes to a shell that keeps its
line to itself. Other tools add a script to the shell's own files, or replace the
line by an editor of their own; the first changes what is the person's, the second
loses their history, completion and key bindings.

## Decision

**The line is read off the screen.** Where the cursor rests before the first key is
where the line begins. On Enter the app reads from there, whatever way the text came
(typed, history, completion). A grey suggestion and a prompt at the right are left
out. Where the line is not certain, Enter goes to the shell as always. No file or
setting of a shell is changed, and nothing is loaded into it.

**Enter is held back only for plain words.** Words after `/t` (the word can be
changed) always count. In agent mode, switched on for one terminal, a line counts
when it reads like a sentence and does not begin with a command this shell knows.
The shell is asked once for its commands, aliases and functions, in a terminal
nobody sees; it reads the person's settings as each new terminal does. In doubt it is
a command.

**Only the shell's own line is ever read.** While another program runs (an editor,
`ssh`, `sudo`), all keys go to it. Text that is not shown, such as a password, is
never taken for a question.

**One question, no session.** The chosen agent gets the words, the folder with the
names in it, the shell and the system. It only reads, and answers with one command and
one sentence. An answer of several lines or with control characters is refused.

**It never runs a command.** The command replaces the words on the line; Enter is
the person's. What deletes, replaces, publishes or runs with more rights is marked
before that, by the app and not by the agent. Escape gives the words back.

**Output is sent only on a press.** *What went wrong?* sends the last lines. It can be
switched off and locked by an organisation, and then the daemon refuses it. So can the
account, the model, the word and the mode.

## Consequences

- Works with zsh and bash as they are; fish and PowerShell should, but were not tried.
- On Windows the system does not say whether a program runs in the terminal.
- An answer takes as long as the agent's program and model take; a small model can be
  chosen for this alone.
- The marks for dangerous commands are a list of patterns: a help, not a guard.

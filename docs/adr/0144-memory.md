# 0144 — Memory for all agents

Date: 2027-01-01. Status: accepted.

## Context

What a person tells Claude Code, Copilot does not know, and the next session of Claude Code
may not either. Each maker keeps notes of its own, in its own place. U7o of the North Star
asks for one memory for all agents, on this computer. The product owner added on 2027-01-01
that it has to know by itself where a thing holds: in one project, in one organisation or
everywhere, and that it may ask when it is in doubt.

Two things go wrong in other tools: one store for all projects, so that a rule of one is
followed in another; and notes that are believed without a look at the code.

## Decision

- **Module `mod-memory`** (`memory.*`). No network and no process in its permissions; it asks
  the index for names and `mod-access` for organisations. `mod-ai` tells agents and lends
  them the tools. Without the module agents work as before.
- **Notes are files**, one Markdown file each in `memory/notes` of the IDE's data (contract
  1.12: `data_dir("memory")`), for their owner only. A person may change them by hand. The
  index is in memory and made at the first use; what is kept beside them (questions, signs,
  last use) can be thrown away. Changed words are kept once, to go back to.
- **Where a note holds** is decided by rules, not by a model; the first that fits counts:
  1. the person named the place ("everywhere", "only here", the name of the organisation);
     an agent may read that narrower, never wider;
  2. it names something of this code (a class the index knows, a file, a ticket, the
     project), or it is a decision or steps of a project: this project;
  3. the person said it, it is about them and not about code: everywhere;
  4. unclear: this project at once, and the person is asked.
  What only an agent believes never leaves its project. The agent's wish is a hint.
- **The question** is one line above the message box with a button for each place. Nobody
  waits for it. At most three a day, each note once; the rest wait on the page. Swarms and
  the app's own questions never ask.
- **Said and found.** An agent hands over the person's words with a note; they count only if
  the person typed them in this session and they carry what the note says. All else is *not
  sure yet*: told to nobody until it comes up in a second session, or the person keeps it.
  Where the session read pages, tools of others or connected systems, only the person can
  keep it. A note marked wrong is not learned again. An agent cannot change or forget what
  the person said without their words.
- **Borders.** A project is its Git address, so worktrees and clones share notes. Notes of an
  organisation go to its projects only; a session in folders of two gets those of the first.
  An account with a sign-in of its own that is kept for no place is asked about once for each
  organisation. An organisation can switch memory off, keep its notes from being for
  everywhere, and forbid learning or taking out (`memory.*`, lockable).
- **What an agent gets:** a card with its first message (400 tokens with its guide), up to
  three notes that share words with a message (300 tokens), each once; again after a summary.
  Notes are told as facts to be checked; instructions and what the person says now win. A
  nearer note speaks for a wider one about the same thing. The rest by `memory_find`.
- **Checked against the code** (added 2027-01-02, D-456). A note of a project that names a
  class, a method or a file keeps with it where that stood (`rests_on`). Before an agent gets
  it, the names are looked up in the index (`search.named`: as they are, never indexing, so
  that no message waits). Only what was there once can be gone; a class of a library is never
  missed. When all that a note is about is gone it is *set aside*: told to nobody, shown with
  the reason, never deleted. When a part is gone the agent is told which. So that a good note
  is not lost:
  - it counts for each folder by itself: another branch or worktree may have the class;
  - the file is read once more before something is called gone, as the index may be behind and
    folders can be left out of searches;
  - where the project is not indexed yet, or only a folder of it is open, nothing is gone;
  - a class whose file Git knows under another name is told with its new name, committed or
    not; the page offers to take it over;
  - what a note turns down (`not LegacyClient`) may go;
  - it is looked up each time, so it comes back with its class; the person can say that it
    holds anyway.
  Not seen: a class renamed inside a file of another name, and whether what a note says of a
  class is still true.
- **For some files only** (added 2027-01-02, D-457). A note may have `files` (`*Test.java`,
  `**/controller/**`), set on the page, by an agent, or by a rule that is brought along
  (`paths`, `applyTo`, `globs`). It is told when the session works with such a file: one the
  agent read or wrote, one sent with a message, one the message names by its path or its
  class. It goes with the next message, and into the turn under way where the agent takes
  words into one (looked at every 0.4 s while there is such a note). The card says for which
  files there are notes, so that an agent can ask (`memory_find` with `files`). It makes a note
  narrower only: how wide it counts is decided as for every other.
- **For the team** (added 2027-01-02, D-460). By hand only: *Put it into the project, for the
  team…* on a note shows the file as it would be, with the line to change and the heading it
  goes below; the person puts it in, and it is a change of the working copy, neither staged nor
  committed. The file is the one of the project that all agents are told: `AGENTS.md`, or the one
  it has in its place, as a new `AGENTS.md` beside a lone `CLAUDE.md` would be told instead of it.
  Everything else in it stays letter by letter, and it is not written when it changed since it
  was shown. Not for notes about the person, for models on this computer, not kept yet, or of
  another project or organisation. While the line stands in the file of the folder a session works
  in, the note is not told a second time; on a branch without it, or once it is taken back, it is.
- **Tools** `memory_note`, `memory_find`, `memory_change`, `memory_forget`. The activity log
  says that one was used, never with words of a note: a log cannot forget.
- **Learning.** A correction the person types twice, alike, is a note. A session with a
  correction or an undone change is looked at once when it rests: the smallest model of the
  same account gets those places only, at most three times a day, not when a plan is used to
  80 %. What it proposes counts only with words the person typed, and is *not sure yet*. Once
  a week the same thing said twice is joined and what nobody used for 90 days sleeps.
- **Bringing and taking out.** Files of Claude Code, Codex, Copilot, Cursor and VS Code, the
  answer of another assistant to a prompt, any text, or our own file; all shown with ticks
  first. Out as a ZIP of the files or a text. With a password it is AES-256-GCM with a key by
  PBKDF2-HMAC-SHA256 (600,000 rounds), with `ring`, which was there.
- **Their own memories.** Sessions of Claude Code we start get
  `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1`, unless `memory.others` is on. Codex keeps none unless
  one switches it on. Copilot has a saved setting only, which is not ours to change; the page
  says so.
- **Words, not meaning.** No model for embeddings. If the use shows that words miss too much,
  that is a decision of its own.

Against U7o as it was: one question may be asked (it said none); a note that clashes with
`AGENTS.md` is not held back, as no rule can tell, the agent is told which counts.

## Consequences

- Measured here with 5,000 notes (release): 0.1 s to read all at the first use, 1 ms to find
  those for a message, 1.5 ms at most, about 4 MB, tidying 0.5 s. With names of the code in all
  of them: 1.8 ms, 3.5 ms at most, 4.7 MB, 0.8 s.
- Notes that are sent go to the maker of the agent, like the message. One can be kept for
  models on this computer; an account has to be marked as one (`ai.agents.<id>.local`).
- A program with the rights of the person can read and write the files, as all of theirs.
- Forgetting deletes the note and its older words, not what was said in a session.
- Corrections are known by how they begin ("No, …", "I said …", "don't …, use …"), in English
  and a few words of Hindi; others are left to the agent and the look afterwards.
- Past sessions and going on with another agent came on 2027-01-02 (ADR-0145). Left for part 4:
  whether memory helps, counted. Left open: signs from Git, tests and the editor.

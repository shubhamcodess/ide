# ADR-0113: The app looks by itself what is new on the server

- Status: accepted
- Date: 2026-12-27
- Builds on ADR-0043 (trusted folders) and ADR-0058 (review copies)

## Context

A push is refused when others pushed before. Git knows that only after a fetch,
and the app fetched only when asked, so one learned of it at the worst moment. A
fetch by itself is traffic, can ask for a password, can wait long, and can start
programs that a repository names in its own settings.

## Decision

**When.** Only while the window is in front: the project of the open file, and,
while *Changes* is open, the projects of the workspace, one after the other and
at most 25 clean ones. Every 10 minutes at most (`git.sync.minutes`, 0 is never);
a server that did not answer is left alone three times as long. An organisation
can set and lock it. *Changes* says when the servers were asked, and one click
asks them all.

**How.** `git.fetch` with `quiet`: it changes nothing but what is known of the
server. It prunes nothing, writes no history entry, runs no hooks and no clean-up,
never asks for a password or a passphrase, gives up on a silent server, and does
not hold the lock of the repository, so a commit never waits for it. A failure is
no notice, only a line in *Changes*.

**Trust.** In a folder that is not trusted, a repository whose own settings name
a program (an SSH command, a credential helper, an `ext::` address and the like)
is not asked by itself. What the person asks for is not touched by this.

**What follows from it.** One next step is offered at the project and in the top
bar: *Pull*, *Push*, *Sync* (pull, then push), *Publish*, or *Replace…*. Nothing is
pulled by itself. A sync puts one's own commits on top, or merges
(`git.sync.way`). A refused push asks the server again and offers the sync.
*Replace…* shows only when the newest commit of the server was made here, on this
branch, and changed since; it names the commits that go, and still fails when the
server moved in between.

## Consequences

- One knows before the push, and gets there in one click.
- Several people on one repository cost a small request every ten minutes each.
- A pull by itself was turned down: files would change under the person's hands.

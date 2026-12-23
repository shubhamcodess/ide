# ADR-0059: A review is written here and sent as a whole

- Status: Accepted
- Date: 2026-12-23
- Decision: D-193, D-194
- Details: ADR-0058 (review copy), ADR-0057 (keys in practice)

## Context

Comments on a pull request have to survive a restart and work without a
network, must never reach the author half finished, and must not be sent twice
when a connection breaks. The lines they are about move when the author goes on.

## Decision

- **Drafts are events.** `mod-pulls` records `pulls.draft.kept` and
  `pulls.draft.dropped` and reads them from its projected table
  `pulls_drafts`, by server, repository and number. The cache is not used: it
  may be thrown away at any time. They stay when the review copy is removed.
- **One review, sent at once.** A review is begun on the server unpublished,
  with its comments; replies are added; then it is submitted with the verdict.
  When a step is refused, what was begun is taken back and the draft stays.
- **Never twice.** The id of the review that was begun is kept with the draft.
  After a broken connection the next attempt first asks what became of it:
  submitted means done, unpublished means it is replaced.
- **What the person agreed to is what is sent.** The plan (text, lines,
  replies, repository, verdict) is shown word for word and carries a stamp;
  sending with another stamp is refused.
- **An unfinished review begun on the web is the person's.** It is never
  submitted or deleted from here; the app says so and links to it.
- **A comment is for lines of one commit.** When another commit is shown the
  lines are found through the difference of the two texts. If they were
  changed, the comment is not moved by guess: it shows the old lines and the
  person places it.
- **Comments where GitHub takes none** (lines the pull request did not touch)
  go into the review's text with a link to those lines, and that is said before
  sending.

## Alternatives

- Keeping drafts on GitHub as an unpublished review: needs a network for each
  sentence, and mixes with one begun on the web.
- One request per comment: the author gets a mail for each, and a failure
  halfway leaves half a review.

## Consequences

- Resolving and reopening a thread are not part of the review; they act at once,
  as on GitHub.
- The text of drafts stays in the ledger, on this machine.

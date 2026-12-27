# ADR-0110: The model, the instructions and the record of questions in the terminal

- Status: accepted
- Date: 2026-12-27
- Builds on ADR-0109 (plain words in the terminal), ADR-0099 (what an account offers), ADR-0097 (agent activity)

## Context

A question from the terminal is small, and the person waits for it. The usual
model of an account is often its largest: slower and dearer than needed. Names of
models change every few weeks, so a list of small ones in the app would be wrong
soon. The person also wants to decide what an agent is told there, and to see
later what was asked.

## Decision

**The quickest model is read from what the account offers.** Each maker describes
its models, and some give a price class. The app weighs these words (*fastest*,
*lightweight*, *low cost* against *powerful*, *complex*, *high cost*) and takes the
best one, the first of equals. No model is named in the app. Where a maker says
nothing of the kind, the account's usual model is used and settings say so. If a
model we chose is refused soon, the question is asked once more with the usual one;
a model that the person chose is never replaced.

**Each account has its own model and instructions**: `ai.terminal.by.<account>.model`
and `.words`. Both can be locked by an organisation. The model can be the quickest,
the account's usual one, or any that it offers.

**The form of the answer stays ours.** It is always said first and is shown in
settings, but it cannot be changed there: without it no answer could be put on the
line. The person's instructions follow it.

**Questions are in Agent activity**, with the account, the model, the command, how
long it took, and whether the command was run, changed or left. They are kept beside
the sessions, for as long as sessions are, readable by the person only, and only in
memory where sessions are not kept. The text of the terminal's output is never kept.
The ledger, which is for ever, gets account, model, time and outcome, and none of
the words.

## Consequences

- A new small model is used as soon as the account offers it.
- The words are English, as the makers write them; a maker that writes otherwise
  counts as one that says nothing.
- The first question of an account that was never used starts its program once more
  to learn what it offers.
- `ai.terminal.model` (one model for all accounts) is gone; it was a day old.

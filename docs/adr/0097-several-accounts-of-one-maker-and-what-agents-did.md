# ADR-0097: Several accounts of one maker, and what agents did

- Status: accepted
- Date: 2026-12-26
- Adds to ADR-0093 (accounts) and ADR-0096 (sessions).

## Context

The product owner has Claude Code from a company, set up by a settings file
that sends it to the company's server, and a subscription of their own. Signing
in from Settings went to the profile of the company, where the company's token
wins; the page showed nothing of it. The form offered "a sign-in of its own" for
the only account there was, which replaced it instead of adding one. After a
program had been downloaded the page did not offer the next step. And nothing
showed what agents did, but each conversation by itself.

## Decision

- **The account of the terminal is left alone.** One's own subscription is a
  second account (`ai.agents.<maker>_personal`) with a folder of its own, where
  the maker's program keeps that sign-in. The form of a built-in account no
  longer has the choice.
- **We ask which one**: from the row of an account that a company's file directs
  (*Use my own…*) and from a session whose server cannot be reached (*Use
  another account…*); the question asked there goes along to the new session.
- **Accounts are a state of the window, not of a page.** They are read again when
  `ai.*` settings change or a program was got. Signing in reads them first, so
  that it never uses a folder of before, and goes on when the page is closed.
- **Saving says so**, and names the next step when there is one.
- **An agent process keeps what it was started with.** If its account differs by
  now it starts anew before the next turn, unless a turn is running.
- **Tables of settings are joined over the layers when read**, as the whole view
  always did. Before, one account of the person hid all of the organisation.
- **One job of a name at a time, until its output is read**; and a program counts
  as ended only when its last lines are read (at most 500 ms).
- **Errors of the window are told.** A part that fails while it is drawn stops
  following what happens, and looks as if nothing was wrong.
- **Agent activity** is a tool of its own at the bottom: each file, command and
  question of the sessions here, newest first, by kind, words or session, with
  the change or the output beside it. It reads the steps the sessions keep; there
  is no second log. The 20 latest sessions are read at once, older on request.

## Consequences

- An entry of a table that the organisation set can be changed by a person but
  not taken out by leaving it away; accounts have `off` for that.
- Copilot does not say who is signed in; a session that ended well counts.
- Claude Code is the person's own program with their own sign-in. The maker's
  written consent is still needed before a release (ADR-0093).

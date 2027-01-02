# 0148 — What the page of the window may do

Date: 2027-01-02. Status: accepted. Replaces the injected endpoint of D-107.

## Context

The window shows a page of ours that talks to the daemon, which can do anything the person can.
The page also shows text of others: code, logs, answers of agents. We know of no way to run a
script through them. Should one be found, it must not be able to take anything out.

## Decision

- **It loads only what came with the app.** The content policy starts at nothing and names what
  is used. No frames, no forms, no scripts from text.
- **It talks to the daemon and nobody else**: the policy names the daemon's port, put in by the
  window program when the page loads. So the daemon takes its last port again when it starts
  (`run/port`), and any other when that is taken; the page then says that it must be loaded anew.
- **It goes nowhere.** The window program refuses every address but the app's own, and new
  windows. Web pages open in the person's browser.
- **Only the rights it uses** (`capabilities/default.json`), not the usual set.
- **The token is asked for, not put in the page**, and given once to each page that loads, and
  again when a new daemon has a new one.
- **The API starts no programs for a client** (`process.start` is gone; modules start theirs)
  and does not change its own rules (`api.*`): those are in the settings file.

## Consequences

- A script in the page could still use the connection that is open, and so the daemon. This
  narrows where it can send things; it does not make the page harmless.
- `withGlobalTauri` stays on. Switching it off hides a name, not a right: the calls below it are
  always there.
- One token still gives every right, and programs of the person, agents too, can read it. That
  is a step of its own.
- Something new in the page that loads from elsewhere needs a change here first.

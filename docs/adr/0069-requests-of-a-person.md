# ADR-0069: HTTP requests have a module of their own

Status: accepted (2026-12-24). Takes the place of the request window of
ADR-0065; its rule that a request goes to this computer alone is given up for
what a person sends.

## Context

The request window could ask one running application, forgot everything when
it closed, and showed an answer one could not scroll. The product owner wants
it to be reason enough not to switch to another HTTP client: write every part
of a request, find those sent before, save and group some, read and copy the
answer. And it must stay small.

## Decision

- **A module, `mod-requests`**, apart from running services: a request goes to
  a running application (its port is looked up each time, so a saved request
  works after the port changed) or to any address. `run.request` stays for
  what the editor asks of an application by itself, on this computer only.
- **Saved requests, groups and environments are ledger events** and belong to
  a place, the folder of the organisation or project.
- **What was sent before is no event.** It is a file in the cache with the
  last 200 requests, readable by the person alone, and it can be cleared.
  Answers stay in memory: the last 20 of a session.
- **Secrets are taken out before anything is written**: the value of an
  authorization, of headers, parameters and form fields whose name says so,
  and of variables marked as secret. `(kept)` stands in their place. Those of
  saved requests and environments are in the keychain; those of sent ones are
  in memory until the program ends. The page never gets one back. A body
  is kept as it was written; a password in it belongs into a variable.
- **No library for it.** The boxes for body and answer are the editor that is
  loaded anyway, with a few patterns for colours. JSON is laid out by moving
  its text, never by reading its numbers, so a long id stays what it is.
- **curl both ways**: a pasted command becomes a request, and every request is
  copied as one, without the secrets that are kept.

## Consequences

- Nothing runs and nothing is read until the window is opened.
- Not in it: scripts and checks after an answer, OAuth sign-in, cookies kept
  between requests, client certificates, WebSocket and gRPC, taking over
  collections of other tools, sharing groups through the repository.

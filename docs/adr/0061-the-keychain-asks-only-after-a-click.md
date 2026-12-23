# ADR-0061: The keychain asks only after a click

Status: accepted (2026-12-23). Adds to ADR-0044.

## Context

macOS gives a keychain entry only to the program that made it, and tells
programs apart by their signature. A build that is not signed with a
certificate is a new program each time, so the system asks for the password of
the login keychain at the first read, for each key, in the middle of work that
nobody clicked for. On a computer whose password was changed by its company the
login keychain may still have the old one, and no password that the person
knows is taken. Meanwhile the lists waited until they timed out.

## Decision

- `SecretStore::peek` reads without a dialog and answers *here*, *absent* or
  *locked*. On macOS dialogs are switched off for the time of the read. All
  work with accounts (lists, fetches, pull requests) uses it.
- A locked key says so on the Accounts page. *Unlock* and *Check it now* read
  it with the dialog. What was read stays in memory until the program ends.
- An entry is replaced by removing it and making a new one, because one made
  by another build cannot be changed. Where macOS lets this program not remove
  its own old entry, the system's `security` tool does it. The secret is never
  passed to that tool.
- A sign-in of the GitHub CLI is not copied: the store name `gh/<server>/<login>`
  is answered by `gh auth token`, kept ten minutes in memory, and asked for
  anew when a server refuses it. `gh` reads its own entry without a dialog.

## Consequences

- Accounts of the GitHub CLI never meet the keychain dialog, and a sign-in
  renewed there works here at once.
- Access tokens and GitHub Apps are locked after each unsigned build until one
  click. Builds signed with the same certificate do not have this.
- Copies of GitHub CLI tokens made before stay in the keychain until the
  account is renewed or removed here.
- Passwords of Kafka clusters, registries and run profiles still ask when they
  are used, which is after a click.

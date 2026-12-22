# ADR-0057: Keys in practice

- Status: Accepted
- Date: 2026-12-23
- Decision: D-184 to D-188
- Details: ADR-0044 (access per repository)

## Context

ADR-0044 decided that keys belong to an organisation and that each repository
points to one. Building it raised five questions: where the choice is made,
how a refusal becomes a repair, what a terminal may use, how a key is taken
from `gh`, and how it is tested without a real account.

## Decision

- **One module decides.** `mod-access` owns organisations, keys and their use.
  Git, the catalog and the terminal ask it (`access.for`) and work as before
  when it is absent. `host-github` alone talks to GitHub.
- **Order of choice:** repository, service group, owner, server, the key it was
  cloned with, then a look with each key of the server (`GET /repos/x`). What
  is found is kept and said once. A key goes only to its own server, over
  HTTPS; the header that carries it is scoped to that address.
- **A refusal is read once, in one place** (`access.explain`): the reason, a
  sentence, and repairs that the screen turns into buttons. After the repair
  the same operation goes on. Addresses for single sign-on are taken from the
  answer only when they are of the same server.
- **Terminals get no key unless the person says so** (`terminal.lend_keys`, off
  at first). Then a new terminal gets a Git credential helper for one server;
  the helper is the daemon's own program and reads the keychain when Git asks.
  No key is ever in the environment.
- **`gh` signs in, the app keeps its own copy** in the keychain. When the copy
  is refused and `gh` has another by now, it is renewed without a question.
- **SSH keys are a path.** The private half is never opened by the app; only
  the public half is sent, when the person asks to add it to their account.
- The daemon's flag `--memory-secrets` keeps secrets in memory, so that tests
  never touch the keychain of a person.

## Alternatives

- Asking GitHub before every push whether it is allowed: one more request and
  a wait each time. The rights are kept for ten minutes and asked again after
  a refusal.
- Lending keys to terminals by default: any program started there could use
  them without the person knowing.
- Git's `useHttpPath` with a helper that asks for each repository: right for a
  terminal that moves between owners; left for later, since most servers need
  one key.

## Consequences

- A terminal keeps the key of the repository that it was opened in.
- The folder of a terminal's shell is read from the system (`/proc`, `lsof`);
  Windows does not tell it, so links there start at the folder it was opened in.
- To verify with real accounts: sign-in through `gh`, single sign-on, a GitHub
  App, fine-grained tokens, an Enterprise Server.

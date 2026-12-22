# ADR-0044: Git hosts, access per repository and review worktrees

- Status: Accepted (U4d, 2026-12-23); the parts for access are detailed in ADR-0057
- Date: 2026-12-22
- Decision: D-143 to D-145, D-147

## Context

The product owner wants all Git work and pull request review inside the IDE
(northstar §9.5–§9.7). Today a token serves the catalog and HTTPS Git, an
identity can name a credential, and nothing talks to the pull request API. An
SSH key gives Git access only; a token may lack rights; GitHub limits
requests; a pull request can hold hostile code.

## Decision

- Git access, API access and identity are three separate parts of one binding
  per repository, resolved with the precedence of ADR-0022. SSH private keys
  are never read; tokens and a GitHub App's key stay in the OS keychain and
  never leave the daemon.
- Keys belong to an organisation, a new level above workspaces that may span
  several Git servers. A repository stores a reference to a key, never the key.
  Keys that exist (catalog sources, identity credentials) move into a default
  organisation, so nobody signs in again.
- A key is matched on clone or import by server, kind and owner, then by a
  read-only check, and is only ever offered to its own server. Without a match
  the person is asked when an operation first needs one.
- A GitHub App's tokens are made in the daemon and renewed before they expire.
  They act as the App; reviews prefer the person's own sign-in.
- Pull requests go through a host interface in its own module, with GitHub
  (.com and Enterprise Server) first. It reuses the catalog's conditional
  requests and rate accounting; background work leaves 20% for the person.
- Sign-in runs `gh auth login --web` in the app's terminal and then takes the
  token as ADR-0042 does. No OAuth application of ours is needed.
- A pull request is reviewed in its own worktree of the shared store, fetched
  from `refs/pull/N/head`, marked as a review, untrusted at first (ADR-0043).
  Settings are copied by choice; files with secrets are named and never
  ticked beforehand for a fork.
- Review comments are drafts in the ledger until sent, in one request. Nothing
  is posted without the person pressing the button for it.

## Alternatives

- Calling `gh` for everything: another program required, slower, no control
  over limits. It stays the easiest way to sign in.
- Checking the pull request out in the person's worktree: disturbs their work.
- A read-only view from the API: cannot be run, tested or navigated.

## Consequences

- Looking at and running a pull request works with an SSH key alone.
- Draft comments must be placed again when the author pushes.
- To verify when built: which rights fine-grained tokens need for checks and
  for resolving threads, on GitHub.com and on Enterprise Server.

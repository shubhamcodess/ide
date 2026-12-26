# ADR-0093: Agents are the vendors' own programs, an account is a folder of its own

- Status: accepted
- Date: 2026-12-26
- Builds on ADR-0027 (providers, ACP)

## Context

People use Claude Code, Codex and GitHub Copilot with subscriptions of their
own, often one from the company and one of theirs. We write no agent of our own
and may not touch their sign-in: Anthropic's terms, for one, do not let another
program offer its sign-in, pass on requests with a plan's credentials or collect
tokens. A person may sign in to the unmodified program themself.

## Decision

- An agent is an entry of `ai.agents`: `kind` (`claude`, `codex`, `copilot`, or
  none for any other program that speaks ACP), `name`, and where wanted
  `command`, `env`, `options`, `only_in`. Three entries are there from the start,
  one for each kind, and use the sign-in this computer already has.
- **An account is an entry with `own_sign_in`.** It gets a folder of its own
  under the data directory (`agents/accounts/<id>`, for its owner only), given to
  the program as `CLAUDE_CONFIG_DIR`, `CODEX_HOME` or `COPILOT_HOME`. Work and
  private stand side by side, each in a process of its own.
- **Signing in** is the vendor's own command in our terminal, set to that folder.
  We never see, store or pass on a password or token.
- **`only_in`** names organisations or folders. Elsewhere the account is refused
  by the daemon, not only hidden. `ai.providers.allowed` holds ids and kinds.
- **Getting one.** What is installed is used: the search path, then the usual
  places of installers. The rest is offered with file, source, size and licence
  and downloaded after a yes, checked against a SHA-256 compiled in. Codex's
  adapter comes through the person's own `npm`, at a fixed version, without
  scripts. Nothing is bundled.
- Names of vendors stand as text. No logos.

## Consequences

- An organisation can allow kinds, lock settings and bind accounts to its folders.
- Whether two Copilot accounts can be used at once must be tried: its tokens are
  in one place of the system's keychain.
- Before a release: written word from Anthropic that people may use their own
  plan here, and Codex's list of known clients.

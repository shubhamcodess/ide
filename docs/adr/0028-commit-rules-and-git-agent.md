# ADR-0028: Commit rules, drafted commit messages and the git agent

- Status: Accepted
- Date: 2026-12-16
- Principles: the agent drafts, the user approves; destructive steps need a yes; one ledger

## Context
§15.5 asks for declarative commit templates per org and repository, checked
before a commit, with the agent drafting and the user approving. §15.6 asks
for a git agent that shows a plan first and runs it step by step, every
step recorded. The exit criterion is an agent-proposed rebase that runs
step by step with ledger entries.

## Decision
- **Rules in the git module.** `git.commit_rules` (user or org policy,
  lockable) and the repository's `.ide/commit.toml` are merged field by
  field; a locked org setting makes the repository file ignored, with a
  note. Rules: title and body templates, allowed commit types, ticket
  pattern and whether a ticket is required, maximum title length,
  forbidden trailers, `Signed-off-by`, an agent co-author trailer, and
  whether to enforce or only warn. Tokens: summary, branch parts, ticket, ticket title,
  diff summary and bullets, author, date. `git.commit` checks the message
  first and refuses with every broken rule listed;
  `git.commit_rules`, `git.commit_validate` and `git.commit_template`
  expose the rules, the check and the filled template. No rules, no checks.
- **Drafts.** `ai.commit.draft` fills the template from a summary in this
  order: one the user gave; otherwise one an agent writes from the staged
  diff (24 KB at most, in a read-only chat that may not write or run
  anything); otherwise the rules' own diff summary, with a note saying why.
  It returns the message and the check; it never commits.
- **Plans are recipes, not free text.** `ai.git.plan` takes a goal
  (`rebase` onto a branch, `sync` with mode, `push`, `merge`) and builds
  steps from the repository's state: fetch first when the target is a
  remote branch, force-with-lease when a push has diverged, and so on. Each
  step names its git command, parameters and whether it is destructive.
  Turning a sentence into a goal is the chat agent's job, later.
- **Plan, confirm, run.** A plan records `ai.plan.proposed`. `ai.git.confirm`
  is the user's yes (recorded as the module, not the agent) and is refused,
  and the plan cancelled, if HEAD moved since the plan was made. Steps then
  run one at a time (`ai.git.step`) or to the end (`ai.git.run`), each
  through `invoke_as` (ADR-0026), so the git module's own events carry
  `actor: agent:git` and the plan id as `corr`, beside `ai.plan.step`.
- **Stops.** A conflict, a git confirmation (`confirm_required`) or a
  blocked identity stops the plan with the reason. `ai.git.continue`
  resumes (git `continue` after conflicts are resolved, a `confirm: true`
  for a destructive step, a retry after a block). `ai.git.cancel` skips the
  remaining steps; if an operation was left half done it aborts it, which
  first answers what would be lost and needs `confirm: true`, like any
  destructive git operation.

## Consequences
- Every plan can be read back from the ledger as one correlated group, and
  undone step by step with the Phase 4 undo where git allows.
- Ticket titles from Jira wait for a tracker plugin; until then the token
  is filled only when given.

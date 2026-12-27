# Pull requests

`pull_requests` lists the open ones; with `number` it gives one with its text,
checks, threads, and what of a review waits to be sent. `changes: true` gives its
lines. It needs no change of the branch one works on.

## Open one

1. The branch has to be pushed: `git_status`, and a plan with `push` if the
   person wants it out.
2. Read all commits since the base: `git_log`, and `git_diff` from the base.
3. The title says what it does. The text: why, what to look at first, how it was
   tested, what is left out. Follow the template of the repository
   (`.github/pull_request_template.md`).
4. `pull_request_act` `open`, as a `draft` when checks have not run or work is left.

## Review one

1. Read text and threads, then `changes`, file by file when it is long.
2. Judge it in the code, not in the diff alone: `symbol` for who calls what was
   changed, `git_look` file for the rest of a file, `spring_callers` for an endpoint
   that others call, the tests that should have changed.
3. Look for, in this order: wrong results, lost data, security, races and
   transactions, contracts that break others (JSON, Kafka messages, database),
   missing tests, then clarity. No remarks on taste or format.
4. Each finding with `pull_request_note`: the line, what goes wrong and when, and
   a `suggestion` when it is short. Kind and plain. Then a `summary`.
5. Tell the person what you wrote. It waits in their review, and they can change
   it. Send it only on their word: `pull_request_act` `review` with the `verdict` they
   chose. You never choose `approve` yourself.

## Work on the answers

For each open thread: change the code or say why not. Commit, push on their word,
`reply` with the commit, then `resolve` what is settled. When checks fail,
read which; `rerun` only for one that fails by chance.

## Merge

`pull_request_act` `merge`, or `merge_later` to let it happen once checks and
approvals are there. It tells why it cannot be merged. Never look for a way around
a rule. `update` brings the newest of the base in.

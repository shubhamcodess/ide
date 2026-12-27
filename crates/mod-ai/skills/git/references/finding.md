# Finding out

## Why is this line so?

1. `git_blame` with `file`, `from`, `to`.
2. `git_show` of that commit: message and the whole change. When it only moved
   or formatted the line, `git_blame` cannot see behind it: `git_log` with
   `changed` set to a piece of the line finds the commit that brought it.
3. `pull_requests` for the discussion, when the message names a number.
4. Answer with the reason, the commit and the date, not with a list.

## When did it come or go?

- Code: `git_log` with `changed: "retryTopic"`; add `file` to be quick.
- A file: `git_log` with `file`. A deleted one as well.
- By words, person or time: `text`, `author`, `since`.
- Is it released? `git_look` holds with the commit: branches and tags with it.

## Compare

- Two branches: `git_diff` with `from` and `to`.
- One file elsewhere: `git_look` file with `commit: origin/release-2`.
- Another folder of the same repository: `project` with the name of the worktree.

## Which commit broke it?

`git_bisect`: `start` with a `good` commit. Then run the narrowest test that
shows the fault (`test_run`), say `good`, `bad`, or `skip` when it does not
build, and go on until it names the commit. Always end with `stop`: it goes back
to the branch. What is not committed has to be put aside before.
Then `git_show` the commit and say what in it breaks what.

# Several repositories and worktrees

`git_look` repositories names those of this session, other worktrees of them,
and other repositories that belong to them. Every tool that reads code or Git
takes one as `project`. Another worktree is open to you; for another repository
the person is asked once.

## The same repository, elsewhere

- Another branch: no need to switch. `git_look` file with `commit`, `git_diff` with
  `from` and `to`.
- Another worktree has work that is not committed: `git_status` and `git_diff` with
  `project`, and `git_look` file without `commit` reads the file as it lies there.
- Take a commit over: `cherry_pick`; all worktrees share their commits.
- Two things at once: `worktree` opens a branch in a folder of its own. Remove it
  when it is merged.

## What depends on what

Find it out, do not guess by names:

- Libraries: `search_text` for the artifact (`<artifactId>orders-api</artifactId>`,
  `"com.example:orders-api`) in the build files, with `project` for each
  repository. Note the version each one uses.
- HTTP: `spring_callers` with method and path, or `search_text` for the path.
- Kafka: `kafka_links`, or `search_text` for the topic and the message class.
- Database: who else reads the table.

## One change over several repositories

1. Say the order: what is used first, those that use it after. A contract
   changes in steps: add the new, move the users, then remove the old.
2. The same name of the branch in all of them.
3. One `git_plan` for each repository, with `project`, in that order. Each
   has its own identity and rules: `git_look` rules for each.
4. Before a push, build the user against the changed library: `git_diff` of the one,
   `problems` and tests of the other.
5. Each gets its own pull request that names the others, and which goes first.
6. When one of them stops, say how the others stand. Never leave the person to
   find out which are done.

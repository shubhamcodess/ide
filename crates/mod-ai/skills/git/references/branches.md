# Branches

## Up to date and out

- `sync` fetches and brings the branch up to date. Own commits go on top.
- `push` sends it, and sets where a new branch belongs. After commits were made
  anew the push replaces the old ones there: the plan says so and shows what
  the server would lose.
- "The server has newer commits": abort, then plan `sync` and `push`.

Usual plan for the end of a day: `commit`, `sync`, `push`, in one call.

## Rebase or merge

- A branch that only one person uses: `rebase` onto the server's main
  (`origin/main`). The history stays a line.
- A branch several people push to: `merge` main into it.
- Look before: `git_look` rebase with `commit: origin/main` names the files
  that would clash. With many clashes `squash` first, or merge, and say why.
- What is not committed is put aside and back by itself.

## Conflicts

1. `git_look` conflicts lists the files; with `file` you get all three sides.
   In a rebase `ours` is the new base and `theirs` is the person's commit.
2. Find out what each side wanted: `git_log` with `file` and `rev` of each side,
   and its commit messages. Both intentions have to live on, unless one was
   replaced. When you cannot tell, ask; do not pick a side to be done.
3. Edit the file and take all marks out. In a build file keep both
   dependencies and the higher version, once. Generated files and lock files are
   made again, not merged by hand.
4. `problems` on each Java or Kotlin file, then `git_solve` with `solved`.
5. `git_plan` with `do: continue`. After the end run the tests of what clashed.

## Work put aside

- `stash`: for minutes, to switch or pull. `unstash` brings the last one back.
- `shelve`: has a name and stays, for work that waits for something. Say its
  name to the person.
- `git_look` aside shows both with their files and ids. Look into it before
  anything is dropped, and never drop one you did not make without a word.

## Tags and releases

`git_look` tags for how they are named here. `tag` with a `message` for a
release. `push_tag` reaches others and often starts a release: only on request.

## Tidy up

`git_look` branches says which are merged and which have lost their branch on
the server. Offer to delete those. One with commits that are nowhere else is
asked about by itself.

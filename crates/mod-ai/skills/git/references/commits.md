# Commits

## Write the message

1. `git_diff` (and `staged: true` when something is staged). Read all of it.
2. `git_look` rules: the form the project wants (length, types, ticket, body,
   trailers) and the identity that will be used. `git_log` with `limit: 10`
   shows how people here really write.
3. The first line says what changes for somebody who uses the code, not which
   files were touched. The body says why, and what a reader would trip over.
   No list of files. No praise. What a test proves needs no sentence.
4. A ticket is in the name of the branch or in the words of the person. Never
   make one up.

A rule that refuses a message tells what is missing: change the words, do not
look for a way around it.

## One change, several commits

Split when parts can be understood, tested or reverted alone. Good cuts:

- a rename or a move, before the change that needs it
- the build file (`pom.xml`, `build.gradle.kts`) with the code that needs it
- a migration of the database with the entity that reads it
- a shared module before the services that use it
- formatting on its own

Give `git_plan` one `commit` step for each, with `message` and `paths`, in an
order in which each one builds. A step takes whole files: when one file holds
two changes, say so and keep it in the commit where most of it belongs, or ask.
Tests go with what they test. Kotlin and Java files of one change stay together.

## Changing commits that are there

First `git_status`: with `ahead` 3, the last three are only here and free to be
changed. Older ones are on the server: changing them means the next push
replaces what others may have. Say so, and prefer a new commit or a `revert`.

- Last one: `amend`. The last few into one: `squash`.
- Older ones: `rework` with `todo`. Name only those that change:
  `{ "action": "reword", "commit": "a1b2c3d", "message": "…" }`.
  `squash` and `fixup` join one with the commit before it. To change the order,
  name all of them, oldest first.
- `edit` stops at a commit: change the files, keep them with `git_commit` (a
  commit of its own, right after that one), then `git_plan` with `do: continue`.
- On the wrong branch: `move` with `from` (the first of them) and `branch`.

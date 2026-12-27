# Getting things back

Stop changing things first. Almost nothing is lost, as long as nobody cleans up.

| What happened | Way back |
| --- | --- |
| Something done in the IDE or by you | `git_look` undo, then `git_plan` with `take_back` and its `number` |
| A commit too early | `undo`: the work stays |
| A bad commit that is on the server | `revert`: a new commit takes it back |
| A reset or a rebase gone wrong, a branch deleted | `git_look` reflog; `branch` with `from` that commit |
| Changes never committed, overwritten or discarded | `local_history` versions of the file |
| A file or folder deleted | `local_history` deleted |
| A stash or a shelf dropped | `git_look` undo, else reflog |

## Local history

The IDE keeps versions of files by itself, before and after what you, the
person and others write, whether committed or not.

1. `local_history` `versions` with `file` (or a folder): number, how long ago, and
   what was done then.
2. `change` with `id` shows what differed from the version before, `version`
   its whole text.
3. Often only a part is wanted: take it from the text and edit the file.
   `local_history_restore` puts the whole version back; what the file has now is
   kept too.

Check what you brought back: `git_diff` for the file, then `problems`.

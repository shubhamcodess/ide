# 0140 — Run settings: one form, steps before the start, a file for the team

Date: 2026-12-29. Status: accepted.

## Context

The page for run settings was one long form, builds could not be edited there, and much of
what IntelliJ offers was missing.

## Decision

- The profile gains `folder`, `before` (goals or tasks, run in turn), `test_classpath`,
  `provided`, `quiet` and `cover`. All have usual values, so older profiles stay as they are.
- `$PROJECT_DIR$`, `$MODULE_DIR$` and `$USER_HOME$` are filled in at the start, not when it
  is kept: the same setting works on every computer.
- Order at a start: other run settings, goals or tasks, the build, the program. A step that
  fails ends the start and says why.
- `cover` narrows both what is measured and what the report shows.
- Templates are a user setting, copied into a new run setting; those that exist stay.
- A setting in the repository is a file beside the one of this computer, not instead of it:
  secrets stay in the keychain.

## Consequences

- Names stay without spaces, as they name processes and files.
- Steps run with the build tool only; other programs are not offered as a step yet.

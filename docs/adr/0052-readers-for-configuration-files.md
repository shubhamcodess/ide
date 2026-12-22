# ADR-0052: Readers of our own for configuration files

- Status: Accepted
- Date: 2026-12-23
- Principles: 3 (correct before clever), 6 (lean)
- Builds on: ADR-0049 (XML), ADR-0050 (configuration formats)

## Context

JSON, YAML, properties, TOML, Dockerfile, SQL and shell files need colours, folds and
problems on their line. A tree-sitter grammar for each adds compiled parsers to the
program, and says only "error here" in a file that is half typed. Language servers for
them need Node and memory.

## Decision

- **One module, `mod-lang-config`, with a small reader for each format.** A reader goes on
  after a mistake, colours what follows and says in words what is wrong.
- **Where a parser is in the program already it has the last word** (`toml`, `yaml-rust2`).
- **In shell scripts, open blocks, quotes and inputs are found by our reader.** No shell is
  started, not even to check.
- **SQL is coloured and checked for what every dialect shares** (open strings, comments,
  brackets). Its dialect is not guessed.

## Consequences

- No new dependency and no process that stays.
- Schemas (what a key may hold) are not known; they can come later over the same command.
- zsh scripts are coloured, not checked.

# ADR-0073: Compose keys from a table of our own

Status: accepted (2026-12-25)

## Context

Compose files and Dockerfiles were coloured and checked as YAML and as
instructions, but nothing knew which keys Compose has. The usual way is a
language server for each, or the JSON schema of Compose with a validator of
schemas. A server is a process with its own runtime for two kinds of files. The
schema says what is allowed, but its errors ("does not match any of the
alternatives") do not help, it has long texts, and it knows nothing of names
that point to other parts of the file.

## Decision

- **One table** (`crates/mod-lang-config/src/compose.keys`): each key with the
  kind of its value and one short explanation. The checks and the suggestions
  both use it. It is read when the first such file is looked at.
- **Checks** walk the parsed YAML with its positions. What Compose itself
  refuses is an error; an unknown key that is like no known one is a doubt, as
  a newer Compose may know it. Values with `$`, `x-` keys, merges and anchors
  are left alone.
- **Whether a file stands for itself** goes by its name: `compose.yaml` and
  `docker-compose.yml` do. Any other may be laid over one of these: only when
  each of its services says what it is made from are missing names mentioned,
  as a doubt.
- **Suggestions** read the lines above the cursor and how far they are
  indented. A file that is being typed is mostly not valid YAML.
- **`doc.complete`** takes the text and the place and starts nothing.

## Consequences

- No process, no dependency and no download.
- A new key of Compose needs a line in the table. Until then it is a doubt,
  never an error, unless it is spelled like a known one.
- Tabs, flow style over several lines and names in quotes with blanks get no
  suggestions.

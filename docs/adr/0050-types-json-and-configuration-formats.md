# ADR-0050: Types as JSON, configuration formats, and how a file is kept

- Status: Accepted
- Date: 2026-12-23
- Principles: 3 (correct before clever), 6 (lean), 9 (seamless product feel)
- Builds on: ADR-0048 (the disk)

## Context

The menus of the tree and the editor were the same for every file. Backend
developers turn classes into JSON and back many times a day, with web pages that
see their company's code. IntelliJ needs plug-ins for most of it.

## Decision

- **One module, `mod-shapes`, reads and writes shapes of data**: a Java or Kotlin
  type as sample JSON (`code.sample`), a type from JSON (`code.from_json`), and
  YAML, JSON and properties into one another (`data.convert`).
- **It reads source with the grammars we have and finds other types through the
  index** (`nav.resolve`), not the language server: it works while that starts, for
  Kotlin, and for types in another repository. A type that only a library has
  becomes `null`, and its name is said.
- **Names in the JSON are those Jackson, Gson or kotlinx would write**
  (annotations, naming strategies, ignored and unwrapped fields).
- **Nothing is guessed silently.** Converting writes a new file beside the old one,
  quotes what YAML could read as something else, keeps a key whole where the tree
  has no place for it, and says that comments are lost.
- **Formatting, sorting and key paths of JSON are done in the editor**, by a small
  reader that keeps every number, escape and comment as it was written. The browser's
  own `JSON.parse` would change `1.10` and long numbers.
- **Documents have `\n` alone.** The daemon remembers how a file's lines end and
  puts that back when it saves; `file.set` changes it, and whether a file may be run.
- **Builds, containers and scripts run in a terminal tab**, with the wrapper of the
  repository when there is one: the person sees the command and can stop it. The
  Run screens of U5 take this over.
- **A file is opened in the system's app only if its kind is shown and not run**
  (pages, pictures, tables, documents); the shell checks the list after following links.

## Consequences

- No new dependency: `yaml-rust2` was there for compose files.
- Not yet: Java to Kotlin, a gist (needs the sign-in of U4d), other encodings,
  formatting YAML and XML, adding a dependency from a list, running SQL and `.http`
  files, previews of OpenAPI and Avro, starting `main` and debugging (U5).

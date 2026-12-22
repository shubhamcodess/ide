# ADR-0054: A file keeps its encoding

- Status: Accepted
- Date: 2026-12-23
- Principles: 3 (correct before clever), 9 (seamless product feel)
- Builds on: ADR-0048 (the disk)

## Context

Older Java projects have files that are not UTF-8. They could not be opened, or would
have been saved with other bytes.

## Decision

- **Text is UTF-8 inside the program**; a file is read from and written back in its own
  encoding (`encoding_rs`, the tables browsers use).
- **Which one:** the byte order mark, else UTF-8 if valid, else what the person chose for
  the file, else Western, where every byte has a character and so nothing is lost.
- **The status line shows it.** *Open with* reads the file again; *convert* writes it. A
  character that the encoding does not have stops the save and is named.
- The choice for a file is kept in this computer's data, not in the repository.

## Consequences

- One new direct dependency, which was in the program already through others.
- The index and text search still read only UTF-8 files.

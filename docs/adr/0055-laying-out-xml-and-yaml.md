# ADR-0055: XML and YAML are laid out by moving white space only

- Status: Accepted
- Date: 2026-12-23
- Principles: 3 (correct before clever), 6 (lean)
- Builds on: ADR-0050 (configuration formats)

## Context

Formatters that read a file and print it again lose comments, quotes, anchors or the
order of things. In YAML, white space has a meaning.

## Decision

- **Our own formatter changes white space and nothing else.** Before it answers, both
  texts must have the same other characters in the same order, and mean the same to a
  parser. If not, the file stays as it is and the reason is said.
- Text with meaning in its white space (mixed XML content, `xml:space`, `CDATA`, YAML block
  text) is not touched.
- The width comes from the file itself.

## Consequences

- Quotes and long lines are not made uniform.
- A second run changes nothing; this and the check above were tried on some two thousand
  files.

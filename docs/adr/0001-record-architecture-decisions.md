# ADR-0001: Record architecture decisions

- Status: Accepted
- Date: 2026-12-12
- Principles: 4 (modular), 8 (built deliberately)

## Context
Northstar rule C4 requires every architectural choice to be written down,
numbered and immutable once accepted.

## Decision
ADRs live in `docs/adr/NNNN-kebab-title.md`, copied from `0000-template.md`.
An accepted ADR is never edited except to mark it superseded; a change of
mind is a new ADR. Each ADR cites the ranked principles it serves or trades
off. Changes to principles, hard rules, contracts, storage formats or
budgets need an ADR before code.

## Consequences
Small overhead per decision; reviewers can reject architectural changes
that arrive without one.

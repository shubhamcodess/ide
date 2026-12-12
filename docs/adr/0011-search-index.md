# ADR-0011: One content-addressed search index per repository

- Status: Accepted
- Date: 2026-12-12
- Principles: built for many repositories and worktrees; snappy; local-first

## Context
A developer here has many services open, often several worktrees of the
same service. Text search must stay under 300 ms warm across ten
worktrees and symbol search under 150 ms (northstar §11), without paying
memory and indexing time once per worktree.

## Decision
- **Pools.** Worktrees that share a git directory share a pool. Inside it,
  each distinct file content (its git blob id) is indexed once. A worktree
  is a *view*: path to blob id. Tracked files take their id from
  `git ls-files -s` without reading them; modified and untracked files are
  hashed. Ignored files are left out by git's own rules.
- **Text.** A trigram index (ASCII case-folded, delta-varint postings) gives
  candidate files; the regex runs on the real file. The regex is parsed
  with `regex-syntax` and turned into a trigram plan (AND/OR of trigrams,
  small exact sets for classes and case folding); a pattern with no usable
  trigram scans every text file. Each content is read once even when ten
  worktrees have it.
- **Symbols.** tantivy, one document per declaration with lower-case
  prefixes of the name and of each camel hump, so `PayRou`, `payrou` and
  `ordhan` find their targets; hits are re-ranked by a fuzzy scorer.
  Fully qualified names and parents are indexed for import resolution.
- **Lifetimes.** Contents are reference counted across views; dead ones are
  dropped from both indexes and the trigram store compacts when a quarter
  is dead. Everything lives in the disposable `cache/index/` and can be
  rebuilt (rule L5).
- Binary files (a NUL in the first 8 KB) and files over 1 MiB are listed
  but not searched or parsed.

## Consequences
- Measured (release, 10 worktrees of a 2,500-file service): text search
  27 to 31 ms warm, symbol search under 10 ms, file finder 6 ms, first
  index of all ten 2.5 s. The perf test asserts the budgets in release.
- The watcher feeds `update_paths`; a change under `.git/` (checkout,
  rebase) triggers a full re-scan of that worktree, which is cheap because
  unchanged contents are reused.
- Not yet: non-ASCII case folding in the trigram plan (falls back to more
  candidates, still correct), content search inside archives.

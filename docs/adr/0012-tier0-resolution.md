# ADR-0012: Tier 0 name resolution without a JVM

- Status: Accepted
- Date: 2026-12-12
- Principles: snappy over complete; honest over clever; cross-repo first

## Context
Go-to-definition must work on open, across repositories, before (or
without) a language server. Syntax plus the cross-repo symbol index can
answer most cases exactly if we follow the languages' own lookup rules,
and must say so when they cannot.

## Decision
For a simple name, in order (Java and Kotlin alike):
1. declarations in the same file, nested types included;
2. explicit imports (Java static imports, Kotlin aliases and top-level
   functions);
3. the file's own package;
4. wildcard (star) imports, Java static wildcards included;
5. default imports (`java.lang`; the `kotlin.*` set plus `java.lang`).

A qualified name is tried as written, then by resolving its first segment
(`Money.Currency`, `Money.of`). The result is one of:

- `resolved`: one declaration (overloads and copies in other worktrees of
  the same repository are locations of it; the requester's worktree first);
- `ambiguous`: several different declarations fit (two wildcard imports,
  or the same name in two other repositories);
- `external`: an import names it but no worktree declares it (a library,
  the JDK);
- `approximate`: a member of an expression (`ledger.post()`), whose owner
  needs types; name-only candidates;
- `unresolved`: with the unindexed packages it may come from.

## Consequences
- Exact for types, imports, statics and top-level functions in indexed
  code. Not handled at Tier 0, left to Tier 1 (language server): members
  through variables and expressions, inherited nested types, local
  variables and parameters, overload choice, extension functions, Kotlin
  `typealias` chains, generated sources not on disk.
- JDK and library classes are `external` until a binary index exists.
- The multi-repo fixture test (`core-index/tests/resolve.rs`) covers each
  rule and each status.

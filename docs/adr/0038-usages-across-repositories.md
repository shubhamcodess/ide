# ADR-0038: Usages and rename across repositories

- Status: Accepted
- Date: 2026-12-19

## Context

A workspace holds several repositories; a service uses a library from
another repository through the jar that library builds. Each repository has
its own language server (per build root), which sees only its own sources and
its classpath. *Find usages* and *Rename* from the library therefore miss
every caller in the other repositories, which is exactly where the risk of a
rename lies. Starting one language server over the whole folder would merge
classpaths that conflict and cost one very large JVM.

## Decision

`lsp.references` and `lsp.rename` take an optional `workspace` folder. After
the origin repository's own answer:

1. The origin is the name at the cursor and the top-level class that declares
   it (from the definition: its source file's package and name, or the class
   in a JDT LS class-file URI).
2. The index (`search.text`: literal, whole word, case-sensitive, `*.java`)
   finds candidate lines in the workspace; no JVM is needed for this, and
   repositories without a candidate are never started.
3. Candidates are grouped by build root, leaving out the origin's. Each other
   repository's own server resolves the definition at each candidate; a
   candidate is a usage when it resolves into the same class, in sources or in
   the jar. At most 8 repositories and 600 candidates per call; a repository
   that cannot be searched is reported as skipped with the reason.
4. For a rename, each confirmed usage becomes an edit replacing the name, merged
   into the origin's edit set, so the Refactoring preview, the version checks
   and the single undo of ADR-0033/0034 apply unchanged.

JDT LS is started with `classFileContentsSupport` so it reports locations in
jars (as `jdt://` URIs) instead of nothing.

## Consequences

- Usages from a library reach its consumers when they build against it, also
  through a released jar, without a shared language server.
- Overloads with the same name in the same class are not told apart in other
  repositories (the class-file URI names the class, not the member); the
  preview lets the person untick such a change.
- Only Java for now; Kotlin follows with its language server.
- A consumer whose classpath is unresolved finds nothing until it is resolved;
  the first search in a repository starts its language server (seconds).

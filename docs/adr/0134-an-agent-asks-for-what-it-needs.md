# 0134. An agent asks for what it needs, and does not read the project first

Status: accepted, 2026-12-29. Builds on ADR-0101 (tools for agents), ADR-0064 (Spring) and ADR-0133 (what the IDE brings).

## Why

Agents tend to read a whole project when a session starts, and search it with `grep` for what the IDE knows exactly:
who calls a method, what implements a type, where a bean goes. That fills their context before the work begins.

## What

- **Small questions, no summary.** No tool explains a class (product owner): the agent picks what it needs. `symbol`
  answers `definition`, `uses`, `implementations`, `parents`, `callers`, `calls` and `about`. `spring_links` tells
  where a bean goes, what comes into a class, its endpoints, messages, queries and entity.
- **A name is enough,** `OrderService` or `OrderService.save`; the index finds the place. If several have it, they are
  listed and no server is asked. A question about calls means the method, one about a bean the class.
- **The language server starts with the first question that needs it,** not with a session. While it still reads the
  project the question waits, or says so; it does not answer "nothing".
- **Where a server knows nothing, the text may:** types that name a type as the one above them, for types of libraries
  and for Kotlin classes that only a compiler plugin opens. The answer says that it is by text.
- **Short answers:** a file is named once, lines that only import a name are left out, what is called in libraries is
  told by name only.
- **An instruction,** *Read only what is needed*, on by itself: begin with what was asked, no tour of the project, ask
  the IDE for the place and read that. What it says about our tools is told only where they are lent.
- **A hook,** *Ask the IDE in place of grep*, off by itself: a search of the whole project for the name of a Java or
  Kotlin class or method that the index knows is held once, with its place and the tool to ask. The same search again
  goes through. Other words, other files and searches in one file are left alone. It costs a step, so one chooses it.

## Measured

Two sample applications on real language servers (JDT LS 1.40, Kotlin LSP 271.4960), letters of the answer:

| Question | Tool | grep | Files that grep names |
|---|---|---|---|
| Java, uses of a repository | 1,307 | 2,754 | 6 with 21,403 |
| Java, callers of a method | 330 | 448 | 2 with 12,049 |
| Java, what a method calls | 176 | 1,381 | 2 with 9,329 |
| Java, wiring of a controller | 1,535 | 387 | 1 with 2,945 |
| Kotlin, uses of a repository | 1,090 | 1,105 | 7 with 28,151 |
| Kotlin, callers of a method | 414 | 658 | 4 with 16,241 |
| Kotlin, classes below a class | 376 | 1,015 | 5 with 6,615 |
| Kotlin, what a method calls | 224 | 169 | 1 with 4,516 |
| Kotlin, wiring of a controller | 647 | 420 | 2 with 9,095 |

`grep` alone is at times as short; the gain is that its files need not be read to know which line counts. The first
question took 3 seconds in Java and 13 to 19 in Kotlin, later ones less than half a second. These are small projects:
a large one takes longer to read the first time.

## Limits

An instruction is a request: an agent may still read more. How many tokens a real session saves was not measured; no
real agent was used. The text search sees a declaration in one line only. What stands above a library type is known
only when the build has its libraries.

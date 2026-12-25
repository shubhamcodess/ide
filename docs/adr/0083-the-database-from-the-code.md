# ADR-0083: The database from the code: read from sources, one translator, nothing runs by itself

Status: accepted (2026-12-25)

## Context

Part 2 of U6c starts at the code: the rows of an entity, a repository method
that is run, SQL in strings, an entity against its table, and the SQL a
service sends while it is debugged (product owner, D-235). The paid IDEs do
this with an own model of JPA, built over a full index. Hibernate itself could
translate, but only inside a running service or in a JVM of ours with the
project's classes loaded, which is slow to start and runs the project's code.

## Decision

- **Entities are read from the sources**, Java and Kotlin alike, by the module
  that already reads Spring (`mod-spring`): annotations, embedded parts,
  superclasses, relations, and the naming strategy that the settings name.
  Nothing is compiled, loaded or started.
- **One translator.** Conditions in field names and names that Spring Data
  derives both become JPQL; one place (`jpql.rs`) turns JPQL into the SQL of
  the engine. What it does not know it refuses, with the word it stopped at and
  why. It never guesses: a wrong query looks like a right one.
- **SQL in the code is checked only against a connection that is open already**
  and belongs to the file. Typing never opens a database. Queries in entity
  terms are checked against the sources and need no connection.
- **An entity against its table is a list, and a draft is only a file.** The
  migration takes the next version of the project's own Flyway or Liquibase
  folder. We never run it: the service does at its next start, or the person
  does. Migration files are read as they are (Flyway's checksum is computed as
  Flyway does), and what has run is a plain read of the history table.
- **SQL that a service sends is read from its own log.** A start with the
  switch on gets log levels as system properties for Hibernate's statements
  and values, for `JdbcTemplate` and for the servlet that begins and ends a
  request. No agent, no proxy driver, no file of the project is touched. The
  thread of the line tells the request. The switch is kept for a run setting on
  this computer, off until it is asked for, since values are then in the log.
- **Whether a transaction is open is asked of Spring** in the stopped thread
  (`TransactionSynchronizationManager`), 350 ms after the program came to rest,
  so quick steps do not wait. A program that cannot say it is not asked again.

## Consequences

- Works before the project compiles, and for a service that does not run.
- A naming strategy written by hand, `orm.xml` and Criteria queries are not
  understood; the window says so where it can.
- Work handed to another thread, reactive services (R2DBC) and MyBatis are not
  put under a request; Hibernate's and `JdbcTemplate`'s lines there stand
  under the thread. A log pattern without a thread puts all under one heading.
- A value the log cuts (binary, or text over several lines) stays a parameter.
- Logging makes a service slower while the switch is on; times measured then
  say nothing about the service.

## Measured

On a Mac with an M-series processor, 200 keystrokes in a Java file of 5,000
lines, to the next paint in a headless browser at 60 frames a second:

| File | p50 | p95 | p99 |
|---|---|---|---|
| 1,240 SQL strings, database open, coloured and checked | 16.6 ms | 18.7 ms | 20.1 ms |
| The same file with plain strings | 16.6 ms | 18.5 ms | 20.3 ms |

The helper with one PostgreSQL connection open: 67 MB. Asking for the open
transaction in a stopped service: 14 to 100 ms.

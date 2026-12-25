# ADR-0082: The database window: one small helper JVM with the driver the project has

Status: accepted (2026-12-25)

## Context

A person who works on a service looks into its database every day (U6c, D-235).
The IDE bundles no driver, no server and no JVM (lean rules, §3.1). It must
reach what the service reaches, also Oracle or DB2, and it must not be able to
change anything by accident, production least of all.

Rust clients exist for PostgreSQL and MySQL and would need no JVM, but each
other database would need a second way, and each client would be a dependency
with its own rules for TLS, sign-in and types.

## Decision

- **One helper process for all connections**, a single Java source inside our
  binary. It is compiled once with a JDK of this computer (`--release 11`)
  into the cache and started when the first database is opened. Each set of
  driver jars has a class loader of its own, so two projects can have two
  versions. It speaks frames over stdin and stdout.
- **The driver is the project's own**, from its class path; without one there,
  one that Maven or Gradle has already downloaded, or a jar that is named.
  Nothing is downloaded. A connection that was found in files opens only in a
  folder that is trusted, since a driver is code.
- **It is small and does not stay.** At most 96 MB of heap, 320 MB for the
  process under the supervisor. An open result is let go after a minute, a
  connection after five, the process after ten (`db.idle_min`). Who scrolls on
  later gets the question asked again without noticing.
- **Rows come in pages** of 500, with a cursor in the database. PostgreSQL's
  driver may read fewer at once for wide rows, never more. A long value comes
  cut and is read whole when asked for. The window keeps 50,000 rows at most.
- **Two nets hold a query to reading.** First our own check: one statement,
  read in every way a database could read its quotes and comments. Then the
  database: the whole session is read only, and what ran is taken back at its
  end. The driver's own read-only setting was not enough: after a `commit`
  inside the text PostgreSQL let a write through. Where the second net was not
  proven to hold (all but PostgreSQL today), the text must also begin like a
  read.
- **A write is another command** (`db.write`), one transaction, refused until
  writing is allowed for the connection. A changed row is a statement by its
  whole key that must change exactly one row, or nothing is kept. Elsewhere
  than on this computer a yes is needed for each write, in production the name
  of the connection. The daemon decides this, not the window. The ledger keeps
  the kind of statement and the count, never its values.
- **Addresses are found, passwords are not told.** They come from what a run
  setting starts with, from settings files and profiles, from running
  containers, and from the log line in which Testcontainers says its random
  port. Passwords are read at the moment of opening and are in no answer.

## Measured

On a Mac with an M-series processor, PostgreSQL 17 on the same machine:

| What | Result |
|---|---|
| Helper starts and connects, first time in a session | 0.27 s; 1.3 s the very first time, with compiling |
| First 500 of 1,000,000 rows | 6 to 8 ms, further pages 4 to 6 ms |
| Memory of the helper | 37 MB with one driver (JDK 21), 74 to 83 MB at most (JDK 25, two connections) |
| Memory when nothing is open, or ten minutes after | none, the process has ended |
| Stop of a query that runs | 3 ms |
| One step of scrolling in the window | 0.4 ms (p95), no long task |

## Consequences

- A JDK has to be on the computer, as for running a service.
- A database in the memory of the service (`jdbc:h2:mem:`) cannot be reached;
  the window says so and names the address that would work.
- Compose files are not read for their databases; their containers are, once
  they run.
- PostgreSQL, H2 and SQLite were tried. MySQL, MariaDB, Oracle, SQL Server and
  DB2 go through the same door and are untried.
- A database in a file is looked for where the service runs, then in its module
  and its build. A file that is not there is said, never made. A SQLite file is
  opened read only, without the settings of the address that would change it; a
  write has a connection of its own; between two pages nothing is held open, so
  the service can write.
- The statement that makes a table is written from what the driver tells:
  checks, triggers, grants and the schema of an own type are not in it.

# ADR-0084: All that a database has, query books, and rows as files

Status: accepted (2026-12-26)

## Context

The database window (ADR-0082) knew tables and views. The product owner asked
for what a database manager has: constraints, triggers, procedures with their
parameters and the rest at the left, few rows at first, several queries kept
side by side, a run sign at each statement, and results that leave in the
forms developers use, big ones in the background.

## Decision

- **JDBC says what tables are; the catalogue of the engine says the rest.**
  `catalog.rs` holds one set of plain `select`s for each engine. They go to the
  helper together, each with a savepoint, so that one that is refused takes only
  its own part away. Names only are read at first; what is in a table or a
  routine is read when it is opened. Nothing is kept on disk.
- **A first look costs a hundred rows.** Who scrolls gets five hundred at once.
  All rows are counted only when one asks.
- **An export is a second connection of its own**, read only, that writes whole
  values row by row into a file in the cache folder: neither the daemon nor the
  window holds the rows, and queries go on beside it. Three at a time. The place
  is chosen before it begins; the shell moves the finished file there, and only
  from that folder to a place chosen in this run. In a browser, what is read is
  saved, up to 50,000 rows. Copying is made in the window, with the same limit.
- **One text of each form.** The helper (files) and the window (clipboard) write
  the same seven forms; tests on both sides hold the same lines.
- **Query books are kept by the window** on this computer, for each folder and
  connection, without a save. Saving makes a `.sql` file of the project.
- **The run signs come from the parser that also runs** (`db.statements`), so a
  sign is never at a place where something else would run. A procedure with its
  body is one statement.

## Measured (PostgreSQL 17, Apple M-series)

300,000 rows with JSON and binary values, 37 MB of CSV: 1.2 s, while another
query answered. The helper stays at about 81 MB.

## Consequences

- MySQL, MariaDB, Oracle, SQL Server, Db2 and HSQLDB have their questions, but
  no server was here to ask. Where a question fails the tree has less, and the
  tables still open.
- An engine that is not known has tables, views, keys and indexes only.

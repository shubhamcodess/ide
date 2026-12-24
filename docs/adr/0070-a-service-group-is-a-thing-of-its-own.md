# ADR-0070: A service group is a thing of its own

Status: accepted (2026-12-25). Adds to ADR-0030, which let a run setting and a
container name one group each.

## Context

Someone who works on one flow needs several services, a database and a broker,
often from several repositories. Until now a group was a word in a run
setting: a service could be in one group only, an empty group did not exist,
and services of a Compose file could not belong to one. Nothing said what was
going on while a group started, and a start could not be stopped.

## Decision

- **A group is saved by itself** (`run.group.saved`, `run.group.removed`): a
  name, run settings by name, services of Compose files, saved containers. A
  member can be in several groups. Groups named only by run settings stay
  listed and work as before; they are not changed from the screen.
- **Memory first.** What a group may take is held against the limit before
  anything starts. When it does not fit nothing starts, and the answer names
  what could be paused.
- **Containers, then services in order.** A service waits only for what it
  depends on. What fails takes along only what needs it. When a container
  fails no service starts: without its database a service fails later and
  says less.
- **Compose files are used as they are.** The IDE takes over containers that
  `docker compose` made for the same project, and leaves services with `build`
  alone: these are the ones run from their source.
- **Stop is always possible**, also during the start. What another running
  group uses is kept.
- **Debugging a group** starts each service so that it waits for its debugger,
  as one alone does; how long it may take to be ready is then not limited to
  the usual time.

## Consequences

- A run setting that gets another name is renamed in its groups by the UI.
- On a JVM without checkpoints "pause" ends the process and keeps how it was
  started. The screen says so.
- Services are started one after the other, since each is compiled first;
  what they have in common is compiled once.

# ADR-0072: Running JVMs are looked up, not asked

Status: accepted (2026-12-25)

## Context

To attach the debugger one had to know the port. A JVM can be found with the
attach mechanism of the JDK, which loads code into each JVM or sends it a
signal, or from what the system knows of its processes. A JVM that waits for a
debugger takes one connection, so trying its port can use it up. Command lines
and variables of processes hold passwords and tokens.

## Decision

- **`run.processes` reads the system**: the process list, which ports each
  JVM has open and the folder it was started in (`ps` and `lsof`, `/proc`,
  or the process list and `netstat` of Windows). Only processes of the person
  are looked at, and on Linux none that run in a container.
- **The debugger's port** comes from the options on the command line, from
  files of arguments (`@file`) or from `JAVA_TOOL_OPTIONS`. The port must be
  open; when it is closed, a debugger is there already. A JVM that chose its
  port itself is answered with all its ports, and those are tried only when
  the person picks it.
- **`run.process.debug` asks one JVM**, only when it was picked and only
  one that was started with `onjcmd=y`: `jcmd` has it open its port.
- **The project** is the one whose folder comes first on the command line,
  else the one it was started in, among those that the caller names.
- **Arguments and variables are never answered**, logged or kept: only the
  main class or the name of the jar, the ports, the age and the project.

## Consequences

- A JVM without the debugger's options can only be started again: Java loads
  the debugger's agent at the start alone. The list says so.
- `jcmd -l` runs only when a class path with blanks hides a main class.
- Windows does not tell the folder or the variables of a process.

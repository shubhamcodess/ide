# ADR-0108: Services that were started elsewhere

- Status: accepted
- Date: 2026-12-27
- Builds on ADR-0072 (the JVMs of this computer) and ADR-0107 (terminals of agents).

## Context

A service that a person or an agent starts in a terminal was only text in that
terminal. The Run window said that nothing runs, although the port was taken. A
person expects one answer to "what runs, and where", whoever started it.

## Decision

**The list of processes is read, nothing is asked of the programs.** `run.outside`
takes the Java programs that the system lists (Kotlin is the same), leaves out what
was started here, build tools, IDEs and test runners, and keeps those whose classes,
jar or folder are of a project. One counts when it listens on a port or when a run
setting knows it.

**It finds its run setting** by the main class, or for a jar by the module's name.
Then it stands as that setting's run: in *Run*, in the top bar, for HTTP requests.
Without a setting it has an entry for as long as it runs; starting it again from
there makes the setting.

**What can be done with it:** stop it (asked to end first, by force only when the
person says so), open its address, show the terminal it runs in, and start it again
from here with its output and the debugger. Only a program of that list is ever
ended. Its output stays where it is: another program's output cannot be read.

**It is looked for when something may have changed:** the window comes to the front, a
terminal gets busy, an agent used a tool or ended its turn. It is looked for on a
clock only while a terminal is busy or such a service runs: every 3 seconds for a
minute and a half after a change, then every 15.

**Agents** see these services in `runs`, stop them with `run_stop`, and are told to
start a service of a project by its run setting before they use a terminal.

## Consequences

- Windows does not tell the folder of a process, so there a program is known only by
  its class path or jar.
- A service in a container is not one of these; *Services* shows containers.
- A group that is started does not know that one of its services runs elsewhere.
- Other languages than those of the JVM are not recognised.

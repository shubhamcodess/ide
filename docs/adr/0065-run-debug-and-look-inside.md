# ADR-0065: Run, debug and look inside, with the tools the JDK and the engine have

Status: accepted (2026-12-24). Adds to ADR-0018 (tests), ADR-0063 (one
debugger) and ADR-0064 (Spring).

## Context

Phase U5 puts on screen what the run, test, debug and container modules do,
and adds a profiler, live Spring values, requests and the care of images and
volumes. Each could bring an agent, a server or a library of its own. A
developer's machine is already full, and what runs is the person's work.

## Decision

- **Run settings belong to a repository.** They are kept by the daemon, can be
  shared as `.run/*.json` files in the repository, and are taken over from
  other IDEs when asked. A secret is only in the keychain of the system: the
  shared file holds its name, never its value.
- **Run and Debug stand over the code** and in the top bar, for the thing that
  was chosen last; the same settings are behind both.
- **Looking inside asks the JDK.** Threads, the count of objects and heap
  dumps come from `jcmd`, a profile from Flight Recorder read by `jfr`. Only
  on a click; no agent, nothing kept running. The start with our settings adds
  `DebugNonSafepoints`, so that a profile names the method that worked.
  Recordings are in our cache, the newest five. Heap dumps can hold secrets:
  they stay on this computer, and deleting them is the person's to do.
- **Live Spring is the application's own actuator.** When it does not show
  its beans and settings, one start can open them with properties of that
  start only: nothing is written into the project. Values stay hidden the way
  Spring hides them, as the application may listen to the network.
- **Requests go only to this computer** (`127.0.0.1`), to a run or a port.
- **Build, push and a shell in a container are typed into our terminal** with
  the engine's own command. Progress, build cache and sign-in to a registry
  are then the person's own, and we hold no registry password.
- **Removing is by name.** The clean-up shows what goes and how much it frees
  before it does anything. Volumes are never part of it: they hold data.

## Consequences

- Nothing new runs when nobody looks. No new dependency.
- A JRE without `jcmd` and `jfr` shows no profile and says so.
- A heap dump is written but not opened by us; a tool for `.hprof` files is.
- Live values need the actuator in the build of the application.

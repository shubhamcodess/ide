# Containers with nothing else to install: the plan for U6b

Status: **proposed**, 2026-12-25. Looked up, not tried. The trial (§7) decides; then an ADR.
Words: *measured by others* = figures of other people on their machines. *Ours to prove* = nobody has shown it for our case.

## 1. The idea in five lines

1. **One small Linux image of ours, the same everywhere.** Inside: Docker's own open-source engine and a tiny agent of ours.
2. **Three thin hosts around it:** `libkrun` on the Mac, a private WSL2 distribution on Windows, no VM at all on Linux.
3. **Everything still speaks the Docker API.** Today's screens, Compose, Testcontainers and the `docker` command work unchanged, and an engine the person already has stays usable.
4. **It sleeps.** No process of ours and no VM while nothing runs; memory goes back to the computer while something does.
5. **The app knows the code,** so it can do what a separate container tool cannot: start Postgres because a service is about to run, and put it to sleep when nobody talks to it.

We write the orchestration in Rust. We do not write an engine or a runtime (decided 2026-12-21).

## 2. What each part is

| Part | Choice | Why | Licence |
|---|---|---|---|
| Engine | `dockerd` 29.10 from Moby, containerd in the same process, BuildKit inside | It *is* the Docker API, so nothing has to be imitated; one process instead of two | Apache-2.0. The paid terms are for Docker Desktop, not for the engine |
| Runtime | `crun` 1.32 | Small C program instead of `runc` (Go) | GPL-2.0-or-later, run as a program of its own |
| Mac VM | `libkrun` 2.0 in a helper process of ours | The only open one found that gives memory back to macOS; a Rust library | Apache-2.0 |
| Kernel | `libkrunfw`'s, later our own small configuration | Made for `libkrun` | GPL-2.0: we must offer its source |
| Windows | a private WSL2 distribution | Works with every version of WSL2, needs no change to the person's own distributions | WSL is Microsoft's, already there |
| Linux | the engine that is there, else ours without root | No VM | |
| Intel images on Apple silicon | FEX, with QEMU as the fallback | Rosetta works only with Apple's own VM, which keeps the memory | MIT, GPL-2.0 |

Sizes looked up: engine 71 MB (arm64) and 79 MB (x86-64) packed, kernel 10–14 MB, `crun` 2–4 MB. So about **90 to 100 MB**, once, only when somebody first wants a container, checked by hash.

## 3. Why not the others

| Option | Strong point | Why it is not the base |
|---|---|---|
| Apple's `container` 1.8 | Apple's own, one VM per container | Wants macOS 26 (on 15 containers cannot reach each other), Apple silicon only, no Docker API, no pause, freed memory is not returned, administrator password to install |
| Apple's Virtualization framework (Colima, Lima, Kiri) | Stable, Rosetta, also Intel Macs | Never gives memory back while the VM runs: 5 GB used and freed stayed at 6 GB (measured by others). Kept as the **fallback host** for Intel Macs and macOS 13, same image |
| WSL containers (Microsoft, since 2026-09-29) | Official, an app gets its own session with its own memory limit | No Docker socket stated, no Compose yet, and its API lists no pause, statistics, logs history or build. **Look again later**: running our image inside such a session could give us a VM apart from the person's distributions |
| Podman 6 | No service while idle; ends itself after 5 s | Says Docker API 1.40; Compose is an outside program; BuildKit is not mentioned. Second choice, and stays supported when it is installed |
| Kiri 0.3.4 | Rust, Docker API, about 9 MB engine by its own figures | About two months of public history, beta, two versions withdrawn, two isolation faults fixed lately, builds from a private repository. **Measure it as the rival**, do not build on it. It speaks the Docker API, so a person can use it with us anyway |
| Our own engine | Everything ours | Years of work and security duty; decided against |

## 4. How it stays lean

**Ladder of sleep.** Each step gives back more; each is a setting with a good default.

| State | What runs | When |
|---|---|---|
| Off | Nothing | No container wanted. The normal state |
| Running | VM, engine, containers | Something is in use |
| Container asleep | Container paused; its memory squeezed out | Nobody talked to it for a while. Wakes on the next connection |
| VM stopped | Nothing | No container has run for 60 s |

- **Memory back to the Mac:** `libkrun`'s free page reporting in *replace* mode (off by default, in 1.19.8 and 2.0). Measured by others: 3080 MB fell to 1065 MB in 2 s. File cache does not count as free, so our agent trims it on idle (`memory.reclaim`, then compaction); without that the saving is mostly lost.
- **Memory back to Windows:** WSL does it by itself (`autoMemoryReclaim`, on as `dropCache`). We never change `.wslconfig`: it holds for all the person's distributions.
- **The engine** gets a memory target (`GOMEMLIMIT`) and small build and download pools. The build cache has a size limit.
- **Limits follow the work:** the VM's ceiling is generous, as unused memory costs nothing; containers get limits from the run settings.
- **The disk** gives space back too: discard on, *Clean up* shows what goes first.

**Honest limit:** Postgres or Kafka need the memory they need. We can make everything *around* them nearly free, not them.

## 5. What makes it outstanding

1. **Wake on connection.** Our daemon holds the port on `localhost`. A sleeping or stopped container starts on the first connection, and the connection waits instead of failing.
2. **Containers with the service.** Start `orders` and its Postgres and Kafka come first, and are ready, not only started; when the last service that needs them ends, they sleep.
3. **Changed files are seen.** Mac file events do not reach the VM by themselves (measured by others). We watch the files already, so our agent passes the events on: live reload works.
4. **Everything in place:** start, stop, kill, pause, resume, restart, logs, shell, files, ports, limits, for one container, a group or all; each with one key and *undo* where possible. The backend has most of it for any engine.
5. **Snapshots of data:** save a database volume before a risky migration, bring it back with one click.
6. **Says why:** port taken by which program, image only for Intel, folder not shared, proxy or company certificate missing; with the fix as a button. Company proxy and certificates are passed on by themselves.
7. **Testcontainers and the terminal just work:** runs and terminals started by the app get `DOCKER_HOST`; outside the app nothing changes unless asked.

## 6. Per platform

**Mac (Apple silicon, macOS 14+).** A signed helper with the right `com.apple.security.hypervisor`; no administrator rights. `libkrun` ends the process with the VM, so it lives in a process of its own under our supervisor. The Docker socket comes over vsock into our folder. Folders are shared with virtio-fs, home by default; a folder outside is *refused with a reason*, not silently empty. Networking through a user-space stack first (`gvproxy`), as the kernel's shortcut (TSI) passes only plain internet sockets on the Mac. Intel Macs and macOS 13: the Virtualization framework, memory not returned, and we say so.

**Windows (10 2004 and 11).** `wsl --import` of our image as a distribution of our own, without a Start or Terminal entry. Switching WSL2 on the first time needs an administrator and a restart; the app explains and asks. One distribution is ended with `--terminate`, **never** `--shutdown`. All distributions share one VM, so a memory limit of ours holds only inside our own group of processes. Microsoft's documents do not say whether importing needs an administrator: to be tried. Projects on `C:` are slow through WSL; projects inside WSL are fast (§14.5 of the northstar).

**Linux.** Docker or Podman there: use it. Otherwise our engine without root, started on demand. It needs `newuidmap`, 65,536 sub-ids and cgroup v2; on some Ubuntu versions once an administrator step. Without cgroup delegation limits are ignored, and then we show that instead of a wrong number.

**Company computers.** Policy can forbid WSL, registries or hypervisors. Then: an engine on another machine, which works today.

## 7. The trial, before any product code

| # | Question | Good enough |
|---|---|---|
| T1 | Cold start on the Mac to a ready Docker API | 2 s wanted, 5 s limit (Colima with krunkit: 6 to 9 s, by others) |
| T2 | Second start of a container | under 300 ms |
| T3 | Our own part, idle | under 30 MB, 0 % processor; **nothing** when off |
| T4 | VM and engine with no container | under 250 MB, and gone after 60 s |
| T5 | Memory after a 2 GB container ends | within 150 MB of before, in 30 s |
| T6 | Postgres asleep | under 50 MB, awake in 200 ms |
| T7 | Maven build in a shared folder | at most 1.5 times the time on the Mac |
| T8 | Port to a container | over 5 Gbit/s |
| T9 | Intel image | starts and passes a Java and a Postgres check; speed told |
| T10 | Pull the plug during writes, 20 times | Postgres comes back each time |
| T11 | Compose, Testcontainers, `docker build` | unchanged projects work |

Same measures for OrbStack (on this Mac) and Kiri. T10 is a gate: others report that the flush to disk on the Mac is weaker than it should be. **If `libkrun` fails T1, T5 or T10,** we take the Virtualization framework with an early VM stop, and lose only the giving back while running.

**Order:** Mac first (this computer), Windows next (the product owner's machine), Linux in a VM. Then the ADR.

## 8. Building it, after a yes to the trial's result

- **B1 Host and image:** a trait `EngineHost` (get, start, stop, sleep, state, remove) beside today's `VmKind`; the image built by a script from pinned sources; download and hash through `core-fetch`; the Mac host.
- **B2 Sleep:** idle rules, memory back, wake on connection, start with the service.
- **B3 Windows and Linux hosts.**
- **B4 Screens:** engine page (state, memory, disk, one switch), sleep states in the list, snapshots, the reasons with buttons, removal without a trace. After `docs/ui.md`.
- **B5 Upkeep:** the same tests against every host; updates of engine and kernel.

## 9. Risks, said early

- **We become responsible for updates.** Docker's plain archives come without automatic security updates and are meant for testing. We pin, watch the security notes and offer updates in the app. This is lasting work.
- `libkrun` 2.0 is a week old and changed its interface; 1.19.8 is the way back.
- Containerd inside `dockerd` is still marked experimental; the switch goes back to two processes.
- Rosetta's future on the Mac is described differently by different sources; not depending on it is safer, but Intel images will be slower. QEMU was 5.6 times slower in one loop, by others.
- The kernel's licence needs a source offer with each release.

## 10. Sources (read 2026-12-25)

[libkrun](https://github.com/libkrun/libkrun), [memory back, PR 941](https://github.com/libkrun/libkrun/pull/941), [libkrunfw](https://github.com/libkrun/libkrunfw), [Mac VM memory measured](https://github.com/nagstaku/macos-container-vm-memory), [vmm-lab](https://github.com/florianPat/vmm-lab), [Apple container](https://github.com/apple/container), [WSL containers](https://blogs.windows.com/windowsdeveloper/2026/09/29/wsl-containers-now-generally-available/), [their API](https://wsl.dev/api-reference/), [WSL settings](https://learn.microsoft.com/en-us/windows/wsl/wsl-config), [embedded containerd](https://docs.docker.com/engine/daemon/embedded-containerd/), [Docker without root](https://docs.docker.com/engine/security/rootless/), [Podman service](https://docs.podman.io/en/latest/markdown/podman-system-service.1.html), [Kiri](https://github.com/libracoder/kiri), [FEX](https://github.com/FEX-Emu/FEX).

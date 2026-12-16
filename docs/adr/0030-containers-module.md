# ADR-0030: Containers module

- Status: Accepted
- Date: 2026-12-16
- Principles: lean by default; never assume one vendor; nothing runs unless asked; never touch what the IDE did not create

## Context
§14 asks for containers beside the JVM services: Postgres, Redis and the
like started from the IDE, grouped with services in run groups, with logs,
exec, ports, volumes and image pulls that cope with a corporate proxy and
CA. The engine must not be Docker Desktop by assumption: Linux uses Podman
or Docker Engine, macOS a small VM, Windows an engine inside WSL2, and a
VDI without nested virtualisation a remote engine. The VM must start only
when a container is needed and stop when none run. The exit criteria are a
Postgres/Redis container beside JVM services on Windows through WSL2
without Docker Desktop, and the VM stopping when no containers run.

## Decision
- **One built-in module, `mod-containers` (`dev.core.containers`,
  `containers.*`), on `bollard` 0.22 over the Docker API.** Podman, Docker
  Engine, Colima, OrbStack, Rancher Desktop and a remote engine all speak
  it, so there is one client and no per-engine code. bollard is built with
  `http`, `pipe` (Windows named pipes) and `ssl` with rustls and ring, so no
  system OpenSSL is needed.
- **Engine discovery, in order:** the `containers.engine` setting (a socket
  or URL, or `{host, tls: {ca, cert, key}}`); the host of the configured VM;
  `CONTAINER_HOST` / `DOCKER_HOST`; then the platform's sockets, Podman
  before Docker (rootless Podman, `/run/podman`, Docker; on macOS Colima,
  Podman machine, OrbStack and Rancher Desktop; on Windows the Podman and
  Docker named pipes). A configured engine is the only one tried. Each
  answer reports the engine kind, version, API version, OS, architecture
  and whether it is local.
- **Setup assistant** (`containers.engine.setup`): per-platform steps that
  name a free engine (Podman, Colima, Docker Engine inside WSL2) and the
  remote-engine settings for a VDI, never Docker Desktop.
- **The engine starts on demand and stops when idle, only if the IDE
  started it.** `containers.vm` names how: `podman-service` (a supervised
  `podman system service` on a private socket), `podman-machine`, `colima`
  (profile, CPUs, memory), `wsl` (a supervised `dockerd` inside a named WSL2
  distribution), or `command` (the team's own start and stop commands and
  host). `auto` picks what is installed; `none` never starts anything. A
  command that needs a container connects with permission to start; list,
  stop and group stop never start an engine. A watcher stops an engine the
  IDE started once no container has run for `containers.idle_stop_seconds`
  (default 300), and on daemon shutdown if none runs. Starts and stops are
  ledger events.
- **Profiles** are saved specs (`containers.profile.*`, projected into
  `containers_profiles`): image, command, env, secret env from the keychain,
  ports, volumes, caps, labels, group, `depends_on`, health and readiness
  (healthcheck, a port, or a log line, with a timeout), workdir, user,
  network and aliases. Start order is topological; cycles and missing
  dependencies are refused.
- **Lean, safe defaults.** Every container gets a memory cap (512 MB) with no
  extra swap, a CPU cap (1 CPU), an init process, and ports bound to
  127.0.0.1 unless a profile says otherwise.
- **Containers are known by labels and a fingerprint.** The IDE labels what
  it creates (`dev.core.containers.managed`, name, workspace, group,
  project, and a hash of the spec). Starting a profile reuses a container
  with the same hash, starts it if stopped, and recreates it if the spec
  changed. A container with the same name that the IDE did not create, or
  that belongs to another profile or workspace, is refused, never replaced.
- **Images** are pulled per policy (`missing`, `always`, `never`).
  Registry credentials live in the keychain under
  `containers/registry/<host>`; a pull is checked by inspecting the image
  afterwards, because an engine can end the stream without an error.
- **Errors explain the likely cause:** a certificate the engine or registry
  does not trust (the corporate CA, which belongs inside the VM), a proxy, an
  unreachable engine, a missing login, a port already in use, or no
  permission on the socket.
- **Compose:** a subset parsed in the module (`yaml-rust2`, with `<<`
  merges, `.env` and `${VAR}` interpolation with defaults and required
  forms): image, command, entrypoint, environment, env files, ports, volumes
  (named volumes become `<project>_<name>`), memory and CPU limits,
  healthchecks, `depends_on`, networks and aliases. `containers.compose.up`,
  `down`, `ps` and `import` (into a profile group). Services with only
  `build` are refused; other unsupported keys are listed, not silently
  dropped. We do not shell out to `docker compose`, which may not exist.
- **Run groups start containers first.** `run.group.start` calls
  `containers.group.start` for the group before the JVM services, so the
  database is ready before the services connect, and `run.group.stop`
  stops the JVMs first. A group may hold only containers. If the containers
  module is absent the run manager carries on without it.
- **Remote engines over TLS only.** `https`/`tcp` with TLS needs a CA,
  client certificate and key, and missing files are named. SSH engine URLs
  are refused with a hint to forward the socket instead: bollard has no SSH
  transport, and a shell-out would hide the error.
- `exec` runs a command attached, with a timeout and a 4 MB output cap; an
  interactive terminal waits for the UI. `inspect` hides env values whose
  names look like passwords, secrets, tokens, keys or credentials.

## Testing
- Unit tests: spec validation, engine names, the create body, start order,
  engine candidates, VM plans, compose interpolation and parsing.
- A fake engine in the tests speaks the Docker API over a Unix socket
  (versioned paths, containers that bind real loopback ports, healthchecks
  that turn healthy, a crashing image, exec with the HTTP upgrade, pulls that
  need a login or fail through a proxy, networks and volumes). Through the
  kernel: profiles, reuse and recreate, refusing foreign containers, logs,
  exec, stats, compose up/ps/down/import, a run group of a container and a
  real JVM service (and a containers-only group), and the engine started on
  demand by a `command` VM and stopped after an idle second.
- Remote engine: an OpenSSL server with a generated CA requiring client
  certificates; mTLS answers, a wrong CA and a stranger's certificate are
  refused, missing files are named, and `https` without TLS is refused.
- A read-only check against a real engine (`real_engine`, run with
  `CONTAINERS_TEST_HOST`): engines, info, list and images on Docker Engine
  29.10.1 (API 1.57). Pulling images and running containers on a real engine
  was not done in the build environment.

## Consequences
- Any Docker-API engine works, and teams keep their licensing choice.
- The engine costs nothing while no container runs, if the IDE started it.
- Not checked yet: Windows with WSL2, macOS with Colima or Podman machine,
  real Podman, real pulls and container runs, a corporate CA inside the VM.
- Deferred: an interactive exec terminal (UI), SSH engines, compose `build`,
  profiles and secrets, image builds, a containerised Kafka broker or
  Redpanda.

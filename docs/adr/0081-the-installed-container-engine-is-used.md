# ADR-0081: The container engine that is installed is used, ours is not built now

Status: accepted (2026-12-25)

## Context

The IDE speaks the Docker API to an engine that is already there. Phase U6b
asked whether it should bring its own, so that nothing has to be installed.
A small VM with Docker's open-source engine was tried on a Mac against
OrbStack and Podman (`docs/containers-plan.md` §7a to §7c). It was better than
Podman overall and level with OrbStack in everyday work, but slower for heavy
Intel images, for first reads of many shared files and on ports.

## Decision

The IDE looks for an installed engine (OrbStack, Podman, Docker) and uses it.
We do not build an engine of our own now. The trial's results, scripts and
library patch are kept as the benchmark.

## Consequences

- No VM, disk image or patched library to maintain, and no size added.
- A machine without any engine needs one installed before containers work.
- Windows was the case where ours could matter most and was not measured. A
  clear gain there over Podman, by the proposed pass mark in §7d, opens this
  decision again.

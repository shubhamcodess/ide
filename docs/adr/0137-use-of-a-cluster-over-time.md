# 0137 — Use of a cluster over time

Date: 2026-12-29. Status: accepted. Builds on 0088 (Kubernetes through `kubectl`).

## Context

Agents saw state, limits, logs and events of a cluster, but not what its pods use.
Whether a pod was killed by a slow leak or a spike is told by the minutes before.
Kubernetes answers `top` with the present only and keeps nothing.

## Decision

- `kube.usage` joins `kubectl top pods --containers` with requests, limits and the
  end of the container before. The past comes from the first of these that has it:
  1. **Google Cloud Monitoring**, when the connection or a machine of the cluster names a
     Google project. It is asked in the language of Prometheus. The token comes from
     `gcloud auth print-access-token`, goes to `monitoring.googleapis.com` only, and is
     not kept, logged or shown to an agent.
  2. **A Prometheus in the cluster**, found by the name and port of its service or named
     by the caller, read with `kubectl get --raw` through the service proxy. Only the
     path `query_range` can be asked.
  3. **What the IDE measured itself**: the open Kubernetes panel measures anyway; after
     a question it goes on once a minute for 30 minutes. In memory, for one hour.
- Settings `kube.usage.outside` (1 and 2) and `kube.usage.keep_minutes` (3).
- The agent's tool `kube_usage` adds the events of the pods, all in UTC.

## Consequences

- Nothing is installed in a cluster, and nothing is changed there.
- Amazon CloudWatch, Azure Monitor and Datadog are not asked; a Prometheus behind its
  own sign-in is not reached.
- Peaks shorter than the measuring step stay unseen; OOMKilled still tells of them.

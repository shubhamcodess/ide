# ADR-0090: The keys of manifests, workflows and OpenAPI are built in

Status: accepted (2026-12-26)

## Context

Editors help in such files by JSON Schema fetched from a public catalogue. A
schema of all Kubernetes kinds is several megabytes, the validator is one more
dependency, and which file was opened is told to a server.

## Decision

1. **Our own short lists**, as Compose files have had: one text file for each
   (`kube.keys`, `workflow.keys`, `openapi.keys`, 48 KB together), with the name,
   the kind of value, the choices and one plain sentence for each key. Read when
   the first such file is open.
2. **Known by content, not by name**: `apiVersion` and `kind`, `on` and `jobs`,
   `openapi` or `swagger`. Several documents in a file are read one by one.
3. **Said carefully.** A misspelt key, a wrong kind of value and a missing key are
   told only where the list is complete. A kind that is not known (a custom
   resource) is left alone, and so are templates with `{{ }}`.
4. **Help on a key** comes from the same list, by the command `doc.about`.

## Consequences

- Nothing is fetched and nothing told to anyone; it works offline.
- New fields of Kubernetes have to be added by hand.
- Schemas a project brings itself are not read yet.

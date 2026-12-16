# ADR-0026: Plugin API 1.5, module-to-module calls with agent attribution

- Status: Accepted
- Date: 2026-12-16
- Principles: one ledger; every agent action attributed; permissions in the manifest

## Context
Phase 6 needs one module to drive another: the git agent runs `git.*`
steps, and a commit draft reads `git.diff` and `git.commit_template`. §15.3
asks that every agent action land in the ledger as `actor: agent:<id>`, and
the plan's steps must share one correlation id so a plan can be read back as
a unit. Until now a module could only be called from the API or the UI.

## Decision
- **Calls through the host.** `ModuleContext::invoke(command, params)` calls
  another module's command. The caller must list it (or a `prefix.*`
  pattern) in its manifest's new `permissions.commands`; anything else is
  `PermissionDenied`. The called module is activated lazily as usual.
- **Attribution.** `ModuleContext::invoke_as(Attribution { agent, corr },
  ...)` runs the call on behalf of an agent. The host keeps the attribution
  in a task-local frame (`plugin_sdk::calls`), and the kernel's ledger
  writer reads it: every event the called module records inside that call
  gets `actor = agent:<agent>` and `corr = <corr>`, with no change to the
  called module. Without an attribution the actor is `plugin:<caller id>`.
  Agent ids are checked (`[a-z0-9._-]`, at most 64 characters).
- **Depth limit.** Nested calls stop at depth 8 with an error, so a cycle
  between modules cannot run away.
- **Settings folder.** `ModuleContext::data_dir("settings")` gives the
  read-only settings folder, where org-managed files such as instruction
  files live; a module still needs `settings:read` in `permissions.fs`.
- **Version.** The API is 1.5. `permissions.commands` defaults to empty in
  manifest files, so 1.x manifests still load. Built-in modules that build
  their manifest in code list the new field.

## Consequences
- The git module stays unaware of agents; its ledger rows say who asked.
- A module's reach into others is visible in its manifest and reviewed like
  any other permission.
- Calls are in-process and synchronous from the caller's view; a long
  command blocks only the calling task.

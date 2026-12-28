# 0126. Connecting and signing in to clusters from a session

Status: accepted, 2026-12-28. Builds on ADR-0101 and ADR-0125.

## Why

Nobody should have to leave the talk to add a cluster or to sign in again when a sign-in has run out.

## What

- `kube_connect` looks into a kubeconfig, or runs the command that fetches one, and saves the connection.
  The person sees the whole command and is asked each time. A command that holds a password, token or key is
  refused. The kubeconfig stays in a file of the IDE; the agent never sees what is in it.
- `kube_sign_in` types a command that only signs in, from a short list and `ai.tools.sign_in_commands`, into a
  terminal that the person sees. It waits, tries the cluster and tells the agent whether it holds. What the
  terminal printed is not handed on, since some programs print codes.
- When a cluster says that the sign-in has run out, the answer of each `kube_` tool says what to do next.
- There is no tool that changes a cluster. The skill `kubernetes` has the agent propose the command, which goes
  through `terminal_run` and its question.

## Left

Tools for restart, scale and apply with a preview; sign-ins of other programs without a setting.

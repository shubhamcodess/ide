# 0133. What the IDE brings for agents

Status: accepted, 2026-12-28. Builds on ADR-0129 (for whom), ADR-0130 (instructions) and ADR-0131 (hooks).

## Why

An agent in this app knows no more than in a terminal unless someone writes instructions and hooks. Few do, and what
they write is a shell script that works on one system and guesses what the IDE already knows.

## What

- **A catalogue in the app,** `ready.rs`: nine hooks and seven instructions. Each says what it does, hooks also what
  they cost. The settings `ai.ready.hooks` and `ai.ready.instructions` hold only what differs from the usual, so a
  better usual reaches everybody. An organisation can lock both.
- **On by themselves:** no forced push and no rewriting of shared branches, a question before production is touched, no
  secrets in files and commits, and the instruction to use the tools of the IDE. All others are off until chosen.
- **Checks in Rust, not scripts.** They call the modules through the plugin contract: Git, language servers, tests,
  Kubernetes. They work the same on each system, for Java and Kotlin, and start nothing while they are off.
- **A command is read as a shell reads it** (`shell_words.rs`): lists, pipes, substitution, `sh -c`, `sudo`, `cd`,
  heredocs. This holds an agent that acts in good faith. It is no wall against one that hides what it does.
- **Refuse or ask.** What cannot be taken back for others is refused (a forced push to a shared branch, a key in a
  commit). What may be right is asked (one's own branch, production, a word that only looks like a password).
  Production is what is named so or marked so in the app. What is found never repeats the secret.
- **After a change** a file is formatted in the lines that changed only, then looked at for errors, then the tests
  named after it or that speak of it are run, 25 classes at most. What is wrong goes back to the agent as with one's
  own hooks, a few times at most.
- **Instructions with facts** are read from the build and the code when they are told: versions, modules, Lombok, test
  libraries, the Spring version, which service calls or listens to which. What cannot be read is left out. They are
  kept for five minutes or until a build file changes, and take eight seconds at most.
- **A layer of their own** between the organisation and the person: one's own with the same heading takes its place.
  None can be deleted, but each can be copied into one's own.
- **They count less in the list of runs:** a check that found nothing is not written down.

## Limits

Steps an agent takes without asking anyone (Codex, Bob) are held only as far as ADR-0131 says. Kotlin versions are
found where builds usually name them, not where a script computes them. Calls between services are matched by path and
by the name of the client, so two services with the same path are both named. Tried with made-up agents, language
servers and test runners; not with real ones.

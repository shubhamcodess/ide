# ADR-0117: The parts of a swarm are tried together, and a plan is not used up

- Status: accepted
- Date: 2026-12-27
- Builds on: ADR-0115 (several agents on one task), ADR-0116 (model, check and review)

## Context

Each part of a swarm is checked alone. Two parts can both be right and not go
together: they change the same lines, or one counts on what the other took
away. So far this showed only once they were in the person's own files. And a
swarm can use up the plan of an account within an hour, so that nothing is
left for the person's own sessions.

## Decision

1. **Try together.** What is ready is merged, in the order of the plan, on a
   branch of its own (`agents/together-…`) in a copy of its own, one for each
   repository. It begins at the commit the person is on; changes that are not
   committed are not in it. The person's files and branch are not touched.
2. A part that changed the same lines as one before it is left out and named;
   the others go on. So one sees everything that does not go together at once.
3. The checks of the parts are run there once more, each command once, by the
   app itself. All are run, also after one fails.
4. What came of it is one line below the parts: go together, or which part
   clashes and which check fails. From there one compares all of it, opens the
   copy as a project to run and debug it, or has it mended: the agent that
   leads is told what failed. That is a message of the person, sent on a click,
   since it costs.
5. When a part goes on, the line says that it is out of date. When the last
   part is brought in, copy and branch go away by themselves. A copy with
   changes that are not committed stays, and so does a branch with commits
   that are not ours.
6. **A share of the plan.** From 90 percent on (`ai.swarm.usage`; 0 for no
   limit; an organisation can lock it) no new part is begun with an account.
   What is at work ends, with its check and its review: to stop it in the
   middle would waste what it cost. The part says how much is used and when
   the limit begins anew; then it goes on by itself, or before when the person
   says so. The agent that leads cannot say so.
7. Only what the maker's own program tells counts. An account that tells
   nothing is not held back. The fullest limit counts, also one that is for
   another model: we cannot know which one a part will use.

## Consequences

- Trying costs no tokens, only the time of the checks.
- To know how much is used, the program of an account may be started a little
  before its part is.
- While a part is held, the app looks again when the limit begins anew, or
  after half an hour at most, since a computer may have slept.
- Skills named for a part come with the skills (U7g).

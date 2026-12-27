# ADR-0115: Several agents on one task

- Status: accepted
- Date: 2026-12-27
- Builds on: ADR-0093 (accounts), ADR-0094 (sessions), ADR-0101 (tools of the IDE)

## Context

A larger task has parts that can be done apart from each other. Agents can do
them at the same time, but not in the same folder: they would overwrite each
other, and nobody could say who changed what. The vendors' own sub-agents work
only within their own product and are not seen by the person.

## Decision

1. **No agent of ours.** Any session can be switched to lead a team. Its agent
   then gets four more tools from our server: `propose_plan`, `check_workers`,
   `message_worker`, `get_result`; without the switch they are not listed. The switch is off
   at first, and a setting that an organisation can lock forbids it.
2. **The person agrees to the plan.** The lead proposes parts with a name, a
   brief, what they come after, and an agent for each. Before the yes, another
   agent can be chosen for a part, and a part can be left out.
3. **Plain code coordinates** (`swarm.rs`): it starts the parts in their order,
   a few at once, tells the lead when they are done or one failed, and stops a
   part that takes too long. The lead ends its turn meanwhile, so waiting costs
   nothing.
4. **Each part has a copy of the repository** (a Git worktree beside it) on a
   branch of its own, and a session below the lead's. A part that comes after
   others starts from their branches merged. When it ends, the coordinator
   commits what it changed; hooks of the repository run as always.
5. **Nothing reaches the person's branch by itself.** They read a part and
   bring it in with one click, as a merge or as changes not yet committed.
   Conflicts go to the conflict editor. Putting a part away keeps its branch.
6. **A restart does not go on spending.** What worked when the program was
   closed stands still until the person says to go on.
7. The rules for accounts hold: where an account may not work, neither may its
   copies; the check looks at the repository, not only at the copy.

## Consequences

- Copies take disk space and have no build output at first; the first build of
  a part is slower.
- Parts begin at the last commit. Changes that are not committed are not in
  them; the question for the plan says so.
- A lead that gives parts touching the same files makes conflicts. It is told
  to avoid it; the person sees the conflict before anything is lost.
- Tests run by the IDE, a review by another agent, and usage as a limit come
  in part 2.

# ADR-0116: A swarm gives each part its model, a check and a review

- Status: accepted
- Date: 2026-12-27
- Builds on: ADR-0115 (several agents on one task), ADR-0110 (the quickest model)

## Context

In the first form every part went to the usual model of an account, and a part
counted as done as soon as its agent said so. Small work does not need the
best model, and the one who wrote code is a poor judge of it. The product
owner asked for an agent and a model for each part, one for writing and one
for reviewing, and for the name *Swarm*.

## The walk of a developer

1. **Switch it on.** *Swarm* below the message box; its hint says what it does.
2. **Say the task** in one's own words. The agent that leads reads the code.
3. **Look at the plan.** Each part has a title, what its agent is told, how
   heavy it is, who does it with which model, and the command that checks it.
   All of it can be changed there, and a part can be left out. One line below
   says who reviews, with which model, or that nobody does.
4. **Start, and go on with one's own work.** Each part goes through the same
   steps in a copy of its own: *writes, checks, in review, mends*. The list
   above the message box says at which step each one is, and who asks something.
5. **What fails goes back by itself.** The output of a failed check, or what
   the reviewer wants, goes to the agent that wrote the part, a few times at
   most. Only then the person hears of it.
6. **Look at the result.** A part that is ready says whether its check passed
   and what the review said. Its changes are one click away.
7. **Bring in** one part, or all that are ready in their order.

## Decision

1. The lead says of each part whether it is `small`, `usual` or `hard`. For
   each of the three, and for the review, the settings name an account and a
   model. Without settings: the lead's account; the quickest model for what is
   small; the lead's own model for the rest and for the review. The plan shows
   what came of it, and the person has the last word.
2. The lead may name a command for a part that shows whether it works. The
   person sees and can change it in the plan; their yes is the permission to
   run it. The app runs it in the part's copy, not the agent, so its result
   cannot be made up. It is a supervised job that ends with the part's time.
3. The review is a session of its own, in the same copy, with the brief, the
   changes and the result of the check. It is told not to change files; what
   it changes with the app's knowledge is undone. It ends with a line
   `VERDICT: ok` or `VERDICT: changes`. The same session looks again after a
   repair, so it knows what it asked for.
4. A part goes back at most `ai.swarm.rounds` times (2). After that a failing
   check makes the part *failed*, and those after it wait. A reviewer who still
   wants more does not stop the others: the part is done, marked *to look at*.
5. Nothing is checked or reviewed twice at the same commit.
6. The feature is called *Swarm* everywhere: labels, commands (`ai.swarm.*`),
   settings (`ai.swarm.*`) and the group of its tools (`swarm`).

## Consequences

- A review costs a session for each part. It can be switched off in the plan
  and in the settings, and an organisation can lock either.
- The quickest model is found in what the makers say of their models
  (ADR-0110); where they say nothing, small parts get the account's usual one.
- A check needs what the project needs (a JDK, a database). One that cannot
  run looks like one that fails; its output says why.

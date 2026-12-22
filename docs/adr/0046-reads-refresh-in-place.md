# ADR-0046: Reads refresh in place

- Status: accepted
- Date: 2026-12-22

## Context

Views read from the daemon again after each action, when files change outside
the app and when the window gets the focus. The framework's own resources take
the whole panel out of the page while they read again. Panels blinked, lists
lost their place and could stay empty until the next scroll, and *Keep* or
*Revert* rebuilt the difference twice.

## Decision

1. Views read with `createRead` (`app/ui/src/core/read.ts`), never with
   `createResource`. The last answer stays until the next one is there.
2. A new answer is settled against the last one: every part that says the same
   stays the very same object. An answer without news changes nothing at all.
3. Rows with something to press use `Rows` (by key); long lists use
   `VirtualList`, which keeps the rows that are still in view.
4. A difference is updated in its editors (`showDiff`). It is built anew only
   when it is another difference, another layout or another kind.
5. A tick or a *Keep* shows at once and goes back if Git refuses.

## Consequences

- A refresh costs one comparison of plain data and touches only what differs.
- A view has to say itself that it is loading the first time: nothing hides it.
- What a read returns belongs to the reader and is not changed by others.

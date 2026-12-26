/**
 * Something read from the daemon for a small part of a view.
 *
 * `createResource` makes the nearest `Suspense` take its whole content out of
 * the window while it loads, and whatever scrolled there is at its top again.
 * This leaves the view alone: until the answer is there it says `undefined`,
 * and while it reads again it keeps what it had.
 */
import { type Accessor, createEffect, createMemo, createSignal, on, onCleanup } from "solid-js";

export function loaded<Q, T>(
  /** What is asked for; nothing is read for `null`. */
  of: () => Q | null | undefined,
  read: (q: Q) => Promise<T>,
): Accessor<T | undefined> {
  const [got, setGot] = createSignal<T>();
  // The same question in a new object is no new question.
  const asked = createMemo(of, undefined, {
    equals: (a, b) => JSON.stringify(a) === JSON.stringify(b),
  });
  createEffect(
    on(asked, (q) => {
      let here = true;
      onCleanup(() => {
        here = false;
      });
      if (q == null) return void setGot(undefined);
      read(q).then(
        (x) => here && setGot(() => x),
        () => here && setGot(undefined),
      );
    }),
  );
  return got;
}

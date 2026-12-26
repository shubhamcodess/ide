import { createRoot, createSignal } from "solid-js";
import { expect, test } from "vitest";
import { loaded } from "../kit/loaded";

const soon = () => new Promise((r) => setTimeout(r));

test("the same question is asked once, and the old answer stays until the new one", async () => {
  const [q, setQ] = createSignal<{ a: number } | null>({ a: 1 });
  const asked: number[] = [];
  let go: (() => void) | undefined;
  const { got, end } = createRoot((end) => ({
    end,
    got: loaded(q, async (x) => {
      asked.push(x.a);
      if (x.a === 2) await new Promise<void>((r) => (go = r));
      if (x.a === 4) throw new Error("gone");
      return x.a * 10;
    }),
  }));
  expect(got()).toBeUndefined();
  await soon();
  expect(got()).toBe(10);
  setQ({ a: 1 });
  await soon();
  expect(asked).toEqual([1]);
  setQ({ a: 2 });
  await soon();
  expect(got()).toBe(10);
  // An answer that comes too late is not taken.
  setQ({ a: 3 });
  await soon();
  go?.();
  await soon();
  expect(got()).toBe(30);
  setQ({ a: 4 });
  await soon();
  expect(got()).toBeUndefined();
  setQ(null);
  await soon();
  expect(got()).toBeUndefined();
  end();
});

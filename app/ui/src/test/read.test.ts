import { createRoot, createSignal } from "solid-js";
import { expect, it } from "vitest";
import { createRead, settle } from "../core/read";

it("keeps every part that did not change", () => {
  const a = {
    list: [
      { path: "x", n: 1 },
      { path: "y", n: 2 },
    ],
    up: new Set(["s"]),
  };
  expect(settle(a, structuredClone(a))).toBe(a);
  const b = settle(a, {
    list: [
      { path: "new", n: 0 },
      { path: "x", n: 1 },
      { path: "y", n: 3 },
    ],
    up: new Set(["s"]),
  });
  expect(b.list[1]).toBe(a.list[0]);
  expect(b.list[2]).toEqual({ path: "y", n: 3 });
  expect(b.up).toBe(a.up);
  expect(settle([1, 2], [1])).toEqual([1]);
  expect(settle({ a: 1 }, { b: undefined } as object)).toEqual({ b: undefined });
});

it("shows the last answer while it reads again, and only the newest question's", async () => {
  await createRoot(async (dispose) => {
    const [ask, setAsk] = createSignal(1);
    const waits: ((v: { n: number }) => void)[] = [];
    const [r, { mutate }] = createRead(
      ask,
      () => new Promise<{ n: number }>((ok) => waits.push(ok)),
    );
    const next = () => new Promise((ok) => setTimeout(ok));
    expect([r(), r.state]).toEqual([undefined, "pending"]);
    waits[0]?.({ n: 1 });
    await next();
    const first = r();
    expect([first, r.state]).toEqual([{ n: 1 }, "ready"]);
    setAsk(2);
    setAsk(3);
    expect([r(), r.state]).toEqual([first, "refreshing"]);
    waits[2]?.({ n: 1 });
    await next();
    waits[1]?.({ n: 9 });
    await next();
    expect(r()).toBe(first);
    mutate(() => ({ n: 4 }));
    expect(r()).toEqual({ n: 4 });
    dispose();
  });
});

it("keeps what it had when a read fails", async () => {
  await createRoot(async (dispose) => {
    let bad = false;
    const [r, { refetch }] = createRead(async () => {
      if (bad) throw new Error("gone");
      return 1;
    });
    await new Promise((ok) => setTimeout(ok));
    bad = true;
    await refetch();
    expect([r(), r.error.message, r.state]).toEqual([1, "gone", "errored"]);
    dispose();
  });
});

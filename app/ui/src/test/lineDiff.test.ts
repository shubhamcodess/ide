import { expect, it } from "vitest";
import { diffLines } from "../editor/lineDiff";

const lines = (s: string) => s.split("");
/** Applies the edits: what is left out of them must be the same on both sides. */
function check(a: string[], b: string[]) {
  const edits = diffLines(a, b);
  const out: string[] = [];
  let i = 0;
  let j = 0;
  for (const e of edits) {
    expect(e.a[0] - i).toBe(e.b[0] - j);
    out.push(...a.slice(i, e.a[0]), ...b.slice(...e.b));
    [i, j] = [e.a[1], e.b[1]];
  }
  out.push(...a.slice(i));
  expect(out).toEqual(b);
  return edits;
}
const cost = (e: ReturnType<typeof diffLines>) =>
  e.reduce((n, x) => n + x.a[1] - x.a[0] + x.b[1] - x.b[0], 0);

it("finds the smallest change", () => {
  expect(check(lines("abc"), lines("abc"))).toEqual([]);
  expect(check(lines("ab"), lines("a"))).toEqual([{ a: [1, 2], b: [1, 1] }]);
  expect(check([], lines("xy"))).toEqual([{ a: [0, 0], b: [0, 2] }]);
  // No line occurs once here, so there is nothing to anchor on.
  expect(cost(check(lines("aabbaabb"), lines("aababb")))).toBe(2);
});

it("turns one list into the other, whatever they are", () => {
  let seed = 3;
  const rnd = (n: number) => {
    seed = (seed * 1103515245 + 12345) & 0x7fffffff;
    return (seed >> 8) % n;
  };
  for (let k = 0; k < 600; k++) {
    const make = (n: number, kinds: number) =>
      Array.from({ length: rnd(n) }, () => String(rnd(kinds)));
    const kinds = [2, 5, 40][k % 3] ?? 2;
    check(make(40, kinds), make(40, kinds));
  }
});

it("is quick on a large file and on two that share nothing", () => {
  const a = Array.from({ length: 50_000 }, (_, i) => (i % 3 ? `line ${i}` : "}"));
  const b = a.flatMap((l, i) => (i % 500 === 7 ? [`${l}!`, "}"] : i % 700 === 9 ? [] : [l]));
  const from = performance.now();
  expect(check(a, b).length).toBeGreaterThan(150);
  check(
    a.map(() => "x"),
    b.map(() => "y"),
  );
  expect(performance.now() - from).toBeLessThan(3000);
});

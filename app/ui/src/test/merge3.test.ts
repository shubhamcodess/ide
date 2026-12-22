import { expect, it } from "vitest";
import { hasMarkers, linesOf, merge3, placeIn, rebuildWith } from "../editor/merge3";

const run = (b: string, m: string, t: string) => {
  const r = merge3(linesOf(b), linesOf(m), linesOf(t));
  return { text: r.lines.join("\n"), kinds: r.regions.map((x) => x.kind), regions: r.regions };
};

it("merges what only one side changed", () => {
  const r = run("a\nb\nc\nd\ne\n", "A\nb\nc\nd\ne\n", "a\nb\nc\nd\ne\nf\n");
  expect(r.text).toBe("A\nb\nc\nd\ne\nf\n");
  expect(r.kinds).toEqual(["mine", "theirs"]);
});

it("leaves a real clash as it was, with both sides' lines", () => {
  const r = run("a\nb\nc\n", "a\nx\ny\nc\n", "a\nz\nc\n");
  expect(r.text).toBe("a\nb\nc\n");
  expect(r.regions).toEqual([
    { kind: "clash", base: [1, 2], mine: [1, 3], theirs: [1, 2], result: [1, 2] },
  ]);
});

it("takes the same change once", () => {
  expect(run("a\nb\nc", "a\nB\nc", "a\nB\nc")).toMatchObject({ text: "a\nB\nc", kinds: ["same"] });
});

it("treats changes that touch, and two inserts at one place, as a clash", () => {
  expect(run("a\nb\nc\nd\n", "a\nB\nc\nd\n", "a\nb\nC\nd\n").kinds).toEqual(["clash"]);
  expect(run("a\nd\n", "a\nb\nd\n", "a\nc\nd\n").kinds).toEqual(["clash"]);
});

it("keeps the places right after lines were added and removed", () => {
  const r = run("1\n2\n3\n4\n5\n6\n7\n8", "0\n1\n2\n3\n5\n6\n7\n8", "1\n2\n3\n4\n5\n6\n7\n8!");
  expect(r.text).toBe("0\n1\n2\n3\n5\n6\n7\n8!");
  expect(r.regions[2]).toMatchObject({ base: [7, 8], mine: [7, 8], result: [7, 8] });
});

it("handles files that begin empty, and deletions against edits", () => {
  expect(run("", "a\nb\n", "c\n").kinds).toEqual(["clash"]);
  expect(run("a\nb\nc\n", "a\nc\n", "a\nB\nc\n").kinds).toEqual(["clash"]);
});

it("agrees with a plain merge on many made-up files", () => {
  // Each side changes lines of its own: nothing may clash and nothing may be lost.
  let seed = 7;
  const rnd = (n: number) => {
    seed = (seed * 1103515245 + 12345) & 0x7fffffff;
    return seed % n;
  };
  for (let k = 0; k < 200; k++) {
    const n = 30;
    const base = Array.from({ length: n }, (_, i) => `line ${i}`);
    const pick = Array.from({ length: n }, (_, i) => (i % 3 ? 0 : rnd(3)));
    const op = pick.map(() => rnd(3));
    const apply = (who: number[]) =>
      base.flatMap((l, i) =>
        !who.includes(pick[i] ?? 0)
          ? [l]
          : op[i] === 0
            ? []
            : op[i] === 1
              ? [`${l}!`]
              : [l, `+${i}`],
      );
    const r = merge3(base, apply([1]), apply([2]));
    expect(r.regions.some((x) => x.kind === "clash")).toBe(false);
    expect(r.lines).toEqual(apply([1, 2]));
  }
});

it("finds the places again in an answer given before", () => {
  const m = merge3(
    linesOf("a\nb\nc\nd\ne\nf"),
    linesOf("a\nx\nc\nd\ne\nF"),
    linesOf("a\nz\nc\nd\ne\nf"),
  );
  const at = (answer: string) => placeIn(m, linesOf(answer)).map((r) => r.result);
  expect(at("a\nx\nz\nc\nd\ne\nF")).toEqual([
    [1, 3],
    [6, 7],
  ]);
  expect(at("a\nc\nd\ne\nF")).toEqual([
    [1, 1],
    [4, 5],
  ]);
  expect(at("a\nb\nc\nd\ne\nF")).toEqual([
    [1, 2],
    [5, 6],
  ]);
});

it("knows the marks, and files a tool writes", () => {
  expect(hasMarkers("a\n<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> b\n")).toBe(true);
  expect(hasMarkers("a <<<<<<< b\n=======\n")).toBe(false);
  expect(rebuildWith("app/package-lock.json")).toBe("npm install --package-lock-only");
  expect(rebuildWith("src/A.java")).toBeUndefined();
});

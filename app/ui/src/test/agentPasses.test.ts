import { expect, test } from "vitest";
import { passAt, passesOf } from "../core/agentPasses";
import type { Step } from "../core/agentText";

const said = (n: number, who: string, text: string, more = {}) =>
  ({ kind: "said", who, n, at: n, until: n, rev: n, text, ...more }) as unknown as Step;

test("each message of the person is a pass, with how its answer begins", () => {
  expect(
    passesOf([
      said(1, "person", "Draw\n it"),
      said(2, "thought", "hm"),
      said(3, "agent", "## Done\n\nIt is in `a.png`."),
      said(4, "agent", "More"),
      said(5, "person", "", { pictures: [{}] }),
    ]),
  ).toEqual([
    { n: 1, words: "Draw it", answer: "Done It is in a.png." },
    { n: 5, words: "What you attached", answer: "" },
  ]);
});
test("one reads the last pass that began above", () => {
  const tops = [
    { n: 1, top: -900 },
    { n: 5, top: 100 },
    { n: 9, top: 700 },
  ];
  expect(passAt(tops, 200)).toBe(5);
  expect(passAt(tops, -1000)).toBe(1);
  expect(passAt([], 1)).toBeUndefined();
});

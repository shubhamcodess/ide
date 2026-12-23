import { describe, expect, it } from "vitest";
import { blocks, pieces } from "../kit/markdownText";
import { type Pull, parts, pullRef, type RepoPulls, waits } from "./pulls";

const pull = (number: number, more: Partial<Pull> = {}) =>
  ({
    number,
    title: `T${number}`,
    author: "bo",
    head: "x",
    updated: `2026-01-0${number}`,
    state: "open",
    ...more,
  }) as Pull;
const repo = (name: string, pulls: Pull[], total = pulls.length) =>
  ({ server: "github.com", repo: name, root: `/${name}`, pulls, total }) as RepoPulls;

describe("pull requests", () => {
  it("stand in the part that says what they want", () => {
    const all = parts(
      [
        repo("a/pay", [pull(1, { asked: true }), pull(3, { own: true, given: true })], 80),
        repo("a/stock", [pull(2)]),
      ],
      "",
    );
    expect(all.map((p) => [p.id, p.rows.map((r) => r.number), p.total])).toEqual([
      ["asked", [1], 1],
      ["own", [3], 1],
      ["given", [], 0],
      ["all", [3, 2, 1], 81],
    ]);
    expect(parts([repo("a/pay", [pull(1), pull(2)], 80)], "pay #2")[3]).toMatchObject({ total: 1 });
  });
  it("say the most pressing thing", () => {
    expect(waits(pull(1, { clash: true, checks: "fail" })).text).toBe("conflicts");
    expect(waits(pull(1, { decision: "approved", checks: "running" })).text).toBe("checks running");
    expect(waits(pull(1)).text).toBe("waits for review");
  });
  it("open by number or link", () => {
    expect(pullRef("#12")).toEqual({ number: 12 });
    expect(pullRef(" 12 ")).toEqual({ number: 12 });
    expect(pullRef("a/pay#12")).toEqual({ number: 12, repo: "a/pay" });
    expect(pullRef("https://github.com/a/pay/pull/12/files#diff-1")).toEqual({
      number: 12,
      repo: "a/pay",
      server: "github.com",
    });
    for (const no of ["retry 12", "https://github.com/a/pay/issues/12", ""])
      expect(pullRef(no)).toBeNull();
  });
});

describe("text from a server", () => {
  it("is read into blocks, without HTML and comments", () => {
    expect(
      blocks(
        "## Why\n<!-- say why -->\nOne\ntwo <b>x</b>\n\n- [x] done\n  - [ ] open\n1. first\n\n```java\n<a>\n```\n> q\n---",
      ),
    ).toEqual([
      { kind: "head", level: 2, text: "Why" },
      { kind: "para", text: "One\ntwo x" },
      { kind: "item", depth: 0, mark: "•", text: "done", done: true },
      { kind: "item", depth: 1, mark: "•", text: "open", done: false },
      { kind: "item", depth: 0, mark: "1.", text: "first" },
      { kind: "code", text: "<a>" },
      { kind: "quote", text: "q" },
      { kind: "line" },
    ]);
  });
  it("links only to the web, and leaves names with underscores alone", () => {
    expect(
      pieces("see [it](https://x.y/z), `a*b*`, **now** some_long_name https://x.y.").map((p) => [
        p.kind,
        p.text,
      ]),
    ).toEqual([
      ["text", "see "],
      ["link", "it"],
      ["text", ", "],
      ["code", "a*b*"],
      ["text", ", "],
      ["bold", "now"],
      ["text", " some_long_name "],
      ["link", "https://x.y"],
      ["text", "."],
    ]);
    expect(pieces("[x](javascript:alert)")).toEqual([
      { kind: "text", text: "[x](javascript:alert)" },
    ]);
  });
});

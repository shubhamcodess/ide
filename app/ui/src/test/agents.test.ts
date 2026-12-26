import { ChangeSet, Text } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import { agentPrefsFrom, USUAL } from "../core/agentPrefs";
import {
  barsOf,
  beginOf,
  type Did,
  fits,
  inOrder,
  joinSteps,
  type Session,
  type Step,
  stateWord,
  stepOf,
  windowOf,
} from "../core/agentText";
import { cutMiddle } from "../core/askAgent";
import { findQuote, ownEdit } from "../editor/agentCode";
import { shownSteps } from "../views/agentSteps";
import { counts } from "../views/agents";
import { idFor, listOf } from "../views/agentsPage";

const MIN = 60_000;
const session = (more: Partial<Session>): Session => ({
  chat: "c1",
  agent: "claude",
  root: "/work/shop",
  title: "Repair the total",
  created: 0,
  used: 0,
  parent: null,
  at: null,
  turns: 1,
  running: false,
  state: "done",
  ended: null,
  error: null,
  files: [],
  edits: 0,
  want: {},
  options: [],
  commands: [],
  usage: null,
  line: [],
  queue: [],
  asks: [],
  rev: 1,
  ...more,
});
const did = (n: number, tool: string, more: Partial<Did> = {}): Did => ({
  kind: "did",
  n,
  at: 0,
  until: 1,
  rev: n,
  call: `t${n}`,
  title: `step ${n}`,
  tool,
  status: "completed",
  files: [],
  out: [],
  ...more,
});

describe("sessions", () => {
  it("puts who waits first, then who works, then the latest", () => {
    const list = [
      session({ chat: "old", used: 1 }),
      session({ chat: "new", used: 9 }),
      session({ chat: "works", state: "works", used: 2 }),
      session({ chat: "asks", state: "asks", used: 0 }),
    ];
    expect(inOrder(list).map((s) => s.chat)).toEqual(["asks", "works", "new", "old"]);
  });
  it("says in a word how it stands", () => {
    expect(stateWord(session({ files: ["A.java"] }))).toBe("to look at");
    expect(stateWord(session({}))).toBe("done");
    expect(stateWord(session({ ended: "sign_in", state: "failed" }))).toBe("not signed in");
    expect(stateWord(session({ state: "works", line: [["test", 1, 2]] }))).toBe("testing");
  });
  it("is found by title, agent, folder and file", () => {
    const s = session({ files: ["src/Prices.java"] });
    expect(fits(s, "prices company", "Claude, company")).toBe(true);
    expect(fits(s, "prices codex", "Claude, company")).toBe(false);
  });
});

describe("lanes", () => {
  const now = 100 * MIN;
  it("share a time that begins with the first thing in it", () => {
    const a = session({ line: [["read", 90 * MIN, 91 * MIN]] });
    const old = session({ line: [["read", 1 * MIN, 2 * MIN]] });
    expect(beginOf([a, old], now, 60)).toBe(90 * MIN);
    expect(beginOf([old], now, 60)).toBe(97 * MIN);
    // What began before the time shown is cut.
    expect(beginOf([session({ line: [["edit", 0, now]] })], now, 60)).toBe(40 * MIN);
  });
  it("give an old session a time of its own", () => {
    const old = session({ line: [["read", 1 * MIN, 2 * MIN]], used: 2 * MIN });
    expect(windowOf(old, now, 90 * MIN)).toEqual({ from: MIN, to: 2 * MIN, own: true });
    expect(windowOf(session({ running: true }), now, 90 * MIN).own).toBe(false);
  });
  it("lose nothing short and stay inside", () => {
    const bars = barsOf(
      [
        ["read", 0, 10],
        ["edit", 999, 1000],
        ["test", 2000, 3000],
      ],
      0,
      1000,
    );
    expect(bars.map((b) => b.kind)).toEqual(["read", "edit"]);
    for (const b of bars) {
      expect(b.width).toBeGreaterThanOrEqual(0.4);
      expect(b.left + b.width).toBeLessThanOrEqual(100);
    }
  });
});

describe("steps", () => {
  it("join by number, the newer one wins", () => {
    const a = [did(1, "read"), did(2, "edit", { rev: 5 })];
    const more = [did(3, "test"), did(2, "edit", { rev: 4, title: "older" })];
    expect(joinSteps(a, more).map((s) => [s.n, s.rev])).toEqual([
      [1, 1],
      [2, 5],
      [3, 3],
    ]);
  });
  it("are told with the file", () => {
    const s = did(1, "edit", { files: [{ path: "/a/Stock.kt" }, { path: "/a/B.java" }] });
    expect(stepOf(s)).toEqual({ verb: "Edited", about: "Stock.kt and 1 more", code: true });
  });
  it("fold many looks in a row, never an edit", () => {
    const steps: Step[] = [did(1, "read"), did(2, "read"), did(3, "search"), did(4, "edit")];
    expect(shownSteps(steps, false, true).map((s) => s.kind)).toEqual(["looked", "did"]);
    expect(shownSteps(steps, true, true)).toHaveLength(4);
  });
  it("count the lines of a change", () => {
    const f = { path: "a", file: "/a", before: "a\nb\n", after: "a\nc\nd\n", unreadable: false };
    expect(counts(f)).toEqual({ added: 2, removed: 1 });
    expect(counts({ ...f, before: null })).toEqual({ added: 3, removed: 0 });
  });
});

describe("in the code", () => {
  const base = Text.of(["one", "two", "three"]);
  const doc = Text.of(["one", "TWO", "2b", "three"]);
  // Line two became two lines.
  const chunks = [{ fromA: 4, toA: 8, fromB: 4, toB: 11 }];
  const typed = (from: number, insert: string) => ChangeSet.of({ from, insert }, doc.length);
  it("takes what the person types elsewhere as theirs", () => {
    expect(ownEdit(chunks, base, doc, typed(0, "zero "))?.apply(base).toString()).toBe(
      "zero one\ntwo\nthree",
    );
    expect(ownEdit(chunks, base, doc, typed(doc.length, "!"))?.apply(base).toString()).toBe(
      "one\ntwo\nthree!",
    );
  });
  it("leaves what is typed into an agent's lines with them", () => {
    expect(ownEdit(chunks, base, doc, typed(6, "x"))).toBeNull();
  });
  it("finds the lines asked about after the file changed", () => {
    const at = { from: 2, to: 3, quote: "  a();\n  b();" };
    expect(findQuote("x\n  a();\n  b();\n", at)).toBe(3);
    expect(findQuote("x\ny\nz\n    a();\n    b();\n", at)).toBe(5);
    expect(findQuote("only", at)).toBe(1);
  });
});

describe("settings of the agents", () => {
  it("take only what makes sense", () => {
    const stored: Record<string, unknown> = {
      "ui.agents.marks": false,
      "ui.agents.span": 7,
      "ui.agents.send": "mod",
      "ui.agents.follow": "yes",
    };
    expect(agentPrefsFrom((k) => stored[k])).toEqual({ ...USUAL, marks: false, send: "mod" });
  });
  it("name an account once", () => {
    expect(idFor("Claude, company", [])).toBe("claude-company");
    expect(idFor("Claude, company", ["claude-company"])).toBe("claude-company-2");
    expect(idFor("***", [])).toBe("agent");
  });
  it("read a list", () => expect(listOf(" /a \nacme, acme\n")).toEqual(["/a", "acme"]));
  it("cut long things in the middle", () => {
    const t = cutMiddle(`begin${"x".repeat(500)}end`, 100);
    expect(t.startsWith("begin") && t.endsWith("end")).toBe(true);
    expect(cutMiddle("short")).toBe("short");
  });
});

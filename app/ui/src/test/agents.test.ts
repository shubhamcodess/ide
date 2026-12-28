import { ChangeSet, Text } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import { agentPrefsFrom, USUAL } from "../core/agentPrefs";
import {
  type Choice,
  cutWords,
  type Did,
  extrasOf,
  faceOf,
  fits,
  freeHand,
  groupsOf,
  inOrder,
  joinSteps,
  lineOf,
  linesOf,
  noteText,
  type Piece,
  pathIn,
  projectsOf,
  type Session,
  type Step,
  sayProjects,
  shortAgo,
  shortFolder,
  shownPath,
  sortOut,
  stateWord,
  stepOf,
  sumOf,
  upIn,
  valuesOf,
  withPieces,
} from "../core/agentText";
import { anewAt, nearing, tightest } from "../core/agentUsage";
import { cutMiddle } from "../core/askAgent";
import { fitInto } from "../core/attach";
import { findQuote, ownEdit } from "../editor/agentCode";
import { meantLines } from "../editor/spot";
import { fileIn, shortNames } from "../kit/Markdown";
import { counts } from "../views/agentShelf";
import { shownSteps } from "../views/agentSteps";
import { idFor, listOf } from "../views/agentsPage";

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

describe("the list", () => {
  const now = new Date(2026, 5, 10, 12).getTime();
  const H = 3_600_000;
  it("has parts: who asks, who works, then by day", () => {
    const list = [
      session({ chat: "month", used: now - 30 * 24 * H }),
      session({ chat: "today", used: now - H }),
      session({ chat: "yesterday", used: now - 14 * H }),
      session({ chat: "week", used: now - 70 * H }),
      session({ chat: "works", state: "works", running: true, used: now }),
      session({ chat: "asks", state: "asks", running: true, used: now }),
    ];
    expect(groupsOf(list, now).map((g) => [g.title, g.list.map((s) => s.chat)])).toEqual([
      ["Asks you", ["asks"]],
      ["At work", ["works"]],
      ["Today", ["today"]],
      ["Yesterday", ["yesterday"]],
      ["This week", ["week"]],
      ["Earlier", ["month"]],
    ]);
  });
  it("goes by project too, what waits and what is pinned before them", () => {
    const now = Date.now();
    const list = [
      session({ chat: "a", root: "/work/shop", used: now }),
      session({ chat: "b", root: "/work/prices", used: now - 1 }),
      session({ chat: "c", root: "/work/shop", used: now - 2 }),
      session({ chat: "d", root: "/work/prices", used: now - 3, state: "works", running: true }),
    ];
    expect(
      groupsOf(list, now, "project", ["c"]).map((g) => [g.title, g.list.map((s) => s.chat)]),
    ).toEqual([
      ["At work", ["d"]],
      ["Pinned", ["c"]],
      ["shop", ["a"]],
      ["prices", ["b"]],
    ]);
  });
  it("goes by agent, under the name of the account", () => {
    const now = Date.now();
    const list = [
      session({ chat: "a", agent: "claude", used: now }),
      session({ chat: "b", agent: "copilot", used: now - 1 }),
      session({ chat: "c", agent: "claude", used: now - 2 }),
    ];
    const groups = groupsOf(list, now, "agent", [], (id) => id.toUpperCase());
    expect(groups.map((g) => [g.title, g.list.length])).toEqual([
      ["CLAUDE", 2],
      ["COPILOT", 1],
    ]);
  });
  it("puts branches after the one they came from, wherever that is", () => {
    const now = Date.now();
    const list = [
      session({ chat: "a", used: now - 9 * 24 * 60 * 60_000 }),
      session({ chat: "a2", parent: "a", created: 2, used: now }),
      session({ chat: "a1", parent: "a", created: 1, used: now - 2 }),
      session({ chat: "a11", parent: "a1", created: 3, used: now - 3 }),
      session({ chat: "lost", parent: "gone", used: now - 1 }),
    ];
    expect(groupsOf(list, now).map((g) => [g.title, g.list.map((s) => s.chat)])).toEqual([
      ["Today", ["a", "a1", "a11", "a2", "lost"]],
    ]);
    // Pinned, or in a group its first one is not in, it stands by itself.
    const up = upIn([...list, session({ chat: "g", parent: "a", group: "Mine" })], ["a2"]);
    expect(["a2", "a1", "g"].map((c) => up(session({ chat: c, parent: "a" }))?.chat)).toEqual([
      undefined,
      "a",
      "a",
    ]);
    expect(up(session({ chat: "g", parent: "a", group: "Mine" }))).toBeUndefined();
  });
  it("keeps the person's groups inside their project, or by themselves", () => {
    const now = Date.now();
    const list = [
      session({ chat: "a", used: now }),
      session({ chat: "b", group: "Payments", state: "works", running: true, used: now }),
      session({ chat: "c", group: "Payments", root: "/work/prices", used: now }),
    ];
    const said = (by: "day" | "project") =>
      groupsOf(list, now, by).map((g) => [g.title, g.under, g.list.map((s) => s.chat)]);
    expect(said("project")).toEqual([
      ["shop", undefined, ["a"]],
      ["Payments", "shop", ["b"]],
      ["prices", undefined, []],
      ["Payments", "prices", ["c"]],
    ]);
    expect(said("day")).toEqual([
      ["Payments", undefined, ["b"]],
      ["Payments", undefined, ["c"]],
      ["Today", undefined, ["a"]],
    ]);
  });
  it("tells how old one is in few letters", () => {
    const now = Date.now();
    const M = 60_000;
    expect([0, 12, 61, 60 * 30].map((m) => shortAgo(now - m * M, now))).toEqual([
      "now",
      "12 min",
      "1 h",
      "1 d",
    ]);
  });
  it("names its projects in few words, and files elsewhere whole", () => {
    const many = session({ also: ["/work/prices", "/work/web"] });
    expect(sayProjects(projectsOf(many))).toBe("shop and 2 more");
    expect(sayProjects(["shop", "prices"])).toBe("shop and prices");
    expect(pathIn(many, "src/A.kt")).toBe("/work/shop/src/A.kt");
    expect(pathIn(many, "/work/prices/A.java")).toBe("/work/prices/A.java");
    expect(shownPath(many, "/work/prices/src/A.java")).toBe("prices/src/A.java");
    expect(shownPath(many, "src/A.kt")).toBe("src/A.kt");
    expect(fits(many, "prices", "Claude")).toBe(true);
  });
  it("says that a server cannot be reached", () => {
    const note = { host: "ai.example.test", from: "/home/me/settings.json", why: "unknown_name" };
    const s = session({ state: "works", note: note as Session["note"] });
    expect(stateWord(s)).toBe("cannot reach its server");
    expect(noteText({ ...note, why: "no_answer", from: null })).toBe(
      "ai.example.test does not answer. Is this computer online?",
    );
  });
});

describe("a chooser", () => {
  const choice = (name: string, currentValue: string, options: object[]) =>
    ({ id: "x", name, type: "select", currentValue, options }) as unknown as Choice;
  it("shows what counts, not that it is the usual", () => {
    const usual = { value: "default", name: "Default (recommended)", description: "Opus 9" };
    expect(faceOf(choice("Model", "default", [usual]))).toBe("Opus 9");
    expect(faceOf(choice("Effort", "default", [{ value: "default", name: "Default" }]))).toBe(
      "Effort: default",
    );
    expect(faceOf(choice("Effort", "", [{ value: "low", name: "Low" }]))).toBe("Effort: default");
    const on = { id: "web", name: "Web", type: "boolean", currentValue: true } as Choice;
    expect(faceOf(on)).toBe("Web: on");
    expect(valuesOf(on)).toHaveLength(2);
    expect(faceOf(choice("Mode", "plan", [{ value: "plan", name: "Plan" }]))).toBe("Plan");
  });
});

describe("words of a person", () => {
  it("are drawn as what they are", () => {
    expect(cutWords("/review see @src/Stock.kt, `add` and https://a.test/x.")).toEqual([
      { kind: "command", text: "/review" },
      { kind: "text", text: " see " },
      { kind: "file", text: "src/Stock.kt" },
      { kind: "text", text: ", " },
      { kind: "code", text: "add" },
      { kind: "text", text: " and " },
      { kind: "link", text: "https://a.test/x" },
      { kind: "text", text: "." },
    ]);
  });
  it("keep code in blocks, and an address of mail as it is", () => {
    const words = "Why?\n```java\nint a;\nint b;\n```\nme@a.test and /usr/bin";
    expect(cutWords(words)).toEqual([
      { kind: "text", text: "Why?" },
      { kind: "block", text: "int a;\nint b;" },
      { kind: "text", text: "me@a.test and /usr/bin" },
    ]);
  });
});

describe("what goes along", () => {
  const lines = (from: number, to: number, text = "x"): Piece => ({
    title: "Stock.kt",
    text,
    at: { kind: "lines", path: "/work/Stock.kt", from, to },
  });
  it("goes once, the newer version of it", () => {
    const file: Piece = {
      title: "Stock.kt",
      text: "",
      at: { kind: "file", path: "/work/Stock.kt" },
    };
    const had = withPieces([file], [lines(1, 3), lines(5, 5)]);
    expect(had).toHaveLength(3);
    expect(withPieces(had, [lines(1, 3, "newer")]).map((p) => p.text)).toEqual(["", "x", "newer"]);
  });
  it("is told with its lines", () => {
    expect([linesOf(lines(12, 20)), linesOf(lines(5, 5))]).toEqual(["12–20", "5"]);
  });
  it("is found in the code of an answer", () => {
    expect(fileIn("src/shop/Prices.java:12")).toEqual({ path: "src/shop/Prices.java", line: 12 });
    expect(fileIn("Stock.kt#L4-L9")).toEqual({ path: "Stock.kt", line: 4, to: 9 });
    expect(fileIn("Stock.kt:68-71")).toEqual({ path: "Stock.kt", line: 68, to: 71 });
    expect(fileIn("Stock.kt:12:5")).toEqual({ path: "Stock.kt", line: 12 });
    expect(fileIn("Prices.total")).toBeNull();
    expect(fileIn("https://a.test/a.html")).toBeNull();
  });
  it("is shown by its name, with a folder where two are called the same", () => {
    const all = ["a/src/Till.java", "b/src/Till.java", "a/src/Order.kt", "a/src/Order.kt"];
    expect([...shortNames(all).values()]).toEqual([
      "a/src/Till.java",
      "b/src/Till.java",
      "Order.kt",
    ]);
  });
  it("means a method where its head is named, else the lines", () => {
    const at = (a: number, b: number) => ({ start: { line: a, col: 0 }, end: { line: b, col: 1 } });
    const total = { name: "total", kind: "method", range: at(2, 6), selection: at(3, 3) };
    const till = { name: "Till", kind: "class", range: at(0, 9), selection: at(0, 0) };
    const tree = [{ ...till, children: [total] }];
    expect(meantLines(tree, 3)).toEqual({ from: 3, to: 7 });
    expect(meantLines(tree, 4)).toEqual({ from: 3, to: 7 });
    expect(meantLines(tree, 5)).toEqual({ from: 5, to: 5 });
    expect(meantLines(tree, 1)).toEqual({ from: 1, to: 1 });
    expect(meantLines(tree, 4, 5)).toEqual({ from: 4, to: 5 });
  });
});

describe("pictures", () => {
  it("are made smaller, never larger, in the same shape", () => {
    expect(fitInto(3136, 1000)).toEqual([1568, 500]);
    expect(fitInto(100, 50)).toEqual([100, 50]);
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
    expect(shownSteps(steps, false, true).map((s) => s.kind)).toEqual(["row", "did"]);
    expect(shownSteps(steps, true, true)).toHaveLength(4);
  });
  it("are summed up in words", () => {
    expect(sumOf([did(1, "read"), did(2, "read"), did(3, "search"), did(4, "execute")])).toBe(
      "Read 2 files, searched once, ran a command",
    );
    expect(sumOf([did(1, "execute"), did(2, "execute")])).toBe("Ran 2 commands");
  });
  it("end with what one may copy or say again", () => {
    const said = (n: number, who: "person" | "agent", text: string): Step =>
      ({ kind: "said", n, at: n * 1000, rev: n, who, text }) as Step;
    const steps = [
      said(1, "person", "Repair it"),
      said(2, "agent", "Done."),
      { kind: "ended", n: 3, at: 5000, rev: 3, reason: "end_turn", error: null } as Step,
    ];
    expect(shownSteps(steps, false, true).at(-1)).toMatchObject({
      kind: "end",
      took: 4000,
      words: "Done.",
      asked: { n: 1, text: "Repair it" },
    });
  });
  it("count the lines of a change", () => {
    const f = { path: "a", file: "/a", before: "a\nb\n", after: "a\nc\nd\n", unreadable: false };
    expect(counts(f)).toEqual({ added: 2, removed: 1 });
    expect(counts({ ...f, before: null })).toEqual({ added: 3, removed: 0 });
  });
});

describe("where an agent is", () => {
  const text = ["class A {", "  }", "  int b;", "  }", "}"];
  it("is found by the line it writes, the nearest of several", () => {
    expect(lineOf(text, { line: 4, text: "  }" })).toBe(4);
    expect(lineOf(text, { line: null, text: "  }" })).toBe(2);
    expect(lineOf(text, { line: 3, text: "  int c;" })).toBeNull();
  });
  it("is the line it names otherwise, inside the file", () => {
    expect(lineOf(text, { line: 3, text: null })).toBe(3);
    expect(lineOf(text, { line: 90, text: null })).toBe(5);
    expect(lineOf(text, { line: null, text: null })).toBe(1);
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
    expect(idFor("Claude, company", [])).toBe("claude_company");
    expect(idFor("Claude, company", ["claude_company"])).toBe("claude_company_2");
    expect(idFor("***", [])).toBe("agent");
  });
  it("read a list", () => expect(listOf(" /a \nacme, acme\n")).toEqual(["/a", "acme"]));
  it("cut long things in the middle", () => {
    const t = cutMiddle(`begin${"x".repeat(500)}end`, 100);
    expect(t.startsWith("begin") && t.endsWith("end")).toBe(true);
    expect(cutMiddle("short")).toBe("short");
  });
});

describe("what is used of a plan", () => {
  const now = Date.parse("2026-12-26T12:00:00Z");
  const meter = (id: string, percent: number | null, resets: string | null = null) => ({
    ...{ id, label: id, percent, resets },
  });
  const usage = (...meters: ReturnType<typeof meter>[]) => ({
    ...{ agent: "claude", at: now, says: true },
    pools: [{ id: "p", label: null, note: null, meters }],
  });
  it("shows the limit that runs out first, and none that started anew", () => {
    const u = usage(
      meter("week", 30),
      meter("hours", 90, "2026-12-26T11:00:00Z"),
      meter("x", null),
    );
    expect(tightest(u, now)?.id).toBe("week");
    expect(tightest(u, now - 7_200_000)?.id).toBe("hours");
    expect(tightest(undefined, now)).toBeUndefined();
  });
  it("reads dates and seconds alike", () => {
    expect(anewAt({ resets: "2026-12-26T12:00:00Z" })).toBe(now);
    expect(anewAt({ resets: now / 1000 })).toBe(now);
    expect(anewAt({ resets: "soon" })).toBeNull();
  });
});

describe("the choices of an agent", () => {
  const one = (category: string, name: string, now: unknown, values: string[]): Choice => ({
    id: name.toLowerCase(),
    name,
    category,
    type: values.length ? "select" : "boolean",
    currentValue: now,
    options: values.map((v) => ({ value: v.toLowerCase(), name: v })),
  });
  const mode = one("mode", "Mode", "agent", ["Agent", "Autopilot"]);
  const may = one("permissions", "Permissions", "allow all", ["Manual", "Allow all"]);
  const model = one("model", "Model", "deep", ["Fast", "Deep"]);
  const effort = one("thought_level", "Effort", "high", ["Default", "High"]);
  const size = one("model_config", "Context", "200k", ["200K", "1M"]);
  it("puts what it may do at the left, and all of its model together", () => {
    const only = one("model_config", "Alone", "x", ["X"]);
    const out = sortOut([size, may, effort, only, model, mode]);
    expect(out.left).toEqual([mode, may]);
    expect(out.model).toBe(model);
    expect(out.rest).toEqual([effort, size]);
    expect(sortOut([])).toEqual({ left: [], model: undefined, rest: [] });
  });
  it("says beside the model only what is not as usual", () => {
    expect(extrasOf([effort, size])).toEqual(["High", "200K"]);
    expect(extrasOf([{ ...effort, currentValue: "default" }])).toEqual([]);
    expect(extrasOf([one("model_config", "Ultra", true, [])])).toEqual(["Ultra"]);
    expect(extrasOf([one("model_config", "Ultra", false, [])])).toEqual([]);
  });
  it("knows when nothing is asked any more", () => {
    expect(freeHand(may)).toBe(true);
    expect(freeHand({ ...may, currentValue: "manual" })).toBe(false);
    expect(freeHand(mode)).toBe(false);
    expect(freeHand({ ...mode, currentValue: "autopilot" })).toBe(true);
    expect(freeHand(one("mode", "Mode", "bypassPermissions", ["Plan"]))).toBe(true);
  });
});

it("says the folder of a file in a few words", () => {
  expect(shortFolder("pay/src/main/java/shop/Till.kt")).toBe("pay/…/shop");
  expect(shortFolder("pay/src/Till.kt")).toBe("pay/src");
  expect(shortFolder("Till.kt")).toBe("");
});

describe("the folders of a session", () => {
  it("go one by one, and never one inside another", async () => {
    const { flipFolder } = await import("../core/agentText");
    expect(flipFolder(["/org"], "/org/a")).toEqual(["/org/a"]);
    expect(flipFolder(["/org/a"], "/org/ab")).toEqual(["/org/a", "/org/ab"]);
    expect(flipFolder(["/org/a", "/org/b"], "/org")).toEqual(["/org"]);
    expect(flipFolder(["/org/a", "/org/b"], "/org/a")).toEqual(["/org/b"]);
    expect(flipFolder(["/org/a"], "/org/a")).toEqual(["/org/a"]);
    expect(flipFolder(["C:\\org"], "C:\\org\\a")).toEqual(["C:\\org\\a"]);
  });
});

describe("what a tool said, and a limit that is near", () => {
  it("takes the fence off when it is around all of it", async () => {
    const { unfenced } = await import("../core/agentText");
    expect(unfenced("```\nNo.\n```")).toBe("No.");
    expect(unfenced("```console\nls\n```\n")).toBe("ls");
    expect(unfenced("a\n```\nb\n```")).toBe("a\n```\nb\n```");
    expect(unfenced("```\na\n```\nand\n```\nb\n```")).toContain("```\nand");
  });
  it("tells the limit that is most used, and only when it is near", () => {
    const u = (...of: [string, number, string?][]) => ({
      ...{ agent: "a", at: 0, says: true },
      pools: [
        {
          ...{ id: "p", label: "Plan", note: null },
          meters: of.map(([id, percent, state]) => ({ id, label: id, percent, state })),
        },
      ],
    });
    expect(nearing(u(["five", 79]), 0)).toBeUndefined();
    expect(nearing(u(["five", 81], ["week", 84]), 0)?.meter.id).toBe("week");
    expect(nearing(u(["five", 60, "warning"]), 0)?.gone).toBe(false);
    expect(nearing(u(["five", 99], ["week", 90, "exceeded"]), 0)?.meter.id).toBe("week");
  });
});

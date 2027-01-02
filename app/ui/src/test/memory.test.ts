import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { Ask, Item, Note } from "../core/memory";

/** Memory that is made up: the daemon's answers, as `mod-memory` gives them. */
const shop = "github.com/acme/shop";
const note = (id: string, text: string, more: Partial<Note> = {}): Note => ({
  ...{ id, text, kind: "code", scope: "project", project: shop, organisation: "github.com/acme" },
  ...{ languages: [], files: [], from: "said", state: "on", local: false, outside: false, seen: 1 },
  ...{ first: "2027-01-01", last: "2027-01-01", chat: "c1", used: null, before: false },
  ...more,
});
const d = vi.hoisted(() => ({
  asked: [] as [string, Record<string, unknown>][],
  notes: [] as unknown[],
  asks: [] as unknown[],
  items: [] as unknown[],
  share: (_: Record<string, unknown>): unknown => ({}),
}));
vi.mock("../core/rpc", async (real) => ({
  ...((await real()) as object),
  subscribe: () => Promise.resolve(() => undefined),
  call: (command: string, p: Record<string, unknown>) => {
    d.asked.push([command, p]);
    const all: Record<string, () => unknown> = {
      "memory.list": () => ({ notes: [...d.notes], odd: [] }),
      "memory.state": () => ({
        ...{ on: true, folder: "/m", asks: [...d.asks], accounts: {}, runs: 3, joined: 0 },
        ...{ slept: 0, today: { asked: 1, runs: 0, letters: 0 } },
      }),
      "memory.where": () => ({
        projects: [
          {
            key: shop,
            name: "shop",
            root: "/w/shop",
            org: { key: "github.com/acme", name: "acme" },
          },
        ],
        organisation: { key: "github.com/acme", name: "acme" },
      }),
      "memory.found": () => ({
        found: [
          {
            app: "Claude Code",
            path: "/h/.claude/CLAUDE.md",
            project: null,
            other: null,
            notes: 2,
          },
        ],
      }),
      "memory.share": () => d.share(p),
      "memory.look": () => ({ items: d.items }),
      "memory.take": () => ({ ids: ["x"], left: [] }),
      "memory.out": () => ({ text: "## Everywhere", left: 1 }),
    };
    return Promise.resolve(all[command]?.() ?? {});
  },
}));
const copied = vi.hoisted(() => ({ text: "" }));
vi.mock("../core/os", async (real) => ({
  ...((await real()) as object),
  copyToClipboard: async (t: string) => {
    copied.text = t;
  },
}));

let root: HTMLElement;
let end = () => undefined as unknown;
async function mount(what: () => Promise<unknown>) {
  const { refresh } = await import("../core/memory");
  const C = (await what()) as Parameters<typeof createComponent>[0];
  await refresh();
  end = render(() => createComponent(C, {}), root);
  await rest();
}
const rest = (ms = 20) => new Promise((r) => setTimeout(r, ms));
const page = () => mount(() => import("../views/agentMemory").then((m) => m.AgentMemory));
const button = (name: string, at: ParentNode = root) => {
  const all = [...at.querySelectorAll("button")];
  const b = all.find((x) => (x.getAttribute("aria-label") ?? x.textContent)?.trim() === name);
  if (!b) throw new Error(`no ${name} in ${all.map((x) => x.textContent).join(" | ")}`);
  return b;
};
const of = (command: string) => d.asked.filter(([c]) => c === command).map(([, p]) => p);

beforeAll(() => {
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
});
beforeEach(() => {
  root = document.body.appendChild(document.createElement("div"));
  d.asked = [];
  d.asks = [];
  d.items = [];
  d.notes = [
    note("a", "Tests use AssertJ, not Hamcrest"),
    note("b", "Keep answers short", { kind: "me", scope: "everywhere", last: "2027-01-02" }),
    note("c", "The broker starts slowly", { state: "unsure", from: "agent", kind: "project" }),
  ];
});
afterEach(() => {
  end();
  root.remove();
});

describe("the page of the notes", () => {
  it("says of each where it holds and from whom it is", async () => {
    await page();
    const names = [...root.querySelectorAll(".thing-name")].map((x) => x.textContent);
    expect(names).toEqual([
      "Keep answers short",
      "Tests use AssertJ, not Hamcrest",
      "The broker starts slowly",
    ]);
    const says = [...root.querySelectorAll(".thing-text > .meta")].map((x) => x.textContent);
    expect(says[0]).toBe("Everywhere, About you, you said it");
    expect(says[1]).toBe("Only shop, Code, you said it");
    button("Keep The broker starts slowly").click();
    await rest();
    expect(of("memory.put")).toEqual([{ id: "c", state: "on" }]);
  });

  it("sets aside what the code has not any more, and takes over a new name", async () => {
    const folder = "/w/shop";
    d.notes = [
      note("a", "OrderService writes first", {
        ...{ aside: true },
        gone: [
          {
            ...{ folder, since: "2027-01-02", aside: true },
            names: [{ name: "OrderService", now: null }],
          },
        ],
      }),
      note("b", "BillRepo.open and BillRepoOld stay", {
        gone: [
          {
            ...{ folder, since: "2027-01-02", aside: false },
            names: [{ name: "BillRepo", now: "BillStore" }],
          },
        ],
      }),
    ];
    await page();
    expect(of("memory.check").length).toBe(1);
    const groups = [...root.querySelectorAll(".tools-group")].map((g) => g.textContent ?? "");
    expect(groups.find((g) => g.includes("Set aside"))).toContain(
      "In shop: OrderService is not in the code any more, Only shop",
    );
    expect(groups.find((g) => g.startsWith("Notes"))).toContain("BillRepo is BillStore now");
    button("OrderService writes first still holds").click();
    button("Use the new name in BillRepo.open and BillRepoOld stay").click();
    await rest();
    expect(of("memory.put")).toEqual([
      { id: "a", holds: true },
      { id: "b", text: "BillStore.open and BillRepoOld stay" },
    ]);
  });

  it("puts a note into the project only as it was seen", async () => {
    const before = "# Shop\n\n## Tests\n\n- JUnit 5\n";
    d.share = (q) => ({
      ...{ name: "AGENTS.md", path: "/w/shop/AGENTS.md", new: "Code", headings: ["Tests"] },
      ...{ heading: q.heading ?? "Tests", line: q.line ?? "Tests use AssertJ, not Hamcrest" },
      ...{ before, after: `${before}- ${q.line ?? "Tests use AssertJ, not Hamcrest"}\n` },
    });
    await page();
    const { noteMenu } = await import("../views/memoryParts");
    const team = (n: Note) =>
      noteMenu(n, () => undefined).find((x) => typeof x === "object" && /team/.test(x.label)) as {
        disabled: boolean;
        reason?: string;
        run: () => void;
      };
    expect(team(note("m", "I like short answers", { kind: "me" })).disabled).toBe(true);
    expect(team(note("o", "x", { project: "github.com/acme/other" })).reason).toContain("not open");
    const n = (d.notes as Note[]).find((x) => x.text.startsWith("Tests use AssertJ"));
    if (!n) throw new Error("no note");
    team(n).run();
    await rest(40);
    const calls = () => d.asked.filter(([c]) => c === "memory.share").map(([, p]) => p);
    const go = button("Put it into AGENTS.md");
    expect(go.disabled).toBe(false);
    expect(calls().every((p) => p.was === undefined)).toBe(true);
    const line = root.querySelector<HTMLTextAreaElement>("textarea[aria-label='The line']");
    if (!line) throw new Error("no line");
    line.value = "Tests use AssertJ";
    line.dispatchEvent(new InputEvent("input", { bubbles: true }));
    await rest();
    // Not seen yet, so it cannot be put in.
    expect(go.disabled).toBe(true);
    await rest(200);
    expect(go.disabled).toBe(false);
    await vi.waitFor(
      () => expect(root.querySelector(".act-diff")?.textContent).toContain("- Tests use AssertJ"),
      5000,
    );
    go.click();
    await rest();
    expect(calls().at(-1)).toEqual({
      ...{ id: n.id, root: "/w/shop", heading: "Tests", line: "Tests use AssertJ", was: before },
    });
    expect(root.querySelector("textarea[aria-label='The line']")).toBeNull();
  });

  it("is searched by words, wildcards too", async () => {
    await page();
    const box = root.querySelector<HTMLInputElement>("input[aria-label='Search the notes']");
    if (!box) throw new Error("no search");
    box.value = "ham*t";
    box.dispatchEvent(new InputEvent("input", { bubbles: true }));
    expect(root.querySelectorAll(".thing-name").length).toBe(1);
  });

  it("asks with a button for each place, and takes the answer once", async () => {
    const q: Ask = {
      ...{ id: 7, about: "place", chat: "c1", notes: ["a"], text: "Tests use AssertJ" },
      ...{ project: "shop", organisation: "acme", account: "", shown: true },
    };
    d.asks = [q];
    await page();
    const line = root.querySelector(".memory-ask") as HTMLElement;
    expect([...line.querySelectorAll("button")].map((b) => b.textContent)).toEqual([
      "Only shop",
      "All of acme",
      "Everywhere",
      "Don't keep",
    ]);
    button("All of acme", line).click();
    expect(button("Everywhere", line).disabled).toBe(true);
    await rest();
    expect(of("memory.answer")).toEqual([{ id: 7, answer: "organisation" }]);
  });

  it("changes the words and leaves the place as it was", async () => {
    await page();
    button("Tests use AssertJ, not Hamcrest").click();
    await rest();
    const t = root.querySelector("textarea") as HTMLTextAreaElement;
    t.value = "Tests use AssertJ 4";
    t.dispatchEvent(new InputEvent("input", { bubbles: true }));
    const like = root.querySelector("input[aria-label='Only for files like']") as HTMLInputElement;
    like.value = "*Test.java, *IT.java";
    like.dispatchEvent(new InputEvent("input", { bubbles: true }));
    button("Keep it").click();
    await rest();
    expect(of("memory.put")).toEqual([
      {
        ...{ id: "a", text: "Tests use AssertJ 4", kind: "code", local: false, languages: [] },
        files: ["*Test.java", "*IT.java"],
      },
    ]);
    expect(root.querySelector(".things-page")).not.toBeNull();
  });
});

describe("bringing notes along", () => {
  const bring = () =>
    mount(async () => {
      const { Bring } = await import("../views/memoryBring");
      return () => createComponent(Bring, { done: () => d.asked.push(["done", {}]) });
    });
  it("keeps only what is ticked, and each with a place", async () => {
    const item = (text: string, more: Partial<Item>): Item => ({
      ...{ note: note("", text, { from: "brought" }), place: false, named: null, from: "" },
      ...{ is: "new", like: null, why: null },
      ...more,
    });
    d.items = [
      item("Use records", {}),
      item("Flyway for migrations", { place: true }),
      item("Use Hamcrest, not AssertJ", {
        is: "clash",
        like: { id: "a", text: "Tests use AssertJ, not Hamcrest" },
      }),
      item("", { is: "no", why: "it holds what looks like a password" }),
    ];
    await bring();
    expect(root.textContent).toContain("Claude Code /h/.claude/CLAUDE.md");
    const t = root.querySelector("textarea") as HTMLTextAreaElement;
    t.value = "---\nkind: code\n---\nUse records";
    t.dispatchEvent(new InputEvent("input", { bubbles: true }));
    button("Look at the answer").click();
    await rest();
    const ticks = [...root.querySelectorAll<HTMLInputElement>("input[type=checkbox]")];
    expect(ticks.map((x) => [x.checked, x.disabled])).toEqual([
      [true, false],
      [false, false],
      [false, false],
      [false, true],
    ]);
    // One without a place cannot be kept yet.
    ticks[1]?.click();
    expect(button("Keep 2 notes").disabled).toBe(true);
    ticks[1]?.click();
    ticks[2]?.click();
    button("Keep 2 notes").click();
    await rest();
    const sent = of("memory.take")[0]?.notes as { note: Note; instead?: string }[];
    expect(sent.map((x) => [x.note.text, x.instead])).toEqual([
      ["Use records", undefined],
      ["Use Hamcrest, not AssertJ", "a"],
    ]);
    expect(of("done").length).toBe(1);
  });
});

it("goes out as a text without those for this computer", async () => {
  const { takeOut } = await import("../core/memory");
  expect(await takeOut({ ids: ["a", "b"], way: "text", password: "" })).toBe(true);
  expect(copied.text).toBe("## Everywhere");
});

it("is switched off for the project or the organisation that is open", async () => {
  const again = vi.fn();
  const set: Record<string, unknown> = { "memory.off_in": ["github.com/other/x"] };
  await mount(async () => {
    const { MemoryPage } = await import("../views/memoryPage");
    return () =>
      createComponent(MemoryPage, {
        locked: (k) => k === "memory.learn",
        read: (k) => set[k],
        again,
      });
  });
  expect(button("Learn from corrections").disabled).toBe(true);
  expect(button("Memory in shop").getAttribute("aria-checked")).toBe("true");
  expect(button("Notes of acme stay there").getAttribute("aria-checked")).toBe("false");
  button("Memory in shop").click();
  await rest();
  const sent = of("settings.set").map((p) => [p.key, p.value]);
  expect(sent).toEqual([["memory.off_in", ["github.com/other/x", shop]]]);
});

it("shows beside a session what went to it and what came of it", async () => {
  await mount(async () => {
    const { MemoryPart } = await import("../views/memoryParts");
    const s = { chat: "c1", memory: { off: false, used: ["a", "b", "gone"], learned: ["b"] } };
    return () => createComponent(MemoryPart, { s: s as never });
  });
  const lines = [...root.querySelectorAll(".sp-note > p, .sp-row.meta")].map((x) => x.textContent);
  expect(lines).toEqual([
    "Learned here",
    "Keep answers short",
    "Told to the agent",
    "Tests use AssertJ, not Hamcrest",
  ]);
  button("Memory in this session").click();
  await rest();
  expect(of("ai.chat.memory")).toEqual([{ chat: "c1", on: false }]);
});

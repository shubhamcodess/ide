import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeAll, expect, it, vi } from "vitest";

/** A session goes on with another agent (ADR-0145). */
const d = vi.hoisted(() => ({
  asked: [] as [string, Record<string, unknown>][],
  running: true,
  told: undefined as boolean | undefined,
  usage: null as unknown,
  leaves: true,
}));
const account = (id: string, name: string, more: object = {}) => ({
  ...{ id, name, vendor: "claude", vendor_title: name, own_sign_in: false, only_in: [] },
  ...{ options: {}, allowed: true, program: "/bin/x", needs: "", tool: null, needs_tool: null },
  ...{ offer: null, sign_in: null, running: false },
  ...more,
});
const one = () => ({
  ...{ chat: "c1", agent: "gh", root: "/w/shop", title: "Discounts", created: 1, used: 2 },
  ...{ parent: null, turns: 3, at: null, running: d.running, state: "done", ended: "end_turn" },
  ...{ error: null, files: [], edits: 0, want: {}, options: [], commands: [], usage: null },
  ...{ line: [], queue: [], asks: [], rev: 1, memory: { off: true, used: [], learned: [] } },
});
vi.mock("../core/rpc", async (real) => ({
  ...((await real()) as object),
  subscribe: () => Promise.resolve(() => undefined),
  call: (command: string, p: Record<string, unknown>) => {
    d.asked.push([command, p]);
    const all: Record<string, () => unknown> = {
      "ai.accounts": () => ({
        accounts: [
          account("gh", "Copilot"),
          account("cc", "Claude Code"),
          account("cx", "Codex"),
          account("far", "Kept for others", { only_in: ["/elsewhere"] }),
        ],
      }),
      "ai.chat.cancel": () => {
        d.running = false;
        return { waiting: [] };
      },
      "ai.chat.handover": () => ({ text: "## What the person asked for", leaves: d.leaves }),
      "ai.chat.start": () => ({ chat: "c2" }),
      "ai.usage": () => d.usage,
      "ai.chat.watch": async () => {
        while (d.told === d.running) await new Promise((r) => setTimeout(r, 10));
        d.told = d.running;
        return { rev: 1, chats: [one()], gone: [], items: { c1: [] }, anew: [], whole: true };
      },
    };
    return Promise.resolve(all[command]?.() ?? {});
  },
}));
const rest = (ms = 20) => new Promise((r) => setTimeout(r, ms));
let end = () => undefined as unknown;
afterEach(() => end());
beforeAll(() => {
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
});

it("is asked who goes on, and shows what it is told before it is sent", async () => {
  const a = await import("../core/agents");
  const { goOnElsewhere } = await import("../core/handover");
  const { picker } = await import("../core/palette");
  await a.loadAccounts();
  const stop = a.watching();
  await rest(50);
  const s = a.session("c1");
  if (!s) throw new Error("no session");
  // Words that the first one did not get any more.
  a.setDraft("c1", { text: "now the tests" });
  await goOnElsewhere(s);
  const p = picker();
  expect(p?.items("").map((i) => i.label)).toEqual([
    "Claude Code",
    "Codex",
    "Copilot, in a new session",
  ]);
  expect(p?.says?.()).toContain("stopped first");
  p?.items("")[0]?.run();
  await rest(400);
  expect(d.asked.find(([c]) => c === "ai.chat.handover")?.[1]).toEqual({ chat: "c1", to: "cc" });
  // Nothing is sent; it stands in the box.
  expect(d.asked.some(([c]) => c === "ai.chat.start")).toBe(false);
  const draft = a.draftOf("");
  expect([draft.text, draft.agent, draft.root, draft.memory]).toEqual([
    "now the tests",
    "cc",
    "/w/shop",
    false,
  ]);
  expect(draft.pieces.map((x) => x.title)).toEqual(["The work so far, with Copilot"]);
  expect(a.draftOf("c1").text).toBe("");
  const { shown } = await import("../core/notify");
  expect(shown().some((t) => t.text.includes("stayed on this computer"))).toBe(true);

  await a.send("");
  const sent = () => d.asked.filter(([c]) => c === "ai.chat.start").at(-1)?.[1];
  expect(sent()).toMatchObject({ agent: "cc", parent: "c1", title: "Discounts", memory: false });
  // Without what was done there it is a session like any other.
  await goOnElsewhere(s);
  picker()?.items("")[1]?.run();
  await rest(50);
  a.setDraft("", { pieces: [], text: "something else" });
  await a.send("");
  expect(sent()).toMatchObject({ agent: "cx", text: "something else" });
  expect([sent()?.parent, sent()?.title]).toEqual([undefined, undefined]);
  stop();
});

it("is offered where a limit is near", async () => {
  const { Talk } = await import("../views/agentTalk");
  const { session } = await import("../core/agents");
  const u = await import("../core/agentUsage");
  const now = Date.now();
  const meter = { id: "five", label: "5 hours", percent: 91, resets: now + 3_600_000 };
  const plan = { id: "plan", label: "Plan", note: null, meters: [meter] };
  d.usage = { agent: "gh", at: now, says: true, pools: [plan] };
  await u.readUsage("gh", false);
  const root = document.body.appendChild(document.createElement("div"));
  end = render(() => createComponent(Talk, { s: session("c1") }), root);
  await rest();
  const near = root.querySelector(".say-near");
  expect(near?.textContent).toContain("Go on with another agent");
});

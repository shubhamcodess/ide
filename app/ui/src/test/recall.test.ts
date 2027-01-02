import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

/** What was said in sessions, found beside their names (ADR-0145). */
const d = vi.hoisted(() => ({
  asked: [] as [string, Record<string, unknown>][],
  found: [] as unknown[],
}));
const chat = (id: string, title: string) => ({
  ...{ chat: id, agent: "gh", root: "/w/shop", title, created: 1, used: 2, parent: null, turns: 1 },
  ...{ at: null, running: false, state: "done", ended: "end_turn", error: null, files: [] },
  ...{ edits: 0, want: {}, options: [], commands: [], usage: null, line: [], queue: [], asks: [] },
  rev: 1,
});
const steps = [
  { n: 1, at: 1, until: 1, rev: 1, kind: "said", who: "person", text: "Why does it time out?" },
  { n: 2, at: 1, until: 1, rev: 1, kind: "said", who: "agent", text: "See [there](session:c2#4)" },
];
vi.mock("../core/rpc", async (real) => ({
  ...((await real()) as object),
  subscribe: () => Promise.resolve(() => undefined),
  call: (command: string, p: Record<string, unknown>) => {
    d.asked.push([command, p]);
    const all: Record<string, () => unknown> = {
      "ai.chat.find": () => ({ found: d.found }),
      "ai.chat.said": () => ({ text: "The person: Why?\n\nThe agent: The timeout was 10 s." }),
      "ai.chat.watch": () =>
        d.asked.filter(([c]) => c === "ai.chat.watch").length > 1
          ? new Promise(() => undefined)
          : {
              rev: 1,
              chats: [chat("c1", "Order table"), chat("c2", "Kafka")],
              ...{ gone: [], items: { c1: steps }, anew: [], whole: true },
            },
    };
    return Promise.resolve(all[command]?.() ?? {});
  },
}));
const rest = (ms = 20) => new Promise((r) => setTimeout(r, ms));
let root: HTMLElement;
let end = () => undefined as unknown;
beforeEach(() => {
  root = document.body.appendChild(document.createElement("div"));
  d.asked = [];
});
afterEach(() => {
  end();
  root.remove();
});

it("finds what was said beside the names, and goes there", async () => {
  d.found = [
    {
      ...{ chat: "c2", title: "Kafka", agent: "gh", root: "/w/shop", n: 4, at: Date.now() },
      ...{
        asked: "Why does the consumer time out?",
        says: "The timeout was 10 s.",
        files: ["a.yml"],
      },
    },
    // One that was deleted meanwhile is not shown.
    {
      ...{ chat: "gone", title: "x", agent: "gh", root: "/w/shop", n: 1, at: 1 },
      ...{ asked: "x", says: "", files: [] },
    },
  ];
  const { Sessions } = await import("../views/agentList");
  const { setWhose } = await import("../core/agentOrgs");
  setWhose("*");
  end = render(() => createComponent(Sessions, {}), root);
  await rest(50);
  const field = root.querySelector("input[type=search]") as HTMLInputElement;
  const type = (v: string) => {
    field.value = v;
    field.dispatchEvent(new InputEvent("input", { bubbles: true }));
  };
  type("co");
  await rest(260);
  expect(d.asked.some(([c]) => c === "ai.chat.find")).toBe(false);
  type("consumer timeout");
  await rest(260);
  const rows = [...root.querySelectorAll(".said-row")];
  expect(rows.map((r) => r.textContent)).toEqual([
    "Why does the consumer time out?nowThe timeout was 10 s.",
  ]);
  expect(root.textContent).not.toContain("No session has these words");
  const { goal, sendAlong, places } = await import("../core/recall");
  (rows[0] as HTMLElement).click();
  const { chosen, draftOf } = await import("../core/agents");
  expect([chosen(), goal()]).toEqual(["c2", { chat: "c2", n: 4 }]);
  // It can go along with a message.
  const p = places()[0];
  if (p) await sendAlong(p);
  const pieces = [...(draftOf("c2").pieces ?? []), ...(draftOf("").pieces ?? [])];
  expect(pieces.map((x) => [x.title, x.text.includes("10 s")])).toEqual([
    ["From a session: Kafka", true],
  ]);
  type("");
  await rest();
  expect(root.querySelector(".said-row")).toBeNull();
  // It loads the whole list of sessions, which takes its time on a busy computer.
}, 20_000);

it("has a way back in an answer, and no other scheme", async () => {
  const { Markdown } = await import("../kit/Markdown");
  const went: unknown[] = [];
  end = render(
    () =>
      createComponent(Markdown, {
        text: "[there](session:chat-1#4) [bad](javascript:alert(1)) [odd](session:../x)",
        open: (u: string) => went.push(u),
        session: (c: string, n: number) => went.push([c, n]),
      }),
    root,
  );
  for (const a of root.querySelectorAll("a")) a.click();
  expect(went).toEqual([["chat-1", 4]]);
});

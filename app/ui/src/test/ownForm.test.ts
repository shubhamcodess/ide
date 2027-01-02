import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

/** Settings, Agents: Copilot with a key or a model of one's own (ADR-0148). */
type P = Record<string, unknown>;
const d = vi.hoisted(() => ({
  asked: [] as [string, P][],
  accounts: [] as P[],
  connections: [] as P[],
  found: [] as P[],
  rules: {} as P,
  test: {} as P,
  fails: {} as Record<string, string>,
}));
const KINDS = [
  ["openai", "OpenAI", "https://api.openai.com/v1", true],
  ["openrouter", "OpenRouter", "https://openrouter.ai/api/v1", true],
  ["ollama", "Ollama", "http://localhost:11434", false],
].map(([id, title, address, needs_key]) => ({
  ...{ id, title, address, needs_key },
  ...{ lists: true, allowed: true },
}));
vi.mock("../core/rpc", async (real) => ({
  ...((await real()) as object),
  subscribe: () => Promise.resolve(() => undefined),
  call: (command: string, p: P = {}) => {
    d.asked.push([command, p]);
    const no = d.fails[command];
    if (no) return Promise.reject(new Error(no));
    const all: Record<string, () => unknown> = {
      "ai.accounts": () => ({ accounts: d.accounts, default: "copilot" }),
      "ai.connections": () => ({
        ...{ connections: d.connections, kinds: KINDS, enough: 64000 },
        rules: {
          ...{ closed: false, refused: false, kinds: null, addresses: null, models: null },
          ...{ tokens_a_day: null, today: 0, here_only: null },
          locked: { tokens_a_day: false, here_only: false },
          ...d.rules,
        },
      }),
      "ai.connection.found": () => ({ found: d.found }),
      "ai.connection.look": () => ({
        models: [
          { id: "gpt-a", reads: 128000, tools: true, allowed: true },
          ...Array.from({ length: 60 }, (_, i) => ({ id: `other-${i}`, allowed: true })),
          { id: "gpt-banned", allowed: false },
        ],
      }),
      "ai.connection.test": () => d.test,
      "ai.chat.watch": () => new Promise(() => undefined),
    };
    const quiet = /^(settings|ai\.(connection|account|agent))\./.test(command);
    if (!all[command] && !quiet) return Promise.reject(new Error("not in this test"));
    return Promise.resolve(all[command]?.() ?? {});
  },
}));
const copilot = {
  ...{ id: "copilot", vendor: "copilot", vendor_title: "GitHub Copilot", name: "GitHub Copilot" },
  ...{ own_sign_in: false, only_in: [], options: {}, allowed: true, program: "/bin/copilot" },
  ...{ needs: "", tool: null, needs_tool: null, offer: null, running: false },
  sign_in: { run: "copilot login", env: {} },
};
const router = {
  ...{ id: "router", name: "Router", kind: "openrouter", kind_title: "OpenRouter" },
  ...{ address: "https://openrouter.ai/api/v1", host: "openrouter.ai", here: false, stays: false },
  models: [
    { id: "a/b", reads: 200000, tools: true, allowed: true },
    { id: "c", allowed: true },
  ],
  ...{ usual: "a/b", only_in: [], has_key: true, why: null, over: null, locked: false },
  ...{ today: { input: 900, kept: 0, output: 100, asked: 1, guessed: 0 }, tokens_a_day: 5000 },
};
const rest = (ms = 30) => new Promise((r) => setTimeout(r, ms));
const of = (command: string) => d.asked.filter(([c]) => c === command).map(([, p]) => p);
const set = (key: string) => of("settings.set").find((p) => p.key === key)?.value;
let root: HTMLElement;
let end = () => undefined as unknown;
const button = (name: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("button")].find(
    (b) => b.textContent?.trim() === name || b.getAttribute("aria-label") === name,
  );
const box = (name: string) =>
  root.querySelector<HTMLInputElement>(`:is(input, textarea)[aria-label="${name}"]`);
const type = (name: string, text: string) => {
  const b = box(name);
  if (!b) throw new Error(`no box ${name}`);
  b.value = text;
  b.dispatchEvent(new InputEvent("input", { bubbles: true }));
};
const tick = (name: string) => box(name)?.click();
async function page(settings: P = {}) {
  const { AgentsPage } = await import("../views/agentsPage");
  end = render(
    () =>
      createComponent(AgentsPage, {
        locked: () => false,
        read: (key: string) => settings[key],
        again: () => undefined,
      }),
    root,
  );
  await rest();
}
beforeEach(() => {
  root = document.body.appendChild(document.createElement("div"));
  Object.assign(d, { asked: [], connections: [], found: [], rules: {}, fails: {} });
  d.accounts = [copilot];
  Element.prototype.scrollIntoView ??= () => undefined;
});
afterEach(() => {
  end();
  root.remove();
});

it("adds Copilot with a key beside the one with a subscription", async () => {
  await page();
  const { addOwnKey } = await import("../core/own");
  addOwnKey();
  await rest();
  expect(button("My own key or model")?.getAttribute("aria-pressed")).toBe("true");
  expect(box("Address")?.value).toBe("https://api.openai.com/v1");
  expect(button("Show its models")?.disabled).toBe(true);
  type("Name", "Copilot, my key");
  button("Add")?.click();
  await rest();
  expect(root.querySelector('[role="alert"]')?.textContent).toBe("The key is missing.");
  expect(of("settings.set")).toEqual([]);

  type("Key", " sk-made-up ");
  button("Show its models")?.click();
  await rest();
  expect(of("ai.connection.look")[0]?.key).toBe("sk-made-up");
  // No more rows than one can look through, and the others are not hidden silently.
  expect(root.querySelectorAll(".own-models li")).toHaveLength(40);
  expect(root.textContent).toContain("22 more.");
  type("Find or add a model", "banned");
  expect(box("gpt-banned")?.disabled).toBe(true);
  type("Find or add a model", "gpt-a");
  tick("gpt-a");
  expect(box("Tokens that gpt-a reads at once")?.value).toBe("128,000");

  d.test = {
    ok: true,
    steps: [
      { ok: true, what: "reached", text: "api.openai.com answers." },
      { ok: false, what: "length", text: "It reads only 32,000 tokens at once." },
    ],
    model: { id: "gpt-a", reads: 32000, tools: true },
    tokens: 42,
  };
  button("Test")?.click();
  await rest();
  expect(of("ai.connection.test")[0]).toMatchObject({ model: "gpt-a", key: "sk-made-up" });
  const found = root.querySelector('[aria-label="What the test found"]');
  expect(found?.querySelectorAll("li.s-warn")).toHaveLength(1);
  expect(found?.textContent).toContain("42 tokens");
  expect(box("Tokens that gpt-a reads at once")?.value).toBe("32,000");

  button("Add")?.click();
  await rest();
  expect(of("ai.connection.key")).toEqual([
    expect.objectContaining({ id: "copilot_my_key", key: "sk-made-up" }),
  ]);
  expect(set("ai.connections.copilot_my_key")).toEqual({
    ...{ kind: "openai", name: "Copilot, my key", address: "https://api.openai.com/v1" },
    models: [{ id: "gpt-a", reads: 32000, tools: true }],
  });
  expect(set("ai.agents.copilot_my_key")).toEqual({
    ...{ kind: "copilot", name: "Copilot, my key", connection: "copilot_my_key", only_in: [] },
  });
  // The key is in no setting, and the form is gone.
  expect(JSON.stringify(of("settings.set"))).not.toContain("sk-made-up");
  expect(box("Key")).toBeNull();
});

it("offers what runs on this computer, and needs no key for it", async () => {
  const models = [{ id: "qwen", reads: 65536, tools: true }];
  d.found = [{ kind: "ollama", title: "Ollama", address: "http://localhost:11434", models }];
  await page();
  button("Add an account")?.click();
  // The makers' own one first: nothing is searched for.
  expect(of("ai.connection.found")).toEqual([]);
  const { addOwnKey } = await import("../core/own");
  addOwnKey();
  await rest();
  expect(root.textContent).toContain("Ollama runs on this computer with 1 model");
  button("Use Ollama")?.click();
  await rest();
  expect(box("Name")?.value).toBe("Copilot with Ollama");
  button("Add")?.click();
  await rest();
  expect(of("ai.connection.key")).toEqual([]);
  expect(set("ai.connections.copilot_with_ollama")).toMatchObject({ kind: "ollama", models });
});

it("saves nothing that the daemon refuses, and says why", async () => {
  d.fails["ai.connection.check"] = "Your organisation allows other addresses only.";
  await page();
  const { addOwnKey } = await import("../core/own");
  addOwnKey();
  await rest();
  type("Name", "Mine");
  type("Key", "k");
  type("Find or add a model", "m-1");
  button("Add it")?.click();
  button("Add")?.click();
  await rest();
  expect(root.textContent).toContain("allows other addresses only");
  expect([of("settings.set"), of("ai.connection.key")]).toEqual([[], []]);
  expect(button("Add")?.disabled).toBe(false);
});

it("shows each with its mark, where it is and what it used; a change keeps its other settings", async () => {
  d.connections = [router, { ...router, id: "given", name: "Acme gateway", locked: true }];
  d.accounts = [
    copilot,
    { ...copilot, id: "r", name: "Router", connection: router, sign_in: null },
  ];
  await page({ "ai.agents.r": { kind: "copilot", connection: "router", options: { mode: "x" } } });
  const row = [...root.querySelectorAll(".agents-line")].find((x) =>
    x.textContent?.startsWith("Routerown key"),
  );
  expect(row?.textContent).toContain("a/b and 1 more, at openrouter.ai");
  expect(row?.textContent).toContain("Today 1,000 tokens of 5,000");
  expect(root.textContent).toContain("For GitHub Copilot, at openrouter.ai. Given by your");

  button("More for Router")?.click();
  await rest();
  const { contextMenu } = await import("../core/menu");
  const change = contextMenu()?.items.find((i) => i !== "-" && i.label === "Change…");
  if (change && change !== "-") change.run?.();
  await rest();
  expect(box("Key")?.placeholder).toBe("Kept in your keychain");
  expect(box("Key")?.value).toBe("");
  type("Name", "Router two");
  button("Save")?.click();
  await rest();
  expect(of("ai.connection.key")).toEqual([]);
  expect(set("ai.agents.r")).toEqual({
    ...{ kind: "copilot", name: "Router two", connection: "router", only_in: [] },
    options: { mode: "x" },
  });
});

it("gives an account over what the organisation set: only its key and name are asked", async () => {
  d.connections = [{ ...router, id: "given", name: "Acme gateway", locked: true, has_key: false }];
  await page();
  button("Use it…")?.click();
  await rest();
  expect(box("Address")).toBeNull();
  expect(root.textContent).toContain("Set by your organisation");
  type("Key", "k");
  button("Add")?.click();
  await rest();
  expect(of("ai.connection.key")).toEqual([{ id: "given", key: "k" }]);
  expect(of("settings.set").map((p) => p.key)).toEqual(["ai.agents.acme_gateway"]);
  expect(set("ai.agents.acme_gateway")).toMatchObject({ connection: "given" });
});

it("is closed where the organisation does not allow it", async () => {
  d.rules = { closed: true };
  await page();
  button("Add an account")?.click();
  await rest();
  expect(button("My own key or model")).toBeUndefined();
  const { addOwnKey } = await import("../core/own");
  addOwnKey();
  await rest();
  expect(root.textContent).toContain("does not allow keys and models of your own");
  expect(box("Key")).toBeNull();
});

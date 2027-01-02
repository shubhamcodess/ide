import { expect, it } from "vitest";
import { standing } from "../core/accountText";
import {
  type Connection,
  costs,
  draftFrom,
  emptyDraft,
  findModels,
  goesTo,
  type Kind,
  keyHolds,
  lacks,
  lacksToAsk,
  markOf,
  modelSays,
  specOf,
  spentSays,
  wholeOf,
  withKind,
} from "../core/ownText";

/** Copilot with a key or a model of one's own: what is said and saved (ADR-0148). */
const kind = (id: string, address: string, needs_key: boolean, more: Partial<Kind> = {}): Kind => ({
  ...{ id, title: id, address, needs_key, lists: true, allowed: true },
  ...more,
});
const KINDS = [
  kind("openai", "https://api.openai.com/v1", true, { allowed: false }),
  kind("openrouter", "https://openrouter.ai/api/v1", true),
  kind("ollama", "http://localhost:11434", false),
  kind("azure", "", true, { lists: false }),
];
const mine: Connection = {
  id: "router",
  name: "Router",
  kind: "openrouter",
  address: "https://openrouter.ai/api/v1",
  host: "openrouter.ai",
  here: false,
  stays: false,
  models: [{ id: "a/b", reads: 200000, tools: true, allowed: true }, { id: "c" }],
  usual: "a/b",
  has_key: true,
  tokens_a_day: 1000,
  price: { input: 2.5, output: 10, currency: "USD" },
};

it("starts with the first kind that is allowed, and its address goes with the kind", () => {
  const d = emptyDraft(KINDS);
  expect([d.kind, d.address]).toEqual(["openrouter", "https://openrouter.ai/api/v1"]);
  const o = withKind({ ...d, models: [{ id: "x" }], usual: "x" }, "ollama", KINDS);
  expect([o.address, o.models, o.usual]).toEqual(["http://localhost:11434", [], ""]);
  // What somebody typed stays.
  const own = withKind({ ...d, address: "https://gate.acme.example/v1" }, "azure", KINDS);
  expect(own.address).toBe("https://gate.acme.example/v1");
});

it("says what is missing, one thing at a time", () => {
  let d = { ...emptyDraft(KINDS), name: " " };
  expect(lacks(d, KINDS)).toBe("Give it a name.");
  d = { ...d, name: "Router" };
  expect(lacks(d, KINDS)).toBe("The key is missing.");
  expect(lacksToAsk({ ...d, address: "" }, KINDS)).toBe("The address is missing.");
  d = { ...d, key: "k" };
  expect(lacks(d, KINDS)).toBe("Tick at least one model.");
  d = { ...d, models: [{ id: "x" }] };
  expect(lacks(d, KINDS)).toBe("");
  expect(lacks({ ...d, limit: "many" }, KINDS)).toContain("whole number");
  expect(lacks({ ...d, limit: "0" }, KINDS)).toContain("whole number");
  expect(lacks({ ...d, price_in: "2" }, KINDS)).toContain("both");
  expect(lacks({ ...d, price_in: "2", price_out: "x" }, KINDS)).toContain("a number");
  expect(lacksToAsk({ ...d, key: "", kind: "ollama" }, KINDS)).toBe("");
});

it("takes the key that is kept only to the server it was given for", () => {
  const d = draftFrom(mine);
  expect(keyHolds(d, mine)).toBe(true);
  expect(lacks(d, KINDS, mine)).toBe("");
  expect(keyHolds({ ...d, address: "https://openrouter.ai/api/v2" }, mine)).toBe(true);
  const away = { ...d, address: "https://openrouter.ai.evil.example/api/v1" };
  expect(lacks(away, KINDS, mine)).toContain("put the key in again");
  expect(lacks({ ...away, key: "k" }, KINDS, mine)).toBe("");
});

it("saves no key, nothing empty, and gives back what was set", () => {
  const d = { ...draftFrom(mine), key: "sk-secret" };
  const spec = specOf(d);
  expect(JSON.stringify(spec)).not.toContain("sk-secret");
  expect(spec).toEqual({
    ...{ kind: "openrouter", name: "Router", address: "https://openrouter.ai/api/v1" },
    models: [{ id: "a/b", reads: 200000, tools: true }, { id: "c" }],
    ...{ usual: "a/b", tokens_a_day: 1000 },
    price: { input: 2.5, output: 10, currency: "USD" },
  });
  expect(specOf({ ...d, usual: "gone", limit: "", price_in: "", price_out: "" })).toEqual({
    ...{ kind: "openrouter", name: "Router", address: "https://openrouter.ai/api/v1" },
    models: [{ id: "a/b", reads: 200000, tools: true }, { id: "c" }],
  });
});

it("reads numbers as people write them", () => {
  expect(wholeOf("1,000,000")).toBe(1_000_000);
  expect(wholeOf("2 000")).toBe(2000);
  expect(wholeOf(" ")).toBeNull();
  for (const bad of ["1.5", "-3", "0", "1e9", "9".repeat(16)]) expect(wholeOf(bad)).toBeNaN();
});

it("finds models by parts of their names, without the ticked ones", () => {
  const all = [{ id: "openai/gpt-x" }, { id: "b/coder", name: "Coder, large" }, { id: "b/small" }];
  expect(findModels(all, "B LARGE", []).map((m) => m.id)).toEqual(["b/coder"]);
  expect(findModels(all, "b*large", []).map((m) => m.id)).toEqual(["b/coder"]);
  expect(findModels(all, "", [{ id: "b/small" }])).toHaveLength(2);
});

it("says where the words go, and what a model is for", () => {
  expect(goesTo(mine)).toBe("to openrouter.ai");
  expect(goesTo({ ...mine, here: true, stays: true, host: "localhost" })).toBe("on this computer");
  expect(goesTo({ ...mine, here: true, host: "localhost" })).toContain("sends some on");
  expect(goesTo(null)).toBe("");
  expect([markOf(mine), markOf({ ...mine, stays: true })]).toEqual(["own key", "on this computer"]);
  expect(modelSays({ id: "x", reads: 32000, tools: false })).toBe(
    "reads 32,000 tokens, for questions only",
  );
  expect(modelSays({ id: "x", allowed: false })).toContain("not allowed");
  const a = { id: "r", vendor: "copilot", own_sign_in: false, connection: mine };
  expect(standing(a)).toBe("Own key, a/b, goes to openrouter.ai");
  expect(standing({ ...a, connection: { ...mine, why: "Its key is missing." } })).toBe(
    "Its key is missing.",
  );
});

it("counts money only where a price was typed in", () => {
  const s = { input: 100_000, output: 2_000, asked: 3 };
  expect(costs(s, mine.price)).toBe("0.27 USD");
  expect(costs({ ...s, input: 10, output: 1 }, mine.price)).toBe("less than 0.01 USD");
  expect(costs({ ...s, input: 1e12 }, mine.price)).toBe("2,500,000.02 USD");
  expect(costs(s, null)).toBe("");
  expect(spentSays(s)).toBe("102,000 tokens");
  expect(spentSays({ ...s, guessed: 1 }, mine.price)).toBe("about 102,000 tokens, 0.27 USD");
  expect(spentSays({ input: 0, output: 0, asked: 0 })).toBe("");
});

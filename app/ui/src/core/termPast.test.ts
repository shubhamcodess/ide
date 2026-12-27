import { expect, it } from "vitest";
import { deedOf, endOf, type TermAsk } from "./termPast";

const ask = (more: Partial<TermAsk>): TermAsk => ({
  ask: "a",
  at: 1000,
  ms: 2100,
  agent: "acme",
  model: "Small",
  root: "/shop",
  say: "largest files",
  output: false,
  command: "ls -S",
  about: "",
  says: "",
  failed: false,
  stopped: false,
  ran: null,
  ...more,
});

it("a question of a terminal says what came of it", () => {
  expect(endOf(ask({}))).toBe("not run");
  expect(endOf(ask({ ran: "ls -S" }))).toBe("run");
  expect(endOf(ask({ ran: "ls -Sr" }))).toBe("changed, then run");
  expect(endOf(ask({ command: "", says: "Which?" }))).toBe("answered in words");
  expect(endOf(ask({ command: "", stopped: true }))).toBe("stopped");
  const d = deedOf(ask({ failed: true, command: "" }));
  expect([d.bad, d.about, d.sort]).toEqual([true, "largest files", "terminal"]);
  expect(deedOf(ask({})).about).toBe("largest files  →  ls -S");
  expect(deedOf(ask({})).note).toMatch(/^not run, 2/);
});

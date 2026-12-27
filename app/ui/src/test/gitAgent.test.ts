import { beforeEach, describe, expect, it, vi } from "vitest";

const call = vi.fn();
vi.mock("../core/rpc", () => ({ call: (...a: unknown[]) => call(...a) }));

import { drop, goOn, markOf, pause, plan, run, stopText, workOf } from "../core/gitAgent";

const step = (title: string, more = {}) => ({
  title,
  about: [],
  shown: [],
  command: "git.fetch",
  destructive: false,
  lasting: false,
  status: "pending",
  ...more,
});
const made = (state: string, next: number, more = {}) => ({
  id: "p",
  summary: "Sync",
  steps: [step("a"), step("b"), step("c")],
  state,
  next,
  stop: null,
  ...more,
});
let at = 0;
const commands = () => call.mock.calls.map((c) => c[0]);

describe("a plan of the Git agent", () => {
  beforeEach(() => {
    call.mockReset();
    at += 1;
  });
  const root = () => `/r${at}`;

  it("runs nothing before the yes, then one step after the other", async () => {
    let n = 0;
    call.mockImplementation(async (c: string) => {
      if (c === "ai.git.plan") return made("proposed", 0);
      if (c === "ai.git.confirm") return made("confirmed", 0);
      n += 1;
      return made(n === 3 ? "done" : "confirmed", n);
    });
    await plan(root(), { say: "sync" });
    expect(commands()).toEqual(["ai.git.plan"]);
    await run(root(), true);
    expect(commands().slice(1)).toEqual([
      "ai.git.confirm",
      "ai.git.step",
      "ai.git.step",
      "ai.git.step",
    ]);
    expect(workOf(root()).plan?.state).toBe("done");
    expect(workOf(root()).busy).toBe("");
  });

  it("waits after each step when asked to, and pauses", async () => {
    let n = 0;
    call.mockImplementation(async (c: string) => {
      if (c === "ai.git.plan") return made("proposed", 0);
      if (c === "ai.git.confirm") return made("confirmed", 0);
      n += 1;
      if (n === 2) pause(root());
      return made("confirmed", n);
    });
    await plan(root(), { say: "sync" });
    await run(root(), false);
    expect(n).toBe(1);
    await run(root(), true);
    expect(n).toBe(2);
  });

  it("stops at a question, and only a yes to it goes on", async () => {
    call.mockImplementation(async (c: string) => {
      if (c === "ai.git.plan") return made("proposed", 0);
      if (c === "ai.git.confirm") return made("confirmed", 0);
      if (c === "ai.git.continue") return made("done", 3);
      return made("stopped", 0, { stop: { kind: "confirm_required", details: {} } });
    });
    await plan(root(), { say: "push" });
    await run(root(), true);
    expect(workOf(root()).plan?.state).toBe("stopped");
    expect(commands().filter((c) => c === "ai.git.step")).toHaveLength(1);
    goOn(root(), true);
    await vi.waitFor(() => expect(workOf(root()).plan?.state).toBe("done"));
    expect(call.mock.calls.at(-1)?.[1]).toEqual({ plan: "p", confirm: true });
  });

  it("does not run a plan whose repository moved, and tells a failure once", async () => {
    call.mockImplementation(async (c: string) => {
      if (c === "ai.git.plan") return made("proposed", 0);
      if (c === "ai.git.show") return made("proposed", 0);
      throw new Error("the repository moved since; plan again");
    });
    await plan(root(), { say: "push" });
    await run(root(), true);
    expect(commands()).not.toContain("ai.git.step");
    expect(workOf(root()).fault).toContain("moved");
    await drop(root());
  });

  it("says why it waits and what cannot be undone", () => {
    expect(stopText({ kind: "conflicts", conflicts: ["a", "b"] }).text).toBe("2 files clash.");
    const lost = { remote_commits: [{ subject: "Theirs" }] };
    expect(stopText({ kind: "confirm_required", details: { will_lose: lost } })).toEqual({
      text: "The server would lose 1 commit:",
      lost: ["Theirs"],
    });
    expect(markOf(step("x", { lasting: true, destructive: true }) as never)).toBe(
      "Cannot be undone",
    );
    expect(markOf(step("x") as never)).toBe("");
  });
});

import { expect, test } from "vitest";
import type { Step } from "../core/agentText";
import { helpersIn, papersIn, readIn, skillsIn, tokens } from "../core/sessionPanel";

const did = (more: object) =>
  ({
    n: 1,
    at: 0,
    until: null,
    rev: 1,
    kind: "did",
    call: "a",
    title: "Task",
    tool: "other",
    status: "completed",
    files: [],
    out: [],
    ...more,
  }) as unknown as Step;

test("agents that an agent called are told by the call itself", () => {
  const steps = [
    did({
      input: { subagent_type: "Explore", description: "Find the uses" },
      status: "in_progress",
    }),
    did({ call: "b", input: { agent_type: "review", name: "Reviewer" }, status: "failed" }),
    did({ call: "c", input: { command: "ls" } }),
  ];
  expect(helpersIn(steps, true).map((h) => [h.title, h.kind, h.state])).toEqual([
    ["Find the uses", "Explore", "works"],
    ["Reviewer", "review", "failed"],
  ]);
  // Its turn ended: nothing of it works any more.
  expect(helpersIn(steps, false)[0]?.state).toBe("done");
});

test("what was read, which skills it used, and the documents it made", () => {
  const steps = [
    { kind: "said", who: "person", text: "", pieces: [{ title: "git", at: { kind: "skill" } }] },
    did({ tool: "read", files: [{ path: "A.java" }] }),
    did({ tool: "read", files: [{ path: "B.kt" }] }),
    did({ tool: "read", files: [{ path: "A.java" }] }),
    did({ ours: "skill_read", input: { name: "kafka" } }),
    did({ out: [{ path: "NOTES.md", old: null, new: "x" }] }),
    did({ out: [{ path: "README.md", old: "x", new: "y" }] }),
    did({ out: [{ path: "Price.java", old: null, new: "x" }] }),
  ] as Step[];
  expect(readIn(steps)).toEqual(["A.java", "B.kt"]);
  expect(skillsIn(steps)).toEqual(["git", "kafka"]);
  expect(papersIn(steps)).toEqual(["NOTES.md"]);
  expect([tokens(900), tokens(76_400), tokens(1_000_000)]).toEqual(["900", "76k", "1M"]);
});

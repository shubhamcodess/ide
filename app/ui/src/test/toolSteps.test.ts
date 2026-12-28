import { expect, test } from "vitest";
import { cameOut, commandIn, type Did, givenTo, readable, stepOf } from "../core/agentText";
import { shownSteps } from "../views/agentSteps";

const did = (n: number, more: Partial<Did>): Did =>
  ({
    n,
    at: n,
    until: n,
    rev: n,
    kind: "did",
    call: `k${n}`,
    title: "",
    tool: "other",
    status: "completed",
    files: [],
    out: [],
    ...more,
  }) as Did;

test("a command is told by what it is for, or without the way to its folder", () => {
  expect(commandIn("cd /a/b && ls -la")).toBe("ls -la");
  expect(commandIn('cd "/a b"\n# look\ngrep x\nwc -l')).toBe("grep x …");
  expect(commandIn("cd /a/b")).toBe("cd /a/b");
  const input = { command: "cd /a && ls", description: "List the services" };
  expect(stepOf(did(1, { tool: "execute", input })).about).toBe("List the services");
  expect(stepOf(did(1, { title: "mcp__jira__find_issue" })).about).toBe("jira: find issue");
  expect(stepOf(did(1, { title: "ToolSearch" })).about).toBe("Looked for tools");
});

test("a line says how it came out, and the parts below what went in", () => {
  expect(cameOut(did(1, { tool: "execute", out: [{ terminal: "t", exit: 2 }] }))).toBe("exit 2");
  expect(cameOut(did(1, { tool: "search", out: [{ text: "```\na\nb\n```" }] }))).toBe("2 lines");
  expect(givenTo(did(1, { input: { max_results: 5, empty: "" } }))).toEqual([["max results", "5"]]);
  expect(readable('{"a":[1]}')).toBe('{\n  "a": [\n    1\n  ]\n}');
  expect(readable("[INFO] ok\n")).toBe("[INFO] ok");
});

test("steps of a helper and of the own list are not among the others", () => {
  const steps = [
    did(1, { tool: "think", input: { subagent_type: "Explore" }, status: "in_progress" }),
    did(2, { tool: "read", within: "k1" }),
    did(3, { tool: "think", title: "Create task: Look" }),
    {
      n: 4,
      at: 4,
      until: null,
      rev: 4,
      kind: "plan",
      steps: [{ content: "Look", status: "pending" }],
    },
  ] as never[];
  expect(shownSteps(steps, false, true).map((s) => s.n)).toEqual([1]);
  expect(shownSteps(steps, true, true).map((s) => s.n)).toEqual([1, 2, 3]);
});

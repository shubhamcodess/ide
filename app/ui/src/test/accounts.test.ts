import { describe, expect, it } from "vitest";
import { signedAs, standing } from "../core/accountText";
import { deedsOf, type Step } from "../core/agentText";
import { RpcError } from "../core/rpc";
import { wordsOf } from "../core/windowErrors";

const mine = { id: "claude_personal", vendor: "claude", own_sign_in: true };
const terminal = { id: "claude", vendor: "claude", own_sign_in: false };
describe("an account in a list", () => {
  it("says whose it is and who is signed in", () => {
    expect(standing(mine, { signed_in: true, as: "a@example.com", plan: "pro" })).toBe(
      "A sign-in of its own. Signed in as a@example.com, pro",
    );
    expect(standing(mine, { signed_in: false })).toBe("A sign-in of its own. Not signed in");
    expect(standing(terminal)).toBe("The one your terminal uses");
    expect(standing(terminal, { signed_in: null })).toBe("The one your terminal uses");
  });
  it("names the server of a company, which decides whose sign-in counts", () => {
    const address = { host: "ai.example", from: "/Users/me/.claude/settings.json" };
    expect(standing(terminal, { signed_in: true, address })).toBe(
      "The one your terminal uses. Goes to ai.example, set in ~/.claude/settings.json",
    );
  });
  it("leaves out what is not known", () => {
    expect(signedAs({ signed_in: true })).toBe("Signed in");
  });
});
describe("errors of the window", () => {
  it("are told, but not answers of the daemon and noise", () => {
    expect(wordsOf(new TypeError("x is null"))).toBe("TypeError: x is null");
    expect(wordsOf(new RpcError(1, "no"))).toBeNull();
    expect(wordsOf("ResizeObserver loop completed with undelivered notifications.")).toBeNull();
    expect(wordsOf(undefined)).toBeNull();
  });
});

describe("what agents did", () => {
  const base = { until: null, rev: 1 };
  const did = (n: number, tool: string, status: string, until: number | null = null) =>
    ({
      ...base,
      kind: "did",
      n,
      at: 1000,
      until,
      call: `c${n}`,
      title: "x",
      tool,
      status,
      files: tool === "execute" ? [] : [{ path: "/p/Stock.kt" }],
      out: [],
      input: tool === "execute" ? { command: "./gradlew test" } : null,
    }) as Step;
  const steps: Step[] = [
    { ...base, kind: "said", n: 1, at: 1, who: "person", text: "go" },
    did(2, "edit", "completed", 1400),
    did(3, "execute", "failed", 9000),
    did(4, "read", "in_progress"),
    {
      ...base,
      kind: "asked",
      n: 5,
      at: 5,
      id: "q",
      title: "Run it",
      call: "c3",
      options: [],
      answer: "Allow once",
      by: "setting",
    },
  ];
  it("is one row for each file, command and question", () => {
    const d = deedsOf("a", steps, true);
    expect(d.map((x) => [x.id, x.sort, x.verb, x.about, x.note])).toEqual([
      ["a:2", "changes", "Edited", "Stock.kt", ""],
      ["a:3", "commands", "Ran", "./gradlew test", "failed"],
      ["a:4", "reading", "Read", "Stock.kt", ""],
      ["a:5", "questions", "Asked", "Run it", "Allow once, by your settings"],
    ]);
    expect(d.map((x) => x.live)).toEqual([false, false, true, false]);
    expect(deedsOf("a", steps, false).some((x) => x.live)).toBe(false);
  });
});

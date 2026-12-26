import { describe, expect, it } from "vitest";
import {
  doing,
  formOf,
  given,
  type Known,
  lacks,
  lineOf,
  type Server,
  sayTried,
  type Tried,
  wordsOf,
} from "../core/mcp";

describe("MCP servers", () => {
  it("cut a command as a shell does, and write it the same way back", () => {
    for (const words of [
      ["npx", "-y", "@company/server@1.2"],
      ["C:/Program Files/a.exe", "it's", "", 'say "hi"'],
      ["run", `$\{KEY:-none}`, "a\\b", "x y"],
    ]) {
      const [command, ...args] = words;
      expect(wordsOf(lineOf({ command, args }))).toEqual(words);
    }
    expect(wordsOf(`a "b \\"c\\"" d\\ e`)).toEqual(["a", 'b "c"', "d e"]);
    expect(wordsOf("  ")).toEqual([]);
  });

  it("keep values that nobody touched, and what is chosen elsewhere", () => {
    const old: Server = {
      name: "jira",
      type: "http",
      url: "https://mcp.example.com/mcp",
      headers: ["X-Key"],
      without: ["delete"],
      agents: ["claude"],
    };
    const f = formOf(old);
    f.headers.push(["X-New", "made-up"], ["", "nobody"]);
    expect(given(f, old)).toMatchObject({
      name: "jira",
      headers: { "X-Key": null, "X-New": "made-up" },
      without: ["delete"],
      agents: ["claude"],
      off: false,
    });
    expect(given(f, old)).not.toHaveProperty("command");
  });

  it("say what is missing", () => {
    const f = formOf({ name: "a b", type: "stdio" });
    expect(lacks(f)).toMatch(/letters/);
    expect(lacks({ ...f, name: "a" })).toMatch(/command/);
    expect(lacks({ ...f, name: "a", line: "npx x" })).toBe("");
    expect(lacks({ ...f, name: "a", type: "http", url: "example.com" })).toMatch(/address/);
    expect(lacks({ ...f, name: "a", type: "sse", url: "https://example.com/sse" })).toBe("");
  });

  it("say how they do in a word", () => {
    const k = (is: Known["is"], more: object = {}) =>
      doing({ is, server: { name: "a", type: "stdio" }, told: null, ...more } as Known);
    expect(k("off")).toBe("Not tried yet");
    expect(k("off", { told: {} })).toBe("Ready");
    expect(k("on")).toBe("Running");
    expect(k("on", { refused: "not on the list" })).toBe("Not allowed");
    expect(k("failed", { server: { off: true } })).toBe("Off");
  });

  it("say what came of a test", () => {
    const told = { tools: 1 } as Tried["told"];
    expect(sayTried({ is: "on", why: "", told })).toBe("It works and has 1 tool.");
    expect(sayTried({ is: "on", why: "" })).toContain("no tools");
    expect(sayTried({ is: "sign_in", why: "" })).toContain("sign in once it is added");
    expect(sayTried({ is: "failed", why: "Nobody answers" })).toBe("Nobody answers");
  });
});

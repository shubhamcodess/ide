import { describe, expect, it } from "vitest";
import { cleaned, type Hook, lacks, saysOf } from "./agentHooks";
import { asksFor, choicesOf } from "./agentTools";

describe("hooks", () => {
  it("keeps only what its moment knows", () => {
    const h: Hook = { on: "end", do: "refuse", match: ["x"], run: " tell.sh ", text: "why" };
    expect(cleaned(h)).toEqual({ name: undefined, on: "end", do: "run", run: "tell.sh" });
    const b = cleaned({ on: "before", do: "ask", match: ["git push*", " ", ""] });
    expect(b.match).toEqual(["git push*"]);
  });
  it("says what is missing", () => {
    expect(lacks({ on: "before", do: "allow" })).toContain("what it is about");
    expect(lacks({ on: "edit" })).toContain("program");
    expect(lacks({ on: "start", do: "say" })).toContain("words");
    expect(lacks({ on: "before", do: "refuse", match: "rm *" })).toBe("");
  });
  it("is one line", () => {
    expect(saysOf({ on: "before", do: "refuse", match: "rm *" })).toBe(
      "Before a command or a change: refuse it (rm *)",
    );
  });
});

describe("tools", () => {
  it("offers only choices that differ", () => {
    const of = (...n: ("free" | "look" | "act" | "always")[]) =>
      choicesOf(n.map((need) => ({ need }))).map((c) => c.label);
    expect(of("free")).toEqual(["Off", "On"]);
    expect(of("free", "look")).toEqual(["Off", "Ask", "Allow"]);
    expect(of("look", "act")).toEqual(["Off", "Ask", "Look freely, ask to change", "Allow"]);
    expect(of("look", "always")).toEqual(["Off", "Ask", "Look freely, ask to change"]);
  });
  it("says when it asks", () => {
    expect(asksFor("always", "allow")).toBe("Always asks");
    expect(asksFor("act", "look")).toBe("Asks");
    expect(asksFor("look", "ask")).toBe("Asks once a session");
  });
});

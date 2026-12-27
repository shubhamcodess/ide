import { describe, expect, it } from "vitest";
import { lineOf, mayGoOn, wordOf } from "../editor/ghost";
import { paceOf } from "../views/agentCommit";

describe("suggested code", () => {
  it("is taken by words and lines in Java and Kotlin", () => {
    expect(wordOf("order.total()")).toBe("order");
    expect(wordOf(".total()")).toBe(".");
    expect(wordOf(" größe + 1")).toBe(" größe");
    expect(wordOf("?: return")).toBe("?:");
    expect(wordOf("\n        val a")).toBe("\n        val");
    expect(lineOf("a + b;\n}")).toBe("a + b;");
    expect(lineOf("\n  val a = 1\n  a")).toBe("\n  val a = 1");
  });

  it("comes by itself only where the line may go on", () => {
    for (const t of ["", ")", ");", "  }"]) expect(mayGoOn(t)).toBe(true);
    for (const t of ["name", ") foo", " + 1"]) expect(mayGoOn(t)).toBe(false);
  });

  it("says how fast it was", () => {
    expect(paceOf(undefined)).toBe("");
    expect(paceOf({ ms: 640, shown: 3, taken: 1 })).toContain("in 0.6 s here; 3 shown, 1 taken");
    expect(paceOf({ ms: 4200, shown: 3, taken: 1 })).toContain("better by the key");
  });
});

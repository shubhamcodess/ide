import { describe, expect, it } from "vitest";
import type { TestResult } from "../core/running";
import { valuesBeside } from "../editor/runGutter";
import { verdictsOf } from "../editor/testing";
import { line, pastedVars, words } from "../views/runConfigs";

const result = (method: string, outcome: TestResult["outcome"]): TestResult => ({
  class: "a.BillTest",
  method,
  name: method,
  outcome,
  time_ms: 1,
});

describe("results beside the code", () => {
  it("the worst of a method that ran several times counts, and for its class", () => {
    const v = verdictsOf([
      result("adds", "failed"),
      result("adds", "passed"),
      result("b", "passed"),
    ]);
    expect(v.get("a.BillTest#adds")).toBe("failed");
    expect(v.get("a.BillTest#b")).toBe("passed");
    expect(v.get("a.BillTest")).toBe("failed");
  });
  it("a new run takes the place of the old one", () => {
    const before = verdictsOf([result("adds", "failed")]);
    expect(verdictsOf([result("adds", "passed")], before).get("a.BillTest")).toBe("passed");
  });
});

describe("values beside the code", () => {
  it("names each once, not calls, words in text or members of others", () => {
    const v = valuesBeside(
      ['log("sum " + sum + sum); // price', "order.price = total(price);", "return;"],
      [
        { name: "sum", value: "3" },
        { name: "price", value: "7" },
        { name: "total", value: "x" },
      ],
    );
    expect(v.get(0)).toBe("sum = 3");
    expect(v.get(1)).toBe("price = 7");
    expect(v.has(2)).toBe(false);
  });
});

describe("a line of options", () => {
  it("splits as a shell does and comes back the same", () => {
    const list = ["-Dname=two words", "-Xmx1g", 'say "hi"', "C:\\temp", "", "it's"];
    expect(words(line(list))).toEqual(list);
    expect(words(`-Da='x y' b"c d"e`)).toEqual(["-Da=x y", "bc de"]);
  });
  it("takes pasted variables from a file or from another program", () => {
    expect(pastedVars('A=1;B_X=two words\nexport C="q=1"\n# no')).toEqual([
      ["A", "1"],
      ["B_X", "two words"],
      ["C", "q=1"],
    ]);
    expect(pastedVars("WHO")).toEqual([]);
  });
});

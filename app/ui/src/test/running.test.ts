import { describe, expect, it } from "vitest";
import type { TestResult } from "../core/running";
import { differs, frameName, meant, sayValue } from "../editor/debug";
import { asText, fromText, joined, KEPT, pastedVars } from "../editor/envText";
import { valuesBeside } from "../editor/runGutter";
import { verdictsOf } from "../editor/testing";
import { line, words } from "../views/runConfigs";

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
    const said = (i: number) => v.get(i)?.map((x) => x.text);
    expect(said(0)).toEqual(["sum = 3"]);
    expect(said(1)).toEqual(["price = 7"]);
    expect(v.has(2)).toBe(false);
  });

  it("a value is said where it comes first, is given or is stopped at, not at each use", () => {
    const v = valuesBeside(
      ["void add(Item item) {", "items.add(item);", "sold += item.count();", "return sold;"],
      [
        { name: "item", value: 'Till$Item@9 "Item[name=tea]"' },
        { name: "sold", value: "3", changed: true },
        { name: "items", value: "ArrayList@4 size=1" },
      ],
    );
    expect([0, 1, 2, 3].map((i) => v.get(i)?.map((x) => x.text))).toEqual([
      ["item = Item[name=tea]"],
      ["items = 1 element"],
      ["sold = 3"],
      ["sold = 3"],
    ]);
    expect(v.get(3)?.[0]?.changed).toBe(true);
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
    expect(pastedVars("Note: this is a sentence")).toEqual([]);
  });
  it("reads variables the many ways they are pasted", () => {
    const two = [
      ["A", "1"],
      ["B", "x,y"],
    ];
    for (const t of [
      "A=1,B=x,y",
      "A=1; B=x,y;",
      "docker run -e A=1 -e B=x,y",
      '{"A": 1, "B": "x,y"}',
      "A: 1\nB: 'x,y'",
      '- name: A\n  value: "1"\n- name: B\n  value: x,y',
      "set A=1\r\nset B=x,y",
    ])
      expect(pastedVars(t)).toEqual(two);
  });
  it("text and table are the same list, and a secret is never written out", () => {
    const have = joined(
      [],
      [
        ["A", "1"],
        ["DB_PASSWORD", "test"],
      ],
      true,
    );
    expect(have[1]?.secret).toBe(true);
    const text = asText(have);
    expect(text).toBe(`A=1\nDB_PASSWORD=${KEPT}`);
    expect(fromText(`${text}\nC=3`, have, true).map((v) => [v.name, v.value])).toEqual([
      ["A", "1"],
      ["DB_PASSWORD", "test"],
      ["C", "3"],
    ]);
    expect(fromText("C=3", have, true)).toHaveLength(1);
  });
});

describe("the debugger's words", () => {
  it("frames of both debuggers read the same", () => {
    expect(frameName("Till.add(Till$Item)")).toEqual({ method: "add", owner: "Till" });
    expect(frameName("at com.corp.Till.add(Till.kt:14)")).toEqual({ method: "add", owner: "Till" });
    expect(frameName("something else")).toEqual({ method: "something else", owner: "" });
  });
  it("a value is marked when it is not what it was at the stop before", () => {
    const known = new Map();
    expect(differs(known, "a", 1, "1")).toBe(false);
    expect(differs(known, "a", 1, "1")).toBe(false);
    expect(differs(known, "a", 2, "2")).toBe(true);
    // Read once more at the same stop, it is still new.
    expect(differs(known, "a", 2, "2")).toBe(true);
    expect(differs(known, "a", 3, "2")).toBe(false);
  });
  it("values are said by what they are", () => {
    expect(sayValue({ value: 'com.corp.Till$Item@9 "Item[a]"' })).toEqual({
      type: "Item@9",
      text: "Item[a]",
      kind: "",
    });
    // Spring stands in front of the class: its zeros say nothing.
    expect(sayValue({ value: "com.live.Shop$$SpringCGLIB$$0@44" }).type).toBe("Shop proxy@44");
    expect(sayValue({ value: '"tea"' }).kind).toBe("string");
    expect(sayValue({ value: "-2.5" }).kind).toBe("number");
    expect(sayValue({ value: "null" }).kind).toBe("word");
  });
  it("only the exceptions that were named stop it", () => {
    expect(meant([], "a.B: no")).toBe(true);
    expect(meant(["IllegalStateException"], "java.lang.IllegalStateException: no")).toBe(true);
    expect(meant(["a.C"], "a.B: no")).toBe(false);
  });
});

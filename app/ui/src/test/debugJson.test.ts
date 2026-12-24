import { EditorState } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import { harmless, sayValue, type Variable } from "../editor/debug";
import { toJson } from "../editor/debugJson";
import { expressionAt } from "../editor/runGutter";

let last = 0;
const made = new Map<number, Variable[]>();
const v = (name: string, value: string, type?: string | null, inside?: Variable[]): Variable => {
  const reference = inside ? ++last : 0;
  if (inside) made.set(reference, inside);
  return { name, value, type, reference };
};
const json = (x: Variable) => toJson(x, async (y) => made.get(y.reference) ?? []);

describe("a value as JSON", () => {
  it("from what the Java debugger says", async () => {
    const order = v("order", "Till$Order@11", "Till$Order", []);
    made
      .get(order.reference)
      ?.push(
        v("day", 'LocalDate@21 "2026-12-24"', "LocalDate", []),
        v("id", "1234567890123456789", "long"),
        v("lines", "ArrayList@22 size=1", "ArrayList", [
          v("0", 'Till$Line@50 "Line[name=tea]"', "Till$Line", [
            v("name", '"for "later""', "String", []),
            v("price", 'BigDecimal@52 "1.50"', "BigDecimal", []),
            v("kind", 'Till$Kind@53 "TEA"', "Till$Kind", [
              v("name", '"TEA"', "String", []),
              v("ordinal", "0", "int"),
            ]),
          ]),
        ]),
        v("none", "ArrayList@23 size=0", "ArrayList", []),
        v("stock", "LinkedHashMap@25 size=1", "LinkedHashMap", [
          v("0", 'LinkedHashMap$Entry@58 "tea":"5"', "LinkedHashMap$Entry", [
            v("key", '"tea"', "String", []),
            v("value", 'Integer@60 "5"', "Integer", []),
          ]),
        ]),
        { ...order, name: "next" },
      );
    const r = await json(order);
    expect(r.text).toBe(
      '{"day":"2026-12-24","id":1234567890123456789,"lines":[{"name":"for \\"later\\"","price":1.50,"kind":"TEA"}],"none":[],"stock":{"tea":5},"next":null}',
    );
    expect(r.left).toBe(1);
  });
  it("from what the Kotlin debugger says", async () => {
    const r = await json(
      v("order", "shop.Order@2d98a335", "Order@608", [
        v("note", '"tea"', null, []),
        v("day", '"2026-12-24"', "LocalDate@866", [v("year", "2026")]),
        v("lines", " size = 1", "ArrayList@867", [v("0", "3", null)]),
        v("marks", "[1, 2]", "int[2]@869", [v("0", "1"), v("1", "2")]),
        v("stock", " size = 1", "LinkedHashMap@868", [
          v("0", '"tea" -> {Integer@883} 5', null, [
            v("key", '"tea"', null, []),
            v("value", "5", "Integer@883", []),
          ]),
        ]),
      ]),
    );
    expect(r).toEqual({
      text: '{"note":"tea","day":"2026-12-24","lines":[3],"marks":[1,2],"stock":{"tea":5}}',
      left: 0,
    });
  });
});

describe("values over the code", () => {
  it("are said without packages and numbers nobody reads", () => {
    const text = (value: string, type?: string) => sayValue({ value, type }).text;
    expect(text('"Vets(vetList=[org.corp.vet.Vet@1a, x])"', "Vets@5")).toBe(
      "Vets(vetList=[Vet@1a, x])",
    );
    expect(sayValue({ value: '"org.corp.SimpleRepo@5fd0"', type: "Proxy@4" })).toMatchObject({
      type: "SimpleRepo@5fd0",
      text: "",
    });
    expect(text('"tea" -> {Integer@883} 5')).toBe('"tea" -> 5');
    expect(text('"see a.b.C"', "String")).toBe('"see a.b.C"');
  });
  it("the expression at a place, with its call when it may be called", () => {
    const line = "  sum += order.lines.get(at(1)).count;";
    const s = EditorState.create({ doc: line });
    expect(expressionAt(s, line.indexOf("rder"))).toBe("order");
    expect(expressionAt(s, line.indexOf("ines"))).toBe("order.lines");
    expect(expressionAt(s, line.indexOf("et("))).toBe("");
    expect(expressionAt(s, line.indexOf("et("), true)).toBe("order.lines.get(at(1))");
    const from = line.indexOf("order");
    const chosen = EditorState.create({ doc: line, selection: { anchor: from, head: from + 11 } });
    expect(expressionAt(chosen, from + 2)).toBe("order.lines");
  });
  it("only what changes nothing is evaluated by itself", () => {
    expect(["a", "a.b?.c", "a[0].b"].every(harmless)).toBe(true);
    expect(["a()", "a = 1", "i++", "new A", "a > b"].some(harmless)).toBe(false);
  });
});

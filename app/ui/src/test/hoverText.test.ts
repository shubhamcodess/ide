import { describe, expect, it } from "vitest";
import { docBlocks, inline, parseHover, parseSignature } from "../editor/hoverText";

describe("hover text", () => {
  it("reads a method signature", () => {
    const s = parseSignature(
      "<T> Map<String, List<T>> a.b.Pay.find(String phase, List<? extends T> ids, int count) throws IllegalStateException",
    );
    expect(s).toEqual({
      word: "method",
      pkg: "a.b",
      owner: "Pay",
      before: "<T> Map<String, List<T>>",
      name: "find",
      params: [
        { type: "String", name: "phase" },
        { type: "List<? extends T>", name: "ids" },
        { type: "int", name: "count" },
      ],
      after: "throws IllegalStateException",
    });
  });
  it("reads types, constructors, fields, locals and packages", () => {
    const of = (t: string) => {
      const s = parseSignature(t);
      return s && [s.word, s.pkg, s.owner, s.before, s.name, s.after];
    };
    expect(of("java.util.List<E>")).toEqual(["type", "java.util", "", "", "List<E>", ""]);
    expect(of("a.Pay.Pay()")).toEqual(["constructor", "a", "Pay", "", "Pay", ""]);
    expect(of("int MAX_TRIES = 3")).toEqual(["field", "", "", "int", "MAX_TRIES", "= 3"]);
    expect(of("Long a.Order.id")).toEqual(["field", "a", "Order", "Long", "id", ""]);
    expect(of("Pay other - a.Pay.find(String, List<? extends T>, int)")).toEqual([
      "variable",
      "a",
      "Pay.find",
      "Pay",
      "other",
      "",
    ]);
    expect(of("com.acme.pay")).toEqual(["package", "", "", "", "com.acme.pay", ""]);
  });
  it("lays out Javadoc tags as sections, unescaped", () => {
    const md =
      "Finds it, see [Runnable](jdt://x%28y#39) and `x_y`.\n\nSecond.\n\n *  **Parameters:**\n    \n     *  **phase** the phase (DATA\\_FETCH, INFO)\n    \n     *  **count**\n *  **Returns:**\n    \n     *  the map\n *  **Throws:**\n    \n     *  [IllegalStateException](jdt://z#1) \\- when broken";
    const b = docBlocks(md);
    expect(b.map((x) => x.kind)).toEqual(["para", "para", "section", "section", "section"]);
    expect(b[0]).toEqual({
      kind: "para",
      parts: [
        { kind: "text", text: "Finds it, see " },
        { kind: "link", text: "Runnable", uri: "jdt://x%28y#39" },
        { kind: "text", text: " and " },
        { kind: "code", text: "x_y" },
        { kind: "text", text: "." },
      ],
    });
    expect(b[2]).toEqual({
      kind: "section",
      title: "Parameters",
      items: [
        { term: "phase", parts: [{ kind: "text", text: "the phase (DATA_FETCH, INFO)" }] },
        { term: "count", parts: [] },
      ],
    });
    expect(b[4]).toMatchObject({
      items: [{ term: "IllegalStateException", parts: [{ text: "when broken" }] }],
    });
  });
  it("keeps snake_case words and quoted code", () => {
    expect(inline("uses my_var_name here")).toEqual([
      { kind: "text", text: "uses my_var_name here" },
    ]);
    expect(docBlocks("For example:\n\n>     a();\n>     b();")).toEqual([
      { kind: "para", parts: [{ kind: "text", text: "For example:" }] },
      { kind: "code", text: "a();\nb();" },
    ]);
  });
  it("splits the fence from the documentation", () => {
    const p = parseHover("```java\na.Pay\n```\n\nPays things.");
    expect(p.signature?.name).toBe("Pay");
    expect(p.blocks).toHaveLength(1);
    expect(parseHover("plain").signature).toBeNull();
  });
});

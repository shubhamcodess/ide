import { describe, expect, it } from "vitest";
import { formatJson, keyPath, sortProperties } from "../editor/data";

describe("JSON", () => {
  it("is laid out anew with its own words", () => {
    const t =
      '// top\n{"b":1.10,"a":[1,{"x":"\\u00e9"}, [ ]],/* c */"big":12345678901234567890, // why\n"e":{} }';
    expect(formatJson(t)).toBe(
      '// top\n{\n  "b": 1.10,\n  "a": [\n    1,\n    {\n      "x": "\\u00e9"\n    },\n    []\n  ],\n  /* c */\n  "big": 12345678901234567890, // why\n  "e": {}\n}\n',
    );
    expect(formatJson(formatJson(t))).toBe(formatJson(t));
    expect(formatJson('{"b":{"d":1,"c":2},"a":0}', "\t", true)).toBe(
      '{\n\t"a": 0,\n\t"b": {\n\t\t"c": 2,\n\t\t"d": 1\n\t}\n}\n',
    );
    expect(JSON.parse(formatJson('{"a":[1,2],"s":"a,b:{}"}'))).toEqual({ a: [1, 2], s: "a,b:{}" });
  });
  it("says where it is wrong", () => {
    for (const [t, m] of [
      ['{\n"a": 1\n"b": 2}', /line 3: a , is/],
      ["{\n'a': 1}", /line 2/],
      ['{"a": }', /value/],
      ['{"a": 1', /not closed/],
      ["{} x", /left after/],
      ['{"a": nope}', /nope/],
    ] as const)
      expect(() => formatJson(t)).toThrow(m);
  });
});

describe("the key at the cursor", () => {
  const at = (f: "json" | "yaml" | "properties", t: string) =>
    keyPath(f, t.replace("¦", ""), t.indexOf("¦"));
  it("in JSON", () => {
    expect(at("json", '{"a":{"b":[0,{"c d":"x¦"}]}}')).toBe('a.b[1]["c d"]');
    expect(at("json", '{"a":{"b¦":1}}')).toBe("a.b");
    expect(at("json", '{"a": ¦')).toBe("");
  });
  it("in YAML", () => {
    const y = (part: string) =>
      at(
        "yaml",
        "spring:\n  datasource:\n    url: x\n  # note\n  list:\n  - name: a\n    port: 1\n  - name: b\n    port: 2\n    deep:\n      - - q\n        - r\n  text: |\n    not: a key\n  after: 1\n---\nother: 1\n".replace(
          part,
          `${part}¦`,
        ),
      );
    expect(y("url: x")).toBe("spring.datasource.url");
    expect(y("port: 2")).toBe("spring.list[1].port");
    expect(y("- r")).toBe("spring.list[1].deep[0][1]");
    expect(y("not: a")).toBe("spring.text");
    expect(y("after")).toBe("spring.after");
    expect(y("other")).toBe("other");
  });
  it("in properties", () => {
    expect(at("properties", "a.b=1\n# x\nc.d = two \\\n  mo¦re\ne=1")).toBe("c.d");
  });
});

it("properties are sorted with their comments", () => {
  expect(sortProperties("# about b\nb=1\n\na=2 \\\n  more\n#---\nd=1\nc=1\n# end\n")).toBe(
    "a=2 \\\n  more\n# about b\nb=1\n#---\nc=1\nd=1\n# end\n",
  );
});

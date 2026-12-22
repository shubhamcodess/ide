import { describe, expect, it } from "vitest";
import { layoutOf } from "../editor/data";
import { encodingLabel } from "../editor/encoding";
import { sameInk } from "../editor/fileActions";

describe("laying a file out again", () => {
  it("knows its files", () => {
    expect(["a.json", "pom.xml", "x/app.yml", "a.properties", "A.java"].map(layoutOf)).toEqual([
      "json",
      "xml",
      "yaml",
      null,
      null,
    ]);
  });
  it("keeps the cursor at its character", () => {
    const a = "a:\n    b:   1\n    c: 2\n";
    const b = "a:\n  b: 1\n  c: 2\n";
    expect(sameInk(a, b, { line: 2, col: 5 })).toEqual({ line: 2, col: 3 });
    expect(sameInk(a, b, { line: 0, col: 0 })).toEqual({ line: 0, col: 0 });
    expect(sameInk(a, b, { line: 1, col: 10 })).toEqual({ line: 1, col: 6 });
  });
  it("names encodings", () => {
    expect(encodingLabel({ name: "UTF-8", bom: true })).toBe("UTF-8 with BOM");
    expect(encodingLabel({ name: "UTF-8", bom: false })).toBe("UTF-8");
    expect(encodingLabel({ name: "GBK", bom: false })).toBe("GBK");
    expect(encodingLabel({ name: "macintosh", bom: false })).toBe("macintosh");
  });
});

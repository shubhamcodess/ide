import { describe, expect, it } from "vitest";
import { type Mark, servedBy } from "../editor/spring";

describe("icons beside the lines", () => {
  // A class of one kind on the icon of another took its clicks (2026-12-24).
  it("each answers only to its own kind", () => {
    const texts = Object.values(
      import.meta.glob<string>("../editor/*.ts", { query: "?raw", import: "default", eager: true }),
    );
    const kinds = texts.flatMap((t) => [...t.matchAll(/icon: "\.(cm-[\w-]+)"/g)].map((m) => m[1]));
    expect(kinds.length).toBeGreaterThan(3);
    for (const t of texts)
      for (const m of t.matchAll(/className = [`"](cm-mark[^`"]*)/g))
        expect(kinds.filter((k) => new RegExp(`${k}(?![\\w-])`).test(m[1] ?? ""))).toHaveLength(1);
  });
  it("sends a request to what answers here, not to what is called", () => {
    const mark = (kind: "endpoint" | "call", path: string): Mark => ({
      line: 1,
      kind,
      title: path,
      places: [],
      endpoint: { method: "GET", path, kind: kind === "call" ? "client" : "server" },
    });
    expect(servedBy([mark("call", "/a"), mark("endpoint", "/b")])?.path).toBe("/b");
    expect(servedBy([mark("call", "/a")])).toBeUndefined();
  });
});

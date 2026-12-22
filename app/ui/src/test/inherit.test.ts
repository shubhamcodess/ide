import { describe, expect, it, vi } from "vitest";

vi.mock("../core/rpc", () => ({ call: vi.fn(async () => ({})) }));

import { arrowTitle, columnOf } from "../editor/inherit";
import { type Relative, relativeRows } from "../editor/navigate";
import { shortName } from "../editor/whoText";

const mark = { name: "send", kind: "method", line: 3, character: 9, down: 0, up: [] as string[] };

describe("inheritance arrows", () => {
  it("says where an arrow leads", () => {
    expect(arrowTitle({ ...mark, down: 1 })).toBe("Implemented or overridden in 1 place");
    expect(arrowTitle({ ...mark, up: ["a.Pay.send"], down: 2 })).toBe(
      "Overrides Pay.send\nImplemented or overridden in 2 places",
    );
    expect(arrowTitle({ ...mark, kind: "interface", down: 3 })).toBe("Implemented in 3 places");
    expect(arrowTitle({ ...mark, kind: "class", up: ["a.b.Base"] })).toBe(
      "Extends or implements Base",
    );
  });

  it("finds the name after the line was edited", () => {
    expect(columnOf("  String send(String x);", mark)).toBe(9);
    expect(columnOf("  protected String send(String x);", mark)).toBe(19);
    expect(columnOf("  Resend send();", mark)).toBe(9);
    expect(columnOf("  gone();", mark)).toBe(9);
  });

  it("lists classes, with the module when there are several", () => {
    const at = (name: string, path: string | null, library = false) =>
      ({ name, path, package: "a", library, uri: "" }) as Relative;
    const meta = (l: Relative[]) => relativeRows(l).map((r) => r !== "-" && r.meta);
    expect(meta([at("A", "/w/lib/src/a/A.java"), at("B", "/w/lib/src/a/B.java")])).toEqual([
      "a",
      "a",
    ]);
    expect(
      meta([at("A", "/w/lib/src/a/A.java"), at("B", "/w/app/src/a/B.java"), at("C", null, true)]),
    ).toEqual(["a · lib", "a · app", "a · library"]);
  });

  it("shows names without what a directory adds", () => {
    expect(shortName("Mia Berg (External - Acme Ltd)")).toBe("Mia Berg");
    expect(shortName("Mia Berg [Contractor]")).toBe("Mia Berg");
    expect(shortName("(bot)")).toBe("(bot)");
  });
});

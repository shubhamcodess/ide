import { describe, expect, it, vi } from "vitest";

vi.mock("../core/rpc", () => ({ call: vi.fn(async () => ({})) }));

import type { OutlineItem } from "../editor/doc";
import { declarations, usageText } from "../editor/usages";

const at = { start: { line: 0, col: 0 }, end: { line: 0, col: 1 } };
const item = (kind: string, name: string, children?: OutlineItem[], generated?: boolean) =>
  ({ kind, name, range: at, selection: at, children, generated }) as OutlineItem;

describe("usage counts", () => {
  it("cover types, methods and fields, but nothing generated", () => {
    const list = declarations([
      item("package", "a"),
      item("class", "Orders", [
        item("field", "repo"),
        item("method", "save"),
        item("method", "save"),
        item("method", "getRepo", undefined, true),
        item("enum", "State", [item("enum_member", "OPEN")]),
      ]),
    ]);
    expect(list.map((d) => d.key)).toEqual([
      "/Orders#0",
      "/Orders#0/repo#0",
      "/Orders#0/save#0",
      "/Orders#0/save#1",
      "/Orders#0/State#0",
      "/Orders#0/State#0/OPEN#0",
    ]);
  });
  it("say nothing where zero would mislead", () => {
    expect(usageText(undefined, false)).toBe("");
    expect(usageText(0, false)).toBe("no usages");
    expect(usageText(0, true)).toBe("");
    expect(usageText(1, true)).toBe("1 usage");
    expect(usageText(12, false)).toBe("12 usages");
  });
});

import { beforeEach, describe, expect, it, vi } from "vitest";

const calls: [string, Record<string, unknown>][] = [];
let opened: () => void = () => {};
let said: { message: string }[] = [];
vi.mock("../core/rpc", () => ({
  subscribe: vi.fn(async () => () => {}),
  call: vi.fn((cmd: string, p: Record<string, unknown>) => {
    calls.push([cmd, p]);
    if (cmd === "lsp.open") return new Promise((done) => (opened = () => done({ server: {} })));
    if (cmd === "lsp.watch") return new Promise(() => {});
    if (cmd === "lsp.diagnostics")
      return Promise.resolve({
        current: said.length > 0,
        diagnostics: said.map((d) => ({
          ...d,
          range: { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } },
        })),
      });
    return Promise.resolve({});
  }),
}));

import { isEmpty } from "../editor/apply";
import { LspFile } from "../editor/lsp";

beforeEach(() => {
  calls.length = 0;
  said = [];
});

describe("a file's session with the language server", () => {
  it("sends what was typed while the server started", async () => {
    let text = "class Test {}";
    const f = new LspFile(
      "/r/Test.java",
      () => {},
      () => text,
    );
    const started = f.start(text);
    text = "class Testy {}";
    f.changed();
    said = [{ message: "x" }];
    opened();
    await started;
    expect(calls.find(([c]) => c === "lsp.change")?.[1]).toEqual({ path: "/r/Test.java", text });
    f.dispose();
  });

  it("closes in the server a tab that was closed meanwhile", async () => {
    const f = new LspFile(
      "/r/A.java",
      () => {},
      () => "",
    );
    const started = f.start("");
    f.dispose();
    opened();
    await started;
    expect(calls.map(([c]) => c)).toEqual(["lsp.open", "lsp.close"]);
  });

  it("keeps asking until the server has looked, however long that takes", async () => {
    const got: boolean[] = [];
    const f = new LspFile(
      "/r/A.java",
      (_, current) => got.push(current),
      () => "",
    );
    const started = f.start("");
    opened();
    await started;
    await vi.waitFor(
      () => expect(calls.filter(([c]) => c === "lsp.diagnostics").length).toBeGreaterThan(7),
      { timeout: 4000 },
    );
    said = [{ message: "late" }];
    await vi.waitFor(() => expect(got).toEqual([true]));
    f.dispose();
  });
});

describe("edit sets", () => {
  it("that only rename a file do something", () => {
    expect(isEmpty({ changes: [{ kind: "rename", from: "/a", to: "/b" }], edits: 0 })).toBe(false);
    expect(isEmpty({ changes: [{ kind: "text", path: "/a", edits: [] }] })).toBe(true);
    expect(isEmpty({})).toBe(true);
  });
});

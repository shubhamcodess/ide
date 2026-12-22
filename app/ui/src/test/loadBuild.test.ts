import { beforeEach, describe, expect, it, vi } from "vitest";

const calls: string[] = [];
let answer: Record<string, unknown> = {};
vi.mock("../core/rpc", () => ({
  subscribe: vi.fn(async () => () => {}),
  call: vi.fn(async (cmd: string) => {
    calls.push(cmd);
    if (cmd === "lsp.build_state") return { root: "/r", tool: "maven", status: "stale" };
    return cmd === "lsp.load_build" ? { root: "/r", ...answer } : {};
  }),
}));

import { shown } from "../core/notify";
import { loadBuild } from "../editor/build";
import { openEditors } from "../editor/state";
import type { EditorSurface } from "../editor/surface";

const editor = (file: string, text: string) =>
  openEditors.set(file, {
    file,
    text: () => text,
    savedText: () => "saved",
    save: async () => void calls.push(`save ${file}`),
  } as unknown as EditorSurface);

beforeEach(() => {
  calls.length = 0;
  openEditors.clear();
});

describe("loading a build's changes", () => {
  it("saves its unsaved build files first, and nothing else", async () => {
    editor("/r/pom.xml", "new");
    editor("/r/api/pom.xml", "saved");
    editor("/r/App.java", "new");
    editor("/other/pom.xml", "new");
    answer = { status: "loaded", libraries: 1 };
    await loadBuild("/r/pom.xml");
    expect(calls.slice(0, 3)).toEqual(["lsp.build_state", "save /r/pom.xml", "lsp.load_build"]);
    expect(shown().at(-1)?.text).toBe("Maven changes loaded: 1 library.");
  });

  it("says why it failed, and asks for trust before a build runs", async () => {
    answer = { status: "failed", reason: "Could not find artifact x" };
    await loadBuild("/r/pom.xml");
    expect(shown().at(-1)).toMatchObject({
      kind: "error",
      text: "Maven could not load the changes: Could not find artifact x",
    });
    answer = { status: "untrusted" };
    await loadBuild("/r/pom.xml");
    expect(
      shown()
        .at(-1)
        ?.actions?.map((a) => a.label),
    ).toEqual(["Trust and load"]);
  });
});

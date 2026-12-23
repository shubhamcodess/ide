import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { expect, it, vi } from "vitest";

const calls: [string, Record<string, unknown>][] = [];
let event: (e: { topic: string; payload: unknown }) => void = () => {};
vi.mock("../core/rpc", () => ({
  subscribe: vi.fn(async (_: string[], f: typeof event) => {
    event = f;
    return () => {};
  }),
  call: vi.fn((cmd: string, p: Record<string, unknown>) => {
    calls.push([cmd, p]);
    if (cmd === "lsp.open") return Promise.resolve({ server: {} });
    if (cmd === "lsp.watch") return new Promise(() => {});
    if (cmd === "lsp.completion_resolve")
      return Promise.resolve({
        edits: [
          {
            range: { start: { line: 1, col: 0 }, end: { line: 1, col: 0 } },
            text: "import x.Duration\n",
          },
          { range: { start: { line: 1, col: 4 }, end: { line: 1, col: 4 } }, text: "tion()" },
        ],
        cursor: { line: 2, col: 9 },
      });
    return Promise.resolve({ current: true, diagnostics: [] });
  }),
}));

import { insertPicked } from "../editor/complete";
import { kotlinUnseen, LspFile, langOf, lspState, stopAll } from "../editor/lsp";

it("knows whose file it is", () => {
  expect(["a/A.java", "A.kt", "build.gradle.kts", "pom.xml"].map(langOf)).toEqual([
    "java",
    "kotlin",
    null,
    null,
  ]);
});

it("keeps the state of each language's server apart", async () => {
  const file = (p: string) =>
    new LspFile(
      p,
      () => {},
      () => "",
    );
  const [java, kotlin] = [file("/r/A.java"), file("/r/B.kt")];
  await java.start("");
  await kotlin.start("");
  expect([lspState(), lspState("kotlin")]).toEqual(["ready", "ready"]);
  event({ topic: "lsp.stopped", payload: { language: "kotlin", reason: "idle" } });
  expect([lspState(), lspState("kotlin"), java.ready, kotlin.ready]).toEqual([
    "ready",
    "stopped",
    true,
    false,
  ]);
  event({ topic: "lsp.kotlin_unseen", payload: { data: { root: "/r", unseen: true } } });
  expect(kotlinUnseen()).toContain("last good state");
  event({ topic: "lsp.kotlin_unseen", payload: { root: "/r", unseen: false } });
  expect(kotlinUnseen()).toBeNull();
  await stopAll("java");
  expect(calls.find(([c]) => c === "lsp.stop")?.[1]).toEqual({ language: "java" });
  java.dispose();
  kotlin.dispose();
});

it("takes a completion the server writes, import and cursor included", async () => {
  const text = "package a\nDura";
  const lsp = new LspFile(
    "/r/B.kt",
    () => {},
    () => text,
  );
  await lsp.start(text);
  const view = new EditorView({
    state: EditorState.create({
      doc: text,
      selection: { anchor: text.length },
    }),
    parent: document.body,
  });
  await insertPicked(lsp, 0)(view);
  expect(view.state.doc.toString()).toBe("package a\nimport x.Duration\nDuration()");
  const at = view.state.selection.main.head;
  expect(at - view.state.doc.lineAt(at).from).toBe(9);
  view.destroy();
  lsp.dispose();
});

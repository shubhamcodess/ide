/**
 * The editor's right-click menu: what can be done with the code under the
 * pointer. Language-server items are listed but disabled until the server is
 * ready, so the menu keeps its shape.
 */

import type { EditorView } from "@codemirror/view";
import { agentPrefs } from "../core/agentPrefs";
import type { MenuEntry } from "../core/menu";
import { notify } from "../core/notify";
import { copyToClipboard, readClipboard } from "../core/os";
import { buildItems, dataItems, keptItems } from "../views/fileMenu";
import { standsAt } from "./debug";
import { type FileAt, type FileInfo, isJvm, isTest } from "./fileActions";
import { isLibrary } from "./library";
import type { LspFile } from "./lsp";
import { inlaysOn, usageCounts, whoAbove, whoAtLine } from "./state";
import { canComment } from "./talkMarks";
import { isJava } from "./toKotlin";

async function copy(text: string) {
  try {
    await copyToClipboard(text);
    return true;
  } catch {
    notify({ kind: "error", text: "Copy is not allowed here; use the keyboard (⌘/Ctrl+C)." });
    return false;
  }
}

export function editorMenu(
  view: EditorView,
  lsp: LspFile | null,
  f: FileAt,
  info?: FileInfo,
  /** What the database can be asked for from here. */
  data: MenuEntry[] = [],
): MenuEntry[] {
  const text = view.state.selection.ranges
    .map((r) => view.state.sliceDoc(r.from, r.to))
    .filter(Boolean)
    .join("\n");
  const java = lsp !== null;
  const ready = Boolean(lsp?.ready);
  const why = java
    ? "The Java language server is not ready yet"
    : "No language server for this file";
  const code = (label: string, command: string): MenuEntry => ({
    label,
    command,
    disabled: !ready,
    reason: why,
  });
  const jvm = isJvm(f.path);
  const own = !isLibrary(f.root);
  // A menu of code items that can do nothing in a file like this would only be in the way.
  const kind: MenuEntry[] = own ? [...buildItems(f), ...dataItems(f, true)] : [];
  const coded = java || jvm;
  const forCode: MenuEntry[] = [
    {
      label: "Go to",
      items: [
        code("Definition", "nav.definition"),
        code("Implementations", "nav.implementation"),
        code("Parent class or method", "nav.super"),
        code("Type definition", "nav.typeDefinition"),
        code("Quick definition", "nav.quickDefinition"),
        code("Usages", "nav.usages"),
        ...(jvm
          ? [
              {
                label: isTest(f.path) ? "The tested class" : "Test",
                command: "nav.test",
              },
            ]
          : []),
        "-",
        code("Call hierarchy", "nav.callHierarchy"),
        code("Type hierarchy", "nav.typeHierarchy"),
      ],
    },
    {
      label: "Refactor",
      items: [
        code("Refactor this…", "code.refactorThis"),
        "-",
        code("Rename…", "code.rename"),
        code("Change signature…", "code.changeSignature"),
        ...(own ? [code("Safe delete", "code.safeDelete")] : []),
        ...(own && isJava(f.path)
          ? ["-" as const, { label: "Convert to Kotlin", command: "code.toKotlin" }]
          : []),
      ],
    },
    code("Generate…", "code.generate"),
    ...(own ? [{ label: "Surround with…", command: "edit.surround" }] : []),
    code("Show fixes and actions", "code.actions"),
    ...(jvm ? [{ label: "Copy as JSON", command: "code.copyAsJson" }] : []),
    "-",
    code("Run test", "code.runTest"),
  ];
  const review: MenuEntry[] = canComment(view)
    ? [
        { label: "Comment on the lines", command: "review.comment" },
        { label: "Suggest a change", command: "review.suggest" },
        "-",
      ]
    : [];
  return [
    ...(standsAt(`${f.root.replace(/[\\/]+$/, "")}/${f.path}`)
      ? [{ label: "Evaluate…", command: "debug.evaluate" } as const, "-" as const]
      : []),
    ...review,
    ...(own && agentPrefs().talk
      ? [
          { label: "Ask an agent about the lines", command: "agents.here" } as const,
          {
            label: "Add to the agent’s chat",
            items: [
              {
                label: "The selected lines",
                command: "agents.addLines",
                disabled: !text,
                reason: "Select some lines first",
              },
              { label: "This method", command: "agents.addMethod" },
              { label: "The file", command: "agents.addFile" },
            ],
          },
          "-" as const,
        ]
      : []),
    ...(data.length ? [...data, "-" as const] : []),
    ...(coded ? forCode : kind),
    "-",
    {
      label: "Compare",
      items: [
        { label: "With HEAD", command: "git.compareWithHead" },
        { label: "With clipboard", command: "edit.compareWithClipboard" },
      ],
    },
    ...(own ? [{ label: "Local history", command: "file.localHistory" }] : []),
    {
      label: "Git",
      items: [
        { label: "History of the file", command: "git.fileHistory" },
        {
          label: "History of the selected lines",
          command: "git.linesHistory",
          disabled: !text,
          reason: "Select some lines first",
        },
        { label: "History of this method", command: "git.methodHistory" },
        { label: "Timeline of the file", command: "git.fileTimeline" },
        "-",
        { label: "Annotate with authors", command: "git.annotate" },
        {
          label: whoAtLine() ? "Hide the author at the line’s end" : "Author at the line’s end",
          command: "git.lineAuthor",
        },
        {
          label: whoAbove() ? "Hide the authors above methods" : "Authors above methods",
          command: "git.authorsAbove",
        },
      ],
    },
    "-",
    {
      label: "Cut",
      disabled: !text,
      run: () =>
        void copy(text).then((ok) => {
          if (ok) view.dispatch({ ...view.state.replaceSelection(""), userEvent: "delete.cut" });
        }),
    },
    { label: "Copy", disabled: !text, run: () => void copy(text) },
    ...(coded ? [{ label: "Copy reference", command: "code.copyReference" }] : []),
    {
      label: "Paste",
      run: () =>
        void readClipboard()
          .then((t) => {
            view.dispatch({ ...view.state.replaceSelection(t), userEvent: "input.paste" });
            view.focus();
          })
          .catch(() =>
            notify({
              kind: "error",
              text: "Paste is not allowed here; use the keyboard (⌘/Ctrl+V).",
            }),
          ),
    },
    "-",
    ...(coded
      ? [
          code("Format file", "code.format"),
          code("Organise imports", "code.organizeImports"),
          {
            label: usageCounts() ? "Hide usage counts" : "Show usage counts",
            command: "editor.toggleUsages",
          },
          {
            label: inlaysOn() ? "Hide names and types" : "Show names and types",
            command: "editor.toggleInlays",
          },
        ]
      : []),
    ...(own && info ? keptItems(f, info) : []),
    { label: "Bookmark", command: "bookmarks.toggle" },
    { label: "Find in file", command: "edit.find" },
  ];
}

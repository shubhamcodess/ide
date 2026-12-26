/**
 * The editor's floating toolbar (top right, over the code, as IntelliJ's):
 * file-level tools. Built-ins are the problem counts with previous/next and
 * the wrap toggle; more register with `registerEditorTool` and appear here.
 */
import { createMemo, For, type JSX, lazy, onCleanup, Show } from "solid-js";
import { keyFor } from "../core/keymap";
import { openView } from "../core/layout";
import { Icon } from "../kit/icons";
import { BuildReload } from "./BuildReload";
import { isHttp } from "./httpKind";
import { langOf, lspState } from "./lsp";
import { isLibrary } from "./navigate";
import { problems, setWrapLines, work, wrapLines } from "./state";
import type { EditorSurface } from "./surface";

export interface ToolProps {
  root: string;
  path: string;
  surface: () => EditorSurface | undefined;
}

/** Tools added by other parts of the app, in order. */
const extra: ((p: ToolProps) => JSX.Element)[] = [];
export function registerEditorTool(tool: (p: ToolProps) => JSX.Element) {
  extra.push(tool);
}

const HttpTool = lazy(() => import("./httpTool").then((m) => ({ default: m.HttpTool })));
registerEditorTool((p) => (
  <Show when={isHttp(p.path)}>
    <HttpTool root={p.root} path={p.path} />
  </Show>
));

const keyHint = (command: string) => {
  const k = keyFor(command);
  return k ? ` (${k})` : "";
};

/** Jump to the next or previous problem from the cursor, wrapping around. */
export function stepProblem(root: string, path: string, s: EditorSurface | undefined, dir: 1 | -1) {
  const list = [...(problems[`${root}|${path}`]?.issues ?? [])].sort(
    (a, b) => a.range.start.line - b.range.start.line || a.range.start.col - b.range.start.col,
  );
  if (!s || !list.length) return;
  const at = s.at();
  const after = (i: (typeof list)[number]) =>
    i.range.start.line > at.line || (i.range.start.line === at.line && i.range.start.col > at.col);
  const before = (i: (typeof list)[number]) =>
    i.range.start.line < at.line || (i.range.start.line === at.line && i.range.start.col < at.col);
  const next =
    dir > 0
      ? (list.find(after) ?? list[0])
      : ([...list].reverse().find(before) ?? list[list.length - 1]);
  if (next) s.gotoLine(next.range.start.line + 1, next.range.start.col + 1);
}

function Problems(p: ToolProps) {
  const counts = createMemo(() => {
    const list = problems[`${p.root}|${p.path}`]?.issues ?? [];
    let errors = 0;
    let warnings = 0;
    for (const i of list) {
      if ((i.severity ?? "error") === "error") errors++;
      else if (i.severity === "warning") warnings++;
    }
    return { errors, warnings, any: list.length > 0 };
  });
  return (
    <Show
      when={counts().any}
      fallback={
        // A Java or Kotlin file is clean only once its server has looked at it.
        <Show
          when={
            isLibrary(p.root) || !langOf(p.path) || lspState(langOf(p.path) ?? "java") === "ready"
          }
        >
          <span class="etool etool-ok" title="No problems in this file">
            <Icon name="check" size={13} />
          </span>
          <span class="etool-sep" />
        </Show>
      }
    >
      <button
        type="button"
        class="etool etool-count"
        title="Problems in this file: open the Problems view"
        onClick={() => openView("problems", { singleton: true, where: "bottom" })}
      >
        <Show when={counts().errors}>
          <span class="etool-err">
            <Icon name="error" size={13} />
            {counts().errors}
          </span>
        </Show>
        <Show when={counts().warnings}>
          <span class="etool-warn">
            <Icon name="warning" size={13} />
            {counts().warnings}
          </span>
        </Show>
      </button>
      <button
        type="button"
        class="etool"
        aria-label="Previous problem"
        title={`Previous problem${keyHint("editor.prevProblem")}`}
        onClick={() => stepProblem(p.root, p.path, p.surface(), -1)}
      >
        <Icon name="up" size={13} />
      </button>
      <button
        type="button"
        class="etool"
        aria-label="Next problem"
        title={`Next problem${keyHint("editor.nextProblem")}`}
        onClick={() => stepProblem(p.root, p.path, p.surface(), 1)}
      >
        <Icon name="down" size={13} />
      </button>
      <span class="etool-sep" />
    </Show>
  );
}

function Wrap() {
  return (
    <button
      type="button"
      class="etool"
      classList={{ on: wrapLines() }}
      aria-pressed={wrapLines()}
      aria-label="Wrap long lines"
      title={`${wrapLines() ? "Long lines wrap" : "Long lines scroll sideways"}: toggle word wrap${keyHint("editor.toggleWrap")}`}
      onClick={() => setWrapLines(!wrapLines())}
    >
      <Icon name="wrap" size={14} />
    </button>
  );
}

/** A slow lookup is running for this editor; a click stops it. */
function Busy() {
  return (
    <Show when={work()}>
      {(w) => (
        <button
          type="button"
          class="etool"
          aria-label={`Stop: ${w().text}`}
          title={`${w().text}… (Escape stops it)`}
          onClick={() => w().cancel()}
        >
          <span class="busy-ring" aria-hidden="true" />
        </button>
      )}
    </Show>
  );
}

export function EditorTools(p: ToolProps) {
  // The toolbar's width, so pinned lines can end before it when it docks into them.
  const measure = (el: HTMLDivElement) => {
    const ro = new ResizeObserver(() =>
      el.parentElement?.style.setProperty("--etools-w", `${el.offsetWidth}px`),
    );
    ro.observe(el);
    onCleanup(() => ro.disconnect());
  };
  return (
    <div class="etools" role="toolbar" aria-label="File tools" ref={measure}>
      <BuildReload {...p} />
      <Busy />
      <Problems {...p} />
      <For each={extra}>{(tool) => tool(p)}</For>
      <Wrap />
    </div>
  );
}

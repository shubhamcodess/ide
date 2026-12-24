/** Where the links and pictures of a Markdown file lead, and its switch. */
import { EditorView } from "@codemirror/view";
import { Show } from "solid-js";
import { notify } from "../core/notify";
import { openWeb } from "../core/os";
import { call } from "../core/rpc";
import { kept } from "../kit/doc/draw";
import { blocksOf, nodesOf, slugOf, textOf, wordsOf } from "../kit/doc/read";
import { registerEditorTool, type ToolProps } from "./EditorTools";
import { goTo } from "./goto";
import { readPages, setReadPages } from "./state";

export const isPage = (path: string) => /\.(?:md|markdown|mdx)$/i.test(path);

/** `../a/b.md` from a file, as a path in the project; null outside it. */
export function beside(path: string, url: string): string | null {
  let to = url.replace(/[?#].*$/, "");
  try {
    to = decodeURIComponent(to);
  } catch {
    // Taken as it is written.
  }
  const at = to.startsWith("/") ? [] : path.split("/").slice(0, -1);
  for (const p of to.split("/")) {
    if (p === "..") {
      if (!at.pop()) return null;
    } else if (p && p !== ".") at.push(p);
  }
  return at.join("/");
}

/** Where the heading of a `#name` stands. */
export function headingAt(text: string, slug: string): number | null {
  const seen = new Map<string, number>();
  for (const b of blocksOf(text)) {
    if (b.kind !== "head") continue;
    let s = slugOf(wordsOf(nodesOf(textOf(text, b).text)));
    const n = seen.get(s) ?? 0;
    seen.set(s, n + 1);
    if (n) s = `${s}-${n}`;
    if (s === slug.toLowerCase()) return b.from;
  }
  return null;
}

export function waysOf(root: string, path: string, view: () => EditorView) {
  return {
    open(url: string) {
      if (/^(?:https?|mailto):/i.test(url)) return void openWeb(url);
      if (url.startsWith("#")) {
        const at = headingAt(view().state.doc.toString(), decodeURIComponent(url.slice(1)));
        if (at === null) return void notify({ kind: "info", text: `No heading is named ${url}.` });
        const there = () => EditorView.scrollIntoView(at, { y: "start", yMargin: 24 });
        view().dispatch({ selection: { anchor: at }, effects: there() });
        // What comes into view on the way has its true height only now.
        requestAnimationFrame(() => view().dispatch({ effects: there() }));
        return;
      }
      const to = beside(path, url);
      if (!to) return void notify({ kind: "info", text: `${url} is outside this project.` });
      const line = Number(/#L(\d+)/.exec(url)?.[1] ?? 1);
      void call("file.info", { root, path: to }).then(
        () => goTo(root, to, line, 1),
        () => notify({ kind: "info", text: `${to} is not there.` }),
      );
    },
    picture(url: string) {
      const to = beside(path, url);
      if (!to) return Promise.resolve(null);
      return kept(`${root}|${to}`, async () => {
        const r = await call<{ data: string | null }>("file.picture", { root, path: to });
        return r.data;
      });
    },
    grown: () => view().requestMeasure(),
  };
}

registerEditorTool((p: ToolProps) => (
  <Show when={isPage(p.path)}>
    <div class="segmented">
      <button
        type="button"
        class="btn sm"
        classList={{ on: readPages() }}
        aria-pressed={readPages()}
        onClick={() => setReadPages(true)}
      >
        Page
      </button>
      <button
        type="button"
        class="btn sm"
        classList={{ on: !readPages() }}
        aria-pressed={!readPages()}
        onClick={() => setReadPages(false)}
      >
        Source
      </button>
    </div>
  </Show>
));

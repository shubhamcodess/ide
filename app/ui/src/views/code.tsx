/** The editor view type: an EditorSurface on one file of the workspace folder. */
import { createMemo, lazy, Show } from "solid-js";
import { isPicture } from "../core/agentFiles";
import { RealEditor } from "../editor/Editor";
import { ReviewFileBar } from "../editor/ReviewViews";
import type { ViewProps } from "./registry";

const PictureFile = lazy(() => import("./picture").then((m) => ({ default: m.PictureFile })));
// A drawing in SVG is text that people edit.
const drawn = (path: string) => isPicture(path) && !/\.svg$/i.test(path);

export function Editor(props: ViewProps) {
  // A renamed file keeps its tab and gets a new editor in it.
  const file = createMemo(
    () => {
      const p = props.view.props;
      return p?.root ? { root: p.root, path: p.path ?? "" } : null;
    },
    undefined,
    { equals: (a, b) => a?.root === b?.root && a?.path === b?.path },
  );
  return (
    <Show
      keyed
      when={file()}
      fallback={<div class="editor-error">This editor has no folder; close it.</div>}
    >
      {(f) => (
        <div class="code-view">
          <ReviewFileBar root={f.root} path={f.path} />
          <Show when={!drawn(f.path)} fallback={<PictureFile root={f.root} path={f.path} />}>
            <RealEditor root={f.root} path={f.path} />
          </Show>
        </div>
      )}
    </Show>
  );
}

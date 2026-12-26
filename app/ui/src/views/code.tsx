/** The editor view type: an EditorSurface on one file of the workspace folder. */
import { createMemo, Show } from "solid-js";
import { RealEditor } from "../editor/Editor";
import { ReviewFileBar } from "../editor/ReviewViews";
import type { ViewProps } from "./registry";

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
          <RealEditor root={f.root} path={f.path} />
        </div>
      )}
    </Show>
  );
}

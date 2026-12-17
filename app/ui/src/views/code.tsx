/** The editor view type: an EditorSurface on one file of the workspace folder. */
import { Show } from "solid-js";
import { RealEditor } from "../editor/Editor";
import type { ViewProps } from "./registry";

export function Editor(props: ViewProps) {
  return (
    <Show
      when={props.view.props?.root}
      fallback={<div class="editor-error">This editor has no folder; close it.</div>}
    >
      {(root) => <RealEditor root={root()} path={props.view.props?.path ?? ""} />}
    </Show>
  );
}

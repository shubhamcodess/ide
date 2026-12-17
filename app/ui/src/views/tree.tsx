/** File tree of a folder, read lazily through `file.list`. */
import { createResource, createSignal, For, Show } from "solid-js";
import { openView } from "../core/layout";
import { call } from "../core/rpc";
import { Icon } from "../kit/icons";
import type { ViewProps } from "./registry";

interface Entry {
  name: string;
  dir: boolean;
  size: number;
}

const HIDDEN = new Set([
  ".git",
  ".gradle",
  ".idea",
  "node_modules",
  "target",
  "build",
  ".DS_Store",
]);

function Dir(props: { root: string; path: string; depth: number }) {
  const [entries] = createResource(
    () => props.path,
    async (path) =>
      (await call<{ entries: Entry[] }>("file.list", { root: props.root, path })).entries.filter(
        (e) => !HIDDEN.has(e.name),
      ),
  );
  return (
    <>
      <Show when={entries.error}>
        <div class="row fg3" style={{ "padding-left": `${12 + props.depth * 14}px` }}>
          Cannot read this folder
        </div>
      </Show>
      <For each={entries()}>
        {(e) => {
          const path = props.path ? `${props.path}/${e.name}` : e.name;
          return e.dir ? (
            <Folder root={props.root} path={path} name={e.name} depth={props.depth} />
          ) : (
            <button
              type="button"
              class="row tree-row"
              style={{ "padding-left": `${12 + props.depth * 14 + 16}px` }}
              onClick={() => openView("editor", { props: { root: props.root, path } })}
            >
              <Icon name="file" size={14} />
              <span class="truncate">{e.name}</span>
            </button>
          );
        }}
      </For>
    </>
  );
}

function Folder(props: { root: string; path: string; name: string; depth: number }) {
  const [open, setOpen] = createSignal(false);
  return (
    <>
      <button
        type="button"
        class="row tree-row"
        aria-expanded={open()}
        style={{ "padding-left": `${12 + props.depth * 14}px` }}
        onClick={() => setOpen(!open())}
      >
        <Icon name="chevron" size={12} class={open() ? "" : "rot"} />
        <Icon name="folder" size={14} />
        <span class="truncate">{props.name}</span>
      </button>
      <Show when={open()}>
        <Dir root={props.root} path={props.path} depth={props.depth + 1} />
      </Show>
    </>
  );
}

export function FileTree(props: { root: string }) {
  return (
    <div class="list scroll" role="tree">
      <Dir root={props.root} path="" depth={0} />
    </div>
  );
}

/** The files view type: the workspace folder's tree. */
export function Files(props: ViewProps) {
  return (
    <Show
      when={props.ws.root}
      fallback={<div class="editor-error">This workspace has no folder.</div>}
    >
      {(root) => <FileTree root={root()} />}
    </Show>
  );
}

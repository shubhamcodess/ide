/** A folder among the files of the Git panel, and the choice between list and tree. */
import type { JSX } from "solid-js";
import { fileView, saveFileView } from "../core/fileRows";
import { Icon } from "../kit/icons";
import { Mid } from "../kit/Mid";

export const indent = (depth: number) => ({ "--depth": String(depth) });

export function FolderRow(props: {
  name: string;
  path: string;
  depth: number;
  count: number;
  open: boolean;
  toggle: () => void;
  onMenu?: (x: number, y: number) => void;
  /** Before the name, such as a tick. */
  lead?: JSX.Element;
  children?: JSX.Element;
}) {
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: the row's buttons do the main things
    <div
      class="row change-row folder-row"
      style={indent(props.depth)}
      onContextMenu={(e) => {
        if (!props.onMenu) return;
        e.preventDefault();
        props.onMenu(e.clientX, e.clientY);
      }}
    >
      {props.lead}
      <button
        type="button"
        class="space-toggle"
        aria-expanded={props.open}
        title={props.path}
        onClick={() => props.toggle()}
      >
        <Icon name="chevron" size={12} class={props.open ? "" : "rot"} />
        <Mid text={props.name} />
        <span class="num fg3">{props.count}</span>
      </button>
      {props.children}
    </div>
  );
}

/** One choice for all parts of the panel. */
export function ViewPick() {
  const tree = () => fileView() === "tree";
  return (
    <button
      type="button"
      class="view-pick"
      title={tree() ? "Show files as a list" : "Show files in their folders"}
      aria-label="Show files in their folders"
      aria-pressed={tree()}
      onClick={() => void saveFileView(tree() ? "list" : "tree")}
    >
      <Icon name="outline" size={14} />
    </button>
  );
}

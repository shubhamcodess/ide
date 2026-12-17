/**
 * The view contract. Every tool (first-party or a mod) registers a view type;
 * the shell knows nothing about what a view shows. Each component is its own
 * lazily loaded chunk (D-095).
 */
import { type Component, lazy } from "solid-js";
import type { ViewInst, Workspace } from "../core/layout";
import type { IconName } from "../kit/icons";

export interface ViewProps {
  view: ViewInst;
  ws: Workspace;
}
export interface ViewType {
  title: string;
  icon: IconName;
  /** Stack it opens in by default. */
  home: "left" | "main" | "right" | "bottom";
  singleton: boolean;
  /** Views kept beside this one in Lens. */
  related?: string[];
  component: Component<ViewProps>;
}

const pick = <K extends string>(load: () => Promise<Record<K, Component<ViewProps>>>, key: K) =>
  lazy(async () => ({ default: (await load())[key] }));

const tree = () => import("./tree");
const code = () => import("./code");

/**
 * Only view types with a working backend are registered. The rest (agent
 * session, terminal, run, git, …) arrive with their phases; the look for them
 * is in the prototype (tag `ui-prototype`).
 */
export const VIEW_TYPES: Record<string, ViewType> = {
  files: {
    title: "Files",
    icon: "folder",
    home: "left",
    singleton: true,
    component: pick(tree, "Files"),
  },
  editor: {
    title: "Editor",
    icon: "file",
    home: "main",
    singleton: false,
    component: pick(code, "Editor"),
  },
};

export function viewTitle(v: ViewInst): string {
  if (v.props?.path) return v.props.path.split("/").pop() ?? v.props.path;
  if (v.props?.title) return v.props.title;
  return VIEW_TYPES[v.type]?.title ?? v.type;
}

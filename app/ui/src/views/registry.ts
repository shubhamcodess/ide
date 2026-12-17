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

const work = () => import("./work");
const code = () => import("./code");
const agent = () => import("./agent");
const tray = () => import("./tray");

export const VIEW_TYPES: Record<string, ViewType> = {
  rail: {
    title: "Work",
    icon: "layers",
    home: "left",
    singleton: true,
    component: pick(work, "WorkRail"),
  },
  files: {
    title: "Files",
    icon: "folder",
    home: "left",
    singleton: true,
    component: pick(work, "Files"),
  },
  editor: {
    title: "Editor",
    icon: "file",
    home: "main",
    singleton: false,
    related: ["trail"],
    component: pick(code, "Editor"),
  },
  outline: {
    title: "Structure",
    icon: "outline",
    home: "right",
    singleton: true,
    component: pick(code, "Outline"),
  },
  agent: {
    title: "Agent session",
    icon: "agent",
    home: "right",
    singleton: true,
    related: ["trail"],
    component: pick(agent, "AgentSession"),
  },
  trail: {
    title: "Trail",
    icon: "list",
    home: "right",
    singleton: true,
    component: pick(agent, "Trail"),
  },
  terminal: {
    title: "Terminal",
    icon: "terminal",
    home: "bottom",
    singleton: false,
    component: pick(tray, "Terminal"),
  },
  services: {
    title: "Services",
    icon: "server",
    home: "bottom",
    singleton: true,
    component: pick(tray, "Services"),
  },
  problems: {
    title: "Problems",
    icon: "alert",
    home: "bottom",
    singleton: true,
    component: pick(tray, "Problems"),
  },
};

export function viewTitle(v: ViewInst): string {
  if (v.props?.path) return v.props.path.split("/").pop() ?? v.props.path;
  if (v.props?.title) return v.props.title;
  return VIEW_TYPES[v.type]?.title ?? v.type;
}

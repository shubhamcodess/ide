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
  /** Buttons in the stack header while this view is active: each runs a command. */
  actions?: { icon: IconName; label: string; command: string }[];
  /** More of them, in the menu beside the buttons. */
  more?: { label: string; command: string }[];
}

const pick = <K extends string>(load: () => Promise<Record<K, Component<ViewProps>>>, key: K) =>
  lazy(async () => ({ default: (await load())[key] }));

const tree = () => import("./tree");
const code = () => import("./code");
const prefs = () => import("./prefs");
const structure = () => import("./structure");
const problemsView = () => import("./problems");
const refs = () => import("./references");
const refactoring = () => import("./refactoring");
const findView = () => import("./find");
const diffView = () => import("./diff");
const terminalView = () => import("./terminal");
const hierarchyView = () => import("./hierarchy");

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
    actions: [
      { icon: "plus", label: "New…", command: "files.new" },
      { icon: "target", label: "Select opened file", command: "ui.files.reveal" },
      { icon: "fold", label: "Collapse all folders", command: "files.collapseAll" },
    ],
    more: [
      { label: "Add projects…", command: "project.add" },
      { label: "Expand all folders", command: "files.expandAll" },
      { label: "Packages in one row", command: "files.compactPackages" },
      { label: "Indent lines", command: "files.toggleGuides" },
    ],
    component: pick(tree, "Files"),
  },
  estate: {
    title: "Home",
    icon: "grid",
    home: "main",
    singleton: true,
    component: pick(() => import("./estate"), "Estate"),
  },
  catalog: {
    title: "Repositories",
    icon: "branch",
    home: "main",
    singleton: true,
    component: lazy(async () => ({ default: (await import("./catalog")).Catalog as Component })),
  },
  start: {
    title: "Set up",
    icon: "settings",
    home: "main",
    singleton: true,
    component: pick(() => import("./start"), "Start"),
  },
  settings: {
    title: "Settings",
    icon: "settings",
    home: "main",
    singleton: true,
    component: pick(prefs, "Settings"),
  },
  project: {
    title: "Project structure",
    icon: "box",
    home: "main",
    singleton: true,
    component: pick(() => import("./project"), "ProjectStructure"),
  },
  structure: {
    title: "Structure",
    icon: "outline",
    home: "right",
    singleton: true,
    component: pick(structure, "Structure"),
  },
  problems: {
    title: "Problems",
    icon: "alert",
    home: "bottom",
    singleton: true,
    component: pick(problemsView, "Problems"),
  },
  references: {
    title: "Usages",
    icon: "list",
    home: "bottom",
    singleton: true,
    component: pick(refs, "References"),
  },
  changes: {
    title: "Changes",
    icon: "branch",
    home: "left",
    singleton: true,
    component: pick(() => import("./changes"), "Changes"),
  },
  pulls: {
    title: "Pull requests",
    icon: "pull",
    home: "left",
    singleton: true,
    component: pick(() => import("./pulls"), "Pulls"),
  },
  pull: {
    title: "Pull request",
    icon: "pull",
    home: "main",
    singleton: false,
    component: pick(() => import("./pull"), "PullView"),
  },
  newpull: {
    title: "New pull request",
    icon: "pull",
    home: "main",
    singleton: false,
    component: pick(() => import("./newPull"), "NewPull"),
  },
  review: {
    title: "Review",
    icon: "pull",
    home: "left",
    singleton: true,
    component: pick(() => import("./review"), "ReviewPanel"),
  },
  run: {
    title: "Run",
    icon: "play",
    home: "bottom",
    singleton: true,
    component: pick(() => import("./run"), "RunView"),
  },
  tests: {
    title: "Tests",
    icon: "flask",
    home: "bottom",
    singleton: true,
    component: pick(() => import("./tests"), "TestsView"),
  },
  coverage: {
    title: "Coverage",
    icon: "cover",
    home: "bottom",
    singleton: true,
    component: pick(() => import("./coverage"), "CoverageView"),
  },
  holes: {
    title: "Library security",
    icon: "shield",
    home: "bottom",
    singleton: true,
    component: pick(() => import("./holes"), "Holes"),
  },
  debugger: {
    title: "Debugger",
    icon: "bug",
    home: "bottom",
    singleton: true,
    more: [{ label: "Attach to a running application…", command: "debug.attach" }],
    component: pick(() => import("./debugger"), "DebuggerView"),
  },
  containers: {
    title: "Containers",
    icon: "box",
    home: "bottom",
    singleton: true,
    component: pick(() => import("./containers"), "Containers"),
  },
  kube: {
    title: "Kubernetes",
    icon: "cluster",
    home: "bottom",
    singleton: true,
    more: [
      { label: "Connect to a cluster…", command: "kube.connect" },
      { label: "Add a connection…", command: "kube.add" },
      { label: "Terminal with kubectl", command: "kube.terminal" },
    ],
    component: pick(() => import("./kube"), "Kube"),
  },
  agents: {
    title: "Agents",
    icon: "agent",
    // Not a view of a panel: a place of the window (ADR-0098).
    home: "left",
    singleton: true,
    component: () => null,
  },
  activity: {
    title: "Agent activity",
    icon: "activity",
    home: "bottom",
    singleton: true,
    component: pick(() => import("./agentActivity"), "Activity"),
  },
  mcp: {
    title: "MCP servers",
    icon: "cable",
    home: "bottom",
    singleton: true,
    component: pick(() => import("./mcp"), "McpServers"),
  },
  kafka: {
    title: "Kafka",
    icon: "topics",
    home: "bottom",
    singleton: true,
    component: pick(() => import("./kafka"), "Kafka"),
  },
  database: {
    title: "Database",
    icon: "database",
    home: "bottom",
    singleton: true,
    component: pick(() => import("./db"), "Database"),
  },
  performance: {
    title: "Performance",
    icon: "gauge",
    home: "bottom",
    singleton: true,
    component: pick(() => import("./performance"), "Performance"),
  },
  request: {
    title: "HTTP requests",
    icon: "send",
    home: "bottom",
    singleton: true,
    component: pick(() => import("./request"), "RequestView"),
  },
  bookmarks: {
    title: "Bookmarks",
    icon: "bookmark",
    home: "left",
    singleton: true,
    component: pick(() => import("./bookmarks"), "BookmarksView"),
  },
  todo: {
    title: "To do",
    icon: "todo",
    home: "bottom",
    singleton: true,
    component: pick(() => import("./todo"), "TodoView"),
  },
  runconfigs: {
    title: "Run settings",
    icon: "settings",
    home: "main",
    singleton: true,
    component: pick(() => import("./runConfigs"), "RunConfigs"),
  },
  rungroups: {
    title: "Service groups",
    icon: "layers",
    home: "main",
    singleton: true,
    component: pick(() => import("./runGroups"), "RunGroups"),
  },
  build: {
    title: "Maven and Gradle",
    icon: "hammer",
    home: "right",
    singleton: true,
    more: [
      { label: "Run a goal or task…", command: "build.run" },
      { label: "Load changes", command: "build.load" },
    ],
    component: pick(() => import("./build"), "BuildTools"),
  },
  spring: {
    title: "Spring",
    icon: "bean",
    home: "bottom",
    singleton: true,
    more: [
      { label: "Go to endpoint…", command: "spring.endpoint" },
      { label: "Add a Spring starter…", command: "spring.starter" },
      { label: "New Spring Boot application…", command: "spring.new" },
    ],
    component: pick(() => import("./spring"), "SpringView"),
  },
  springnew: {
    title: "New Spring Boot application",
    icon: "bean",
    home: "main",
    singleton: false,
    component: pick(() => import("./springNew"), "SpringNew"),
  },
  find: {
    title: "Find in files",
    icon: "search",
    home: "left",
    singleton: true,
    component: pick(findView, "Find"),
  },
  search: {
    title: "Search",
    icon: "search",
    home: "main",
    singleton: true,
    component: pick(() => import("../shell/Search"), "SearchTab"),
  },
  refactoring: {
    title: "Refactoring",
    icon: "layers",
    home: "bottom",
    singleton: true,
    component: pick(refactoring, "Refactoring"),
  },
  hierarchy: {
    title: "Hierarchy",
    icon: "outline",
    home: "bottom",
    singleton: true,
    component: pick(hierarchyView, "Hierarchy"),
  },
  terminal: {
    title: "Terminal",
    icon: "terminal",
    home: "bottom",
    singleton: false,
    actions: [{ icon: "plus", label: "New terminal", command: "terminal.new" }],
    component: pick(terminalView, "TerminalView"),
  },
  git: {
    title: "Git",
    icon: "branch",
    home: "main",
    singleton: true,
    component: pick(() => import("./git"), "GitPage"),
  },
  log: {
    title: "Git log",
    icon: "commit",
    home: "bottom",
    singleton: true,
    component: pick(() => import("./git"), "GitPage"),
  },
  conflicts: {
    title: "Conflicts",
    icon: "alert",
    home: "main",
    singleton: true,
    component: pick(() => import("./conflicts"), "Conflicts"),
  },
  rebase: {
    title: "Rebase",
    icon: "commit",
    home: "main",
    singleton: true,
    component: pick(() => import("./rebase"), "Rebase"),
  },
  diff: {
    title: "Diff",
    icon: "compare",
    home: "main",
    singleton: false,
    component: pick(diffView, "Diff"),
  },
  history: {
    title: "History",
    icon: "clock",
    home: "main",
    singleton: false,
    component: pick(() => import("./history"), "History"),
  },
  work: {
    title: "My work",
    icon: "clock",
    home: "main",
    singleton: true,
    component: pick(() => import("./work"), "Work"),
  },
  localhistory: {
    title: "Local history",
    icon: "clock",
    home: "main",
    singleton: false,
    component: pick(() => import("./localHistory"), "LocalHistory"),
  },
  timeline: {
    title: "Timeline",
    icon: "clock",
    home: "main",
    singleton: false,
    component: pick(() => import("./timeline"), "Timeline"),
  },
  editor: {
    title: "Editor",
    icon: "file",
    home: "main",
    singleton: false,
    related: ["structure"],
    component: pick(code, "Editor"),
  },
};

export function viewTitle(v: ViewInst): string {
  if (v.props?.title) return v.props.title;
  if (v.props?.path) return v.props.path.split("/").pop() ?? v.props.path;
  return VIEW_TYPES[v.type]?.title ?? v.type;
}

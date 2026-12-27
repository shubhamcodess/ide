/**
 * The menus of the window (D-250): the same commands as the keys and the
 * search window, in the places people look for them. macOS shows them in the
 * system's bar (`app/shell-tauri`), Windows, Linux and the browser behind the
 * button at the top left.
 */
import {
  activeFile,
  autoSave,
  guideLines,
  inlaysOn,
  readComments,
  readPages,
  stickyLinesOn,
  treeLines,
  usageCounts,
  whoAbove,
  whoAtLine,
  wrapLines,
} from "../editor/state";
import { ws } from "./layout";
import type { MenuEntry, MenuItem } from "./menu";

/** What must be open for a command to mean something. */
type Needs = "folder" | "file" | undefined;
type Row = "-" | [id: string, label: string, needs?: Needs] | { label: string; rows: Row[] };

const F = "folder";
const E = "file";
export const MENUS: { label: string; rows: Row[] }[] = [
  {
    label: "File",
    rows: [
      ["files.new", "New…", F],
      ["spring.new", "New Spring Boot application…"],
      ["workspace.new", "New organisation…"],
      "-",
      ["workspace.openFolder", "Open folder…"],
      ["project.add", "Add projects…"],
      ["ui.open.catalog", "Clone from GitHub…"],
      ["nav.recentFiles", "Recent files", F],
      ["ui.view.reopen", "Reopen closed tab", F],
      "-",
      ["editor.toggleAutosave", "Autosave"],
      ["file.reload", "Reload from disk", E],
      ["file.encoding", "Encoding…", E],
      {
        label: "Local history",
        rows: [
          ["file.localHistory", "Of the file", E],
          ["folder.localHistory", "Of the folder", F],
          ["file.label", "Put a label…", F],
        ],
      },
      ["file.gist", "Create a gist…", E],
      "-",
      ["ui.settings.open", "Settings…"],
      ["ui.keys.open", "Accounts and keys…"],
      ["ui.view.close", "Close tab", F],
      ["workspace.close", "Close folder", F],
    ],
  },
  {
    label: "Edit",
    rows: [
      ["edit.undo", "Undo"],
      ["edit.redo", "Redo"],
      "-",
      ["edit.cut", "Cut"],
      ["edit.copy", "Copy"],
      ["edit.paste", "Paste"],
      ["edit.selectAll", "Select all"],
      ["code.copyReference", "Copy reference", E],
      "-",
      {
        label: "Find",
        rows: [
          ["edit.find", "In the file…", E],
          ["edit.replace", "Replace in the file…", E],
          "-",
          ["search.inFiles", "In all files…", F],
          ["search.replaceInFiles", "Replace in all files…", F],
          "-",
          ["nav.usages", "Usages", E],
        ],
      },
      {
        label: "Selection and cursors",
        rows: [
          ["edit.grow", "Grow the selection", E],
          ["edit.shrink", "Shrink the selection", E],
          "-",
          ["edit.nextOccurrence", "Select the next like it", E],
          ["edit.dropOccurrence", "Let the last one go", E],
          ["edit.allOccurrences", "Select all like it", E],
          "-",
          ["edit.cursorAbove", "Add a cursor above", E],
          ["edit.cursorBelow", "Add a cursor below", E],
        ],
      },
      {
        label: "Lines",
        rows: [
          ["edit.duplicate", "Duplicate", E],
          ["edit.duplicateUp", "Duplicate upwards", E],
          ["edit.deleteLine", "Delete", E],
          ["edit.joinLines", "Join", E],
          "-",
          ["edit.lineUp", "Move up", E],
          ["edit.lineDown", "Move down", E],
        ],
      },
      "-",
      ["edit.toggleCase", "Upper or lower case", E],
      ["edit.compareWithClipboard", "Compare with clipboard", E],
      {
        label: "JSON and YAML",
        rows: [
          ["code.copyAsJson", "Copy as JSON", E],
          ["edit.copyKeyPath", "Copy the key's path", E],
          ["edit.sortKeys", "Sort keys", E],
        ],
      },
    ],
  },
  {
    label: "View",
    rows: [
      ["tools", "Tool windows"],
      "-",
      ["ui.stack.left.toggle", "Left panel", F],
      ["ui.stack.right.toggle", "Right panel", F],
      ["ui.stack.bottom.toggle", "Lower panel", F],
      ["ui.full.toggle", "Fill the window", F],
      ["ui.lens.toggle", "Lens", F],
      "-",
      {
        label: "In the editor",
        rows: [
          ["editor.toggleWrap", "Wrap long lines"],
          ["editor.toggleStickyLines", "Sticky lines"],
          ["editor.toggleGuides", "Indent lines"],
          ["editor.toggleUsages", "Usage counts"],
          ["editor.toggleInlays", "Parameter names and types"],
          ["editor.toggleComments", "Comments as text"],
          ["editor.togglePage", "Markdown as a page"],
          "-",
          ["git.lineAuthor", "Author at the end of the line"],
          ["git.authorsAbove", "Authors above methods"],
        ],
      },
      {
        label: "In the files",
        rows: [
          ["files.toggleGuides", "Indent lines"],
          ["files.compactPackages", "Packages in one row, or each on its own"],
          "-",
          ["files.expandAll", "Expand all", F],
          ["files.collapseAll", "Collapse all", F],
        ],
      },
      {
        label: "Appearance",
        rows: [
          ["ui.theme.pick", "Colour theme…"],
          ["ui.theme.accent", "Accent colour…"],
          ["ui.density.pick", "Density…"],
        ],
      },
      "-",
      ["editor.hover", "Quick documentation", E],
      ["code.parameterInfo", "Parameter hints", E],
      ["ui.background", "Background work"],
      ["ui.notifications.show", "Notifications"],
    ],
  },
  {
    label: "Navigate",
    rows: [
      ["ui.palette.open", "Search everything…"],
      ["ui.palette.files", "File…", F],
      ["ui.palette.workspaceSymbols", "Class or symbol…", F],
      ["ui.palette.symbols", "Symbol in the file…", E],
      ["ui.palette.line", "Line…", E],
      ["spring.endpoint", "Endpoint…", F],
      "-",
      ["nav.back", "Back", F],
      ["nav.forward", "Forward", F],
      ["nav.recentPlaces", "Recent places", F],
      "-",
      ["nav.definition", "Definition", E],
      ["nav.quickDefinition", "Quick definition", E],
      ["nav.implementation", "Implementation", E],
      ["nav.typeDefinition", "Type definition", E],
      ["nav.super", "Parent class or method", E],
      ["nav.test", "Test, or what is tested", E],
      ["nav.typeHierarchy", "Type hierarchy", E],
      ["nav.callHierarchy", "Call hierarchy", E],
      "-",
      ["editor.nextProblem", "Next problem", E],
      ["editor.prevProblem", "Previous problem", E],
      ["edit.matchingBracket", "Matching bracket", E],
      {
        label: "Bookmarks",
        rows: [
          ["bookmarks.toggle", "Bookmark the line", E],
          ["bookmarks.named", "With a digit or letter…", E],
          ["bookmarks.describe", "Describe…", E],
          "-",
          ["bookmarks.next", "Next", F],
          ["bookmarks.previous", "Previous", F],
          ["ui.open.bookmarks", "All bookmarks", F],
        ],
      },
      ["ui.files.reveal", "Show the file in the tree", E],
    ],
  },
  {
    label: "Code",
    rows: [
      ["code.generate", "Generate…", E],
      ["edit.surround", "Surround with…", E],
      ["edit.template", "Insert a template…", E],
      "-",
      ["edit.comment", "Comment the line", E],
      ["edit.blockComment", "Comment the selection", E],
      ["edit.statementUp", "Move the statement up", E],
      ["edit.statementDown", "Move the statement down", E],
      "-",
      ["code.format", "Format file", E],
      ["code.organizeImports", "Organise imports", E],
      ["code.actions", "Fixes…", E],
      "-",
      ["code.toKotlin", "Convert to Kotlin", E],
      {
        label: "Language servers",
        rows: [
          ["java.server.menu", "Java…"],
          ["java.server.restart", "Restart Java"],
          "-",
          ["kotlin.server.menu", "Kotlin…"],
          ["kotlin.server.restart", "Restart Kotlin"],
        ],
      },
    ],
  },
  {
    label: "Refactor",
    rows: [
      ["code.refactorThis", "Refactor this…", E],
      "-",
      ["code.rename", "Rename…", E],
      ["code.changeSignature", "Change signature…", E],
      ["code.safeDelete", "Safe delete…", E],
      "-",
      ["code.undoRefactoring", "Undo last refactoring", F],
    ],
  },
  {
    label: "Build",
    rows: [
      ["build.load", "Load Maven or Gradle changes", F],
      "-",
      ["build.addDependency", "Add a dependency…", F],
      ["spring.starter", "Add a Spring starter…", F],
      "-",
      ["holes.show", "Library security", F],
    ],
  },
  {
    label: "Run",
    rows: [
      ["run.start", "Run", F],
      ["run.debug", "Debug", F],
      ["run.cover", "Run with coverage", F],
      ["run.record", "Run and record", F],
      ["run.stop", "Stop", F],
      ["run.stopAll", "Stop everything", F],
      "-",
      ["run.choose", "Choose what to run…", F],
      ["run.edit", "Run settings…", F],
      ["run.groups", "Service groups…", F],
      "-",
      {
        label: "Tests",
        rows: [
          ["code.runTest", "Run the test at the cursor", E],
          ["code.debugTest", "Debug the test at the cursor", E],
          "-",
          ["tests.again", "Run the last tests again", F],
          ["tests.failed", "Run the failed ones again", F],
          ["tests.cover", "Run the last with coverage", F],
          "-",
          ["coverage.show", "Coverage", F],
          ["coverage.marks", "Coverage in the code", F],
        ],
      },
      {
        label: "Debugger",
        rows: [
          ["debug.attach", "Attach to an application…", F],
          "-",
          ["debug.resume", "Go on", F],
          ["debug.pause", "Pause", F],
          ["debug.over", "Step over", F],
          ["debug.into", "Step into", F],
          ["debug.intoOne", "Step into one of the calls…", F],
          ["debug.out", "Step out", F],
          ["debug.toCursor", "Run to the cursor", E],
          ["debug.drop", "Drop frame", F],
          "-",
          ["debug.evaluate", "Evaluate…", F],
          ["debug.swap", "Put changed code in", F],
          ["debug.stop", "Stop debugging", F],
        ],
      },
      ["debug.breakpoint", "Breakpoint on the line", E],
      ["debug.breakpoints", "All breakpoints…", F],
      "-",
      {
        label: "Performance",
        rows: [
          ["performance.record", "Start or stop a recording", F],
          ["performance.show", "Recordings", F],
          ["performance.marks", "Numbers in the code", F],
        ],
      },
    ],
  },
  {
    label: "Tools",
    rows: [
      ["terminal.new", "New terminal", F],
      ["terminal.ask", "Turn the terminal's line into a command", F],
      ["ui.open.containers", "Containers", F],
      {
        label: "HTTP requests",
        rows: [
          ["ui.request.new", "New request", F],
          ["ui.request.openapi", "From an OpenAPI file…", F],
          ["ui.request.open", "Requests", F],
        ],
      },
      {
        label: "Database",
        rows: [
          ["db.connections", "Connections", F],
          ["db.add", "Add a connection…", F],
          "-",
          ["db.tables", "Tables", F],
          ["db.table", "Go to table…", F],
          ["db.query", "Query", F],
          ["db.fromEditor", "Take the SQL of the editor", E],
          ["db.entity", "Rows of an entity…", F],
        ],
      },
      {
        label: "Agents",
        rows: [
          ["agents.open", "Agents", F],
          ["agents.new", "New session", F],
          ["agents.show", "Show or hide", F],
          ["agents.work", "Code beside them", F],
          "-",
          ["agents.next", "Next session", F],
          ["agents.previous", "Previous session", F],
          ["agents.beside", "Open one beside", F],
          "-",
          ["suggest.ask", "Suggest code here", E],
          {
            label: "The suggestion",
            rows: [
              ["suggest.all", "Take all", E],
              ["suggest.word", "Take a word", E],
              ["suggest.line", "Take a line", E],
              ["suggest.next", "Another one", E],
              ["suggest.previous", "The one before", E],
            ],
          },
          "-",
          ["agents.here", "Ask about the lines", E],
          ["agents.addLines", "Add the selected lines", E],
          ["agents.addMethod", "Add the method", E],
          ["agents.addFile", "Add the file", E],
          "-",
          ["agents.nextChange", "Next change of an agent", E],
          ["agents.follow", "Follow in the editor", F],
          "-",
          ["agents.activity", "What the agents did", F],
          ["agents.mcp", "MCP servers", F],
          ["agents.rules", "Instructions", F],
          ["agents.search", "Search the sessions", F],
          ["agents.awake", "Keep the computer awake", F],
          ["agents.settings", "Settings of the agents"],
        ],
      },
      {
        label: "Kubernetes",
        rows: [
          ["kube.connect", "Connect to a cluster…", F],
          ["kube.add", "Add a connection…", F],
          ["kube.namespace", "Namespace…", F],
          ["kube.terminal", "Terminal with kubectl", F],
        ],
      },
      {
        label: "Kafka",
        rows: [
          ["kafka.clusters", "Clusters", F],
          ["kafka.cluster.add", "Add a cluster…", F],
          "-",
          ["kafka.topics", "Topics", F],
          ["kafka.topic", "Go to topic…", F],
          ["kafka.groups", "Consumer groups", F],
          ["kafka.streams", "Draw a Streams topology", F],
          ["kafka.code", "Topics in the code", F],
        ],
      },
      ["ui.open.spring", "Spring", F],
      "-",
      ["work.daily", "My work"],
      ["tools.choose", "Choose tools…"],
    ],
  },
  {
    label: "Git",
    rows: [
      ["git.changes", "Git panel", F],
      ["git.agent", "Ask Git…", F],
      ["git.branches", "Branches…", F],
      ["git.log", "Log", F],
      ["git.startWork", "Start work on a ticket…", F],
      ["git.conflicts", "Solve conflicts", F],
      ["git.rebase", "Rebase my commits…", F],
      ["git.undoList", "Undo a Git action…", F],
      "-",
      {
        label: "The file",
        rows: [
          ["git.annotate", "Annotate", E],
          ["git.compareWithHead", "Compare with HEAD", E],
          "-",
          ["git.fileHistory", "History", E],
          ["git.linesHistory", "History of the lines", E],
          ["git.methodHistory", "History of the method", E],
          ["git.fileTimeline", "Timeline", E],
        ],
      },
      {
        label: "Pull requests",
        rows: [
          ["pulls.list", "Pull requests", F],
          ["pulls.new", "New…", F],
          ["pulls.open", "Open by number or link…", F],
          "-",
          ["review.comment", "Comment on the lines", E],
          ["review.suggest", "Suggest a change", E],
        ],
      },
      "-",
      ["git.page", "All of Git", F],
      ["git.timeline", "Timeline of the repository", F],
      ["git.lost", "Find a lost commit…", F],
      ["git.rules", "Branch rules…", F],
      ["git.key", "Key of this repository…", F],
    ],
  },
  {
    label: "Window",
    rows: [
      ["ui.view.pin", "Pin the tab", F],
      ["ui.view.splitRight", "Split right", F],
      {
        label: "Move the tab",
        rows: [
          ["ui.view.toMain", "To the middle", F],
          ["ui.view.toLeft", "To the left", F],
          ["ui.view.toRight", "To the right", F],
          ["ui.view.toBottom", "To the lower panel", F],
        ],
      },
      "-",
      ["ui.focus.editor", "Go to the editor", F],
      ["ui.focus.nextStack", "Next panel", F],
      ["ui.focus.prevStack", "Previous panel", F],
      "-",
      ["ui.layout.reset", "Put the window back in order", F],
      ["ui.open.estate", "Home"],
    ],
  },
  {
    label: "Help",
    rows: [
      ["ui.palette.commands", "Every command…"],
      ["ui.keymap.open", "Keys"],
      ["ui.keymap.pick", "Keys like IntelliJ or VS Code…"],
      ["ui.open.start", "Set up"],
      "-",
      ["app.about", "About"],
      ["app.reload", "Reload the window"],
      ["app.restart", "Restart"],
      "-",
      ["dev.measureTyping", "Measure typing", E],
    ],
  },
];

/** The switches among them, and how they stand. */
const ON: Record<string, () => boolean> = {
  "editor.toggleAutosave": autoSave,
  "editor.toggleWrap": wrapLines,
  "editor.toggleStickyLines": stickyLinesOn,
  "editor.toggleGuides": guideLines,
  "editor.toggleUsages": usageCounts,
  "editor.toggleInlays": inlaysOn,
  "editor.toggleComments": readComments,
  "editor.togglePage": readPages,
  "files.toggleGuides": treeLines,
  "git.lineAuthor": whoAtLine,
  "git.authorsAbove": whoAbove,
};

/** Keys that the system gives them, not the keymap. */
const KEYS: Record<string, string> = {
  "edit.undo": "mod+z",
  "edit.redo": "mod+shift+z",
  "edit.cut": "mod+x",
  "edit.copy": "mod+c",
  "edit.paste": "mod+v",
  "edit.selectAll": "mod+a",
};

/** The menus as they are now; `tools` are the entries of "Tool windows". */
export function menusNow(tools: MenuEntry[]): (MenuItem & { items: MenuEntry[] })[] {
  const has = { folder: Boolean(ws()), file: Boolean(activeFile()) };
  const entries = (rows: Row[]): MenuEntry[] =>
    rows.map((r) => {
      if (r === "-") return r;
      if (!Array.isArray(r)) return { label: r.label, items: entries(r.rows) };
      const [id, label, needs] = r;
      if (id === "tools") return { label, items: tools, disabled: !has.folder };
      return {
        label,
        command: id,
        keys: KEYS[id],
        checked: ON[id]?.(),
        disabled: needs ? !has[needs] : false,
        reason: needs === "file" ? "Needs an open file" : "Needs an open folder",
      };
    });
  return MENUS.map((m) => ({ label: m.label, items: entries(m.rows) }));
}

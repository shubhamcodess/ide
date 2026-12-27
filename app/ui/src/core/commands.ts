import { createSignal } from "solid-js";
import { openBranches, openLog, withRepo } from "../editor/branches";
import { quickDefinition } from "../editor/quickDefinition";
import { agentCommands } from "./agentCommands";
import { canRestart, reloadWindow, restartApp } from "./app";
import { setShowJobs } from "./background";
import { openGitTab } from "./gitTab";
import { setAboutOpen } from "./statusBar";

/**
 * Command registry. Every action is a command with a stable id; buttons,
 * menus, the palette and keys all call commands. Keymap presets (IntelliJ,
 * VS Code) arrive in U1 and map onto these ids. Titles show in the palette as
 * "Category: Title".
 */

import { addLibrary } from "../editor/addLibrary";
import { toggleAnnotate } from "../editor/annotate";
import { undoRefactoring } from "../editor/apply";
import { absolute, loadBuild } from "../editor/build";
import { changeSignature } from "../editor/changeSignature";
import { copyReference, runTestAtCursor } from "../editor/codeTools";
import { compareWithClipboard, compareWithHead } from "../editor/compare";
import { dataFormat, layoutOf } from "../editor/data";
import { stepProblem } from "../editor/EditorTools";
import { pickEncoding } from "../editor/encoding";
import {
  copyAsJson,
  copyKeyPath,
  formatData,
  goToTest,
  isJvm,
  reloadFile,
} from "../editor/fileActions";
import { openFind } from "../editor/find";
import { createGist } from "../editor/gist";
import { openLost, openRules, openUndoList, startWork } from "../editor/gitActions";
import { goBack, goForward } from "../editor/goto";
import { showHierarchy } from "../editor/hierarchy";
import { methodAt, openHistory, openTimeline, openTimelineOf } from "../editor/history";
import {
  install,
  LANGS,
  type Lang,
  lspLabel,
  lspState,
  restartAll,
  SERVERS,
  startAll,
  stopAll,
} from "../editor/lsp";
import { goToSuper, navigate } from "../editor/navigate";
import {
  codeActions,
  formatFile,
  generate,
  organizeImports,
  refactorThis,
  renameSymbol,
} from "../editor/refactor";
import { openConflicts, rebaseMine } from "../editor/replay";
import {
  activeFile,
  activeOutline,
  activeSurface,
  autoSave,
  compactPackages,
  guideLines,
  inlaysOn,
  readComments,
  readPages,
  setCompactPackages,
  setGuideLines,
  setInlaysOn,
  setReadComments,
  setReadPages,
  setRevealTick,
  setStickyLines,
  setTreeLines,
  setUsageCounts,
  setWhoAbove,
  setWhoAtLine,
  setWrapLines,
  stickyLinesOn,
  treeLines,
  usageCounts,
  whoAbove,
  whoAtLine,
  wrapLines,
} from "../editor/state";
import { newTerminal, toggleTerminal } from "../editor/terminal";
import { isJava, toKotlin } from "../editor/toKotlin";
import {
  type Appearance,
  applyTheme,
  type Density,
  loadAppearance,
  type Mode,
  SEEDS,
  saveAppearance,
} from "../kit/theme";
import { openNew } from "../views/newFile";
import { VIEW_TYPES } from "../views/registry";
import { askRename, deleteAll, onTree, paste, toClipboard } from "../views/treeActions";
import { door, openKeys, pickKey } from "./access";
import { dbCommands } from "./dbCommands";
import { cycleFocus, focusEditor } from "./focus";
import { handCommands } from "./handCommands";
import { kafkaCommands } from "./kafkaCommands";
import { isMac, PRESET_NAMES, type PresetId, preset } from "./keymap";
import { kubeCommands } from "./kubeCommands";
import {
  closeWorkspace,
  fillWindow,
  focusedView,
  moveView,
  openView,
  resetLayout,
  setLens,
  splitView,
  state,
  switchWorkspace,
  toggleStack,
  ws,
} from "./layout";
import { openNewPull } from "./newPull";
import { history, markRead, notify } from "./notify";
import { pickFolder } from "./os";
import { lineIn, openPicker, openSearch, type PickItem } from "./palette";
import { addProject, openPlace, setSheet } from "./places";
import { saveAppearancePref, saveAutoSave, savePreset } from "./prefs";
import { askPull } from "./pulls";
import { runCommands } from "./runCommands";

export interface Command {
  id: string;
  title: string;
  category: string;
  run: () => void;
}

const moveTo = (where: string) => () => {
  const v = focusedView();
  if (v) moveView(v.id, where);
};

/** Apply an appearance for preview; `commit` saves it. */
function setAppearance(patch: Partial<Appearance>, commit: boolean) {
  const next = { ...loadAppearance(), ...patch };
  applyTheme(next);
  if (commit) {
    saveAppearance(next);
    saveAppearancePref(next);
  }
}
const restore = () => applyTheme(loadAppearance());

const MODE_NAME: Record<Mode, string> = {
  dark: "Dark",
  light: "Light",
  contrast: "High contrast",
  system: "Match system",
};

function themePicker() {
  const current = loadAppearance();
  openPicker({
    title: "Colour theme",
    placeholder: "Pick a theme (arrow keys preview it)",
    onCancel: restore,
    items: () => {
      const out: PickItem[] = [];
      for (const mode of ["dark", "light"] as const) {
        for (const s of SEEDS) {
          out.push({
            id: `${mode}:${s.hex}`,
            label: `${MODE_NAME[mode]} · ${s.name}`,
            description: current.mode === mode && current.seed === s.hex ? "current" : undefined,
            group: MODE_NAME[mode],
            preview: () => setAppearance({ mode, seed: s.hex }, false),
            run: () => setAppearance({ mode, seed: s.hex }, true),
          });
        }
      }
      out.push({
        id: "contrast",
        label: `${MODE_NAME.contrast} · keep accent`,
        group: "Other",
        preview: () => setAppearance({ mode: "contrast" }, false),
        run: () => setAppearance({ mode: "contrast" }, true),
      });
      out.push({
        id: "system",
        label: `${MODE_NAME.system} · keep accent`,
        group: "Other",
        preview: () => setAppearance({ mode: "system" }, false),
        run: () => setAppearance({ mode: "system" }, true),
      });
      out.push({
        id: "custom",
        label: "Custom accent colour…",
        group: "Other",
        run: () => queueMicrotask(accentPicker),
      });
      return out;
    },
  });
}

function accentPicker() {
  openPicker({
    title: "Accent colour",
    placeholder: "Type a hex colour, for example #4fa7a0",
    onCancel: restore,
    items: (q) => {
      const hex = q.trim().replace(/^#?/, "#").toLowerCase();
      if (!/^#[0-9a-f]{6}$/.test(hex)) {
        return [
          {
            id: "hint",
            label: "Type six hex digits",
            description: "the whole theme is built from this colour",
            disabled: true,
            run: () => {},
          },
        ];
      }
      return [
        {
          id: hex,
          label: `Use ${hex}`,
          description: "applies to dark and light",
          preview: () => setAppearance({ seed: hex }, false),
          run: () => setAppearance({ seed: hex }, true),
        },
      ];
    },
  });
}

async function openFolderCommand() {
  const picked = await pickFolder();
  if (picked) return openPlace(picked);
  if (picked === null) return; // cancelled in the native dialog
  openPicker({
    title: "Open folder",
    placeholder: "Absolute path of a folder, for example /Users/me/src/payments",
    items: (q) => {
      const path = q.trim();
      if (!path.startsWith("/") && !/^[a-zA-Z]:[\\/]/.test(path)) {
        return [{ id: "hint", label: "Type an absolute path", disabled: true, run: () => {} }];
      }
      return [
        {
          id: path,
          label: `Open ${path}`,
          run: () => void openPlace(path),
        },
      ];
    },
  });
}

async function measureTyping() {
  const surface = activeSurface();
  if (!surface) {
    openPicker({
      title: "Measure typing latency",
      placeholder: "Open a file first",
      items: () => [],
    });
    return;
  }
  const t = (await surface.measureTyping(200)).sort((a, b) => a - b);
  const at = (q: number) => (t[Math.min(t.length - 1, Math.floor(q * t.length))] ?? 0).toFixed(1);
  const summary = `p50 ${at(0.5)} ms · p95 ${at(0.95)} ms · p99 ${at(0.99)} ms · max ${at(1)} ms`;
  console.info(`typing latency (200 keystrokes, to next paint): ${summary}`);
  openPicker({
    title: "Typing latency, 200 keystrokes to next paint",
    placeholder: "Budget: p99 at or under 16 ms",
    items: () => [{ id: "r", label: summary, run: () => {} }],
  });
}

door.open = () => openPage("settings");
/** Settings: a view in the workspace, or a full page when no folder is open. */
export type PageId = "settings" | "estate" | "catalog" | "start";
export const [page, setPage] = createSignal<PageId | null>(null);
/** Writes about the selected lines of a file that is open from a pull request. */
function sayHere(suggest: boolean) {
  if (!activeSurface()?.comment(suggest))
    notify({
      kind: "info",
      text: "Open a file of a pull request's review copy first; its lines can be commented on.",
    });
}
/** The part of Settings to turn to, until the page has done so. */
export const [settingsAt, setSettingsAt] = createSignal("");
function openPage(which: PageId) {
  if (ws()) openView(which, { singleton: true });
  else setPage(which);
}

/** Settings, at one of its parts. */
export function openSettings(part: string) {
  setSettingsAt(part);
  openPage("settings");
}
export const openAccounts = () => openSettings("Accounts");

function serverPicker(lang: Lang) {
  const st = lspState(lang);
  const about = SERVERS[lang];
  const items: PickItem[] = [
    {
      id: "state",
      label: `${about.name} language server: ${lspLabel(lang)}`,
      description: `${about.server}, started on demand, stopped when idle`,
      disabled: true,
      run: () => {},
    },
  ];
  if (st === "missing" || st === "error")
    items.push({
      id: "install",
      label: "Install language server",
      description: `about ${about.size}`,
      run: () => void install(lang).then(() => startAll(lang)),
    });
  if (st === "off" || st === "stopped" || st === "error")
    items.push({
      id: "start",
      label: "Start language server",
      run: () => void startAll(lang),
    });
  if (st === "ready" || st === "starting" || st === "libraries") {
    items.push({
      id: "restart",
      label: "Restart language server",
      run: () => void restartAll(lang),
    });
    items.push({
      id: "stop",
      label: "Stop language server",
      description: "frees its memory now",
      run: () => void stopAll(lang),
    });
  }
  openPicker({
    title: `${about.name} language server`,
    placeholder: "Choose an action",
    items: () => items,
  });
}

function notificationsPicker() {
  markRead();
  openPicker({
    title: "Notifications",
    placeholder: "Recent notifications, newest first",
    items: () => {
      const list = history();
      if (!list.length)
        return [{ id: "none", label: "No notifications", disabled: true, run: () => {} }];
      return list.map((n) => ({
        id: String(n.id),
        label: n.text,
        description: n.at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }),
        group: n.kind === "error" ? "Errors" : "Messages",
        run: () => n.actions?.[0]?.run(),
      }));
    },
  });
}

function keymapPicker() {
  const current = preset();
  openPicker({
    title: "Keymap",
    placeholder: "Pick the shortcuts you already know",
    items: () =>
      (Object.keys(PRESET_NAMES) as PresetId[]).map((id) => ({
        id,
        label: PRESET_NAMES[id],
        description: id === current ? "current" : isMac ? "macOS keys" : "Windows and Linux keys",
        run: () => void savePreset(id),
      })),
  });
}

function densityPicker() {
  const opts: [Density, string, string][] = [
    ["compact", "Compact", "26 px rows"],
    ["cozy", "Cozy", "30 px rows"],
  ];
  openPicker({
    title: "Density",
    placeholder: "Pick a density",
    onCancel: restore,
    items: () =>
      opts.map(([d, label, description]) => ({
        id: d,
        label,
        description,
        preview: () => setAppearance({ density: d }, false),
        run: () => setAppearance({ density: d }, true),
      })),
  });
}

/** What is selected in the code is what one looks for; else the search as it was left. */
function searchAll() {
  const sel = activeSurface()?.selectedText?.()?.trim() ?? "";
  if (sel && sel.length < 80 && !sel.includes("\n")) openSearch("all", sel);
  else openSearch();
}
function askLine() {
  const editor = activeSurface();
  if (!editor) return notify({ kind: "info", text: "Open a file to go to a line." });
  openPicker({
    title: "Go to line",
    placeholder: "Line, or line:column",
    asTyped: true,
    items: (q) => {
      const at = lineIn(`:${q}`);
      return [
        {
          id: "line",
          label: at ? `Line ${at.line}${at.col > 1 ? `, column ${at.col}` : ""}` : "Type a number",
          disabled: !at,
          run: () => at && editor.gotoLine(at.line, at.col),
        },
      ];
    },
  });
}

export function commands(): Command[] {
  const list: Command[] = [
    {
      id: "ui.palette.files",
      title: "Go to file",
      category: "Go",
      run: () => openSearch("files"),
    },
    {
      id: "ui.palette.commands",
      title: "Show all commands",
      category: "View",
      run: () => openSearch("commands"),
    },
    {
      id: "code.format",
      title: "Format file",
      category: "Code",
      run: () => {
        const f = activeFile();
        if (f && layoutOf(f.path)) void formatData(f);
        else void formatFile();
      },
    },
    {
      id: "edit.sortKeys",
      title: "Sort keys (JSON, properties)",
      category: "Edit",
      run: () => {
        const f = activeFile();
        const kind = f && dataFormat(f.path);
        if (f && kind && kind !== "yaml") void formatData(f, true);
        else notify({ kind: "info", text: "This sorts the keys of JSON and properties files." });
      },
    },
    {
      id: "edit.copyKeyPath",
      title: "Copy the key’s path (JSON, YAML, properties)",
      category: "Edit",
      run: () => void copyKeyPath(),
    },
    {
      id: "code.toKotlin",
      title: "Convert to Kotlin",
      category: "Code",
      run: () => {
        const f = activeFile();
        if (f && isJava(f.path)) void toKotlin(f);
        else notify({ kind: "info", text: "Open a Java file first." });
      },
    },
    {
      id: "code.copyAsJson",
      title: "Copy as JSON",
      category: "Code",
      run: () => {
        const f = activeFile();
        if (f && isJvm(f.path)) void copyAsJson(f, true);
        else notify({ kind: "info", text: "Open a Java or Kotlin class first." });
      },
    },
    {
      id: "nav.test",
      title: "Go to test, or to the tested class",
      category: "Go",
      run: () => {
        const f = activeFile();
        if (f && isJvm(f.path)) void goToTest(f);
        else notify({ kind: "info", text: "Open a Java or Kotlin class first." });
      },
    },
    {
      id: "file.encoding",
      title: "Change the file’s encoding",
      category: "File",
      run: () => {
        const f = activeFile();
        if (f) void pickEncoding(f);
      },
    },
    {
      id: "file.reload",
      title: "Reload file from disk",
      category: "File",
      run: () => {
        const f = activeFile();
        if (f) void reloadFile(f);
      },
    },
    {
      id: "code.organizeImports",
      title: "Organise imports",
      category: "Code",
      run: () => void organizeImports(),
    },
    { id: "code.rename", title: "Rename symbol", category: "Code", run: renameSymbol },
    {
      id: "git.annotate",
      title: "Annotate: who changed each line (on or off)",
      category: "Git",
      run: () => {
        const f = activeFile();
        if (f) toggleAnnotate(`${f.root.replace(/[\\/]+$/, "")}/${f.path}`);
      },
    },
    {
      id: "git.fileHistory",
      title: "History of the file",
      category: "Git",
      run: () => {
        const s = activeSurface();
        if (s) void openHistory(s.file);
      },
    },
    {
      id: "git.linesHistory",
      title: "History of the selected lines",
      category: "Git",
      run: () => {
        const s = activeSurface();
        if (!s) return;
        const { start, end } = s.selection();
        // A selection that ends at the start of a line does not hold that line.
        const to = end.col === 0 && end.line > start.line ? end.line : end.line + 1;
        void openHistory(s.file, { from: start.line + 1, to });
      },
    },
    {
      id: "git.methodHistory",
      title: "History of this method",
      category: "Git",
      run: () => {
        const s = activeSurface();
        if (!s) return;
        const m = methodAt(activeOutline(), s.at().line);
        if (!m) notify({ kind: "info", text: "The cursor is not in a method." });
        else
          void openHistory(s.file, {
            from: m.range.start.line + 1,
            to: m.range.end.line + 1,
            name: m.name,
          });
      },
    },
    {
      id: "file.localHistory",
      title: "Local history of the file",
      category: "File",
      run: () => {
        const s = activeSurface();
        if (s) void import("../editor/localHistory").then((m) => m.openLocalHistory(s.file));
      },
    },
    {
      id: "folder.localHistory",
      title: "Local history of the open folder",
      category: "File",
      run: () => {
        const root = ws()?.root;
        if (root) void import("../editor/localHistory").then((m) => m.openLocalHistory(root, true));
      },
    },
    {
      id: "file.label",
      title: "Put a label in local history",
      category: "File",
      run: () => {
        const root = ws()?.root;
        if (root) void import("../editor/localHistory").then((m) => m.putLabel(root));
      },
    },
    {
      id: "git.fileTimeline",
      title: "Timeline of the file: when, how much, by whom",
      category: "Git",
      run: () => {
        const s = activeSurface();
        if (s) void openTimelineOf(s.file, false);
      },
    },
    {
      id: "work.daily",
      title: "My work: daily update, notes and timeline",
      category: "Git",
      run: () => openView("work", { singleton: true }),
    },
    {
      id: "git.timeline",
      title: "Timeline of a repository: when, who, the most changed files",
      category: "Git",
      run: () => void withRepo((root) => openTimeline(root)),
    },
    {
      id: "git.lineAuthor",
      title: "Author at the end of the current line (on or off)",
      category: "Git",
      run: () => setWhoAtLine(!whoAtLine()),
    },
    {
      id: "git.authorsAbove",
      title: "Authors above classes and methods (on or off)",
      category: "Git",
      run: () => setWhoAbove(!whoAbove()),
    },
    {
      id: "editor.toggleUsages",
      title: "Usage counts beside classes, methods and fields (on or off)",
      category: "View",
      run: () => setUsageCounts(!usageCounts()),
    },
    {
      id: "editor.toggleInlays",
      title: "Parameter names and types between the code (on or off)",
      category: "View",
      run: () => setInlaysOn(!inlaysOn()),
    },
    {
      id: "nav.quickDefinition",
      title: "Quick definition",
      category: "Go",
      run: () => void quickDefinition(),
    },
    {
      id: "code.safeDelete",
      title: "Safe delete",
      category: "Code",
      run: () => void import("../editor/safeDelete").then((m) => m.safeDelete()),
    },
    {
      id: "editor.toggleAutosave",
      title: "Autosave (on or off)",
      category: "File",
      run: () => {
        const on = !autoSave();
        void saveAutoSave(on).then(() =>
          notify({ kind: "info", text: `Autosave is ${autoSave() ? "on" : "off"}.` }),
        );
      },
    },
    {
      id: "git.compareWithHead",
      title: "Compare with HEAD",
      category: "Git",
      run: () => {
        const f = activeFile();
        if (f) compareWithHead(f.root, f.path);
      },
    },
    {
      id: "edit.compareWithClipboard",
      title: "Compare with clipboard",
      category: "Edit",
      run: () => {
        const f = activeFile();
        if (f) void compareWithClipboard(f.root, f.path);
      },
    },
    { id: "terminal.toggle", title: "Terminal", category: "View", run: toggleTerminal },
    { id: "terminal.new", title: "New terminal", category: "View", run: newTerminal },
    {
      id: "terminal.ask",
      title: "Terminal: turn the line into a command",
      category: "View",
      run: () => void import("../views/termHelp").then((h) => h.askHere()),
    },
    {
      id: "build.addDependency",
      title: "Add a dependency",
      category: "Build",
      run: () => void addLibrary(),
    },
    {
      id: "spring.starter",
      title: "Add a Spring starter",
      category: "Build",
      run: () => void addLibrary(null, "spring-boot-starter"),
    },
    {
      id: "spring.endpoint",
      title: "Go to endpoint",
      category: "Go",
      run: () => void import("../editor/springPlaces").then((m) => m.goToEndpoint()),
    },
    {
      id: "spring.new",
      title: "New Spring Boot application",
      category: "File",
      run: () => openView("springnew", { singleton: true }),
    },
    {
      id: "build.load",
      title: "Load Maven or Gradle changes",
      category: "Build",
      run: () => {
        const f = activeFile();
        const root = f?.root ?? ws()?.root;
        if (root) void loadBuild(f ? absolute(f.root, f.path) : absolute(root, "pom.xml"));
      },
    },
    {
      id: "editor.toggleWrap",
      title: "Toggle word wrap",
      category: "View",
      run: () => setWrapLines(!wrapLines()),
    },
    {
      id: "editor.nextProblem",
      title: "Next problem in file",
      category: "Go",
      run: () => {
        const f = activeFile();
        if (f) stepProblem(f.root, f.path, activeSurface() ?? undefined, 1);
      },
    },
    {
      id: "editor.prevProblem",
      title: "Previous problem in file",
      category: "Go",
      run: () => {
        const f = activeFile();
        if (f) stepProblem(f.root, f.path, activeSurface() ?? undefined, -1);
      },
    },
    {
      id: "editor.toggleComments",
      title: "Comments as text, or their source",
      category: "View",
      run: () => setReadComments(!readComments()),
    },
    {
      id: "editor.togglePage",
      title: "Markdown as a page, or its source",
      category: "View",
      run: () => setReadPages(!readPages()),
    },
    {
      id: "editor.toggleGuides",
      title: "Indent lines in the code (on or off)",
      category: "View",
      run: () => setGuideLines(!guideLines()),
    },
    {
      id: "files.toggleGuides",
      title: "Indent lines in the file tree (on or off)",
      category: "View",
      run: () => setTreeLines(!treeLines()),
    },
    {
      id: "editor.toggleStickyLines",
      title: "Toggle sticky lines",
      category: "View",
      run: () => setStickyLines(!stickyLinesOn()),
    },
    {
      id: "nav.callHierarchy",
      title: "Call hierarchy",
      category: "Go",
      run: () => showHierarchy("calls"),
    },
    {
      id: "nav.typeHierarchy",
      title: "Type hierarchy",
      category: "Go",
      run: () => showHierarchy("types"),
    },
    { id: "search.inFiles", title: "Find in files", category: "Search", run: () => openFind() },
    {
      id: "search.replaceInFiles",
      title: "Replace in files",
      category: "Search",
      run: () => openFind(true),
    },
    { id: "code.generate", title: "Generate", category: "Code", run: () => void generate() },
    {
      id: "code.runTest",
      title: "Run test at cursor",
      category: "Code",
      run: () => void runTestAtCursor(),
    },
    ...runCommands,
    ...kafkaCommands,
    ...agentCommands,
    ...kubeCommands,
    ...dbCommands,
    {
      id: "code.copyReference",
      title: "Copy reference",
      category: "Code",
      run: () => void copyReference(),
    },
    {
      id: "code.changeSignature",
      title: "Change signature",
      category: "Code",
      run: () => void changeSignature(),
    },
    {
      id: "code.refactorThis",
      title: "Refactor this",
      category: "Code",
      run: () => void refactorThis(),
    },
    {
      id: "code.actions",
      title: "Fixes and refactorings",
      category: "Code",
      run: () => void codeActions(),
    },
    {
      id: "code.undoRefactoring",
      title: "Undo last refactoring (every file)",
      category: "Code",
      run: () => void undoRefactoring(),
    },
    {
      id: "code.parameterInfo",
      title: "Parameter hints",
      category: "Code",
      run: () => void activeSurface()?.parameterHints(),
    },
    {
      id: "edit.find",
      title: "Find in file",
      category: "Edit",
      run: () => void activeSurface()?.find(false),
    },
    {
      id: "edit.replace",
      title: "Replace in file",
      category: "Edit",
      run: () => void activeSurface()?.find(true),
    },
    ...handCommands(),
    { id: "nav.back", title: "Back", category: "Go", run: goBack },
    { id: "nav.forward", title: "Forward", category: "Go", run: goForward },
    {
      id: "editor.hover",
      title: "Show information at the cursor",
      category: "Editor",
      run: () => void activeSurface()?.hoverCard(),
    },
    {
      id: "nav.super",
      title: "Go to parent class or overridden method",
      category: "Go",
      run: () => void goToSuper(),
    },
    {
      id: "nav.definition",
      title: "Go to definition",
      category: "Go",
      run: () => void navigate("definition"),
    },
    {
      id: "nav.implementation",
      title: "Go to implementation",
      category: "Go",
      run: () => void navigate("implementation"),
    },
    {
      id: "nav.typeDefinition",
      title: "Go to type definition",
      category: "Go",
      run: () => void navigate("type_definition"),
    },
    {
      id: "nav.usages",
      title: "Find usages",
      category: "Go",
      run: () => void navigate("references"),
    },
    {
      id: "ui.palette.workspaceSymbols",
      title: "Go to class or symbol in the open folder",
      category: "Go",
      run: () => openSearch("classes"),
    },
    {
      id: "ui.palette.symbols",
      title: "Go to symbol in file",
      category: "Go",
      run: () => openSearch("here", ""),
    },
    {
      id: "ui.palette.line",
      title: "Go to line",
      category: "Go",
      run: askLine,
    },
    {
      id: "ui.palette.open",
      title: "Search everything",
      category: "Go",
      run: searchAll,
    },
    {
      id: "ui.search.tab",
      title: "Search in a tab",
      category: "Go",
      run: () => openView("search", { singleton: true, where: "main" }),
    },
    {
      id: "ui.request.open",
      title: "HTTP requests",
      category: "Run",
      run: () => openView("request", { singleton: true, where: "bottom" }),
    },
    {
      id: "ui.request.openapi",
      title: "HTTP request from an OpenAPI file",
      category: "Run",
      run: () => void import("./openapi").then((m) => m.fromFile()),
    },
    {
      id: "ui.request.new",
      title: "New HTTP request",
      category: "Run",
      run: () => {
        openView("request", { singleton: true, where: "bottom" });
        void import("./http").then((h) => h.newRequest());
      },
    },
    {
      id: "dev.measureTyping",
      title: "Measure typing latency",
      category: "Developer",
      run: () => void measureTyping(),
    },
    {
      id: "git.changes",
      title: "Changes: stage, commit, push",
      category: "Git",
      run: () => openGitTab("commit"),
    },
    {
      id: "git.agent",
      title: "Ask Git: say what is to happen",
      category: "Git",
      run: () => void withRepo((root) => void import("./skills").then((s) => void s.askGit(root))),
    },
    {
      id: "git.words",
      title: "Plan Git steps without an agent",
      category: "Git",
      run: () =>
        void withRepo((root) => void import("./gitAgent").then((g) => g.openGitAgent(root))),
    },
    {
      id: "pulls.list",
      title: "Pull requests",
      category: "Git",
      run: () => openView("pulls", { singleton: true, where: "left" }),
    },
    {
      id: "review.comment",
      title: "Review: comment on the selected lines",
      category: "Git",
      run: () => sayHere(false),
    },
    {
      id: "review.suggest",
      title: "Review: suggest a change to the selected lines",
      category: "Git",
      run: () => sayHere(true),
    },
    {
      id: "pulls.new",
      title: "New pull request from a branch",
      category: "Git",
      run: () => void withRepo((root) => openNewPull(root)),
    },
    {
      id: "pulls.open",
      title: "Open a pull request by number or link",
      category: "Git",
      run: askPull,
    },
    {
      id: "git.branches",
      title: "Branches: switch, new, rename, delete",
      category: "Git",
      run: () => void withRepo((r) => void openBranches(r)),
    },
    {
      id: "git.page",
      title: "Git: branches, history, stashes, tags, worktrees",
      category: "Git",
      run: () => void withRepo((root) => openView("git", { singleton: true, props: { root } })),
    },
    {
      id: "git.startWork",
      title: "Start work on a ticket",
      category: "Git",
      run: () => void withRepo((r) => void startWork(r)),
    },
    {
      id: "git.conflicts",
      title: "Solve the files that clash",
      category: "Git",
      run: () => void withRepo((r) => openConflicts(r)),
    },
    {
      id: "git.rebase",
      title: "Put my commits in order: join, reword, leave out (rebase)",
      category: "Git",
      run: () => void withRepo((r) => void rebaseMine(r)),
    },
    {
      id: "git.shelve",
      title: "Shelve changes",
      category: "Git",
      run: () =>
        void withRepo((r) => void import("../editor/shelf").then((m) => m.putAside("shelf", r))),
    },
    {
      id: "git.stash",
      title: "Stash changes",
      category: "Git",
      run: () =>
        void withRepo((r) => void import("../editor/shelf").then((m) => m.putAside("stash", r))),
    },
    {
      id: "git.shelf",
      title: "Shelf: bring changes back",
      category: "Git",
      run: () => openGitTab("shelf"),
    },
    {
      id: "git.stashList",
      title: "Stashes: bring changes back",
      category: "Git",
      run: () => openGitTab("stash"),
    },
    {
      id: "git.past",
      title: "Local history in the Git panel",
      category: "Git",
      run: () => openGitTab("past"),
    },
    {
      id: "git.undoList",
      title: "Undo a Git action",
      category: "Git",
      run: () => void withRepo((r) => void openUndoList(r)),
    },
    {
      id: "git.lost",
      title: "Find a lost commit",
      category: "Git",
      run: () => void withRepo((r) => void openLost(r)),
    },
    {
      id: "git.rules",
      title: "Branch naming and branching rules",
      category: "Git",
      run: openRules,
    },
    {
      id: "git.log",
      title: "Log: commits, graph and branches",
      category: "Git",
      run: () => void withRepo(openLog),
    },
    {
      id: "ui.background",
      title: "Background work: see and stop it",
      category: "View",
      run: () => setShowJobs(true),
    },
    {
      id: "ui.open.estate",
      title: "Home: organisations and projects",
      category: "View",
      run: () => openPage("estate"),
    },
    {
      id: "ui.open.catalog",
      title: "Repositories on GitHub",
      category: "View",
      run: () => openPage("catalog"),
    },
    { id: "ui.open.start", title: "Set up", category: "Preferences", run: () => openPage("start") },
    {
      id: "workspace.new",
      title: "New organisation…",
      category: "File",
      run: () => setSheet({ kind: "new" }),
    },
    {
      id: "project.add",
      title: "Add projects…",
      category: "File",
      run: () => addProject(),
    },
    {
      id: "workspace.openFolder",
      title: "Open folder…",
      category: "File",
      run: () => void openFolderCommand(),
    },
    {
      id: "ui.full.toggle",
      title: "Fill the window with this place, or share it again",
      category: "View",
      run: () => fillWindow(),
    },
    {
      id: "ui.lens.toggle",
      title: "Lens: keep only what this task needs",
      category: "View",
      run: () => setLens(),
    },
    {
      id: "ui.stack.left.toggle",
      title: "Show or hide left stack",
      category: "View",
      run: () => toggleStack("left"),
    },
    {
      id: "ui.stack.right.toggle",
      title: "Show or hide right stack",
      category: "View",
      run: () => toggleStack("right"),
    },
    {
      id: "ui.stack.bottom.toggle",
      title: "Show or hide tray",
      category: "View",
      run: () => toggleStack("bottom"),
    },
    {
      id: "ui.view.toMain",
      title: "Move focused view to the centre",
      category: "View",
      run: moveTo("main"),
    },
    {
      id: "ui.view.toLeft",
      title: "Move focused view left",
      category: "View",
      run: moveTo("left"),
    },
    {
      id: "ui.view.toRight",
      title: "Move focused view right",
      category: "View",
      run: moveTo("right"),
    },
    {
      id: "ui.view.toBottom",
      title: "Move focused view to the tray",
      category: "View",
      run: moveTo("bottom"),
    },
    {
      id: "ui.view.splitRight",
      title: "Split focused view right",
      category: "View",
      run: () => {
        const v = focusedView();
        if (v) splitView(v.id, "row");
      },
    },
    {
      id: "ui.layout.reset",
      title: "Reset this window's arrangement",
      category: "View",
      run: resetLayout,
    },
    {
      id: "workspace.close",
      title: "Close this folder",
      category: "File",
      run: () => {
        const w = ws();
        if (w) closeWorkspace(w.id);
      },
    },
    {
      id: "files.new",
      title: "New file, class or folder in the selected folder",
      category: "File",
      run: () => void openNew(),
    },
    {
      id: "files.cut",
      title: "Cut the chosen files",
      category: "File",
      run: () =>
        onTree(
          (t, c) =>
            void toClipboard(
              t.root,
              c.map((x) => x.path),
              true,
            ),
        ),
    },
    {
      id: "files.copy",
      title: "Copy the chosen files",
      category: "File",
      run: () =>
        onTree(
          (t, c) =>
            void toClipboard(
              t.root,
              c.map((x) => x.path),
              false,
            ),
        ),
    },
    {
      id: "files.paste",
      title: "Paste files into the selected folder",
      category: "File",
      run: () => onTree((t) => void paste(t.root, t.here())),
    },
    {
      id: "files.rename",
      title: "Rename the selected file, class or folder",
      category: "File",
      run: () => onTree((t, c) => c.length === 1 && c[0] && askRename(t.root, c[0])),
    },
    {
      id: "files.delete",
      title: "Delete the chosen files",
      category: "File",
      run: () =>
        onTree(
          (t, c) =>
            void deleteAll(
              t.root,
              c.map((x) => x.path),
            ),
        ),
    },
    {
      id: "files.expandAll",
      title: "Expand all folders",
      category: "View",
      run: () => onTree((t) => void t.expand("")),
    },
    {
      id: "files.collapseAll",
      title: "Collapse all folders",
      category: "View",
      run: () => onTree((t) => t.collapse("")),
    },
    {
      id: "files.compactPackages",
      title: "Show packages in one row, or each on its own",
      category: "View",
      run: () => setCompactPackages(!compactPackages()),
    },
    {
      id: "ui.files.reveal",
      title: "Select opened file in the files",
      category: "View",
      run: () => {
        openView("files", { singleton: true, where: "left" });
        setRevealTick((n) => n + 1);
      },
    },
    {
      id: "ui.keys.open",
      title: "Keys and sign-in",
      category: "Preferences",
      run: () => openKeys({}),
    },
    {
      id: "git.key",
      title: "Choose the key of this repository",
      category: "Git",
      run: () => void withRepo((root) => void pickKey({ root })),
    },
    {
      id: "file.gist",
      title: "Create a gist from the file or the selection",
      category: "File",
      run: () => {
        const f = activeFile();
        if (f) void createGist(f);
      },
    },
    {
      id: "app.about",
      title: "About: version and system",
      category: "Help",
      run: () => setAboutOpen(true),
    },
    {
      id: "app.restart",
      title: "Restart the app",
      category: "Help",
      // In a browser there is only the window.
      run: () => (canRestart() ? restartApp() : reloadWindow()),
    },
    {
      id: "app.reload",
      title: "Reload the window",
      category: "Help",
      run: reloadWindow,
    },
    {
      id: "ui.settings.open",
      title: "Open settings",
      category: "Preferences",
      run: () => openPage("settings"),
    },
    {
      id: "ui.keymap.open",
      title: "Open keymap",
      category: "Preferences",
      run: () => {
        setSettingsAt("Keymap");
        openPage("settings");
      },
    },
    ...LANGS.flatMap((l): Command[] =>
      (
        [
          ["menu", "Language server status and actions", () => serverPicker(l)],
          ["start", "Start language server", () => void startAll(l)],
          ["stop", "Stop language server", () => void stopAll(l)],
          ["restart", "Restart language server", () => void restartAll(l)],
        ] as const
      ).map(([id, title, run]) => ({
        id: `${l}.server.${id}`,
        title,
        category: SERVERS[l].name,
        run,
      })),
    ),
    {
      id: "ui.notifications.show",
      title: "Show notifications",
      category: "View",
      run: notificationsPicker,
    },
    {
      id: "tools.choose",
      title: "Choose tools: which there are, and where",
      category: "Preferences",
      run: () => openSettings("Tools"),
    },
    { id: "ui.keymap.pick", title: "Keymap", category: "Preferences", run: keymapPicker },
    {
      id: "ui.focus.nextStack",
      title: "Focus next stack",
      category: "View",
      run: () => cycleFocus(1),
    },
    {
      id: "ui.focus.prevStack",
      title: "Focus previous stack",
      category: "View",
      run: () => cycleFocus(-1),
    },
    { id: "ui.focus.editor", title: "Focus the editor", category: "View", run: focusEditor },
    { id: "ui.theme.pick", title: "Colour theme", category: "Preferences", run: themePicker },
    {
      id: "ui.theme.accent",
      title: "Accent colour from hex",
      category: "Preferences",
      run: accentPicker,
    },
    { id: "ui.density.pick", title: "Density", category: "Preferences", run: densityPicker },
  ];
  for (const [type, t] of Object.entries(VIEW_TYPES)) {
    // Settings and Keymap have their own Preferences commands.
    if (!t.singleton || type === "settings" || type === "agents") continue;
    list.push({
      id: `ui.open.${type}`,
      title: `Open ${t.title.toLowerCase()}`,
      category: "View",
      run: () => openView(type, { singleton: true, where: t.home }),
    });
  }
  for (let i = 1; i <= 9; i++) {
    const w = state.workspaces[i - 1];
    if (!w) break;
    list.push({
      id: `workspace.switch.${i}`,
      title: `Switch to ${w.name}`,
      category: "File",
      run: () => switchWorkspace(w.id),
    });
  }
  return list;
}

export const commandTitle = (id: string) => commands().find((c) => c.id === id)?.title ?? id;

/** Run a command by id (keymaps, buttons, menus). */
export function runCommand(id: string): boolean {
  const cmd = commands().find((c) => c.id === id);
  cmd?.run();
  return !!cmd;
}

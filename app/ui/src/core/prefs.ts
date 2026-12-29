/**
 * User preferences kept in the daemon's settings (layered: default, org, user,
 * workspace), so they follow the user between the desktop window and browser
 * mode. The theme is also cached locally so the first paint has no flash.
 */
import { createSignal } from "solid-js";
import { setAutoSave } from "../editor/state";
import { marksFrom, setMarks, USUAL_MARKS } from "../editor/todos";
import { type Appearance, applyTheme, loadAppearance, saveAppearance } from "../kit/theme";
import { loadAgentPrefs } from "./agentPrefs";
import { loadBookmarks } from "./bookmarks";
import { loadCodePrefs } from "./codePrefs";
import { loadFileView, VIEW_KEY } from "./fileRows";
import { loadSync } from "./gitNews";
import { type Binding, overrides, type PresetId, preset, setKeymap } from "./keymap";
import { notify } from "./notify";
import { type Own, ownFrom, setOwn } from "./ownTemplates";
import { call } from "./rpc";
import { loadTemplates, TEMPLATES } from "./runOptions";
import { loadBar } from "./statusBar";
import { loadTools } from "./tools";

const [locked, setLocked] = createSignal<string[]>([]);

export { locked };

type Tree = Record<string, unknown>;
function read(tree: Tree, key: string): unknown {
  if (key in tree) return tree[key];
  return key.split(".").reduce<unknown>((at, part) => (at as Tree | undefined)?.[part], tree);
}

/** Load preferences once the daemon is connected. */
export async function loadPrefs() {
  try {
    const s = await call<{ effective: Tree; locked: string[] }>("settings.get", {});
    setLocked(s.locked ?? []);
    const keymap = read(s.effective, "editor.keymap");
    const extra = read(s.effective, "ui.keymap.overrides");
    setKeymap(
      keymap === "vscode" ? "vscode" : "intellij",
      Array.isArray(extra) ? (extra as Binding[]) : [],
    );
    const auto = read(s.effective, "editor.autosave");
    if (typeof auto === "boolean") setAutoSave(auto);
    const said = marksFrom(read(s.effective, "editor.todo_marks"));
    if (said.length) setMarks(said);
    loadAgentPrefs((key) => read(s.effective, key));
    loadTools(read(s.effective, "ui.tools"));
    loadSync(read(s.effective, "git.sync.minutes"), read(s.effective, "git.sync.way"));
    loadFileView(read(s.effective, VIEW_KEY));
    loadCodePrefs((key) => read(s.effective, key));
    loadTemplates(read(s.effective, TEMPLATES));
    loadBar(read(s.effective, "ui.status_bar"));
    setOwn(ownFrom(read(s.effective, "editor.templates")));
    loadBookmarks(read(s.effective, "editor.bookmarks"));
    const look = read(s.effective, "ui.appearance") as Partial<Appearance> | undefined;
    if (look && typeof look === "object") {
      const a = { ...loadAppearance(), ...look };
      saveAppearance(a);
      applyTheme(a);
    }
  } catch {
    // Defaults stay in place; the status line shows the daemon state.
  }
}

/** Save one user setting; says why when the organisation has locked it. */
export async function savePref(key: string, value: unknown): Promise<boolean> {
  if (locked().includes(key)) {
    notify({
      kind: "error",
      text: `${key} is set by your organisation and cannot be changed here.`,
    });
    return false;
  }
  try {
    await call("settings.set", { key, value });
    return true;
  } catch (e) {
    notify({ kind: "error", text: `Could not save ${key}: ${e instanceof Error ? e.message : e}` });
    return false;
  }
}

/** Turns autosave on or off, everywhere the person works. */
export async function saveAutoSave(on: boolean) {
  if (await savePref("editor.autosave", on)) setAutoSave(on);
}

/** The words that say something is still to do; none given, the usual ones. */
export async function saveMarks(list: string[]) {
  const next = list.length ? list : USUAL_MARKS;
  if (await savePref("editor.todo_marks", next)) setMarks(next);
}

/** The person's own templates. */
export async function saveTemplates(list: Own[]) {
  if (!(await savePref("editor.templates", list))) return false;
  setOwn(list);
  return true;
}

export async function savePreset(id: PresetId) {
  setKeymap(id, overrides());
  if (await savePref("editor.keymap", id))
    notify({ kind: "success", text: `Keymap: ${id === "vscode" ? "VS Code" : "IntelliJ IDEA"}` });
}

export async function saveOverrides(list: Binding[]) {
  const p = preset();
  setKeymap(p, list);
  await savePref("ui.keymap.overrides", list);
}

/** Reload everything, for screens that show the settings tree. */
export async function readSettings(): Promise<{ effective: Tree; locked: string[] }> {
  const s = await call<{ effective: Tree; locked: string[] }>("settings.get", {});
  setLocked(s.locked ?? []);
  return s;
}

export function saveAppearancePref(a: Appearance) {
  void savePref("ui.appearance", a);
}

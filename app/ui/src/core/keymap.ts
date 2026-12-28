/**
 * Keymaps (rule P4, northstar §24.2). Presets are data mapping key sequences to
 * stable command ids: IntelliJ IDEA (default) and VS Code, each with a macOS and
 * a Windows/Linux variant. User overrides come on top (`-id` removes a binding).
 *
 * - A key is one or two strokes separated by a space ("mod+k z"); "shift shift"
 *   is IntelliJ's double Shift. "mod" is ⌘ on macOS and Ctrl elsewhere.
 * - `when` is a small expression over context keys: `a && !b || c`.
 * - The preset and overrides live in the user's settings in the daemon
 *   (`editor.keymap`, `ui.keymap.overrides`), so they follow the user.
 */
import { createSignal } from "solid-js";

export type PresetId = "intellij" | "vscode";
export interface Binding {
  key: string;
  command: string;
  when?: string;
}

export const PRESET_NAMES: Record<PresetId, string> = {
  intellij: "IntelliJ IDEA",
  vscode: "VS Code",
};

export const isMac = /Mac|iPhone|iPad/.test(navigator.platform);

const b = (key: string, command: string, when?: string): Binding => ({ key, command, when });

/** Both presets: workspace switching and stack focus are this product's own. */
function shared(prevStack = true): Binding[] {
  const out = [b("f6", "ui.focus.nextStack")];
  if (prevStack) out.push(b("shift+f6", "ui.focus.prevStack"));
  out.push(b(isMac ? "ctrl+meta+i" : "ctrl+alt+i", "agents.open"));
  out.push(b(isMac ? "ctrl+meta+v" : "ctrl+alt+shift+v", "agents.talk"));
  out.push(b(isMac ? "ctrl+meta+s" : "ctrl+alt+shift+s", "voice.steer"));
  out.push(b(isMac ? "ctrl+meta+arrowdown" : "ctrl+alt+pagedown", "agents.next"));
  out.push(b(isMac ? "ctrl+meta+arrowup" : "ctrl+alt+pageup", "agents.previous"));
  for (let i = 1; i <= 9; i++) out.push(b(`mod+alt+${i}`, `workspace.switch.${i}`));
  return out;
}

/** Keys of the file tree: first, as they are taken for other things elsewhere. */
function inTree(id: PresetId, mac: boolean): Binding[] {
  const t = (key: string, command: string) => b(key, command, "treeFocus");
  return [
    t("mod+x", "files.cut"),
    t("mod+c", "files.copy"),
    t("mod+v", "files.paste"),
    // Laptops of one kind have no Delete key; the first is the one shown.
    ...(mac ? [t(id === "vscode" ? "mod+backspace" : "backspace", "files.delete")] : []),
    t("delete", "files.delete"),
    ...(mac && id !== "vscode" ? [t("mod+backspace", "files.delete")] : []),
    ...(id === "vscode"
      ? [t("f2", "files.rename")]
      : [
          t("shift+f6", "files.rename"),
          t(mac ? "mod+n" : "alt+insert", "files.new"),
          t(mac ? "mod+-" : "ctrl+-", "files.collapseAll"),
          t(mac ? "mod+=" : "ctrl+=", "files.expandAll"),
        ]),
  ];
}

/** Keys that only mean something while one is in the code. */
function inCode(id: PresetId, mac: boolean): Binding[] {
  const c = (key: string, command: string) => b(key, command, "codeFocus");
  const s = (key: string, command: string) => b(key, command, "suggestion");
  const both = [
    // While code of an agent is shown, its keys come before their usual meaning.
    s("tab", "suggest.all"),
    s(mac ? "alt+arrowright" : "ctrl+arrowright", "suggest.word"),
    s(mac ? "mod+arrowright" : "end", "suggest.line"),
    s("alt+]", "suggest.next"),
    s("alt+[", "suggest.previous"),
    c("alt+\\", "suggest.ask"),
    c("mod+alt+arrowup", "edit.cursorAbove"),
    c("mod+alt+arrowdown", "edit.cursorBelow"),
    c("mod+/", "edit.comment"),
    c(id === "vscode" ? "mod+i" : "ctrl+\\", "agents.here"),
    b(mac ? "mod+i" : "alt+i", "terminal.ask", "terminalFocus"),
  ];
  if (id === "vscode")
    return [
      ...both,
      c("mod+d", "edit.nextOccurrence"),
      c("mod+shift+l", "edit.allOccurrences"),
      c("mod+u", "edit.dropOccurrence"),
      c(mac ? "ctrl+shift+meta+arrowright" : "shift+alt+arrowright", "edit.grow"),
      c(mac ? "ctrl+shift+meta+arrowleft" : "shift+alt+arrowleft", "edit.shrink"),
      c("shift+alt+arrowdown", "edit.duplicate"),
      c("shift+alt+arrowup", "edit.duplicateUp"),
      c("alt+arrowup", "edit.lineUp"),
      c("alt+arrowdown", "edit.lineDown"),
      c("mod+shift+k", "edit.deleteLine"),
      ...(mac ? [c("ctrl+j", "edit.joinLines")] : []),
      c("shift+alt+a", "edit.blockComment"),
      c("mod+shift+\\", "edit.matchingBracket"),
      c("mod+alt+k", "bookmarks.toggle"),
      c("mod+alt+j", "bookmarks.previous"),
      c("mod+alt+l", "bookmarks.next"),
      c("alt+f12", "nav.quickDefinition"),
      c(mac ? "mod+delete" : "alt+delete", "code.safeDelete"),
    ];
  return [
    ...both,
    c(mac ? "ctrl+g" : "alt+j", "edit.nextOccurrence"),
    c(mac ? "ctrl+shift+g" : "alt+shift+j", "edit.dropOccurrence"),
    c(mac ? "ctrl+meta+g" : "ctrl+alt+shift+j", "edit.allOccurrences"),
    c(mac ? "alt+arrowup" : "ctrl+w", "edit.grow"),
    c(mac ? "alt+arrowdown" : "ctrl+shift+w", "edit.shrink"),
    c("mod+d", "edit.duplicate"),
    c(mac ? "mod+backspace" : "ctrl+y", "edit.deleteLine"),
    c("alt+shift+arrowup", "edit.lineUp"),
    c("alt+shift+arrowdown", "edit.lineDown"),
    c("mod+shift+arrowup", "edit.statementUp"),
    c("mod+shift+arrowdown", "edit.statementDown"),
    c("ctrl+shift+j", "edit.joinLines"),
    c(mac ? "mod+alt+/" : "ctrl+shift+/", "edit.blockComment"),
    c("mod+shift+u", "edit.toggleCase"),
    c(mac ? "mod+alt+t" : "ctrl+alt+t", "edit.surround"),
    c("mod+j", "edit.template"),
    c(mac ? "alt+space" : "ctrl+shift+i", "nav.quickDefinition"),
    ...(mac ? [c("mod+y", "nav.quickDefinition")] : []),
    c(mac ? "mod+delete" : "alt+delete", "code.safeDelete"),
    c(mac ? "ctrl+m" : "ctrl+shift+m", "edit.matchingBracket"),
    c(mac ? "f3" : "f11", "bookmarks.toggle"),
    c(mac ? "alt+f3" : "ctrl+f11", "bookmarks.named"),
    ...[..."1234567890"].map((n) => c(`ctrl+${n}`, `bookmarks.go.${n}`)),
  ];
}

export function presetBindings(id: PresetId, mac: boolean): Binding[] {
  if (id === "vscode") {
    return [
      ...inTree(id, mac),
      ...inCode(id, mac),
      b("mod+p", "ui.palette.files"),
      b("mod+shift+p", "ui.palette.commands"),
      b("f1", "ui.palette.commands"),
      b("ctrl+g", "ui.palette.line"),
      b("mod+o", "workspace.openFolder"),
      b("mod+b", "ui.stack.left.toggle"),
      b("mod+j", "ui.stack.bottom.toggle"),
      b("mod+alt+b", "ui.stack.right.toggle"),
      b("mod+\\", "ui.view.splitRight"),
      b("mod+k z", "ui.lens.toggle"),
      b("mod+k mod+t", "ui.theme.pick"),
      b("mod+k f", "workspace.close"),
      b("mod+w", "ui.view.close"),
      b("mod+shift+t", "ui.view.reopen"),
      b("mod+k shift+enter", "ui.view.pin"),
      b("mod+,", "ui.settings.open"),
      b("f12", "nav.definition"),
      b("ctrl+f5", "run.start"),
      b("f5", "run.debug", "!debugging"),
      b("f5", "debug.resume", "debugging"),
      b("shift+f5", "debug.stop"),
      b("f10", "debug.over"),
      b("f11", "debug.into"),
      b("shift+f11", "debug.out"),
      b("alt+f8", "debug.evaluate"),
      b("f9", "debug.breakpoint"),
      b("mod+shift+d", "debug.show"),
      b("mod+; c", "code.runTest"),
      b("mod+; mod+c", "code.debugTest"),
      b("mod+; f", "tests.failed"),
      b("mod+f", "edit.find"),
      b("shift+alt+f", "code.format"),
      b("shift+alt+o", "code.organizeImports"),
      b("f2", "code.rename"),
      b("ctrl+shift+r", "code.refactorThis"),
      b("mod+shift+f", "search.inFiles"),
      b("alt+z", "editor.toggleWrap"),
      b("shift+alt+u", "build.load"),
      b("shift+alt+h", "nav.callHierarchy"),
      b("f8", "editor.nextProblem"),
      b("mod+k mod+i", "editor.hover"),
      b("ctrl+shift+g", "git.changes"),
      b("shift+f8", "editor.prevProblem"),
      b("ctrl+`", "terminal.toggle"),
      b("ctrl+shift+`", "terminal.new"),
      b("mod+shift+h", "search.replaceInFiles"),
      b("mod+.", "code.actions"),
      b("mod+shift+space", "code.parameterInfo"),
      b(mac ? "mod+alt+f" : "ctrl+h", "edit.replace"),
      b(mac ? "ctrl+-" : "alt+arrowleft", "nav.back"),
      b(mac ? "ctrl+shift+-" : "alt+arrowright", "nav.forward"),
      b("mod+f12", "nav.implementation"),
      b("shift+f12", "nav.usages"),
      b("mod+shift+o", "ui.palette.symbols"),
      b("mod+t", "ui.palette.workspaceSymbols"),
      b("mod+shift+m", "ui.open.problems"),
      b("mod+k mod+s", "ui.keymap.open"),
      ...shared(),
    ];
  }
  return [
    ...inTree(id, mac),
    ...inCode(id, mac),
    b("shift shift", "ui.palette.open"),
    b(mac ? "mod+shift+o" : "ctrl+shift+n", "ui.palette.files"),
    b("mod+shift+a", "ui.palette.commands"),
    b(mac ? "mod+l" : "ctrl+g", "ui.palette.line"),
    b(mac ? "mod+1" : "alt+1", "ui.stack.left.toggle"),
    b(mac ? "mod+w" : "ctrl+f4", "ui.view.close"),
    b("mod+alt+shift+t", "ui.view.reopen"),
    b("mod+e", "nav.recentFiles"),
    b("mod+shift+e", "nav.recentPlaces"),
    b(mac ? "mod+f3" : "shift+f11", "ui.open.bookmarks"),
    b(mac ? "mod+2" : "alt+2", "ui.open.bookmarks"),
    b("alt+f12", "terminal.toggle"),
    b("mod+shift+f12", "ui.full.toggle"),
    b("mod+shift+'", "ui.full.toggle"),
    b("ctrl+`", "ui.theme.pick"),
    b(mac ? "mod+," : "ctrl+alt+s", "ui.settings.open"),
    b("mod+b", "nav.definition"),
    b("mod+f", "edit.find"),
    b("mod+r", "edit.replace"),
    b(mac ? "mod+alt+l" : "ctrl+alt+l", "code.format"),
    b("ctrl+alt+o", "code.organizeImports"),
    b("mod+shift+t", "nav.test"),
    b("shift+f6", "code.rename"),
    b("ctrl+t", "code.refactorThis"),
    b("mod+f6", "code.changeSignature"),
    b("mod+shift+f", "search.inFiles"),
    b("mod+shift+r", "search.replaceInFiles"),
    b("f2", "editor.nextProblem"),
    b("f1", "editor.hover"),
    b("mod+u", "nav.super"),
    b("mod+k", "git.changes"),
    b(mac ? "ctrl+j" : "ctrl+q", "editor.hover"),
    b("ctrl+alt+h", "nav.callHierarchy"),
    b(mac ? "mod+o" : "ctrl+n", "ui.palette.workspaceSymbols"),
    b(mac ? "mod+alt+o" : "ctrl+alt+shift+n", "ui.palette.workspaceSymbols"),
    b(mac ? "mod+shift+i" : "ctrl+shift+o", "build.load"),
    b("ctrl+h", "nav.typeHierarchy"),
    b("shift+f2", "editor.prevProblem"),
    b(mac ? "mod+n" : "alt+insert", "code.generate"),
    b(mac ? "ctrl+shift+r" : "ctrl+shift+f10", "code.runTest"),
    b(mac ? "ctrl+shift+d" : "ctrl+shift+f9", "code.debugTest"),
    b(mac ? "ctrl+r" : "shift+f10", "run.start"),
    b(mac ? "ctrl+d" : "shift+f9", "run.debug"),
    b(mac ? "mod+f2" : "ctrl+f2", "run.stop"),
    b(mac ? "ctrl+alt+r" : "alt+shift+f10", "run.choose"),
    b(mac ? "mod+4" : "alt+4", "run.show"),
    b(mac ? "mod+5" : "alt+5", "debug.show"),
    b(mac ? "mod+alt+r" : "f9", "debug.resume"),
    b("f8", "debug.over"),
    b("f7", "debug.into"),
    b("shift+f7", "debug.intoOne"),
    b("shift+f8", "debug.out"),
    b("alt+f9", "debug.toCursor"),
    b("alt+f8", "debug.evaluate"),
    b("mod+f8", "debug.breakpoint"),
    b("mod+shift+f8", "debug.breakpoints"),
    b("mod+alt+shift+c", "code.copyReference"),
    b("alt+enter", "code.actions"),
    b("mod+p", "code.parameterInfo"),
    b(mac ? "mod+[" : "ctrl+alt+arrowleft", "nav.back"),
    b(mac ? "mod+]" : "ctrl+alt+arrowright", "nav.forward"),
    b("mod+alt+b", "nav.implementation"),
    b("mod+shift+b", "nav.typeDefinition"),
    b("alt+f7", "nav.usages"),
    b(mac ? "mod+f12" : "ctrl+f12", "ui.palette.symbols"),
    b(mac ? "mod+7" : "alt+7", "ui.open.structure"),
    b(mac ? "mod+6" : "alt+6", "ui.open.problems"),
    // Shift+F6 is Rename in IntelliJ, so it does not also move focus here.
    ...shared(false),
  ];
}

// ---- strokes ------------------------------------------------------------

const MOD_ORDER = ["ctrl", "alt", "shift", "meta"] as const;
const CODE_KEYS: Record<string, string> = {
  Backquote: "`",
  Backslash: "\\",
  Slash: "/",
  Comma: ",",
  Period: ".",
  Semicolon: ";",
  Quote: "'",
  BracketLeft: "[",
  BracketRight: "]",
  Minus: "-",
  Equal: "=",
  Space: "space",
};

/** "mod+Shift+P" -> "shift+meta+p" on macOS: lower case, platform modifier, fixed order. */
export function normalizeStroke(stroke: string): string {
  const parts = stroke.toLowerCase().split("+");
  const key = parts.pop() ?? "";
  const mods = new Set(parts.map((p) => (p === "mod" ? (isMac ? "meta" : "ctrl") : p)));
  return [...MOD_ORDER.filter((m) => mods.has(m)), key].join("+");
}

export const normalizeKey = (key: string) => key.split(" ").map(normalizeStroke).join(" ");

/** The stroke a key event makes, in normal form. */
export function strokeOf(e: KeyboardEvent): string {
  let key: string;
  if (e.code.startsWith("Key")) key = e.code.slice(3).toLowerCase();
  else if (e.code.startsWith("Digit")) key = e.code.slice(5);
  else key = CODE_KEYS[e.code] ?? e.key.toLowerCase();
  const mods = [e.ctrlKey && "ctrl", e.altKey && "alt", e.shiftKey && "shift", e.metaKey && "meta"];
  return [...mods.filter(Boolean), key].join("+");
}

const MAC_MOD: Record<string, string> = { ctrl: "⌃", alt: "⌥", shift: "⇧", meta: "⌘" };
const PC_MOD: Record<string, string> = { ctrl: "Ctrl", alt: "Alt", shift: "Shift", meta: "Win" };
const NAMED: Record<string, string> = {
  escape: "Esc",
  arrowup: "↑",
  arrowdown: "↓",
  arrowleft: "←",
  arrowright: "→",
  enter: isMac ? "↩" : "Enter",
  space: "Space",
  tab: "Tab",
  backspace: isMac ? "⌫" : "Backspace",
  delete: isMac ? "⌦" : "Delete",
};

/** Key caps for display: one array per stroke. */
export function keyCaps(key: string): string[][] {
  if (key === "shift shift") return [["⇧"], ["⇧"]].map((s) => (isMac ? s : ["Shift"]));
  return normalizeKey(key)
    .split(" ")
    .map((stroke) =>
      stroke.split("+").map((p) => {
        const mod = (isMac ? MAC_MOD : PC_MOD)[p];
        return mod ?? NAMED[p] ?? p.toUpperCase();
      }),
    );
}

// ---- when ---------------------------------------------------------------

const contexts = new Map<string, () => boolean>();

/** Make a context key available to `when` expressions. */
export function defineContext(name: string, read: () => boolean) {
  contexts.set(name, read);
}

export function evalWhen(when: string | undefined): boolean {
  if (!when) return true;
  return when.split("||").some((any) =>
    any.split("&&").every((term) => {
      const t = term.trim();
      const neg = t.startsWith("!");
      const v = contexts.get(neg ? t.slice(1).trim() : t)?.() ?? false;
      return neg ? !v : v;
    }),
  );
}

// ---- state --------------------------------------------------------------

const [preset, setPresetSignal] = createSignal<PresetId>("intellij");
const [overrides, setOverridesSignal] = createSignal<Binding[]>([]);

export { overrides, preset };

export function setKeymap(p: PresetId, o: Binding[]) {
  setPresetSignal(p);
  setOverridesSignal(o);
}

let made: { of: PresetId; and: Binding[]; list: Binding[] } | null = null;

/** Preset plus overrides, normalized. `-command` in an override removes that command's bindings. */
export function bindings(): Binding[] {
  // Asked on every key: made anew only when a preset or an own key changed.
  if (made?.of === preset() && made.and === overrides()) return made.list;
  const removed = new Set(
    overrides()
      .filter((o) => o.command.startsWith("-"))
      .map((o) => o.command.slice(1)),
  );
  const base = presetBindings(preset(), isMac).filter((x) => !removed.has(x.command));
  const added = overrides().filter((o) => !o.command.startsWith("-"));
  const list = [...added, ...base].map((x) => ({
    ...x,
    key: x.key === "shift shift" ? x.key : normalizeKey(x.key),
  }));
  made = { of: preset(), and: overrides(), list };
  return list;
}

/** The first binding of a command, for display next to it. */
export function keyFor(command: string): string | undefined {
  return bindings().find((x) => x.command === command)?.key;
}

// ---- dispatch -----------------------------------------------------------

const CHORD_MS = 1500;
const DOUBLE_SHIFT_MS = 350;
export const [pendingChord, setPendingChord] = createSignal<string | null>(null);
/** True while the keymap editor records keys: shortcuts must not fire. */
export const [recording, setRecording] = createSignal(false);
let chordTimer: ReturnType<typeof setTimeout> | undefined;
let lastShiftUp = 0;
let shiftClean = false;

function clearChord() {
  clearTimeout(chordTimer);
  setPendingChord(null);
}

/**
 * Handle a key event against the keymap. Returns the command id to run, or
 * undefined. Events already handled (the editor's own keys) are left alone.
 */
export function resolveKeyDown(e: KeyboardEvent): string | undefined {
  if (e.key === "Shift") {
    shiftClean = true;
    return undefined;
  }
  shiftClean = false;
  if (recording()) return undefined;
  if (e.defaultPrevented || ["Control", "Alt", "Meta"].includes(e.key)) return undefined;
  const stroke = strokeOf(e);
  const all = bindings().filter((x) => evalWhen(x.when));
  const pending = pendingChord();
  if (pending) {
    clearChord();
    e.preventDefault();
    return all.find((x) => x.key === `${pending} ${stroke}`)?.command;
  }
  const hit = all.find((x) => x.key === stroke);
  if (hit) {
    e.preventDefault();
    return hit.command;
  }
  if (all.some((x) => x.key.startsWith(`${stroke} `))) {
    e.preventDefault();
    setPendingChord(stroke);
    chordTimer = setTimeout(clearChord, CHORD_MS);
  }
  return undefined;
}

/** IntelliJ's double Shift: two clean Shift presses in quick succession. */
export function resolveKeyUp(e: KeyboardEvent): string | undefined {
  if (e.key !== "Shift" || !shiftClean || recording()) return undefined;
  shiftClean = false;
  const now = performance.now();
  const double = now - lastShiftUp < DOUBLE_SHIFT_MS;
  lastShiftUp = double ? 0 : now;
  if (!double) return undefined;
  return bindings().find((x) => x.key === "shift shift" && evalWhen(x.when))?.command;
}

/** Key sequences bound to more than one command whose `when` could both hold. */
export function conflicts(list: Binding[] = bindings()): [string, string[]][] {
  const by = new Map<string, Binding[]>();
  for (const x of list)
    by.set(`${x.key}|${x.when ?? ""}`, [...(by.get(`${x.key}|${x.when ?? ""}`) ?? []), x]);
  return [...by.entries()]
    .filter(([, v]) => new Set(v.map((x) => x.command)).size > 1)
    .map(([k, v]) => [k.split("|")[0] ?? k, [...new Set(v.map((x) => x.command))]]);
}

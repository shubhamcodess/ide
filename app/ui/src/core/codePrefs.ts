/**
 * How the code is shown, typed, saved and laid out: settings kept by the
 * daemon, so an organisation can set and lock each of them.
 */
import { createSignal } from "solid-js";
import { savePref } from "./prefs";

export interface CodePrefs {
  "editor.font.family": string;
  "editor.font.size": number;
  "editor.font.line_height": number;
  "editor.font.ligatures": boolean;
  "editor.whitespace": boolean;
  /** A line down the code at this column; 0 for none. */
  "editor.margin": number;
  "editor.suggest_typing": boolean;
  "editor.close_brackets": boolean;
  "editor.save.imports": boolean;
  "editor.save.format": boolean;
  "editor.save.trim": boolean;
  "editor.save.newline": boolean;
  /** `tab`, or how many spaces, where the repository says nothing. */
  "code.indent": string;
}
export const USUAL: CodePrefs = {
  "editor.font.family": "",
  "editor.font.size": 12,
  "editor.font.line_height": 1.6,
  "editor.font.ligatures": true,
  "editor.whitespace": false,
  "editor.margin": 0,
  "editor.suggest_typing": true,
  "editor.close_brackets": true,
  "editor.save.imports": false,
  "editor.save.format": false,
  "editor.save.trim": false,
  "editor.save.newline": false,
  "code.indent": "4",
};
type Key = keyof CodePrefs;
const [prefs, setPrefs] = createSignal<CodePrefs>(USUAL);
export const codePref = <K extends Key>(key: K): CodePrefs[K] => prefs()[key];

const within = (n: number, low: number, high: number) => Math.min(high, Math.max(low, n));
/** A value of the right kind, in its bounds; else the usual one. */
export function checked<K extends Key>(key: K, v: unknown): CodePrefs[K] {
  const usual = USUAL[key];
  if (typeof v !== typeof usual) return usual;
  if (typeof v !== "number") return v as CodePrefs[K];
  if (!Number.isFinite(v)) return usual;
  const n =
    key === "editor.font.size"
      ? within(v, 8, 32)
      : key === "editor.font.line_height"
        ? within(v, 1, 3)
        : within(Math.round(v), 0, 400);
  return n as CodePrefs[K];
}

/** The font counts for all code: editors, terminals, logs and differences. */
function dress(p: CodePrefs) {
  const css = document.documentElement.style;
  const set = (name: string, value: string) =>
    value ? css.setProperty(name, value) : css.removeProperty(name);
  const family = p["editor.font.family"].replace(/["\\;{}]/g, "").trim();
  set("--font-mono", family && `"${family}", ui-monospace, Menlo, Consolas, monospace`);
  const size = p["editor.font.size"];
  set("--fs-code", size === USUAL["editor.font.size"] ? "" : `${size}px`);
  const height = p["editor.font.line_height"];
  set("--lh-code", height === USUAL["editor.font.line_height"] ? "" : String(height));
  set("--code-ligatures", p["editor.font.ligatures"] ? "" : "none");
}
export function loadCodePrefs(read: (key: string) => unknown) {
  const next = Object.fromEntries(
    (Object.keys(USUAL) as Key[]).map((k) => [k, checked(k, read(k))]),
  ) as unknown as CodePrefs;
  setPrefs(next);
  dress(next);
}
export async function setCodePref<K extends Key>(key: K, value: CodePrefs[K]): Promise<boolean> {
  const was = prefs();
  const next = { ...was, [key]: checked(key, value) };
  setPrefs(next);
  dress(next);
  if (await savePref(key, next[key])) return true;
  setPrefs(was);
  dress(was);
  return false;
}

/** Fonts for code that are on this computer, of those people use. */
const FONTS = [
  "JetBrains Mono",
  "SF Mono",
  "Menlo",
  "Fira Code",
  "Cascadia Code",
  "Source Code Pro",
  "IBM Plex Mono",
  "Hack",
  "Inconsolata",
  "Consolas",
  "Ubuntu Mono",
  "Monaco",
  "Courier New",
];
export function fontsHere(): string[] {
  const at = document.createElement("canvas").getContext("2d");
  if (!at) return [];
  const wide = (font: string) => {
    at.font = `40px ${font}`;
    return at.measureText("mmmwwwiii0Ol1").width;
  };
  // One that is not there falls back to the font behind it, whichever that is.
  return FONTS.filter((f) =>
    ["serif", "sans-serif"].every((other) => wide(`"${f}", ${other}`) !== wide(other)),
  );
}

/** What saving does to the end of lines and of the file: the changes, from the last to the first. */
export function trimmed(
  text: string,
  what: { trim: boolean; newline: boolean },
  /** The line that is typed in keeps its blanks. */
  keep = -1,
): { from: number; to: number; insert: string }[] {
  const out: { from: number; to: number; insert: string }[] = [];
  if (what.newline && text && !text.endsWith("\n"))
    out.push({ from: text.length, to: text.length, insert: "\n" });
  if (what.trim) {
    for (const m of text.matchAll(/[ \t]+$/gm)) {
      const from = m.index ?? 0;
      const to = from + m[0].length;
      if (keep < from || keep > to) out.push({ from, to, insert: "" });
    }
  }
  return out.sort((a, b) => b.from - a.from);
}

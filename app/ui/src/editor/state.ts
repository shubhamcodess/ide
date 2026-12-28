/** What the status line shows about the focused editor. */

import { createSignal } from "solid-js";
import { createStore } from "solid-js/store";
import { remembered } from "../kit/Grip";
import type { Encoding, Issue, OutlineItem } from "./doc";
import type { Cursor, EditorSurface } from "./surface";

export const [cursor, setCursor] = createSignal<Cursor | null>(null);
/** The encoding of each open file, by its whole path. */
export const [encodings, setEncodings] = createStore<Record<string, Encoding>>({});

/** Bumped after anything changes what git sees (stage, commit, discard): lists re-read. */
export const [gitTick, setGitTick] = createSignal(0);
/** Bumped a moment after files changed, by whatever hand: what Git says of them is read again. */
export const [workTick, setWorkTick] = createSignal(0);
/** When a file was saved here last. */
export const [savedAt, setSavedAt] = createSignal(0);

/** Something slow the person asked for (a search, a lookup), with how to give it up. */
export const [work, setWork] = createSignal<{ text: string; cancel: () => void } | null>(null);

/**
 * Shows `text` while `task` runs, once it has taken longer than a blink.
 * Gives null when the person cancelled (Escape) or started something else.
 */
export async function withWork<T>(text: string, task: Promise<T>): Promise<T | null> {
  let off = false;
  let giveUp: (v: null) => void = () => {};
  const cancelled = new Promise<null>((r) => {
    giveUp = r;
  });
  work()?.cancel();
  const mine = {
    text,
    cancel: () => {
      off = true;
      giveUp(null);
    },
  };
  const timer = setTimeout(() => {
    if (!off) setWork(mine);
  }, 250);
  try {
    return await Promise.race([task, cancelled]);
  } finally {
    clearTimeout(timer);
    if (work() === mine) setWork(null);
  }
}

/** Code of an agent is shown ahead of the cursor, for its keys. */
export const [suggested, setSuggested] = createSignal(false);
/** The switch in the bottom bar: whether code comes by itself in the file in front. */
export interface SuggestHere {
  on: boolean;
  /** False where the organisation has decided. */
  may: boolean;
  /** Who suggests. */
  by: string;
  busy: boolean;
  toggle(): void;
}
export const [suggestHere, setSuggestHere] = createSignal<SuggestHere | null>(null);

/** The problem of the cursor's line, for the bottom bar. */
export interface IssueHere {
  text: string;
  /** The whole message. */
  full: string;
  severity: string;
  open(): void;
}
export const [issueHere, setIssueHere] = createSignal<IssueHere | null>(null);
/** Where the message of the cursor's line is said. */
export type IssueWords = "bar" | "code" | "off";
const WORDS_KEY = "ui.editor.issue_words";
export const issueWordsFrom = (v: unknown): IssueWords => (v === "bar" || v === "off" ? v : "code");
export const [issueWords, setIssueWordsSignal] = createSignal(
  issueWordsFrom(localStorage.getItem(WORDS_KEY)),
);
export function setIssueWords(v: IssueWords) {
  localStorage.setItem(WORDS_KEY, v);
  setIssueWordsSignal(v);
}

/** The editor that last had focus, for commands that act on it. */
export const [activeSurface, setActiveSurface] = createSignal<EditorSurface | null>(null);

/** The file in the editor that was opened or focused last; the tree follows it. */
export const [activeFile, setActiveFile] = createSignal<{ root: string; path: string } | null>(
  null,
);
let quiet = { file: "", at: 0 };
/** The next opening of a file leaves the keys where they are (a click in the tree). */
export const openQuietly = (file: string) => {
  quiet = { file, at: performance.now() };
};
/** Whether this file was opened so; asked once. */
export function tookQuietly(file: string): boolean {
  const yes = quiet.file === file && performance.now() - quiet.at < 5000;
  if (yes) quiet = { file: "", at: 0 };
  return yes;
}
/** Bumped by "Select opened file" to reveal even when the file did not change. */
export const [revealTick, setRevealTick] = createSignal(0);

/** A file or folder the file tree shows and picks once, such as a project clicked on Home. */
export const [showAt, setShowAt] = createSignal<{ root: string; path: string } | null>(null);

/** Structure of the active editor's file (for the Structure view and `@` in the palette). */
export const [activeOutline, setActiveOutline] = createSignal<OutlineItem[]>([]);

/** Syntax issues of every open file, keyed `root|path` (for the Problems view). */
export const [problems, setProblems] = createStore<
  Record<string, { root: string; path: string; issues: Issue[] }>
>({});

/** A line to show once the editor for that file is open (Problems, symbols). */
export const [pendingGoto, setPendingGoto] = createSignal<{
  root: string;
  path: string;
  line: number;
  col: number;
  to?: number;
} | null>(null);

/** Open editors by absolute file path (refactorings change these in place). */
export const openEditors = new Map<string, EditorSurface>();

/**
 * Unsaved text of files whose editor is not mounted (a hidden tab), by
 * absolute path, with the saved text it was based on. The editor puts it back
 * when the file is shown again.
 */
export const unsavedText = new Map<string, { text: string; saved: string }>();

/** Bumped when files may have changed on disk (window focus, a refactoring); the tree re-reads. */
export const [filesTick, setFilesTick] = createSignal(0);
export const filesChanged = () => setFilesTick((n) => n + 1);

const WRAP_KEY = "ui.editor.wrap";
/** Soft-wrap long lines in every editor (remembered). */
export const [wrapLines, setWrapLinesSignal] = createSignal(localStorage.getItem(WRAP_KEY) === "1");
export function setWrapLines(on: boolean) {
  localStorage.setItem(WRAP_KEY, on ? "1" : "0");
  setWrapLinesSignal(on);
}

const STICKY_KEY = "ui.editor.sticky";
/** Pin enclosing class and method lines at the top while scrolling (remembered; on by default). */
export const [stickyLinesOn, setStickySignal] = createSignal(
  localStorage.getItem(STICKY_KEY) !== "0",
);
export function setStickyLines(on: boolean) {
  localStorage.setItem(STICKY_KEY, on ? "1" : "0");
  setStickySignal(on);
}

/** The author at the end of the current line, and in the status bar. */
export const [whoAtLine, setWhoAtLine] = remembered("editor.who", true);
/** Authors above classes and methods (on by default, as in IntelliJ). */
export const [whoAbove, setWhoAbove] = remembered("editor.authors", true);
/** How often classes, methods and fields are used, beside them (on by default, as in IntelliJ). */
export const [usageCounts, setUsageCounts] = remembered("editor.usages", true);
/** Names of parameters and types that are left out, between the code. */
export const [inlaysOn, setInlaysOn] = remembered("editor.inlays", true);
/** Lines down the blocks of the code, and down the open folders of the tree. */
export const [guideLines, setGuideLines] = remembered("editor.guides", true);
/** Comments of the code as text, without their stars and slashes. */
export const [readComments, setReadComments] = remembered("editor.comments", true);
/** Markdown files as a page to read and write; off, their source. */
export const [readPages, setReadPages] = remembered("editor.pages", true);
/** Terminal output that has no colours of its own gets some. */
export const [termTints, setTermTints] = remembered("terminal.colours", true);
export const [treeLines, setTreeLines] = remembered("files.guides", true);
/**
 * Saves by itself: a second after typing stops, and when the window or the tab
 * is left. Follows the person as the setting `editor.autosave` (core/prefs.ts);
 * the copy here is for the first paint. Off until switched on.
 */
export const [autoSave, setAutoSave] = remembered("editor.autosave", false);
/** Packages that hold only the next one share a row in the tree (on by default, as in IntelliJ). */
export const [compactPackages, setCompactPackages] = remembered("files.compact", true);
/** Who last changed the cursor's line, by absolute path. */
export const [lineWho, setLineWho] = createStore<
  Record<string, { text: string; title: string; show?: () => void } | undefined>
>({});

/** Open files with unsaved text, by absolute path (the tab shows a dot). */
export const [dirtyFiles, setDirtyFiles] = createStore<Record<string, boolean>>({});
/** Open files that no longer exist on disk, by absolute path (the tab is struck through). */
export const [goneFiles, setGoneFiles] = createStore<Record<string, boolean>>({});

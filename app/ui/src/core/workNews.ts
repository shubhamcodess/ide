/**
 * Tells what shows Git's view of the files that they changed: saved here, or
 * written by a terminal, an agent or another program (the daemon says those).
 * Nothing is read while the window is hidden; one look is made when it is back.
 */
import { createEffect, on } from "solid-js";
import { savedAt, setGitTick, setWorkTick } from "../editor/state";
import { subscribe } from "./rpc";

/** Typing with autosave and busy tools: one look a moment later is enough. */
const SOON_MS = 300;
const APART_MS = 1000;

let waiting = false;
let last = 0;
let git = false;
let missed = false;

function look() {
  waiting = false;
  if (document.visibilityState !== "visible") {
    missed = true;
    return;
  }
  last = Date.now();
  missed = false;
  // Commits and branches moved: histories and lists read again too.
  if (git) setGitTick((n) => n + 1);
  else setWorkTick((n) => n + 1);
  git = false;
}

/** Something changed; `state` when it was Git's own state. */
export function worked(state = false) {
  git ||= state;
  if (waiting) return;
  waiting = true;
  setTimeout(look, Math.max(SOON_MS, last + APART_MS - Date.now()));
}

let watching = false;
/** Follows the daemon; call it in a root, on every connection. */
export function watchWork() {
  if (watching) return;
  watching = true;
  createEffect(on(savedAt, () => worked(), { defer: true }));
  document.addEventListener("visibilitychange", () => {
    if (missed && document.visibilityState === "visible") worked();
  });
  void subscribe(["index."], (e) => {
    if (e.topic !== "index.changed") return;
    const p = e.payload as { data?: { git?: boolean }; git?: boolean } | undefined;
    worked(!!(p?.data?.git ?? p?.git));
  }).catch(() => {});
}

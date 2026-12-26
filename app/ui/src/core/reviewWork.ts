/**
 * What is done with a review as a whole: asking the server for news, bringing
 * the author's commits in, going back to where one came from and removing the
 * copy. The bar over the window and the panel beside the tree share it.
 */
import { createSignal } from "solid-js";
import { dirtyFiles, setFilesTick, setGitTick } from "../editor/state";
import { remote, text } from "./access";
import { closeWorkspace, openFolder, state, switchWorkspace, ws } from "./layout";
import { notify } from "./notify";
import type { PullAnswer } from "./pulls";
import { loadReview, reviewOf } from "./review";
import { call } from "./rpc";
import { alive, configs, refreshRuns, runningOf } from "./running";
import { untrust } from "./trust";

/** The sheet that hangs from the bar. */
export const [sheet, setSheet] = createSignal<"finish" | "setup" | null>(null);
export const [busy, setBusy] = createSignal(false);

/** What the server says of it, by folder: `open`, `merged` or `closed`. */
const [states, setStates] = createSignal<Record<string, string>>({});
export const pullState = (root: string) => states()[root] ?? "open";
/** Reviews that were sent from here since the start. */
const [sent, setSent] = createSignal<ReadonlySet<string>>(new Set());
export const wasSent = (root: string) => sent().has(root);
export const noteSent = (root: string) => setSent(new Set([...sent(), root]));

const said = (e: unknown) => notify({ kind: "error", text: text(e) });

export async function changedOnDisk(root: string) {
  await loadReview(root);
  setGitTick((n) => n + 1);
  setFilesTick((n) => n + 1);
}

/** Asks the server whether the author went on; `asked` fetches in any case. */
export async function lookForNews(root: string, asked: boolean) {
  const now = reviewOf(root);
  if (!now) return;
  setBusy(true);
  try {
    const a = await call<PullAnswer>("pulls.get", { root, number: now.number }, 60_000).catch(
      () => undefined,
    );
    const p = a?.pull;
    if (p) setStates({ ...states(), [root]: p.state });
    if (asked || (p && p.sha !== now.head && p.sha !== now.newer))
      await remote(
        "git.fetch.pull",
        {
          root,
          number: now.number,
          remote: now.remote,
          base: p?.base ?? (now.base || undefined),
          base_sha: p?.base_sha,
        },
        () => void lookForNews(root, true),
      );
  } catch (e) {
    if (asked) said(e);
  }
  await loadReview(root);
  setBusy(false);
}

/** Brings the author's newer commits into the copy. */
export async function takeNews(root: string) {
  setBusy(true);
  try {
    // New build files are somebody else's code again: asked about once more.
    if (!reviewOf(root)?.newer_risky || (await untrust(root))) {
      await call("git.review.update", { root }, 120_000);
      await changedOnDisk(root);
    }
  } catch (e) {
    said(e);
  }
  setBusy(false);
}

const holds = (folder: string | undefined, path: string) =>
  !!folder && (path === folder || path.startsWith(`${folder}/`));

/** Where one came from: the workspace it was opened from, else one with its repository. */
export function cameFrom() {
  const here = ws();
  const from = state.workspaces.find((w) => w.id === here?.from && w.id !== here?.id);
  if (from) return from;
  const home = reviewOf(here?.root)?.home;
  if (!home) return undefined;
  return state.workspaces
    .filter((w) => w.id !== here?.id && holds(w.root, home))
    .sort((a, b) => (b.root?.length ?? 0) - (a.root?.length ?? 0))[0];
}
export const backName = () =>
  cameFrom()?.name ?? reviewOf(ws()?.root)?.home.split(/[\\/]/).pop() ?? "the project";

/** Back to where one came from; the copy stays as it is, and can be opened again. */
export function goBack() {
  const to = cameFrom();
  const home = reviewOf(ws()?.root)?.home;
  setSheet(null);
  if (to) switchWorkspace(to.id);
  else if (home) openFolder(home);
}

/** Removes the copy with the run settings made for it, and goes back. */
export async function removeCopy(root: string) {
  const under = (path: string) => holds(root, path);
  if (Object.entries(dirtyFiles).some(([f, d]) => d && under(f)))
    return notify({ kind: "info", text: "Save or close the changed files first." });
  const own = configs().filter((c) => under(c.root));
  const live = own.find((c) => alive(runningOf(c)));
  if (live) return notify({ kind: "info", text: `Stop ${live.name} first, it runs from here.` });
  setBusy(true);
  try {
    await call("git.review.remove", { root }, 120_000);
    for (const c of own) await call("run.profile.remove", { run: c.run }).catch(() => {});
    if (own.length) await refreshRuns().catch(() => {});
    // Opened again, it is untrusted again.
    await untrust(root);
    const gone = state.workspaces.find((w) => w.root === root);
    if (gone && ws()?.id === gone.id) goBack();
    if (gone) closeWorkspace(gone.id);
  } catch (e) {
    said(e);
  }
  setBusy(false);
}

/**
 * Pull requests of the workspace: what the daemon says about them, in which
 * part of the list each one stands, and how one is opened by number or link.
 */

import { createSignal, untrack } from "solid-js";
import { type Key, openFix, openKeys, type Tried, text } from "./access";
import type { RepoState } from "./estate";
import { openView, ws } from "./layout";
import { notify } from "./notify";
import { openWeb } from "./os";
import { openPicker } from "./palette";
import { call } from "./rpc";
import { has } from "./wild";

/** One was opened, merged or changed from here: what shows them reads again. */
export const [pullsTick, setPullsTick] = createSignal(0);
export const bumpPulls = () => void setPullsTick((n) => n + 1);

export type CheckState = "pass" | "fail" | "running" | "skipped";
export interface Pull {
  number: number;
  title: string;
  url: string;
  draft: boolean;
  state: "open" | "closed" | "merged";
  author: string;
  created: string;
  updated: string;
  head: string;
  base: string;
  sha: string;
  base_sha: string;
  fork: boolean;
  files: number;
  added: number;
  removed: number;
  clash: boolean;
  decision: "approved" | "changes_requested" | "review_required" | null;
  checks: CheckState | null;
  comments: number;
  asked: boolean;
  own: boolean;
  given: boolean;
  reviewers: string[];
  teams: number;
  assignees: string[];
}
export interface Run {
  name: string;
  state: CheckState;
  url: string | null;
  text?: string | null;
  group?: string | null;
  started?: string | null;
  ended?: string | null;
  /** Of GitHub Actions: these can be run again from here. */
  run?: number | null;
  job?: number | null;
}
export interface PullPage extends Pull {
  body: string;
  merged: string | null;
  closed: string | null;
  labels: string[];
  reviews: { who: string; state: string; at: string | null }[];
  threads: number;
  /** What was said about it as a whole, oldest first. */
  talk?: { who: string; body: string; at: string; url: string; how: string | null }[];
  runs: Run[];
  runs_total: number | null;
}
export interface Trouble {
  kind: "sign_in" | "renew" | "sso" | "offline" | "wait" | "refused" | "gone" | "unseen";
  message: string;
  key?: Pick<Key, "id" | "name"> | null;
  url?: string | null;
  /** `unseen`: whose repositories no key opens, and what each key was told. */
  owner?: string;
  tried?: Tried[];
}
export interface RepoPulls {
  server: string;
  repo: string;
  root: string;
  remote: string;
  at: number | null;
  total: number | null;
  pulls: Pull[];
  problem: Trouble | null;
}
export interface PullAnswer {
  server: string;
  repo: string;
  root: string;
  remote: string;
  me?: string;
  /** When it was read, if that was not just now. */
  at?: number | null;
  pull?: PullPage;
  problem?: Trouble | null;
}
export interface Row extends Pull {
  repo: string;
  server: string;
  root: string;
}

/** A pull request goes to the first part it fits; everything is in the last. */
export interface Part {
  id: "asked" | "own" | "given" | "all";
  title: string;
  rows: Row[];
  /** On the server; more than there are rows when a repository is very busy. */
  total: number;
}
export function parts(repos: RepoPulls[], filter: string): Part[] {
  const words = filter.toLowerCase().split(/\s+/).filter(Boolean);
  const rows = repos
    .flatMap((r) =>
      r.pulls.map((p): Row => ({ ...p, repo: r.repo, server: r.server, root: r.root })),
    )
    .filter((p) => {
      const hay = `${p.title} #${p.number} ${p.repo} ${p.author} ${p.head}`.toLowerCase();
      return words.every((w) => has(hay, w));
    })
    .sort((a, b) => b.updated.localeCompare(a.updated));
  const part = (id: Part["id"], title: string, want: (p: Row) => boolean): Part => {
    const mine = rows.filter(want);
    return { id, title, rows: mine, total: mine.length };
  };
  const all = part("all", "All open", () => true);
  if (!words.length)
    all.total = repos.reduce((n, r) => n + Math.max(r.total ?? 0, r.pulls.length), 0);
  return [
    part("asked", "Needs my review", (p) => p.asked),
    part("own", "Mine", (p) => p.own),
    part("given", "Assigned to me", (p) => p.given && !p.own),
    all,
  ];
}

/** What it waits for, in a word or two: the most pressing thing only. */
export function waits(p: Pull): { text: string; tone: "ok" | "bad" | "warn" | "" } {
  if (p.state === "merged") return { text: "merged", tone: "ok" };
  if (p.state === "closed") return { text: "closed", tone: "" };
  if (p.clash) return { text: "conflicts", tone: "bad" };
  if (p.checks === "fail") return { text: "checks failed", tone: "bad" };
  if (p.decision === "changes_requested") return { text: "changes asked", tone: "warn" };
  if (p.draft) return { text: "draft", tone: "" };
  if (p.checks === "running") return { text: "checks running", tone: "" };
  if (p.decision === "approved") return { text: "approved", tone: "ok" };
  return { text: "waits for review", tone: "" };
}

/** `#12`, `12`, `owner/name#12` or a link to one. */
export function pullRef(s: string): { number: number; repo?: string; server?: string } | null {
  const t = s.trim();
  const link = t.match(/^https?:\/\/([^/\s]+)\/([^/\s]+\/[^/\s]+)\/pull\/(\d{1,9})(?:[/?#]\S*)?$/);
  if (link) return { server: link[1]?.toLowerCase(), repo: link[2], number: Number(link[3]) };
  const m = t.match(/^(?:([\w.-]+\/[\w.-]+)?#|(?=\d))(\d{1,9})$/);
  return m ? { number: Number(m[2]), ...(m[1] ? { repo: m[1] } : {}) } : null;
}

const SEEN = "ui.pulls.seen";
const read = (): Record<string, string> => {
  try {
    return JSON.parse(localStorage.getItem(SEEN) ?? "{}");
  } catch {
    return {};
  }
};
const [seen, setSeen] = createSignal(read());
const seenId = (p: { repo: string; number: number }) => `${p.repo.toLowerCase()}#${p.number}`;
/** Something happened since the person last opened it. */
export const unread = (p: Row) => !p.own && (seen()[seenId(p)] ?? "") < p.updated;
export function markSeen(p: { repo: string; number: number; updated: string }) {
  const old = untrack(seen);
  if (old[seenId(p)] === p.updated) return;
  const { [seenId(p)]: _, ...rest } = old;
  // The newest last; a thousand are enough to remember.
  const all = Object.entries({ ...rest, [seenId(p)]: p.updated }).slice(-1000);
  const now = Object.fromEntries(all);
  setSeen(now);
  localStorage.setItem(SEEN, JSON.stringify(now));
}

/** One folder for each repository of the workspace. */
export const repoRoots = async (w: { root: string; space?: string | null }) =>
  (await reposHere(w)).flatMap((r) => r.worktrees[0]?.path ?? []);

/** The repository one works in: the one of this folder, or the only one there is. */
export function rootHere(repos: RepoState[], here: string | null | undefined): string | null {
  const own = here && repos.find((r) => r.worktrees.some((t) => t.path === here));
  const only = repos.length === 1 ? repos[0] : undefined;
  return (own || only)?.worktrees[0]?.path ?? null;
}

export async function reposHere(w: { root: string; space?: string | null }) {
  const found = w.space
    ? await call<{ repos: RepoState[] }>("repo.dashboard", { ws: w.space }, 60_000)
    : await call<{ repos: RepoState[] }>("repo.scan", { path: w.root }, 60_000);
  return found.repos;
}

export const showPull = (at: { root: string; number: number; repo?: string }) =>
  openView("pull", {
    props: {
      root: at.root,
      number: String(at.number),
      title: `${at.repo ? `${at.repo.split("/").pop()} ` : ""}#${at.number}`,
    },
  });

/** Opens what was typed or clicked; asks which repository when it could be several. */
export async function openPull(ref: { number: number; repo?: string; server?: string }) {
  const w = ws();
  if (!w?.root) return;
  const at = { root: w.root, space: w.space };
  try {
    const all = await call<{ repos: RepoPulls[] }>(
      "pulls.list",
      { roots: await repoRoots(at), kept: true },
      60_000,
    );
    const same = (r: RepoPulls) =>
      (!ref.repo || r.repo.toLowerCase() === ref.repo.toLowerCase()) &&
      (!ref.server || r.server === ref.server);
    const fit = all.repos.filter(same);
    const [one] = fit;
    if (!one)
      notify({
        kind: "info",
        text: ref.repo
          ? `${ref.repo} is not in the open folder.`
          : "No repository here has a server with pull requests.",
      });
    else if (fit.length === 1) showPull({ ...one, number: ref.number });
    else
      openPicker({
        title: `Pull request #${ref.number} of`,
        placeholder: "Which repository",
        items: () =>
          fit.map((r) => ({
            id: `${r.server}/${r.repo}`,
            label: r.repo,
            description: r.pulls.find((p) => p.number === ref.number)?.title,
            run: () => showPull({ ...r, number: ref.number }),
          })),
      });
  } catch (e) {
    notify({ kind: "error", text: text(e) });
  }
}

export function askPull() {
  openPicker({
    title: "Open a pull request",
    placeholder: "A number like #12, or its link",
    asTyped: true,
    items: (q: string) => {
      const ref = pullRef(q);
      return ref
        ? [
            {
              id: "open",
              label: `Open ${ref.repo ?? ""}#${ref.number}`,
              run: () => void openPull(ref),
            },
          ]
        : [];
    },
  });
}

/** A fault in words a person can act on. */
export function plain(message: string): string {
  if (!message.startsWith("keychain error")) return message;
  return "The key could not be read from the keychain: its prompt was closed or refused.";
}

/** The one thing to do about a trouble. */
export function remedy(t: Trouble, server: string, again: () => void) {
  if (t.kind === "sign_in")
    return { label: "Sign in", run: () => openKeys({ server, after: again }) };
  if (t.kind === "unseen")
    return {
      label: "Fix…",
      run: () => openFix({ server, owner: t.owner ?? server, tried: t.tried ?? [] }, again),
    };
  if (t.kind === "renew")
    return {
      label: "Renew the key",
      run: () => openKeys({ server, renew: t.key?.id, after: again }),
    };
  if (t.kind === "sso" && t.url) {
    const url = t.url;
    return { label: "Approve on GitHub", run: () => void openWeb(url).catch(() => {}) };
  }
  return { label: "Try again", run: again };
}

/** Branches (U4): switch, make, rename and delete, from one list you type into. */

import { createSignal } from "solid-js";
import { Told } from "../core/access";
import type { RepoState } from "../core/estate";
import { ago } from "../core/estate";
import { keyCaps } from "../core/keymap";
import { openView, ws } from "../core/layout";
import type { MenuEntry } from "../core/menu";
import { notify } from "../core/notify";
import { match, matchWords, openPicker, type PickItem } from "../core/palette";
import { call } from "../core/rpc";
import { has } from "../core/wild";
import { folders } from "./branchTree";
import { headOf } from "./compare";
import {
  activeFile,
  filesTick,
  gitTick,
  openEditors,
  setFilesTick,
  setGitTick,
  unsavedText,
} from "./state";

export interface Local {
  name: string;
  upstream: string | null;
  ahead: number;
  behind: number;
  /** Its branch on the server is deleted. */
  upstream_gone: boolean;
  date: string;
  subject: string;
  worktree: string | null;
  current: boolean;
  /** All of it is in the default branch. */
  merged?: boolean;
  mine?: boolean;
}
export interface Branches {
  local: Local[];
  remote: { name: string; date: string; subject: string }[];
  default?: string | null;
}
export interface Reply {
  seq?: number;
  confirm_required?: boolean;
  will_lose?: { commits: { subject: string }[] };
}

export const said = (e: unknown) => (e instanceof Error ? e.message : String(e));
export const short = (root: string) => root.split(/[\\/]/).filter(Boolean).pop() ?? root;

/** Runs a git action, tells what went wrong, and lets every view read again. */
export async function act(job: () => Promise<string | undefined>) {
  try {
    const done = await job();
    if (done) notify({ kind: "success", text: done });
  } catch (e) {
    if (!(e instanceof Told)) notify({ kind: "error", text: said(e) });
  }
  setGitTick(gitTick() + 1);
  setFilesTick(filesTick() + 1);
}

export interface RepoAt {
  path: string;
  name: string;
  /** Organisation, with its server when that is not github.com; empty without a server. */
  org: string;
  branch: string;
  dirty: boolean;
}

/** Every repository of the workspace, by organisation. */
export async function reposByOrg(): Promise<RepoAt[]> {
  const w = ws();
  if (!w?.root) return [];
  const found = w.space
    ? await call<{ repos: RepoState[] }>("repo.dashboard", { ws: w.space }, 60_000)
    : await call<{ repos: RepoState[] }>("repo.scan", { path: w.root }, 60_000);
  return found.repos
    .flatMap((r) => {
      const cut = r.repo.lastIndexOf("/");
      const owner = r.owner ?? r.repo.slice(0, Math.max(0, cut));
      const host = r.host && r.host !== "github.com" ? `${r.host}/` : "";
      return r.worktrees.map((c) => ({
        path: c.path,
        name: r.repo.slice(cut + 1),
        org: owner ? host + owner : "",
        branch: c.branch ?? "",
        dirty: !!c.status?.dirty,
      }));
    })
    .sort(
      (a, b) =>
        Number(!a.org) - Number(!b.org) ||
        a.org.localeCompare(b.org) ||
        a.name.localeCompare(b.name),
    );
}
export const reposHere = async () => (await reposByOrg()).map((r) => r.path);

/** Those that hold every typed word; only when none does, a looser match. */
export function fits(all: RepoAt[], q: string): RepoAt[] {
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  const text = (r: RepoAt) => `${r.org}/${r.name} ${r.branch}`.toLowerCase();
  const exact = all.filter((r) => words.every((w) => has(text(r), w)));
  return exact.length ? exact : all.filter((r) => match(q.trim(), r.name));
}

/** A picker of repositories under their organisations; long names stay whole. */
export function pickRepo(title: string, all: RepoAt[], then: (r: RepoAt) => void) {
  openPicker({
    title,
    placeholder: "Repository, organisation or branch",
    asTyped: true,
    items: (q) =>
      fits(all, q).map((r) => ({
        id: r.path,
        label: r.name,
        description: `${r.branch}${r.dirty ? " · changed" : ""}`,
        group: r.org || "Without a server",
        icon: "folder" as const,
        run: () => then(r),
      })),
  });
}

/** The repository of the open file, or the only one, or the one the person picks. */
export async function withRepo(then: (root: string) => void) {
  try {
    const f = activeFile();
    if (f) {
      const at = await headOf(`${f.root.replace(/[\\/]+$/, "")}/${f.path}`).catch(() => null);
      if (at?.repo) return then(at.repo.root);
    }
    const all = await reposByOrg();
    if (all.length === 1 && all[0]) return then(all[0].path);
    if (!all.length) return notify({ kind: "info", text: "There is no Git repository here." });
    pickRepo("Which repository?", all, (r) => then(r.path));
  } catch (e) {
    notify({ kind: "error", text: said(e) });
  }
}

export const unsavedIn = (root: string) =>
  [...unsavedText.keys()].some((p) => p.startsWith(`${root}/`)) ||
  [...openEditors].some(([p, e]) => p.startsWith(`${root}/`) && e.text() !== e.savedText());

export function switchBranch(root: string, name: string) {
  // The files change underneath the editors: unsaved text must not end up on another branch.
  if (unsavedIn(root)) {
    notify({ kind: "info", text: `Save the open files of ${short(root)} first, then switch.` });
    return;
  }
  void act(async () => {
    try {
      return await goTo(root, name);
    } catch (e) {
      if (!/would be overwritten/.test(said(e))) throw e;
      askAboutChanges(root, name, () => goTo(root, name));
      return undefined;
    }
  });
}

const goTo = async (root: string, name: string) => {
  const r = await call<{ branch: string } & Reply>("git.branch.switch", { root, name }, 60_000);
  if (r.confirm_required) {
    askAboutLone(root, name, r.will_lose?.commits ?? []);
    return undefined;
  }
  return `${short(root)} is on ${r.branch}.`;
};

/** Leaving a commit without a branch, with work on it that no branch holds. */
function askAboutLone(root: string, name: string, commits: { subject: string }[]) {
  const n = `${commits.length} ${commits.length === 1 ? "commit is" : "commits are"}`;
  openPicker({
    title: `${n} on no branch`,
    placeholder: commits
      .slice(0, 3)
      .map((c) => c.subject)
      .join(" · "),
    items: () => [
      {
        id: "keep",
        label: "Make a branch of them",
        description: `then switch to ${name} when you like`,
        icon: "branch",
        run: () => newBranch(root),
      },
      {
        id: "leave",
        label: `Switch to ${name} anyway`,
        description: "they stay in Lost commits for a while",
        icon: "follow",
        run: () =>
          void act(async () => {
            await call("git.branch.switch", { root, name, confirm: true }, 60_000);
            return `${short(root)} is on ${name}.`;
          }),
      },
    ],
  });
}

/** Changed files stand in the way: take them along, or leave them in a stash. */
export function askAboutChanges(root: string, name: string, go: () => Promise<string | undefined>) {
  const through = (take: boolean) =>
    act(async () => {
      const kept = await call<{ stashed: boolean }>("git.stash.push", {
        root,
        include_untracked: true,
        message: `Before switching to ${name}`,
      });
      const back = () => call<{ conflicts: unknown[] }>("git.stash.pop", { root });
      let done: string | undefined;
      try {
        done = await go();
      } catch (e) {
        // Still on the old branch: everything goes back as it was.
        if (kept.stashed) await back();
        throw e;
      }
      if (!kept.stashed || !done) {
        if (kept.stashed) await back();
        return done;
      }
      if (!take) return `${done} Your changes are in a stash (Branches, Stashes).`;
      const { conflicts } = await back();
      if (conflicts.length)
        throw new Error(
          `${done} ${conflicts.length} of your files clash with it and are marked in Changes; the stash is kept as well.`,
        );
      return `${done} Your changes came along.`;
    });
  openPicker({
    title: `Your changes are in the way of ${name}`,
    placeholder: "Nothing was changed yet",
    items: () => [
      {
        id: "take",
        label: "Take my changes along",
        description: "put on top of what is there",
        icon: "follow",
        run: () => void through(true),
      },
      {
        id: "leave",
        label: "Leave them in a stash",
        description: "to bring back later",
        icon: "layers",
        run: () => void through(false),
      },
    ],
  });
}

interface Stash {
  index: number;
  message: string;
  date?: string;
}
/** The stashes of a repository; choosing one brings it back. */
export async function openStashes(root: string) {
  const list = await call<{ stashes: Stash[] }>("git.stashes", { root }).catch((e) => {
    notify({ kind: "error", text: said(e) });
    return null;
  });
  if (!list) return;
  openPicker({
    title: `Stashes of ${short(root)}`,
    placeholder: list.stashes.length ? "Choose one to bring it back" : "There are no stashes",
    items: (q) =>
      [
        {
          id: "+stash",
          label: "Stash all changes",
          description: "the files go back to the last commit",
          icon: "plus" as const,
          run: () =>
            void act(async () => {
              const r = await call<{ stashed: boolean }>("git.stash.push", {
                root,
                include_untracked: true,
              });
              return r.stashed ? "Stashed your changes." : "There is nothing to stash.";
            }),
        },
        ...list.stashes.map((s) => ({
          id: String(s.index),
          label: s.message,
          description: ago(s.date),
          icon: "layers" as const,
          run: () =>
            void act(async () => {
              const r = await call<{ conflicts: unknown[] }>("git.stash.pop", {
                root,
                index: s.index,
              });
              if (r.conflicts.length)
                throw new Error("Some files clash and are marked in Changes; the stash is kept.");
              return `Brought back “${s.message}”.`;
            }),
        })),
      ].filter((i) => match(q, i.label)),
  });
}

/** Asks for a name; makes the branch at `from` (or here) and switches to it. */
export function newBranch(root: string, from?: string, fromLabel = "the current commit") {
  openPicker({
    title: "New branch",
    placeholder: "Name, e.g. feature/ABC-123-short-name",
    items: (q) => {
      const name = q.trim().replace(/\s+/g, "-");
      return [
        {
          id: "new",
          label: name ? `Create ${name}` : "Type a name",
          description: `from ${fromLabel}`,
          icon: "plus",
          disabled: !name,
          run: () =>
            void act(async () => {
              await call("git.branch.create", { root, name, from });
              if (unsavedIn(root)) return `Created ${name}. Save your files to switch to it.`;
              await call("git.branch.switch", { root, name });
              return `${short(root)} is on the new branch ${name}.`;
            }),
        },
      ];
    },
  });
}

export function renameBranch(root: string, name: string) {
  openPicker({
    title: `Rename ${name}`,
    placeholder: "New name",
    initial: name,
    items: (q) => {
      const to = q.trim().replace(/\s+/g, "-");
      return [
        {
          id: "rename",
          label: `Rename to ${to || "…"}`,
          description: "the copy on the remote keeps its name",
          disabled: !to || to === name,
          run: () =>
            void act(async () => {
              await call("git.branch.rename", { root, name, to });
              return `Renamed ${name} to ${to}.`;
            }),
        },
      ];
    },
  });
}

export async function deleteBranch(root: string, name: string) {
  const go = (confirm: boolean) =>
    act(async () => {
      const done = await call<Reply>("git.branch.delete", { root, name, confirm });
      if (done.confirm_required) {
        const lost = done.will_lose?.commits ?? [];
        openPicker({
          title: `Delete ${name}?`,
          placeholder: `${lost.length} ${lost.length === 1 ? "commit is" : "commits are"} only on this branch`,
          items: () => [
            {
              id: "go",
              label: "Delete the branch",
              description: lost
                .slice(0, 3)
                .map((c) => c.subject)
                .join(" · "),
              run: () => void go(true),
            },
          ],
        });
        return;
      }
      notify({
        kind: "success",
        text: `Deleted ${name}.`,
        actions: done.seq
          ? [
              {
                label: "Undo",
                run: () =>
                  void act(async () => {
                    await call("git.undo", { root, seq: done.seq });
                    return `${name} is back.`;
                  }),
              },
            ]
          : undefined,
      });
      return undefined;
    });
  await go(false);
}

/** Folders one opened or closed, by repository, while the app runs. */
const folded = new Map<string, boolean>();
/** So many of one folder or place; the rest is found by typing. */
const MOST = 200;
/** With more than this, folders begin closed. */
const FEW = 20;

type Ref = { name: string; date: string; here?: Local };
/** The branches of one place: here, or a server. */
export interface Place {
  id: string;
  label: string;
  refs: Ref[];
}
/** Here first, then each server with everything it has. */
export function placesOf(b: Branches): Place[] {
  const places: Place[] = [
    { id: "", label: "Local", refs: b.local.map((x) => ({ name: x.name, date: x.date, here: x })) },
  ];
  for (const r of b.remote) {
    const cut = r.name.indexOf("/");
    const id = r.name.slice(0, cut);
    const name = r.name.slice(cut + 1);
    let at = places.find((p) => p.id === id);
    if (!at) {
      at = { id, label: id, refs: [] };
      places.push(at);
    }
    const here = b.local.find((x) => x.upstream === r.name) ?? b.local.find((x) => x.name === name);
    at.refs.push({ name, date: r.date, here });
  }
  return places;
}

const standsAs = (r: Ref, local: boolean) => {
  const x = r.here;
  const where = x?.current ? "current" : x?.worktree ? `open in ${short(x.worktree)}` : "";
  return [
    where || (!local && x ? "also here" : ""),
    local && x?.ahead ? `↑${x.ahead}` : "",
    local && x?.behind ? `↓${x.behind}` : "",
    local && x?.upstream_gone ? "gone from the remote" : "",
    ago(r.date),
  ]
    .filter(Boolean)
    .join(" · ");
};

/** The rows of all places: folders while nothing is typed, else what holds the words. */
export function branchRows(
  places: Place[],
  q: string,
  isOpen: (key: string, first: boolean) => boolean,
  fold: (key: string, open: boolean) => void,
  go: (name: string) => void,
  menu?: (r: Ref, server: string) => MenuEntry[],
): PickItem[] {
  const row = (p: Place, r: Ref): PickItem => {
    const busy = !!r.here && (r.here.current || !!r.here.worktree);
    // What is here already is taken from here, not made once more.
    const run = () => go(r.here?.name ?? (p.id ? `${p.id}/${r.name}` : r.name));
    return {
      id: `${p.id}/${r.name}`,
      label: r.name,
      description: standsAs(r, !p.id),
      icon: r.here?.current ? "check" : p.id ? "server" : "branch",
      // With a menu there is always something to do with it.
      disabled: busy && !menu,
      run,
      menu: menu && (() => menu(r, p.id)),
      direct: menu && !busy ? run : undefined,
    };
  };
  const rest = (p: Place, key: string, n: number, more: Partial<PickItem>): PickItem[] =>
    n > 0
      ? [
          {
            id: `+more:${p.id}:${key}`,
            label: `${n} more, type to find them`,
            disabled: true,
            run: () => {},
            ...more,
          },
        ]
      : [];
  if (q.trim()) {
    const found = (by: typeof match) =>
      places.flatMap((p) => {
        const all = p.refs
          .flatMap((r) => {
            const m = by(q.trim(), r.name);
            return m ? [{ r, m }] : [];
          })
          .sort((a, b) => b.m.score - a.m.score);
        return [
          ...all.slice(0, MOST).map(({ r, m }) => ({ ...row(p, r), hits: m.hits, group: p.label })),
          ...rest(p, "", all.length - MOST, { group: p.label }),
        ];
      });
    const exact = found(matchWords);
    return exact.length ? exact : found(match);
  }
  return places.flatMap((p) => {
    const top = isOpen(p.id, true);
    const head: PickItem = {
      id: `+place:${p.id}`,
      label: p.label,
      description: `${p.refs.length}${p.id ? " on the server" : ""}`,
      group: "Branches",
      depth: 0,
      open: top,
      stay: true,
      run: () => fold(p.id, !top),
    };
    if (!top) return [head];
    const few = p.refs.length <= FEW;
    const at = p.refs.find((r) => r.here?.current)?.name ?? "";
    const seen = new Map<string, number>();
    const out: PickItem[] = [];
    const end = (key: string) =>
      out.push(
        ...rest(p, key, (seen.get(key) ?? 0) - MOST, {
          group: "Branches",
          depth: key ? key.split("/").length + 1 : 1,
        }),
      );
    for (const x of folders(p.refs, (k) => isOpen(`${p.id}:${k}`, few || at.startsWith(`${k}/`)))) {
      const depth = x.depth + 1;
      if (x.item) {
        const within = x.key.slice(0, x.key.length - x.label.length);
        const n = (seen.get(within) ?? 0) + 1;
        seen.set(within, n);
        if (n > MOST) continue;
        out.push({ ...row(p, x.item), label: x.label, depth, group: "Branches" });
      } else {
        out.push({
          id: `+dir:${p.id}:${x.key}`,
          label: x.label,
          description: `${x.count}`,
          icon: "folder",
          group: "Branches",
          depth,
          open: !!x.open,
          stay: true,
          run: () => fold(`${p.id}:${x.key}`, !x.open),
        });
      }
    }
    for (const key of seen.keys()) if ((seen.get(key) ?? 0) > MOST) end(key);
    return [head, ...out];
  });
}

export async function openBranches(root: string) {
  const read = () => call<Branches>("git.branches", { root });
  let first: Branches;
  try {
    first = await read();
  } catch (e) {
    notify({ kind: "error", text: said(e) });
    return;
  }
  const { branchMenu, remoteMenu } = await import("./gitActions");
  const [b, setB] = createSignal(first);
  const [turn, setTurn] = createSignal(0);
  const [asking, setAsking] = createSignal(false);
  const [says, setSays] = createSignal(
    `${keyCaps("mod+enter").flat().join("")} checks out at once`,
  );
  const places = () => placesOf(b());
  const isOpen = (key: string, begin: boolean) => {
    turn();
    return folded.get(`${root}|${key}`) ?? begin;
  };
  const fold = (key: string, open: boolean) => {
    folded.set(`${root}|${key}`, open);
    setTurn((n) => n + 1);
  };
  const getAll = async () => {
    if (asking()) return;
    setAsking(true);
    setSays("");
    const { branchesNow } = await import("../core/gitSync");
    const got = await branchesNow(root, () => void openBranches(root));
    if (got) {
      setB(await read().catch(() => b()));
      const n = got.updated;
      setSays(
        got.missed?.length
          ? `${got.missed.join(", ")} did not answer`
          : n
            ? `${n} ${n === 1 ? "branch" : "branches"} updated`
            : "Up to date",
      );
    }
    setAsking(false);
  };
  const pickOne = (title: string, run: (name: string) => void) =>
    openPicker({
      title,
      placeholder: "Branch",
      items: (q) =>
        b()
          .local.filter((x) => !x.current && !x.worktree && match(q, x.name))
          .map((x) => ({
            id: x.name,
            label: x.name,
            description: ago(x.date),
            icon: "branch" as const,
            run: () => run(x.name),
          })),
    });
  const here = () => b().local.find((x) => x.current);
  const actions = (): PickItem[] => {
    const now = here();
    return [
      { id: "+new", label: "New branch…", icon: "plus", run: () => newBranch(root) },
      { id: "+log", label: "Show the log", icon: "commit", run: () => openLog(root) },
      { id: "+stashes", label: "Stashes…", icon: "layers", run: () => void openStashes(root) },
      ...(now
        ? [
            {
              id: "+rename",
              label: "Rename the current branch…",
              icon: "edit" as const,
              run: () => renameBranch(root, now.name),
            },
          ]
        : []),
      ...(b().local.length > 1
        ? [
            {
              id: "+delete",
              label: "Delete a branch…",
              icon: "trash" as const,
              run: () => pickOne("Delete a branch", (n) => void deleteBranch(root, n)),
            },
          ]
        : []),
    ];
  };
  openPicker({
    title: `Branches of ${short(root)}`,
    placeholder: `On ${here()?.name ?? "no branch"}. Type to find a branch, here or on the server, or an action`,
    asTyped: true,
    says,
    tools: [
      {
        label: "Fetch all",
        title: "Get every branch from the server, and let go of those deleted there",
        icon: "reload",
        busy: asking,
        run: () => void getAll(),
      },
    ],
    items: (q) => {
      const go = (name: string) => switchBranch(root, name);
      const rows = branchRows(places(), q, isOpen, fold, go, (r, server) => {
        const on = here()?.name ?? null;
        if (!server && r.here) return branchMenu(root, r.here, on);
        return remoteMenu(root, `${server}/${r.name}`, on, r.here);
      });
      if (!q.trim()) return [...actions().map((a) => ({ ...a, group: "Actions" })), ...rows];
      const can = actions().flatMap((a) => {
        const m = matchWords(q.trim(), a.label);
        return m ? [{ ...a, hits: m.hits, group: "Actions" }] : [];
      });
      const ask: PickItem = {
        id: "+ask",
        label: asking() ? "Asking the server…" : "Not here? Fetch all and look again",
        icon: "reload",
        group: "Actions",
        stay: true,
        disabled: asking(),
        run: () => void getAll(),
      };
      return [...rows, ...can, ask];
    },
  });
}

/** The log of a repository, with one commit open in it when given. */
export function openLog(root: string, sha = "") {
  openView("log", { singleton: true, where: "bottom", props: { root, sha } });
}

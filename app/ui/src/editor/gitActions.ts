/**
 * What can be done to a commit, branch, tag, stash or worktree (northstar
 * §9.5). Named by the wish; what could be lost is said before it runs, with
 * the git command to copy, and everything lands in the undo list.
 */

import { remote } from "../core/access";
import { askNow } from "../core/askAgent";
import { ago } from "../core/estate";
import { openFolder, openView, ws } from "../core/layout";
import type { MenuEntry } from "../core/menu";
import { openNewPull } from "../core/newPull";
import { notify } from "../core/notify";
import { copyToClipboard } from "../core/os";
import { match, openPicker, type PickItem } from "../core/palette";
import { readSettings, savePref } from "../core/prefs";
import { call } from "../core/rpc";
import { isOn } from "../core/tools";
import {
  act,
  askAboutChanges,
  type Branches,
  deleteBranch,
  type Local,
  newBranch,
  openLog,
  type Reply,
  renameBranch,
  said,
  short,
  switchBranch,
  unsavedIn,
} from "./branches";
import { type BranchRules, branchName, PRESETS, rulesFrom } from "./branchTree";
import type { LogCommit } from "./graph";
import { clashed, openRebase, startBisect } from "./replay";
import { filesChanged } from "./state";

type Done = Reply & {
  pushed?: number;
  conflicts?: unknown[];
  stopped?: boolean;
  blocked?: string;
  message?: string;
  will_lose?: { commits: { subject: string }[]; files?: string[] };
};

export async function copyText(text: string, what: string) {
  try {
    await copyToClipboard(text);
    notify({ kind: "info", text: `Copied ${what}.` });
  } catch {
    notify({ kind: "error", text: "Writing to the clipboard is not allowed here." });
  }
}

/** Says it is done, with the way back. */
export function told(root: string, done: Done, text: string) {
  notify({
    kind: "success",
    text,
    actions: done.seq ? [{ label: "Undo", run: () => undo(root, done.seq as number) }] : undefined,
  });
}
export const undo = (root: string, seq: number) =>
  void act(async () => {
    await call("git.undo", { root, seq }, 60_000);
    return "Undone.";
  });

/** Files change under the editors: unsaved text has to be safe first. */
export function savedFirst(root: string) {
  if (!unsavedIn(root)) return true;
  notify({ kind: "info", text: `Save the open files of ${short(root)} first.` });
  return false;
}

/** One question with its choices; the command it stands for can be copied. */
function ask(title: string, detail: string, items: PickItem[], command?: string) {
  openPicker({
    title,
    placeholder: detail,
    items: () => [
      ...items,
      ...(command
        ? [
            {
              id: "copy",
              label: command,
              description: "copy the command",
              icon: "terminal" as const,
              run: () => void copyText(command, "the command"),
            },
          ]
        : []),
    ],
  });
}

const some = (list: { subject: string }[] = []) =>
  list
    .slice(0, 3)
    .map((c) => c.subject)
    .join(" · ");
const many = (n: number, one: string, more = `${one}s`) => `${n} ${n === 1 ? one : more}`;

/** Runs something that may stop in a conflict or be refused by the identity rules. */
export function change(
  root: string,
  cmd: string,
  params: Record<string, unknown>,
  text: string,
  then?: () => void,
) {
  if (!savedFirst(root)) return;
  void act(async () => {
    const r = await call<Done>(cmd, { root, ...params }, 120_000);
    if (r.blocked) throw new Error(`Not done: ${r.message ?? r.blocked}`);
    // Never call something done that only came back with a question.
    if (r.confirm_required) throw new Error("Not done: it would lose something.");
    then?.();
    if (clashed(root, r)) return undefined;
    if (r.stopped) return "Stopped where you asked: change or split the commit, then go on.";
    told(root, r, text);
    return undefined;
  });
}

export function resetTo(root: string, c: LogCommit) {
  if (!savedFirst(root)) return;
  const id = c.sha.slice(0, 8);
  const go = (mode: string, confirm = false): void =>
    void act(async () => {
      const r = await call<Done>("git.reset", { root, to: c.sha, mode, confirm });
      if (r.confirm_required) {
        const commits = r.will_lose?.commits ?? [];
        const files = r.will_lose?.files ?? [];
        ask(
          "Throw this away?",
          [
            commits.length ? `${many(commits.length, "commit")}: ${some(commits)}` : "",
            files.length ? `changes in ${files.slice(0, 3).join(", ")}` : "",
          ]
            .filter(Boolean)
            .join("; "),
          [
            {
              id: "go",
              label: "Yes, go back to that commit",
              description: "Undo brings all of it back",
              icon: "trash",
              run: () => go(mode, true),
            },
          ],
        );
        return undefined;
      }
      told(root, r, `The branch is at ${id}.`);
      return undefined;
    });
  ask(`Move the branch back to ${id}`, c.subject, [
    {
      id: "soft",
      label: "Keep the work, ready to commit",
      description: "git reset --soft",
      icon: "check",
      run: () => go("soft"),
    },
    {
      id: "mixed",
      label: "Keep the work as changed files",
      description: "git reset",
      icon: "file",
      run: () => go("mixed"),
    },
    {
      id: "hard",
      label: "Throw the work away…",
      description: "git reset --hard",
      icon: "trash",
      run: () => go("hard"),
    },
  ]);
}

export function lookAt(root: string, rev: string, confirm = false) {
  if (!savedFirst(root)) return;
  const go = async () => {
    const r = await call<Done>("git.checkout", { root, rev, confirm });
    if (r.confirm_required) {
      ask("Leave commits that are on no branch?", some(r.will_lose?.commits), [
        {
          id: "keep",
          label: "Make a branch of them first",
          icon: "branch",
          run: () => newBranch(root),
        },
        { id: "go", label: "Leave them", icon: "follow", run: () => lookAt(root, rev, true) },
      ]);
      return undefined;
    }
    return `You are looking at ${rev.slice(0, 8)}. Your branches did not move.`;
  };
  void act(async () => {
    try {
      return await go();
    } catch (e) {
      if (!/would be overwritten/.test(said(e))) throw e;
      askAboutChanges(root, rev.slice(0, 8), go);
      return undefined;
    }
  });
}

/** This commit and all after it go to another branch. */
export async function moveCommits(root: string, c: LogCommit) {
  if (!savedFirst(root)) return;
  const b = await call<Branches>("git.branches", { root }).catch(() => null);
  if (!b) return;
  const go = (to: string, confirm = false): void =>
    void act(async () => {
      const r = await call<Done & { moved?: number; from?: string }>("git.move_commits", {
        root,
        first: c.sha,
        to,
        confirm,
      });
      if (r.blocked) throw new Error(`Not done: ${r.message ?? r.blocked}`);
      if (r.confirm_required) {
        ask(
          `${many(r.pushed ?? 0, "commit")} already on the remote`,
          "The old branch has to replace them there with the next push",
          [{ id: "go", label: "Move them anyway", icon: "follow", run: () => go(to, true) }],
        );
        return undefined;
      }
      told(root, r, `Moved ${many(r.moved ?? 0, "commit")} from ${r.from} to ${to}.`);
      return undefined;
    });
  openPicker({
    title: "Move this commit and the newer ones to…",
    placeholder: "A branch, or a new name",
    items: (q) => {
      const name = q.trim().replace(/\s+/g, "-");
      const known = b.local.filter((x) => !x.current && !x.worktree);
      return [
        ...(name && !b.local.some((x) => x.name === name)
          ? [
              {
                id: "+new",
                label: `New branch ${name}`,
                icon: "plus" as const,
                run: () => go(name),
              },
            ]
          : []),
        ...known
          .filter((x) => match(q, x.name))
          .map((x) => ({
            id: x.name,
            label: x.name,
            description: ago(x.date),
            icon: "branch" as const,
            run: () => go(x.name),
          })),
      ];
    },
  });
}

export function newTag(root: string, rev: string) {
  openPicker({
    title: "New tag",
    placeholder: "Name, e.g. v1.4.0",
    items: (q) => {
      const name = q.trim();
      return [
        {
          id: "go",
          label: name ? `Tag ${rev.slice(0, 8)} as ${name}` : "Type a name",
          icon: "plus",
          disabled: !name,
          run: () =>
            void act(async () => {
              const r = await call<Done>("git.tag.create", { root, name, rev });
              told(root, r, `Tagged as ${name}.`);
              return undefined;
            }),
        },
      ];
    },
  });
}

/** Two points of the history against each other, on the Git page. */
export const compareOnPage = (root: string, from: string, to: string) =>
  openView("git", { singleton: true, props: { root, from, to } });

/** Chooses what to compare a branch, tag or commit with. */
export async function compareWith(root: string, to: string) {
  const [b, t] = await Promise.all([
    call<Branches>("git.branches", { root }),
    call<{ tags: { name: string; date: string }[] }>("git.tags", { root }),
  ]).catch((e) => {
    notify({ kind: "error", text: said(e) });
    return [null, null] as const;
  });
  if (!b || !t) return;
  const all = [
    ...b.local.map((x) => ({ ...x, icon: "branch" as const })),
    ...b.remote.map((x) => ({ ...x, icon: "server" as const })),
    ...t.tags.map((x) => ({ ...x, icon: "target" as const })),
  ].filter((x) => x.name !== to);
  openPicker({
    title: `Compare ${to.length === 40 ? to.slice(0, 8) : to} with…`,
    placeholder: "A branch, a tag or a commit id",
    items: (q) => [
      ...all
        .filter((x) => match(q, x.name))
        .map((x) => ({
          id: x.name,
          label: x.name,
          description: ago(x.date),
          icon: x.icon,
          run: () => compareOnPage(root, x.name, to),
        })),
      ...(/^[0-9a-f]{4,40}$/i.test(q.trim())
        ? [
            {
              id: "+sha",
              label: `Commit ${q.trim()}`,
              icon: "commit" as const,
              run: () => compareOnPage(root, q.trim(), to),
            },
          ]
        : []),
    ],
  });
}

export interface At {
  branch: string | null;
  head: string | null;
}

/** The menu of a commit in the graph. */
/** A menu entry that has an agent explain a change; it gets the change, not only its name. */
const explain = (label: string, title: string, root: string, read: () => Promise<string>) =>
  isOn("agents")
    ? [
        {
          label,
          run: () =>
            void read().then(
              (text) =>
                askNow({
                  piece: { title, text },
                  root,
                  text: "Explain this change: what it does, why, and what to watch for.",
                }),
              (e) => notify({ kind: "error", text: said(e) }),
            ),
        },
      ]
    : [];
const patchOf = async (root: string, rev: string) =>
  (await call<{ patch: string }>("git.patch", { root, rev }, 60_000)).patch;
/** What a branch has that the other has not: its newest commits, whole. */
const EXPLAINED = 20;
async function patchesOf(root: string, from: string, to: string) {
  const { commits } = await call<{ commits: LogCommit[] }>("git.log", {
    root,
    rev: `${from}..${to}`,
    limit: EXPLAINED + 1,
  });
  if (!commits.length) throw new Error(`${to} has nothing that ${from} has not.`);
  const some = commits.slice(0, EXPLAINED);
  const all = await Promise.all(
    some.map((c) => (c.parents.length > 1 ? `Merge: ${c.subject}\n` : patchOf(root, c.sha))),
  );
  const more = commits.length > EXPLAINED ? "Older commits are left out.\n" : "";
  return more + all.reverse().join("\n");
}

export function commitMenu(root: string, c: LogCommit, at: At, onBranch: boolean): MenuEntry[] {
  const id = c.sha.slice(0, 8);
  const merge = c.parents.length > 1;
  const isHead = at.head === c.sha;
  const off = onBranch ? undefined : "It is not on the branch you are on";
  return [
    { label: "New branch here…", run: () => newBranch(root, c.sha, id) },
    { label: "New tag here…", run: () => newTag(root, c.sha) },
    { label: "Look at this commit", disabled: isHead, run: () => lookAt(root, c.sha) },
    ...(merge
      ? []
      : explain("Explain with an agent", `Commit ${id}: ${c.subject}`, root, () =>
          patchOf(root, c.sha),
        )),
    "-",
    {
      label: "Bring it onto my branch (cherry-pick)",
      disabled: onBranch || merge || !at.branch,
      reason: merge ? "A merge cannot be brought over on its own" : "It is on your branch already",
      run: () =>
        change(root, "git.cherry_pick", { commits: [c.sha] }, `Brought “${c.subject}” here.`),
    },
    {
      label: "Take it back with a new commit (revert)",
      disabled: !onBranch || merge,
      reason: off ?? "A merge cannot be taken back this way yet",
      run: () => change(root, "git.revert", { commits: [c.sha] }, `Took back “${c.subject}”.`),
    },
    {
      label: "Move this and newer commits to another branch…",
      disabled: !onBranch || !at.branch || !c.parents.length,
      reason: off,
      run: () => void moveCommits(root, c),
    },
    ...(isHead && c.parents[0]
      ? [
          {
            label: "Undo this commit, keep the work",
            run: () =>
              void act(async () => {
                const r = await call<Done>("git.reset", { root, to: c.parents[0], mode: "soft" });
                told(root, r, "The commit is undone; its changes are ready to commit.");
                return undefined;
              }),
          },
        ]
      : []),
    {
      label: "Put the commits after this one in order…",
      disabled: !onBranch || isHead || !at.branch,
      reason: isHead ? "Nothing comes after it" : off,
      run: () => openRebase(root, c.sha, `“${c.subject}”`),
    },
    {
      label: "It worked here: find what broke it since",
      disabled: !onBranch || isHead,
      reason: isHead ? "Nothing comes after it" : off,
      run: () => startBisect(root, c.sha),
    },
    { label: "Move the branch back to here…", disabled: isHead, run: () => resetTo(root, c) },
    "-",
    { label: "Compare with…", run: () => void compareWith(root, c.sha) },
    {
      label: "Compare with the files as they are now",
      run: () => compareOnPage(root, c.sha, ""),
    },
    {
      label: "Copy",
      items: [
        { label: "Commit id", run: () => void copyText(c.sha, id) },
        { label: "Message", run: () => void copyText(c.subject, "the message") },
        {
          label: "As a patch",
          disabled: merge,
          run: () =>
            void call<{ patch: string }>("git.patch", { root, rev: c.sha }).then(
              (r) => copyText(r.patch, "the patch"),
              (e) => notify({ kind: "error", text: said(e) }),
            ),
        },
      ],
    },
  ];
}

const sync = () => import("../core/gitSync");

export function branchMenu(root: string, b: Local, here: string | null): MenuEntry[] {
  const busy = !!b.worktree && !b.current;
  return [
    busy
      ? {
          label: `Open its folder, ${short(b.worktree ?? "")}`,
          icon: "folder",
          run: () => openFolder(b.worktree ?? ""),
        }
      : {
          label: "Check out",
          icon: "check",
          disabled: b.current,
          reason: "You are on it",
          run: () => switchBranch(root, b.name),
        },
    {
      label: `New branch from ${b.name}…`,
      icon: "plus",
      run: () => newBranch(root, b.name, b.name),
    },
    {
      label: "Check out in a folder of its own",
      icon: "layers",
      disabled: b.current || busy,
      reason: b.current ? "You are on it" : "It has one",
      run: () => void openWorktree(root, b.name),
    },
    "-",
    {
      label: "Pull",
      icon: "arrowDown",
      meta: b.behind ? `↓${b.behind}` : undefined,
      disabled: !b.upstream || b.upstream_gone,
      reason: b.upstream ? "Its branch on the server is gone" : "It is on no server yet",
      run: () => void sync().then((s) => s.pullOf(root, b)),
    },
    {
      label: b.upstream && !b.upstream_gone ? "Push" : "Push to the server for the first time",
      icon: "arrowUp",
      meta: b.ahead ? `↑${b.ahead}` : undefined,
      run: () => void sync().then((s) => s.pushOf(root, b)),
    },
    "-",
    {
      label: `Merge it into ${here ?? "my branch"}`,
      disabled: b.current || !here,
      run: () => change(root, "git.merge", { branch: b.name }, `Merged ${b.name} into ${here}.`),
    },
    {
      label: `Put my commits on top of it (rebase ${here ?? ""})`,
      disabled: b.current || !here,
      run: () => change(root, "git.rebase", { onto: b.name }, `${here} now starts from ${b.name}.`),
    },
    {
      label: "The same, but put them in order first…",
      disabled: b.current || !here,
      run: () => openRebase(root, b.name, b.name),
    },
    {
      label: "Compare with my branch",
      disabled: b.current || !here,
      run: () => here && compareOnPage(root, here, b.name),
    },
    { label: "Compare with…", run: () => void compareWith(root, b.name) },
    ...explain("Explain with an agent", `Branch ${b.name}`, root, async () => {
      const { default: main } = await call<Branches>("git.branches", { root });
      const from = main && main !== b.name ? main : b.current ? b.upstream : here;
      if (!from) throw new Error("There is no other branch to compare it with.");
      return patchesOf(root, from, b.name);
    }),
    { label: "New pull request from it…", run: () => openNewPull(root, b.name) },
    "-",
    { label: "Rename…", run: () => renameBranch(root, b.name) },
    { label: "Copy name", run: () => void copyText(b.name, b.name) },
    {
      label: "Delete…",
      danger: true,
      disabled: b.current || busy,
      run: () => void deleteBranch(root, b.name),
    },
  ];
}

/** A branch of a server; `mine` is the one here that goes with it. */
export function remoteMenu(
  root: string,
  name: string,
  here: string | null,
  mine?: Local,
): MenuEntry[] {
  const busy = !!mine?.worktree && !mine.current;
  return [
    busy
      ? {
          label: `Open its folder, ${short(mine?.worktree ?? "")}`,
          icon: "folder",
          run: () => openFolder(mine?.worktree ?? ""),
        }
      : {
          label: mine ? `Check out ${mine.name}` : "Check out as a branch here",
          icon: "check",
          disabled: !!mine?.current,
          reason: "You are on it",
          run: () => switchBranch(root, mine?.name ?? name),
        },
    { label: `New branch from ${name}…`, icon: "plus", run: () => newBranch(root, name, name) },
    "-",
    {
      label: `Merge it into ${here ?? "my branch"}`,
      disabled: !here,
      run: () => change(root, "git.merge", { branch: name }, `Merged ${name} into ${here}.`),
    },
    {
      label: `Put my commits on top of it (rebase ${here ?? ""})`,
      disabled: !here,
      run: () => change(root, "git.rebase", { onto: name }, `${here} now starts from ${name}.`),
    },
    {
      label: "Compare with my branch",
      disabled: !here,
      run: () => here && compareOnPage(root, here, name),
    },
    "-",
    { label: "Copy name", run: () => void copyText(name, name) },
  ];
}

function pushTag(root: string, name: string) {
  void act(async () => {
    await remote("git.push", { root, tag: name }, () => pushTag(root, name));
    return `Pushed ${name}.`;
  });
}

export function tagMenu(root: string, t: { name: string; sha: string }): MenuEntry[] {
  return [
    { label: "Look at it", run: () => lookAt(root, t.sha) },
    { label: "New branch from it…", run: () => newBranch(root, t.sha, t.name) },
    { label: "Compare with…", run: () => void compareWith(root, t.name) },
    "-",
    {
      label: "Push the tag",
      run: () => pushTag(root, t.name),
    },
    { label: "Copy name", run: () => void copyText(t.name, t.name) },
    {
      label: "Delete here",
      danger: true,
      run: () =>
        void act(async () => {
          const r = await call<Done>("git.tag.delete", { root, name: t.name });
          told(root, r, `Deleted ${t.name} here; the remote keeps it.`);
          return undefined;
        }),
    },
  ];
}

export interface Stash {
  index: number;
  sha: string;
  message: string;
  date?: string;
}
export function stashMenu(root: string, s: Stash): MenuEntry[] {
  return [
    {
      label: "Bring it back",
      run: () => change(root, "git.stash.pop", { index: s.index }, `Brought back “${s.message}”.`),
    },
    {
      label: "Bring it back and keep the stash",
      run: () =>
        change(root, "git.stash.apply", { index: s.index }, `Brought back “${s.message}”.`),
    },
    "-",
    {
      label: "Delete the stash",
      danger: true,
      run: () =>
        void act(async () => {
          let r = await call<Done>("git.stash.drop", { root, index: s.index });
          // It has Undo, so one click is enough.
          if (r.confirm_required)
            r = await call<Done>("git.stash.drop", { root, index: s.index, confirm: true });
          told(root, r, `Deleted “${s.message}”.`);
          return undefined;
        }),
    },
  ];
}

export interface Worktree {
  path: string;
  sha: string | null;
  branch: string | null;
  current: boolean;
  main: boolean;
  locked: boolean;
  missing: boolean;
}
export function worktreeMenu(root: string, w: Worktree): MenuEntry[] {
  return [
    {
      label: "Show its commits and changes",
      disabled: w.missing,
      run: () => openView("git", { singleton: true, props: { root: w.path } }),
    },
    {
      label: "Open its folder here",
      disabled: w.missing,
      run: () => openFolder(w.path),
    },
    { label: "Copy its folder", run: () => void copyText(w.path, "the folder") },
    "-",
    {
      label: "Remove the worktree",
      danger: true,
      disabled: w.main || w.current,
      reason: w.main ? "This is the repository's own folder" : "You are in it",
      run: () => {
        if (!savedFirst(w.path)) return;
        void act(async () => {
          const space = ws()?.space;
          if (space) {
            const r = await call<{ removed: boolean; reason?: string }>(
              "worktree.remove",
              { ws: space, path: w.path },
              120_000,
            );
            if (!r.removed) throw new Error(`Not removed: ${r.reason ?? "it holds work"}.`);
          } else await call("git.worktree.remove", { root, path: w.path }, 60_000);
          return `Removed ${short(w.path)}; the branch ${w.branch ?? ""} stays.`;
        });
      },
    },
  ];
}

/** The branch in a folder of its own, beside the others. */
async function openWorktree(root: string, branch: string, from?: string) {
  await act(async () => {
    const w = ws();
    let path: string;
    if (w?.space) {
      const d = await call<{ repos: { repo: string; worktrees: { path: string }[] }[] }>(
        "repo.dashboard",
        { ws: w.space },
        60_000,
      );
      const mine = d.repos.find((r) => r.worktrees.some((x) => x.path === root));
      if (!mine) throw new Error("This repository is not in the open folder.");
      const r = await call<{ path: string }>(
        "repo.open",
        { ws: w.space, repo: mine.repo, branch, from },
        180_000,
      );
      path = r.path;
    } else
      path = (await call<{ path: string }>("git.worktree.add", { root, branch, from }, 120_000))
        .path;
    filesChanged();
    openView("git", { singleton: true, props: { root: path } });
    const inside = w?.space || (w?.root && path.startsWith(`${w.root}/`));
    notify({
      kind: "success",
      text: `${branch} is open in ${short(path)}.`,
      actions: inside ? undefined : [{ label: "Open the folder", run: () => openFolder(path) }],
    });
    return undefined;
  });
}

/** Set by the settings; asked each time, so a change counts at once. */
export async function branchRules(): Promise<BranchRules> {
  const s = await readSettings().catch(() => null);
  const git = s?.effective.git as Record<string, unknown> | undefined;
  return rulesFrom(git?.branch_rules ?? s?.effective["git.branch_rules"]);
}

/**
 * Ticket or title in, branch by the rules out, here or in its own worktree.
 * With `carry` it starts from where this folder is, so its work comes along.
 */
export async function startWork(root: string, carry = false) {
  const [rules, b] = await Promise.all([
    branchRules(),
    call<Branches>("git.branches", { root }).catch(() => null),
  ]);
  if (!b) return;
  const has = (n: string) =>
    b.local.some((x) => x.name === n) || b.remote.some((x) => x.name === n);
  const base = (from: string) =>
    [from && `origin/${from}`, from, b.default && `origin/${b.default}`, b.default].find(
      (n): n is string => !!n && has(n),
    );
  openPicker({
    title: `Start work in ${short(root)}`,
    placeholder: "Ticket and title, e.g. ABC-123 Show the price",
    asTyped: true,
    items: (q) => {
      const made = rules.kinds.map((k) => ({
        name: branchName(rules, k.name, q),
        from: carry ? undefined : base(k.from),
      }));
      const rows: PickItem[] = made.flatMap(({ name, from }) =>
        name
          ? [
              {
                id: name,
                label: name,
                description: `from ${from ?? "the current commit"}`,
                icon: "branch" as const,
                disabled: has(name),
                run: () => (carry ? inPlace(root, name) : where(root, name, from)),
              },
            ]
          : [],
      );
      if (!rows.length)
        rows.push({ id: "none", label: "Type a ticket or a title", disabled: true, run: () => {} });
      rows.push({
        id: "+rules",
        label: "Naming and branching rules…",
        icon: "settings",
        run: () => openRules(),
      });
      return rows;
    },
  });
}

function inPlace(root: string, name: string, from?: string) {
  if (!savedFirst(root)) return;
  void act(async () => {
    await call("git.branch.create", { root, name, from });
    switchBranch(root, name);
    return undefined;
  });
}

function where(root: string, name: string, from?: string) {
  ask(name, "Where do you want to work on it?", [
    {
      id: "tree",
      label: "In its own worktree",
      description: "a folder beside this one; nothing here changes",
      icon: "layers",
      run: () => void openWorktree(root, name, from),
    },
    {
      id: "here",
      label: "In this folder",
      description: "switches this folder to the new branch",
      icon: "folder",
      run: () => inPlace(root, name, from),
    },
  ]);
}

export function openRules() {
  openPicker({
    title: "Naming and branching rules",
    placeholder: "Start from one; change it in Settings, git.branch_rules",
    items: (q) =>
      PRESETS.filter((p) => match(q, p.label)).map((p) => ({
        id: p.id,
        label: p.label,
        description: `${p.rules.pattern}, protects ${p.rules.protected.join(", ")}`,
        icon: "branch" as const,
        run: () =>
          void savePref("git.branch_rules", p.rules).then(
            (ok) => ok && notify({ kind: "success", text: "The branch rules are set." }),
          ),
      })),
  });
}

interface Op {
  seq: number;
  ts: string;
  summary: string;
  undoable: number | boolean;
  undone_by: number | null;
}
/** What was done here, newest first; each can be taken back while that is safe. */
export async function openUndoList(root: string) {
  const list = await call<{ ops: Op[] }>("git.ops", { root, limit: 200 }).catch((e) => {
    notify({ kind: "error", text: said(e) });
    return null;
  });
  if (!list) return;
  openPicker({
    title: `Undo in ${short(root)}`,
    placeholder: list.ops.length ? "Choose what to take back" : "Nothing was done here yet",
    items: (q) =>
      list.ops
        .filter((o) => match(q, o.summary))
        .map((o) => ({
          id: String(o.seq),
          label: o.summary,
          description: `${o.undone_by ? "undone · " : o.undoable ? "" : "cannot be undone · "}${ago(o.ts)}`,
          icon: "commit" as const,
          disabled: !o.undoable || !!o.undone_by,
          run: () => savedFirst(root) && undo(root, o.seq),
        })),
  });
}

interface Walked {
  sha: string;
  action: string;
  date: string;
  subject: string;
  lost: boolean;
}
/** Commits that no branch holds any more, and where HEAD has been. */
export async function openLost(root: string) {
  const r = await call<{ entries: Walked[] }>("git.reflog", { root }).catch((e) => {
    notify({ kind: "error", text: said(e) });
    return null;
  });
  if (!r) return;
  openPicker({
    title: "Find a lost commit",
    asTyped: true,
    placeholder: "Words of its message",
    items: (q) =>
      [...r.entries]
        .sort((a, b) => Number(b.lost) - Number(a.lost))
        .filter((e) => match(q, e.subject) || e.sha.startsWith(q.trim()))
        .map((e) => ({
          id: e.sha,
          label: e.subject,
          description: `${e.action.split(":")[0]} · ${ago(e.date)} · ${e.sha.slice(0, 8)}`,
          icon: "commit" as const,
          group: e.lost ? "On no branch" : "Where you have been",
          run: () =>
            ask(e.subject, e.sha.slice(0, 8), [
              {
                id: "branch",
                label: "Make a branch of it",
                icon: "branch",
                run: () => newBranch(root, e.sha, e.sha.slice(0, 8)),
              },
              {
                id: "pick",
                label: "Bring it onto my branch",
                icon: "plus",
                run: () =>
                  change(root, "git.cherry_pick", { commits: [e.sha] }, `Brought “${e.subject}”.`),
              },
              {
                id: "show",
                label: "Show it",
                icon: "lens",
                run: () => openLog(root, e.sha),
              },
            ]),
        })),
  });
}

/** Local branches that the default branch holds completely. */
export function cleanUp(root: string, b: Branches) {
  const done = b.local.filter((x) => x.merged && !x.current && !x.worktree && x.name !== b.default);
  if (!done.length)
    return notify({ kind: "info", text: "No branch is finished: nothing to clean up." });
  ask(
    `Delete ${many(done.length, "merged branch", "merged branches")}?`,
    done
      .slice(0, 4)
      .map((x) => x.name)
      .join(", "),
    [
      {
        id: "go",
        label: "Delete them",
        description: `all of it is in ${b.default}; each can come back from the undo list`,
        icon: "trash",
        run: () =>
          void act(async () => {
            for (const x of done) await call("git.branch.delete", { root, name: x.name });
            return `Deleted ${done.length === 1 ? done[0]?.name : `${done.length} branches`}.`;
          }),
      },
    ],
  );
}

export interface Ghost {
  id: number;
  ws: string;
  repo: string;
  branch: string;
  ticket: string | null;
}
/** A checkout that was taken away comes back. */
export function bringBack(g: Ghost, after: () => unknown) {
  const bring = (mode: string) =>
    void act(async () => {
      await call("ghost.restore", { id: g.id, mode }, 180_000);
      await after();
      return `${g.repo} is back on ${g.branch}.`;
    });
  openPicker({
    title: `Bring back ${g.repo}`,
    placeholder: g.branch,
    items: () => [
      { id: "remote", label: "As the branch is on the server now", run: () => bring("remote") },
      {
        id: "remembered",
        label: "As it was here when removed",
        description: "on a new branch",
        run: () => bring("remembered"),
      },
      {
        id: "base",
        label: "Fresh from the default branch",
        description: "on a new branch",
        run: () => bring("base"),
      },
    ],
  });
}

/** Takes back what stopped half way; files already settled are named first. */
export const takeBack = (root: string) =>
  void act(async () => {
    const stop = async () => {
      await call("git.abort", { root, confirm: true }, 120_000);
      return "Everything is as it was before.";
    };
    const r = await call<Done & { will_lose?: { resolved_files?: string[] } }>("git.abort", {
      root,
    });
    const settled = r.will_lose?.resolved_files ?? [];
    if (!settled.length) return stop();
    ask("Take it all back?", `What was settled in ${settled.slice(0, 3).join(", ")} is lost`, [
      { id: "go", label: "Yes, back to how it was", icon: "trash", run: () => void act(stop) },
    ]);
    return undefined;
  });

/**
 * Push, pull and both in one step, the same from the top bar and the Changes
 * panel. Nothing here loses anything: a refused push says what is newer, a pull
 * that meets unsaved or uncommitted work stops before it, and commits of the
 * server are replaced only after one has read which.
 */
import { type Local, openBranches, short } from "../editor/branches";
import { copyText, savedFirst, startWork } from "../editor/gitActions";
import type { Status } from "../editor/gitStatus";
import { openConflicts } from "../editor/replay";
import { setFilesTick, setGitTick } from "../editor/state";
import { failed, remote, text } from "./access";
import { askConfirm } from "./confirm";
import { ask, doingOf, noteAsked, setDoing, settled, way } from "./gitNews";
import { commits, type Doing, inTheWay } from "./gitNext";
import { openGitTab } from "./gitTab";
import type { MenuEntry } from "./menu";
import { openNewPull } from "./newPull";
import { notify } from "./notify";
import { openPicker } from "./palette";
import { call } from "./rpc";

interface Reply {
  protected?: string;
  rejected?: boolean;
  blocked?: string;
  message?: string;
  up_to_date?: boolean;
  confirm_required?: boolean;
  will_lose?: { remote_commits?: { sha: string; author: string; subject: string }[] };
  stopped?: boolean;
  conflicts?: unknown[];
  changed?: boolean;
  seq?: number;
}

async function busy(root: string, what: string, job: () => Promise<void>): Promise<boolean> {
  if (doingOf(root)) return false;
  setDoing((all) => ({ ...all, [root]: what }));
  try {
    await job();
    return true;
  } catch (e) {
    failed(e);
    return false;
  } finally {
    setDoing(({ [root]: _, ...rest }) => rest);
    setGitTick((n) => n + 1);
  }
}
const statusOf = (root: string) => call<Status>("git.status", { root });

/** The branch rules ask before work goes straight to this branch. */
export const askProtected = (root: string, branch: string | null, verb: string, go: () => void) =>
  openPicker({
    title: `${verb} straight on ${branch}?`,
    placeholder: "The branch rules protect it",
    items: () => [
      {
        id: "work",
        label: "Start a branch for this work",
        description: "your changes come along",
        icon: "branch",
        run: () => void startWork(root, true),
      },
      { id: "go", label: `${verb} on ${branch} anyway`, icon: "check", run: go },
    ],
  });

/** The server went on: what comes first is said and done from here. */
function askNewer(s: Status, sure: boolean) {
  const n = s.behind;
  openPicker({
    title: `The server has ${n ? `${n} newer ${n === 1 ? "commit" : "commits"}` : "newer commits"} on ${s.branch}`,
    placeholder: "What is newer comes first, then yours can be pushed",
    items: () => [
      {
        id: "sync",
        label: "Pull, then push",
        description: way() === "merge" ? "merged with yours" : "yours go on top",
        icon: "check",
        run: () => void syncNow(s.root, sure),
      },
      { id: "pull", label: "Only pull", run: () => void pullNow(s.root) },
    ],
  });
}

async function push(root: string, sure: boolean, note = ""): Promise<void> {
  const r = await remote<Reply>(
    "git.push",
    { root, protected_ok: sure },
    () => void pushNow(root, sure),
  );
  const s = await statusOf(root);
  if (r.protected) return askProtected(root, s.branch, "Push", () => void pushNow(root, true));
  if (r.rejected) {
    // It knows better than what was fetched last: ask it, then say what is there.
    await ask(root);
    const now = await statusOf(root);
    if (now.rewritten) return askReplace(now, sure);
    return askNewer(now, sure);
  }
  if (r.blocked) throw new Error(`Not pushed: ${r.message ?? r.blocked}`);
  noteAsked(root);
  const { branch } = s;
  notify({
    kind: "success",
    text: r.up_to_date ? `${branch} was on the server already.` : `${note}Pushed ${branch}.`,
    actions: branch
      ? [{ label: "Pull request…", run: () => openNewPull(root, branch) }]
      : undefined,
  });
}

/** Commits of the server that yours replace are named before they go. */
async function askReplace(s: Status, sure: boolean) {
  const { root } = s;
  const send = (confirm: boolean) =>
    remote<Reply>(
      "git.push",
      { root, force: true, confirm, protected_ok: sure },
      () => void replaceNow(root),
    );
  const first = await send(false);
  if (first.protected)
    return askProtected(root, s.branch, "Push", () => void replaceNow(root, true));
  const lost = first.will_lose?.remote_commits ?? [];
  if (first.confirm_required) {
    const names = lost.slice(0, 3).map((c) => `“${c.subject}” by ${c.author}`);
    const more = lost.length > 3 ? ` and ${lost.length - 3} more` : "";
    const yes = await askConfirm({
      title: `Replace ${commits(lost.length)} of ${s.branch} on the server?`,
      body: `${names.join(", ")}${more} ${lost.length === 1 ? "goes" : "go"} from there; yours take the place`,
      action: "Replace with mine",
    });
    if (!yes) return;
  }
  const done = first.confirm_required ? await send(true) : first;
  if (done.rejected || done.blocked) throw new Error(`Not pushed: ${done.message ?? done.blocked}`);
  notify({ kind: "success", text: `${s.branch} on the server is now as yours.` });
}

/** Brings the server's commits in; false when it stopped on the way. */
async function pull(root: string): Promise<{ on: boolean; count: number; seq?: number }> {
  const before = await statusOf(root);
  if (!before.behind) return { on: true, count: 0 };
  // Uncommitted work is only set aside when commits have to be put on top.
  const mode = before.ahead ? way() : "ff";
  let r: Reply;
  try {
    r = await remote<Reply>("git.pull", { root, mode }, () => void pullNow(root));
  } catch (e) {
    const files = inTheWay(text(e));
    if (!files.length) throw e;
    const [first] = files;
    notify({
      kind: "error",
      text: `Not pulled: ${first}${files.length > 1 ? ` and ${files.length - 1} more` : ""} ${files.length > 1 ? "were" : "was"} changed here and on the server. Commit your changes first, then pull.`,
    });
    return { on: false, count: 0 };
  }
  setFilesTick((n) => n + 1);
  if (r.blocked) throw new Error(`Not pulled: ${r.message ?? r.blocked}`);
  if (r.stopped) {
    notify({
      kind: "info",
      text: `The server's commits clash with yours in ${r.conflicts?.length === 1 ? "one file" : "some files"}. Solve it, then go on; or take it back.`,
    });
    openConflicts(root);
    return { on: false, count: before.behind };
  }
  const after = await statusOf(root);
  if ((after.stashes ?? 0) > (before.stashes ?? 0)) {
    notify({
      kind: "error",
      text: "The commits are here, but your uncommitted changes clash with them. They are safe in a stash.",
      actions: [
        {
          label: "Show the stash",
          run: async () => (await import("../editor/branches")).openStashes(root),
        },
      ],
    });
    return { on: false, count: before.behind };
  }
  return { on: true, count: before.behind, seq: r.seq };
}

/** Asked aloud: a key that is missing is asked for, with its repairs. */
async function fetchNow(root: string, again: () => void) {
  // One look at a time: two would trip over each other.
  await settled(root);
  await remote("git.fetch", { root }, again);
  noteAsked(root);
}

export const pushNow = (root: string, sure = false) =>
  busy(root, "Pushing…", () => push(root, sure));
export const replaceNow = (root: string, sure = false) =>
  busy(root, "Pushing…", async () => askReplace(await statusOf(root), sure));
export const pullNow = async (root: string) =>
  savedFirst(root) &&
  busy(root, "Pulling…", async () => {
    await fetchNow(root, () => void pullNow(root));
    const { on, count, seq } = await pull(root);
    if (!on) return;
    notify({
      kind: "success",
      text: count
        ? `Pulled ${commits(count)} into ${short(root)}.`
        : `${short(root)} is up to date.`,
      actions: seq ? [{ label: "Undo", run: () => undoPull(root, seq) }] : undefined,
    });
  });
const undoPull = (root: string, seq: number) =>
  void busy(root, "Undoing…", async () => {
    await call("git.undo", { root, seq }, 60_000);
    setFilesTick((n) => n + 1);
  });
/** Gets what is newer, puts one's own on top and sends it. */
export const syncNow = async (root: string, sure = false) =>
  savedFirst(root) &&
  busy(root, "Syncing…", async () => {
    await fetchNow(root, () => void syncNow(root, sure));
    if ((await statusOf(root)).rewritten) return askReplace(await statusOf(root), sure);
    const { on, count } = await pull(root);
    if (!on) return;
    const now = await statusOf(root);
    const got = count ? `Pulled ${commits(count)}. ` : "";
    if (now.ahead || !now.upstream) return push(root, sure, got);
    notify({ kind: "success", text: `${got}${short(root)} is up to date.` });
  });
/** Where a branch is checked out: here, in a folder of its own, or nowhere. */
const placeOf = (root: string, b: Local) => (b.current ? root : b.worktree);
/** Gets what is newer for any branch, also one that is nowhere checked out: then no file changes. */
export function pullOf(root: string, b: Local) {
  const at = placeOf(root, b);
  if (at) return void pullNow(at);
  void busy(root, "Pulling…", async () => {
    await settled(root);
    const r = await remote<{ commits: number }>(
      "git.pull",
      { root, branch: b.name },
      () => void pullOf(root, b),
    );
    notify({
      kind: "success",
      text: r.commits ? `Pulled ${commits(r.commits)} into ${b.name}.` : `${b.name} is up to date.`,
    });
  });
}
/** Sends any branch without going to it. */
export function pushOf(root: string, b: Local, sure = false) {
  const at = placeOf(root, b);
  if (at) return void pushNow(at);
  void busy(root, "Pushing…", async () => {
    const r = await remote<Reply>(
      "git.push",
      { root, branch: b.name, protected_ok: sure },
      () => void pushOf(root, b, sure),
    );
    if (r.protected) {
      const yes = await askConfirm({
        title: `Push straight to ${b.name}?`,
        body: "The branch rules protect it",
        action: "Push",
      });
      if (yes) setTimeout(() => pushOf(root, b, true));
      return;
    }
    if (r.rejected)
      throw new Error(`Not pushed: the server has newer commits on ${b.name}. Pull it first.`);
    if (r.blocked) throw new Error(`Not pushed: ${r.message ?? r.blocked}`);
    notify({
      kind: "success",
      text: r.up_to_date ? `${b.name} was on the server already.` : `Pushed ${b.name}.`,
      actions: [{ label: "Pull request…", run: () => openNewPull(root, b.name) }],
    });
  });
}
/** Every branch of every server of it, also those that a narrow clone left out. */
export async function branchesNow(root: string, again: () => void) {
  let got: { updated: number; missed?: string[] } | undefined;
  await busy(root, "Fetching…", async () => {
    await settled(root);
    got = await remote("git.fetch", { root, all: true }, again);
    noteAsked(root);
  });
  return got;
}
/** Only looks what is new. */
export const lookNow = (root: string) =>
  busy(root, "Fetching…", async () => {
    await fetchNow(root, () => void lookNow(root));
    const s = await statusOf(root);
    notify({
      kind: "success",
      text: s.behind
        ? `The server has ${s.behind} newer ${s.behind === 1 ? "commit" : "commits"} on ${s.branch}.`
        : `Nothing newer on ${s.branch ?? short(root)}.`,
    });
  });

export const takeStep = (root: string, what: Doing): void =>
  void { publish: pushNow, push: pushNow, pull: pullNow, sync: syncNow, replace: replaceNow }[what](
    root,
  );

/** Every Git action of one repository: under its name in the top bar and behind its dots. */
export function gitMenu(s: Status, more: { panel?: () => void } = {}): MenuEntry[] {
  const { root } = s;
  const none = s.branch ? undefined : "No branch is checked out";
  const alone = none ?? (s.upstream ? undefined : "This branch is not on the server yet");
  const commands = () => import("./commands");
  return [
    { label: short(root), heading: true },
    ...(more.panel
      ? [
          {
            label: "Open Git panel",
            icon: "panelLeft" as const,
            meta: s.files.length ? `${s.files.length} changed` : undefined,
            run: more.panel,
          },
          "-" as const,
        ]
      : []),
    {
      label: "Ask Git…",
      icon: "agent",
      meta: "an agent does it",
      run: async () => (await import("./skills")).askGit(root),
    },
    "-",
    {
      label: "Sync",
      meta: "pull, then push",
      icon: "sync",
      disabled: !!alone,
      reason: alone,
      run: () => void syncNow(root),
    },
    {
      label: "Pull",
      icon: "arrowDown",
      meta: s.behind ? `${s.behind}` : undefined,
      disabled: !!alone,
      reason: alone,
      run: () => void pullNow(root),
    },
    {
      label: s.upstream || none ? "Push" : "Publish the branch",
      icon: "arrowUp",
      meta: s.ahead ? `${s.ahead}` : undefined,
      disabled: !!none,
      reason: none,
      run: () => void pushNow(root),
    },
    { label: "Fetch", icon: "reload", run: () => void lookNow(root) },
    "-",
    { label: "Branches…", icon: "branch", run: () => void openBranches(root) },
    {
      label: "New branch…",
      icon: "plus",
      run: async () => (await import("../editor/branches")).newBranch(root),
    },
    {
      label: "New pull request…",
      icon: "pull",
      run: () => void openNewPull(root, s.branch ?? undefined),
    },
    "-",
    {
      label: "History",
      icon: "commit",
      run: async () => (await import("../editor/branches")).openLog(root),
    },
    {
      label: "Shelve changes…",
      icon: "shelf",
      disabled: !s.files.length,
      reason: "Nothing is changed",
      run: async () => (await import("../editor/shelf")).putAside("shelf", root),
    },
    {
      label: "Stash changes…",
      icon: "layers",
      disabled: !s.files.length,
      reason: "Nothing is changed",
      run: async () => (await import("../editor/shelf")).putAside("stash", root),
    },
    { label: "Shelf", icon: "shelf", run: () => openGitTab("shelf") },
    { label: "Stashes", icon: "layers", run: () => openGitTab("stash") },
    "-",
    {
      label: "Tags and worktrees",
      icon: "bookmark",
      run: async () => (await commands()).runCommand("git.page"),
    },
    {
      label: "Pull requests",
      icon: "pull",
      run: async () => (await commands()).runCommand("pulls.list"),
    },
    {
      label: "Undo a Git action…",
      icon: "back",
      run: async () => (await import("../editor/gitActions")).openUndoList(root),
    },
    { label: "Copy the path", icon: "copy", run: () => void copyText(root, "the path") },
  ];
}

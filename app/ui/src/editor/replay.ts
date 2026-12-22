/**
 * What stopped half way (a merge, rebase, cherry-pick or revert) and the
 * search for the commit that broke something: their state and their steps.
 */

import { createEffect, on } from "solid-js";
import { openView, uid } from "../core/layout";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { act, type Branches, type Reply } from "./branches";
import { told } from "./gitActions";
import { filesTick, gitTick, setGitTick } from "./state";

export interface Marked {
  sha: string;
  subject: string;
  verdict: string;
}
export interface Bisect {
  from: string | null;
  marks: Marked[];
  first_bad: Marked | null;
  possible: Marked[];
  left: number | null;
  steps: number | null;
  at: string | null;
}
export interface RepoState {
  state: string | null;
  head: string | null;
  branch: string | null;
  previous_branch: string | null;
  detached_only: { subject: string }[];
  conflicts: string[];
  todo: string[];
  done: string[];
  stopped_at: string | null;
  stopped_subject: string | null;
  can_split: boolean;
  bisect: Bisect | null;
}
export type Stopped = Reply &
  Partial<RepoState> & {
    message?: string;
    blocked?: string;
    stopped?: boolean;
  };

export const stateOf = (root: string) => call<RepoState>("git.state", { root });
/** Starting values for loaders, so a page never blanks while one reads. */
export const empty = <T>() => ({ initialValue: undefined as T | undefined });
export type StateAt = { root: string; at: RepoState };
/** The state with whose it is: right after a switch the last one is another repository's. */
export const stateAt = async (root: string): Promise<StateAt> => ({
  root,
  at: await stateOf(root),
});
/**
 * Notices what git did elsewhere, such as in a terminal: when files change or
 * the window comes back, the state is read again and a new one tells the views.
 */
export function noticeOutside(shown: () => StateAt | undefined) {
  createEffect(
    on(
      filesTick,
      () => {
        const was = shown();
        if (!was || document.visibilityState !== "visible") return;
        void stateOf(was.root)
          .then((now) => {
            if (shown() === was && JSON.stringify(now) !== JSON.stringify(was.at))
              setGitTick(gitTick() + 1);
          })
          .catch(() => {});
      },
      { defer: true },
    ),
  );
}
export const openConflicts = (root: string, file = "") =>
  openView("conflicts", { singleton: true, where: "main", props: { root, file } });
export const openRebase = (root: string, onto: string, name: string) =>
  openView("rebase", { singleton: true, where: "main", props: { root, onto, name } });

/** The commits that are not on the server yet; without that branch, those since the main one. */
export const rebaseMine = (root: string) =>
  act(async () => {
    const b = await call<Branches>("git.branches", { root });
    const here = b.local.find((x) => x.current);
    if (!here) throw new Error("Switch to a branch first.");
    const main = b.default && b.default !== here.name ? b.default : "";
    const from = here.upstream || main;
    if (!from) throw new Error("Choose the commit to start after in the Git log.");
    openRebase(root, from, from);
    return undefined;
  });

/** After a step: true when it stopped in a clash, which is then on screen. */
export function clashed(root: string, r: { conflicts?: unknown[] }): boolean {
  if (!r.conflicts?.length) return false;
  openConflicts(root);
  return true;
}

/** `git.continue` or `git.skip`, on to the next clash or the end. */
const step = (root: string, cmd: "git.continue" | "git.skip") =>
  act(async () => {
    const r = await call<Stopped>(cmd, { root }, 120_000);
    if (r.blocked) throw new Error(`Not done: ${r.message ?? r.blocked}`);
    if (clashed(root, r)) return undefined;
    if (r.stopped) return "Stopped at the next commit you asked for.";
    told(root, r, "Finished: the branch is as you asked.");
    return undefined;
  });
export const goOn = (root: string) => void step(root, "git.continue");

export const skipCommit = (root: string, subject: string) =>
  openPicker({
    title: "Leave this commit out?",
    placeholder: `“${subject}” will not be on the branch`,
    items: () => [
      { id: "go", label: "Leave it out and go on", run: () => void step(root, "git.skip") },
    ],
  });

export const splitCommit = (root: string) =>
  void act(async () => {
    await call("git.rebase.split", { root });
    openView("changes", { singleton: true });
    return "The commit is apart. Commit its files in parts, then go on.";
  });

export const startBisect = (root: string, good: string) =>
  void act(async () => {
    await call("git.bisect.start", { root, good }, 60_000);
    return undefined;
  });
export const markBisect = (root: string, verdict: "good" | "bad" | "skip") =>
  void act(async () => {
    await call("git.bisect.mark", { root, verdict }, 60_000);
    return undefined;
  });
export const stopBisect = (root: string) =>
  void act(async () => {
    await call("git.bisect.stop", { root }, 60_000);
    return "Back where you were.";
  });

/** A terminal in `root` that runs one command; the person sees it and can stop it. */
export function runInTerminal(root: string, title: string, command: string) {
  openView("terminal", {
    props: { title, key: uid(), cwd: root, run: command },
    where: "bottom",
  });
}

/** Lets a command judge each commit: it passes on a good one and fails on a bad one. */
export const bisectByTest = (root: string) =>
  openPicker({
    title: "Which command fails when it is broken?",
    placeholder: "Such as ./gradlew test --tests OrderTest",
    asTyped: true,
    items: (q: string) => {
      const cmd = q.trim();
      return cmd
        ? [
            {
              id: "go",
              label: `git bisect run ${cmd}`,
              description: "runs in a terminal, commit by commit",
              icon: "terminal" as const,
              run: () => runInTerminal(root, "Bisect", `git bisect run ${cmd}`),
            },
          ]
        : [];
    },
  });

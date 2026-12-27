/**
 * Where a repository stands with its server, in words, and the one thing to do
 * next. The top bar, the Changes panel and its commit box all say the same.
 */
import { BUILD, type Status } from "../editor/gitStatus";

export type Doing = "publish" | "push" | "pull" | "sync" | "replace";
export interface Step {
  do: Doing;
  /** On the button. */
  label: string;
  /** What it will do, before it is done. */
  title: string;
}
type Standing = Pick<Status, "branch" | "upstream" | "ahead" | "behind"> &
  Partial<Pick<Status, "state" | "rewritten" | "gone" | "remote">>;

/** The sign of each, wherever it is offered. */
export const STEP_ICON = {
  pull: "arrowDown",
  push: "arrowUp",
  publish: "arrowUp",
  replace: "arrowUp",
  sync: "sync",
} as const;

export const commits = (n: number) => `${n} ${n === 1 ? "commit" : "commits"}`;

/** Whether there is a server to pull from or push to. */
export const pressable = (s: Standing) => !!s.branch && !s.state && !s.gone && s.remote !== false;

/** What to do with the server; nothing while a merge is half way or no branch is there. */
export function nextStep(s: Standing): Step | undefined {
  if (!pressable(s)) return undefined;
  if (!s.upstream)
    return { do: "publish", label: "Publish", title: `Put ${s.branch} on the server` };
  if (s.ahead && s.behind) {
    if (s.rewritten)
      return {
        do: "replace",
        label: "Replace…",
        title: `You changed commits that are on the server already: yours can take their place`,
      };
    return {
      do: "sync",
      label: `Sync ↓${s.behind} ↑${s.ahead}`,
      title: `Pull ${commits(s.behind)} first, then push yours (${s.ahead})`,
    };
  }
  if (s.behind)
    return {
      do: "pull",
      label: `Pull ${s.behind}`,
      title: `The server has ${s.behind} newer ${s.behind === 1 ? "commit" : "commits"}: get them`,
    };
  if (s.ahead)
    return {
      do: "push",
      label: `Push ${s.ahead}`,
      title: `Send ${commits(s.ahead)} to the server`,
    };
  return undefined;
}

/** The same in a line of quiet words. */
export function standing(s: Standing): string {
  if (s.state) return `${s.state} half way`;
  if (!s.branch) return "at a commit, not on a branch";
  if (s.remote === false) return "has no server";
  if (!s.upstream) return "Not published";
  if (s.gone) return "its branch on the server was removed";
  if (s.rewritten && s.ahead && s.behind) return "not as on the server: you changed its commits";
  if (s.behind && s.ahead) return `${s.behind} to pull, ${s.ahead} to push`;
  if (s.behind) return `${s.behind} to pull`;
  if (s.ahead) return `${s.ahead} to push`;
  return "Up to date";
}

/** Files that are work: not what a build left behind. */
export const work = (s: Pick<Status, "files">) =>
  s.files.filter((f) => !(f.untracked && BUILD.test(f.path)));

/** What to do from here, for the line over the commit box. */
export function hint(
  s: Status,
  at: { ticked: number; message: boolean; amend: boolean; mayNot?: string | null },
): string {
  if (s.files.some((f) => f.conflicted)) return "Solve the files in conflict first.";
  const next = nextStep(s);
  if (!at.amend && !work(s).length && !at.ticked) {
    if (next && next.do !== "pull" && at.mayNot) return `Everything is committed. ${at.mayNot}`;
    if (next?.do === "push") return `Everything is committed: ${s.ahead} to push.`;
    if (next?.do === "publish") return `${s.branch} is not on the server yet.`;
    if (next?.do === "pull" || next?.do === "sync") return `${next.title}.`;
    if (next) return `${next.title}.`;
    return "Nothing to commit or to push.";
  }
  if (!at.ticked && !at.amend) return "Tick files for this commit.";
  const files = `${at.ticked} ${at.ticked === 1 ? "file" : "files"}`;
  if (!at.message) return `${files} ticked: say what changed.`;
  if (s.behind && !s.rewritten)
    return `${files} ready. The server has ${commits(s.behind)} more: they come first when you push.`;
  return at.amend ? "Changes the last commit." : `${files} ready to commit.`;
}

/** The files that kept Git from pulling, from what it said. */
export function inTheWay(said: string): string[] {
  const lines = said.split("\n");
  const from = lines.findIndex((l) => /would be overwritten by/.test(l));
  if (from < 0) return [];
  const list: string[] = [];
  for (const l of lines.slice(from + 1)) {
    if (!/^\s+\S/.test(l)) break;
    list.push(l.trim());
  }
  return list;
}

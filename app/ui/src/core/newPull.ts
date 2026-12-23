/** What a new pull request starts from: its branch, its base and its first words. */
import type { Branches, Local } from "../editor/branches";
import { type BranchRules, readWork } from "../editor/branchTree";
import { openView } from "./layout";

/** The branch meant when none was named: this folder's, or the newest own one with work in it. */
export function branchOf(b: Branches, named?: string): Local | undefined {
  const at = (n: string | undefined) => b.local.find((x) => x.name === n);
  const here = b.local.find((x) => x.current);
  const own = b.local.find((x) => x.mine && !x.merged && x.name !== b.default);
  return at(named) ?? (here && here.name !== b.default ? here : (own ?? here));
}

/** Where a branch goes: what the rules start its kind from, if the server has it. */
export function baseOf(
  branch: string,
  rules: BranchRules,
  onServer: string[],
  usual: string | null | undefined,
): string {
  const kind = rules.kinds.find((k) => k.from && branch.startsWith(`${k.name}/`));
  const from = kind?.from.replace(/^origin\//, "");
  if (from && from !== branch && onServer.includes(from)) return from;
  return usual ?? "";
}

/** `feature/ABC-12-fix-the-price` as `ABC-12 Fix the price`. */
export function titleOf(branch: string): string {
  const { ticket, title } = readWork(branch.split("/").pop() ?? branch);
  const words = title.replace(/[-_]+/g, " ").trim();
  const said = words.charAt(0).toUpperCase() + words.slice(1);
  return [ticket, said].filter(Boolean).join(" ");
}

/** The first words: of the one commit, or of the branch; the template comes after them. */
export function firstWords(
  branch: string,
  commits: { subject: string }[],
  message: string,
  template: string,
): { title: string; body: string } {
  const [one] = commits;
  const alone = commits.length === 1 && one;
  const more = alone
    ? message.split("\n").slice(1).join("\n").trim()
    : template
      ? ""
      : // Oldest first, as they are read.
        [...commits]
          .reverse()
          .map((c) => `- ${c.subject}`)
          .join("\n");
  return {
    title: alone ? one.subject : titleOf(branch),
    body: [more, template.trim()].filter(Boolean).join("\n\n"),
  };
}

export const openNewPull = (root: string, branch?: string) =>
  openView("newpull", {
    props: { root, ...(branch ? { branch } : {}), title: "New pull request" },
  });

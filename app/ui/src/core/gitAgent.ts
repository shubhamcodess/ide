/** The steps of a plan for Git (ADR-0106, ADR-0119), as an agent asks to run them. */

export interface Step {
  title: string;
  about: string[];
  shown: string[];
  command: string;
  destructive: boolean;
  lasting: boolean;
  status: "pending" | "running" | "done" | "stopped" | "failed" | "skipped";
}

/** What one should know before the yes; one mark at most. */
export const markOf = (s: Step) =>
  s.lasting
    ? "Cannot be undone"
    : !s.destructive
      ? ""
      : s.command === "git.branch.delete"
        ? "Deletes"
        : "Rewrites history";

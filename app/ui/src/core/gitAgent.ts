/**
 * Git by one's own words (ADR-0106). The daemon makes the plan and runs its
 * steps; here is what is known of each repository's plan. It is kept outside
 * of the view, so a plan goes on when the view is closed.
 */
import { createStore, reconcile } from "solid-js/store";
import { setGitTick } from "../editor/state";
import { isRefusal, refused } from "./access";
import { gitAgent } from "./agentPrefs";
import { writersFor } from "./commitAgent";
import { openView } from "./layout";
import { call } from "./rpc";

export interface Step {
  title: string;
  about: string[];
  shown: string[];
  command: string;
  destructive: boolean;
  lasting: boolean;
  status: "pending" | "running" | "done" | "stopped" | "failed" | "skipped";
}
interface Lost {
  sha?: string;
  subject?: string;
}
export interface Stop {
  kind: "conflicts" | "clashes" | "rejected" | "confirm_required" | "blocked" | "failed";
  conflicts?: unknown[] | null;
  message?: string | null;
  details?: {
    message?: string;
    protected?: unknown;
    will_lose?: { remote_commits?: Lost[]; commits?: Lost[] };
  };
}
export interface Plan {
  id: string;
  root: string;
  summary: string;
  branch: string | null;
  steps: Step[];
  state: "proposed" | "confirmed" | "stopped" | "done" | "cancelled" | "failed";
  next: number;
  stop: Stop | null;
  by: string | null;
  note: string | null;
}
export interface Goal {
  goal: string;
  onto?: string;
  branch?: string;
}
interface Work {
  /** What is typed. */
  words: string;
  busy: "" | "thinking" | "running";
  /** Pause after the step that runs. */
  halt: boolean;
  /** Run what is left, not one step only. */
  toEnd: boolean;
  /** What the agent said in place of a plan. */
  says: string;
  /** Why no plan came, or a call was refused. */
  fault: string;
  plan: Plan | null;
}
const NONE: Work = {
  words: "",
  busy: "",
  halt: false,
  toEnd: true,
  says: "",
  fault: "",
  plan: null,
};
const [works, setWorks] = createStore<Record<string, Work>>({});
export const workOf = (root: string): Work => works[root] ?? NONE;
const put = (root: string, w: Partial<Work>) => {
  if (!works[root]) setWorks(root, { ...NONE });
  const { plan, ...rest } = w;
  setWorks(root, rest);
  // A step that did not change keeps its row.
  if (plan !== undefined) setWorks(root, "plan", reconcile(plan, { key: null, merge: true }));
};
export const setWords = (root: string, words: string) => put(root, { words });

const said = (e: unknown) => (e instanceof Error ? e.message : String(e));
/** Longer than the daemon waits for an agent, twice over: goals, then commits. */
const THINK = 400_000;
const STEP = 600_000;

/** Who understands one's words here, the first one unless another is picked. */
export const readersFor = (root: string) => writersFor(root, gitAgent());

export const openGitAgent = (root: string) =>
  openView("gitask", { singleton: true, where: "left", props: { root } });

/** A plan that is not over is there again after a restart of the window. */
export async function look(root: string) {
  if (works[root]) return;
  put(root, {});
  try {
    const { plans } = await call<{ plans: { plan: string; root: string; state: string }[] }>(
      "ai.git.plans",
      {},
    );
    const open = plans.find(
      (p) => p.root === root && ["confirmed", "stopped", "failed"].includes(p.state),
    );
    if (!open || workOf(root).plan || workOf(root).busy) return;
    put(root, { plan: await call<Plan>("ai.git.show", { plan: open.plan }) });
  } catch {
    // Without the list one begins anew.
  }
}

type Answer = Plan | { says: string } | { stopped: true };

/** Asks for a plan. Nothing runs by this. */
export async function plan(root: string, ask: { say: string } | { goals: Goal[] }, agent?: string) {
  if (workOf(root).busy) return;
  const before = workOf(root).plan;
  put(root, { busy: "thinking", says: "", fault: "", plan: null });
  try {
    // One that waited gives way, so it does not come back later.
    if (before && ["proposed", "confirmed"].includes(before.state))
      await call("ai.git.cancel", { plan: before.id });
    const a = await call<Answer>("ai.git.plan", { root, ...ask, agent }, THINK);
    if ("says" in a) put(root, { says: a.says });
    else if ("steps" in a) put(root, { plan: a });
  } catch (e) {
    put(root, { fault: said(e) });
  }
  put(root, { busy: "" });
}
export const stopThinking = (root: string) => call("ai.git.stop", { root }).catch(() => undefined);

/** One call that moves the plan; its new state is read also when it failed. */
async function move(root: string, id: string, command: string, more: object = {}) {
  try {
    const p = await call<Plan>(command, { plan: id, ...more }, STEP);
    put(root, { plan: p, fault: "" });
  } catch (e) {
    const p = await call<Plan>("ai.git.show", { plan: id }).catch(() => null);
    if (p) put(root, { plan: p });
    // What a step said is told at the step already.
    if (p?.state !== "failed" || p.stop?.message == null) put(root, { fault: said(e) });
  }
  setGitTick((n) => n + 1);
}

async function onward(root: string, id: string, first?: () => Promise<void>) {
  if (workOf(root).busy) return;
  put(root, { busy: "running", halt: false, fault: "" });
  await first?.();
  const w = () => workOf(root);
  const free = () => w().plan?.state === "confirmed" && !w().fault;
  // After a stop that one answered, one step at a time waits again.
  if (!first || w().toEnd)
    do {
      if (!free()) break;
      await move(root, id, "ai.git.step");
    } while (w().toEnd && !w().halt);
  put(root, { busy: "", halt: false });
}

/** The yes, and then all of it or the first step. */
export async function run(root: string, toEnd: boolean) {
  const p = workOf(root).plan;
  if (!p || workOf(root).busy) return;
  put(root, { toEnd });
  if (p.state === "proposed") {
    await move(root, p.id, "ai.git.confirm");
    if (workOf(root).fault) return;
  }
  await onward(root, p.id);
}
export const pause = (root: string) => put(root, { halt: true });

/** Goes on after a stop; `confirm` is the yes to what the step asked. */
export function goOn(root: string, confirm = false) {
  const p = workOf(root).plan;
  if (p) void onward(root, p.id, () => move(root, p.id, "ai.git.continue", { confirm }));
}

/** Nothing more of it runs. A plan nobody said yes to is only put away. */
export async function drop(root: string) {
  const p = workOf(root).plan;
  if (!p || workOf(root).busy) return;
  const over = ["done", "cancelled"].includes(p.state);
  if (!over) await move(root, p.id, "ai.git.cancel");
  if (over || p.state === "proposed") put(root, { plan: null, fault: "" });
}

/** The way out of a refused key: its repairs, then the step again. */
export function repairStop(root: string) {
  const d = workOf(root).plan?.stop?.details;
  if (isRefusal(d)) refused(d, { root }, () => goOn(root));
}
export const canRepair = (s: Stop) => isRefusal(s.details);

const many = (n: number, one: string) => `${n} ${n === 1 ? one : `${one}s`}`;
/** Why it waits, in words, and what would be lost. */
export function stopText(s: Stop): { text: string; lost: string[] } {
  const lose = s.details?.will_lose;
  const lost = (lose?.remote_commits ?? lose?.commits ?? []).map((c) => c.subject ?? c.sha ?? "");
  const n = s.conflicts?.length ?? 0;
  switch (s.kind) {
    case "conflicts":
    case "clashes":
      return {
        text: n ? `${many(n, "file")} ${n === 1 ? "clashes" : "clash"}.` : "Files clash.",
        lost,
      };
    case "rejected":
      return { text: "The server has newer commits, so it did not take the push.", lost };
    case "confirm_required":
      if (s.details?.protected)
        return { text: "This branch is protected. Do it all the same?", lost };
      return {
        text: lose?.remote_commits
          ? `The server would lose ${many(lost.length, "commit")}:`
          : lost.length
            ? `${many(lost.length, "commit")} would be on no branch any more:`
            : "Something would be lost by this.",
        lost,
      };
    case "blocked":
      return { text: s.details?.message ?? "A rule does not allow it.", lost };
    default:
      return { text: s.message ?? "It did not work.", lost };
  }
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

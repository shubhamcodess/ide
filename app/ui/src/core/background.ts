/** Work the daemon does on the side: reading libraries, compiling, tests; each can be stopped. */
import { createMemo, createRoot, createSignal } from "solid-js";
import { notify } from "./notify";
import { call, subscribe } from "./rpc";

interface Process {
  id: string;
  kind: string;
  state: string;
  running_ms?: number | null;
  cwd?: string | null;
}
export interface Job {
  id: string;
  /** What it does, as a sentence would begin. */
  text: string;
  project: string;
  since: number;
  /** For work that is no process of its own. */
  stop?: () => void;
}

const WORDS: [RegExp, string][] = [
  [/\.build\.classpath-/, "Reading the libraries"],
  [/\.run\..*\.compile$/, "Compiling"],
  [/\.tests\.coverage/, "Reading the coverage"],
  [/\.tests\./, "Running tests"],
  [/\.containers\./, "Asking the container engine"],
];
/** The jobs of a process list, the longest running first. */
export const jobsOf = (list: Process[], now: number): Job[] =>
  list
    .filter((p) => p.kind === "job" && p.running_ms != null)
    .map((p) => ({
      id: p.id,
      text: WORDS.find(([at]) => at.test(p.id))?.[1] ?? "Working",
      project: p.cwd?.split(/[\\/]/).filter(Boolean).pop() ?? "",
      since: now - (p.running_ms ?? 0),
    }))
    .sort((a, b) => a.since - b.since);

const [processes, setJobs] = createSignal<Job[]>([]);
/** Work inside the daemon, such as an export of rows; whoever began it keeps this current. */
export const [others, setOthers] = createSignal<Job[]>([]);
export const jobs = createRoot(() => createMemo(() => [...others(), ...processes()]));
/** The list over the status line. */
export const [showJobs, setShowJobs] = createSignal(false);
const [tick, setTick] = createSignal(0);
/** Worth a place in the status line: short ones would only flicker. */
const SHOWN_AFTER_MS = 1500;
export const longJobs = createRoot(() =>
  createMemo(() => {
    tick();
    return jobs().filter((j) => Date.now() - j.since >= SHOWN_AFTER_MS);
  }),
);

export async function refreshJobs() {
  setJobs(jobsOf(await call<Process[]>("process.list"), Date.now()));
  if (processes().length) setTimeout(() => setTick((n) => n + 1), SHOWN_AFTER_MS + 50);
}
let watching = false;
let soon: ReturnType<typeof setTimeout> | undefined;
export function watchJobs() {
  if (watching) return;
  watching = true;
  void refreshJobs().catch(() => undefined);
  void subscribe(["process."], () => {
    clearTimeout(soon);
    soon = setTimeout(() => void refreshJobs().catch(() => undefined), 150);
  }).catch(() => {
    watching = false;
  });
}
export async function stopJob(j: Job) {
  if (j.stop) return j.stop();
  try {
    await call("process.stop", { id: j.id }, 40_000);
  } catch (e) {
    notify({ kind: "error", text: `Not stopped: ${e instanceof Error ? e.message : e}` });
  }
  void refreshJobs().catch(() => undefined);
}

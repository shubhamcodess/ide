/** What was asked in terminals, for the list of what agents did (ADR-0110). */
import { createSignal } from "solid-js";
import { type Deed, lasted } from "./agentText";
import { call, subscribe } from "./rpc";

export interface TermAsk {
  ask: string;
  at: number;
  ms: number;
  agent: string;
  /** Its name; empty for the usual one of the account. */
  model: string;
  root: string;
  say: string;
  output: boolean;
  command: string;
  about: string;
  says: string;
  failed: boolean;
  stopped: boolean;
  /** The line that was run in the end. */
  ran: string | null;
}
const [asked, setAsked] = createSignal<TermAsk[]>([]);

export { asked };

let watched = 0;
const load = () =>
  call<{ asked: TermAsk[] }>("ai.terminal.past", {}).then(
    (r) => setAsked(r.asked),
    () => undefined,
  );
/** While somebody looks at the list; returns how to stop. */
export function watchAsked(): () => void {
  watched++;
  void load();
  const off = subscribe(["ai.terminal.asked"], () => void load());
  return () => {
    watched--;
    void off.then((stop) => stop()).catch(() => undefined);
  };
}
/** The person ran what stood on the line. */
export function noteRan(ask: string, line: string) {
  void call("ai.terminal.ran", { ask, line }).then(
    () => (watched ? load() : undefined),
    () => undefined,
  );
}

/** How much code was suggested since the start, and by whom. */
export type Suggested = Record<string, { shown: number; taken: number }>;
export const suggestedCode = () =>
  call<{ paces: Suggested }>("ai.suggest.state", {}).then((s) => s.paces);

/** What came of it, in a word or two. */
export function endOf(a: TermAsk): string {
  if (a.failed) return "failed";
  if (a.stopped) return "stopped";
  if (!a.command) return "answered in words";
  if (a.ran === null) return "not run";
  return a.ran === a.command ? "run" : "changed, then run";
}

/** As a row beside what sessions did. */
export const deedOf = (a: TermAsk): Deed => ({
  id: a.ask,
  chat: "",
  at: a.at,
  sort: "terminal",
  bad: a.failed,
  live: false,
  verb: "Terminal",
  about: a.command ? `${a.say}  →  ${a.command}` : a.say,
  code: false,
  note: [endOf(a), a.ms >= 1000 ? lasted(a.ms) : ""].filter(Boolean).join(", "),
  asked: a,
  step: {
    n: 0,
    rev: 0,
    at: a.at,
    until: a.at + a.ms,
    kind: "did",
    call: a.ask,
    title: a.say,
    tool: "execute",
    status: a.failed ? "failed" : "completed",
    files: [],
    out: [],
  },
});

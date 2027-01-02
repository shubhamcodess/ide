/** What was said in earlier sessions, of all agents (ADR-0145). */
import { createSignal } from "solid-js";
import { addPieces, openSession, session } from "./agents";
import { notify } from "./notify";
import { call } from "./rpc";

/** Words of the person and what came of them, where some words stand. */
export interface Place {
  chat: string;
  title: string;
  agent: string;
  root: string;
  /** The step with the person's words. */
  n: number;
  at: number;
  asked: string;
  says: string;
  files: string[];
}

const [places, setPlaces] = createSignal<Place[]>([]);
/** The words they were found for; empty while nothing is looked for. */
const [lookedFor, setLookedFor] = createSignal("");

export { lookedFor, places };

/** Fewer letters say nothing. */
const LEAST = 3;
let turn = 0;
let soon: ReturnType<typeof setTimeout> | undefined;
/** Looks while one types, a moment after the last key. */
export function lookFor(words: string) {
  const mine = ++turn;
  clearTimeout(soon);
  const q = words.trim();
  if (q.length < LEAST) {
    setPlaces([]);
    setLookedFor("");
    return;
  }
  soon = setTimeout(() => {
    call<{ found: Place[] }>("ai.chat.find", { words: q }, 30_000).then(
      (r) => {
        if (mine !== turn) return;
        setPlaces(r.found);
        setLookedFor(q);
      },
      (e) => {
        if (mine !== turn) return;
        setPlaces([]);
        setLookedFor("");
        notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
      },
    );
  }, 200);
}

/** Where a session is to be opened; it goes there when its steps have come. */
export const [goal, setGoal] = createSignal<{ chat: string; n: number }>();
export function goToPlace(chat: string, n: number) {
  if (!session(chat)) {
    notify({ kind: "info", text: "This session is not kept any more." });
    return;
  }
  setGoal({ chat, n });
  openSession(chat);
}

/** What was said there goes along with the next message. */
export async function sendAlong(p: Place) {
  const r = await call<{ text: string | null }>("ai.chat.said", { chat: p.chat, n: p.n }, 30_000);
  if (!r.text) return;
  const title = `From a session: ${p.title || p.asked}`;
  addPieces([{ title: title.slice(0, 80), text: r.text }]);
}

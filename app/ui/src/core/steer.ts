/**
 * The window by voice (northstar U7m, a trial). One microphone and two states:
 * while one steers, words are orders; while one writes, they go into the box of
 * the agent, and an order counts only when it is said alone after a pause.
 * The words become orders by rule (steerRules.ts); no model chooses.
 */
import { createEffect, createRoot, createSignal, on } from "solid-js";
import { ws } from "./layout";
import { call } from "./rpc";
import { act, base, forget, type Result, seenNow } from "./steerActs";
import {
  APART_MS,
  alone,
  due,
  foldersOf,
  type Order,
  PAUSE_MS,
  type Parsed,
  parse,
  type Spot,
} from "./steerRules";
import { setSteering, steering } from "./steerShown";
import {
  begin,
  beginning,
  cancel,
  type Found,
  finish,
  type Heard,
  type Into,
  offered,
  setOffered,
  setSteers,
  talking,
  turnTo,
} from "./voice";

/** What the microphone hears belongs to the bar and to no session. */
export const STEER = "window";

const [writes, setWrites] = createSignal(false);
const [heard, setHeard] = createSignal("");
/** What came of the last sentence, step by step. */
const [did, setDid] = createSignal<Result[]>([]);
const [choices, setChoices] = createSignal<Spot[]>([]);
const [undos, setUndos] = createSignal<(() => unknown)[]>([]);

export { choices, did, heard, writes };
export const canUndo = () => undos().length > 0;

/** What a sentence still wanted when it had to ask. */
let rest: { order: Order; after: Order[] } | undefined;
let files: string[] = [];
let folders: string[] = [];
let known = false;

async function readNames() {
  known = false;
  const root = base();
  try {
    const r = await call<{ files: { root: string; path: string }[] }>("search.files", {
      query: "",
      roots: ws()?.root ? [ws()?.root] : undefined,
      limit: 20_000,
    });
    files = r.files
      .map((f) => `${f.root.replace(/[\\/]+$/, "")}/${f.path}`)
      .filter((p) => p.startsWith(`${root}/`))
      .map((p) => p.slice(root.length + 1));
  } catch {
    // Without the index there is still what the tree shows.
    files = [];
  }
  folders = foldersOf(files);
  known = true;
}
const seen = () => seenNow(files, folders, choices().length);

const put = (r: Result) => {
  setDid((all) => [...all, r]);
  if (r.undo) setUndos((all) => [...all.slice(-19), r.undo as () => unknown]);
};

async function run(orders: Order[]) {
  for (const [i, o] of orders.entries()) {
    if (o.what === "undo") {
      await undoLast();
      continue;
    }
    if (o.what === "quit") return void finish();
    if (o.what === "pick") {
      const s = choices()[(o.n ?? 0) - 1];
      if (!s) return put({ text: `There is no number ${o.n}`, bad: true });
      return pick(s, orders.slice(i + 1));
    }
    const r = await act(o, seen(), { write: writeIn, send: sendSeen });
    if (r.ask) {
      rest = { order: o, after: orders.slice(i + 1) };
      setChoices(r.ask);
      return;
    }
    put(r);
    if (r.bad) return;
  }
}
/** One of those that stand there with a number. */
export async function pick(s: Spot, more: Order[] = []) {
  const r = rest;
  drop();
  if (!r) return;
  put(await act({ ...r.order, name: undefined }, seen(), { write: writeIn, send: sendSeen }, s));
  await run([...r.after, ...more]);
}
export function drop() {
  rest = undefined;
  setChoices([]);
}
export async function undoLast() {
  const f = undos().at(-1);
  if (!f) return put({ text: "There is nothing to take back", bad: true });
  setUndos((all) => all.slice(0, -1));
  await f();
  setDid([{ text: "Taken back" }]);
}

function done(p: Parsed): () => unknown {
  return () => {
    setDid([]);
    if (!p.orders.some((o) => o.what === "pick")) drop();
    if (p.lost.length) return put({ text: `Not understood: ${p.lost.join(", ")}`, bad: true });
    return run(p.orders);
  };
}

/** Words are orders. */
function orders(): Into {
  let text = "";
  return {
    id: STEER,
    roots: ws()?.root ? [ws()?.root as string] : [],
    expects: ["files panel", "agent panel", "microphone", "expand", "collapse", "scroll", "line"],
    read: () => ({ text, from: text.length, to: text.length }),
    write: (t) => {
      text = t;
    },
    found: () => undefined,
    send: () => undefined,
    heard: (h: Heard, end) => {
      if (h.text) setHeard(h.text);
      if (!h.text.trim() || !known || (h.quiet_ms < PAUSE_MS && !end)) return undefined;
      const p = parse(h.text, seen());
      return due(p, h.quiet_ms, end) ? { keep: "", after: done(p) } : undefined;
    },
  };
}

/** The message one has just seen written; "send" is for this one only. */
let written: { box: () => Into; text: string } | undefined;

/** Words go into a box, until "stop" or "send" is said alone. */
function writeIn(box: () => Into): Result {
  let before = "";
  const to = box();
  const named = new Map<string, Found>();
  const into: Into = {
    ...to,
    heard: (h, end) => {
      setHeard(h.text);
      for (const f of h.files) named.set(f.path, f);
      // Begun anew, as the text was changed by hand.
      if (!h.text) before = "";
      const o = h.quiet_ms >= PAUSE_MS || end ? alone(before, h.text) : undefined;
      if (h.quiet_ms >= APART_MS) before = h.text;
      if (!o) return undefined;
      return {
        keep: o.keep,
        after: async () => {
          to.found([...named.values()], h.lines);
          const text = to.read().text;
          written = text.trim() ? { box, text } : undefined;
          steer();
          setDid([{ text: written ? "Written. Say send, or go on" : "Nothing was written" }]);
          if (o.what !== "send" || !written) return;
          // The files that were named are on their way into the box.
          await new Promise((r) => setTimeout(r, 300));
          setDid([sendSeen()]);
        },
      };
    },
  };
  written = undefined;
  if (!turnTo(into)) return { text: "The microphone is closed", bad: true };
  setWrites(true);
  setHeard("");
  return { text: "Speak your message, then say stop" };
}
function steer() {
  setWrites(false);
  setHeard("");
  turnTo(orders());
}
/** Sends what one has just seen written, and nothing else. */
function sendSeen(): Result {
  const w = written;
  written = undefined;
  if (!w) return { text: "Nothing to send: write a message first", bad: true };
  if (w.box().read().text !== w.text)
    return { text: "The message was changed. Send it by hand", bad: true };
  w.box().send();
  return { text: "Sent to the agent" };
}

let away: ReturnType<typeof setTimeout> | undefined;
export async function start() {
  clearTimeout(away);
  if (!ws()) return;
  // One was talking to an agent: that ends first.
  if (talking() !== undefined) await finish();
  written = undefined;
  forget();
  drop();
  setUndos([]);
  setDid([]);
  setHeard("");
  setWrites(false);
  setSteering(true);
  setSteers((into) => void put(writeIn(() => into)));
  void readNames();
  await begin(orders());
  // Not begun: it says why, or offers the model.
  if (talking() === undefined && offered()?.at !== STEER) end();
}
export function end() {
  clearTimeout(away);
  setSteers(undefined);
  drop();
  if (talking() !== undefined) cancel();
  if (offered()?.at === STEER) setOffered(undefined);
  setSteering(false);
}
createRoot(() =>
  createEffect(
    on(talking, (now, was) => {
      if (now !== undefined || was === undefined || !steering()) return;
      setSteers(undefined);
      setWrites(false);
      // What came of the last words can still be read.
      clearTimeout(away);
      away = setTimeout(() => talking() === undefined && !choices().length && end(), 4000);
    }),
  ),
);

/** A short press begins or ends; a long one lasts as long as it is held. */
export function byKey() {
  if (beginning()) return;
  if (steering() && talking() !== undefined) return void finish();
  void start();
  const pressed = performance.now();
  const up = () => {
    window.removeEventListener("keyup", up, true);
    if (performance.now() - pressed > 600 && steering()) void finish();
  };
  window.addEventListener("keyup", up, true);
}

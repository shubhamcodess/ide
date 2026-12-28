/**
 * Talking instead of typing (ADR-0128). The microphone is heard here, the words
 * are found by the daemon on this computer, and stand in the box while one speaks.
 */
import { createSignal } from "solid-js";
import { voiceSet } from "./agentPrefs";
import { chime, readyToSound } from "./chime";
import ear from "./ear.worklet.js?url&no-inline";
import { notify } from "./notify";
import { call } from "./rpc";
import { base64, join, loud, RATE, Slower, size } from "./voiceText";

export interface Pack {
  id: string;
  use: "listen" | "read";
  title: string;
  about: string;
  licence: string;
  licence_url: string;
  english: boolean;
  bytes: number;
  missing: number;
  here: boolean;
  from: string | null;
}
interface Chosen {
  id: string;
  own: boolean;
  ready: boolean;
  trouble: string | null;
}
export interface VoiceState {
  on: boolean;
  /** There is an engine for this computer. */
  can: boolean;
  listen: Chosen;
  read: Chosen;
  packs: Pack[];
  voices: string[];
  getting: { id: string; done: number; total: number; error: string | null; over: boolean } | null;
}
export interface Found {
  path: string;
  said: string;
  lines: [number, number] | null;
}
export interface Heard {
  text: string;
  files: Found[];
  lines: [number, number] | null;
  quiet_ms: number;
}
/** The box one talks into. */
export interface Into {
  /** The session. */
  id: string;
  roots: string[];
  read: () => { text: string; from: number; to: number };
  write: (text: string, at: number) => void;
  /** What was named: files, and lines of one or of the open file. */
  found: (files: Found[], lines: [number, number] | null) => void;
  /** After a silence, when it is set to send by itself. */
  send: () => void;
  /** Words the recogniser should expect, besides the names of the project. */
  expects?: string[];
  /**
   * For orders (northstar U7m): told of all that is heard. When it answers, only `keep`
   * stays of what was said, and `after` is done before more is heard.
   */
  heard?: (h: Heard, end: boolean) => { keep: string; after: () => unknown } | undefined;
}
/** The boxes of the sessions on screen, by session. */
export const boxes = new Map<string, () => Into>();

const [state, setState] = createSignal<VoiceState>();

export { state as voiceState };

/** The session one talks into; "" is a new one. */
const [talking, setTalking] = createSignal<string>();

export { talking };
export const [beginning, setBeginning] = createSignal(false);
/** How loud one is, from 0 to 1; each time it was heard anew, also when it stayed the same. */
export const [level, setLevel] = createSignal(0, { equals: false });
/** Since when it is heard. */
export const [since, setSince] = createSignal<number>();
/** Which use of the voice waits to be fetched, asked for in which session. */
export const [offered, setOffered] = createSignal<{ use: "listen" | "read"; at: string }>();

/** By a key: a short press begins or ends, a long one lasts as long as it is held. */
export const [keyTick, setKeyTick] = createSignal(0);
export function byKey(open: () => void) {
  if (now) return void finish();
  open();
  const pressed = performance.now();
  const up = () => {
    window.removeEventListener("keyup", up, true);
    if (performance.now() - pressed > 600) void finish();
  };
  window.addEventListener("keyup", up, true);
  requestAnimationFrame(() => setKeyTick((n) => n + 1));
}

const say = (e: unknown): void => {
  notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
};

let watch: ReturnType<typeof setTimeout> | undefined;
export async function look(): Promise<VoiceState | undefined> {
  try {
    const s = await call<VoiceState>("voice.state", {});
    setState(s);
    clearTimeout(watch);
    if (s.getting && !s.getting.over) watch = setTimeout(() => void look(), 400);
    return s;
  } catch (e) {
    say(e);
  }
}
export const packOf = (use: "listen" | "read", s = state()): Pack | undefined =>
  s?.packs.find((p) => p.id === s[use].id);
/** What one fetches for a use: a model of ours, or the engine for one's own. */
export async function get(id: string) {
  try {
    await call("voice.get", { id });
  } catch (e) {
    say(e);
  }
  await look();
}
export const halt = () => call("voice.halt", {}).then(look, say);
export async function drop(id: string) {
  try {
    await call("voice.remove", { id });
  } catch (e) {
    say(e);
  }
  await look();
}
/** How far it is, in words. */
export function progress(s = state()): string {
  const g = s?.getting;
  if (!g || g.over) return "";
  return `${size(g.done)} of ${size(g.total)}`;
}

/** Whether it can begin; else says what is missing, where one asked. */
export async function ready(use: "listen" | "read", at: string): Promise<boolean> {
  const s = await look();
  if (!s) return false;
  if (s[use].ready) {
    setOffered(undefined);
    return true;
  }
  if (!s.can || (s[use].own && !s[use].trouble?.includes("engine is not")))
    say(s[use].trouble ?? "The voice is not there");
  else setOffered({ use, at });
  return false;
}

class Talk {
  private id?: number;
  private sound?: AudioContext;
  private mic?: MediaStream;
  private slow?: Slower;
  private waits: Int16Array<ArrayBuffer>[] = [];
  private before = "";
  private after = "";
  /** What stands in the box since the last answer. */
  private wrote = "";
  private fresh = false;
  private over = false;
  private gone = false;
  private last?: Heard;
  private files = new Map<string, Found>();
  private turn?: Promise<void>;
  constructor(private into: Into) {
    this.base();
  }
  private base() {
    const { text, from, to } = this.into.read();
    this.before = text.slice(0, from);
    this.after = text.slice(to);
    this.wrote = text;
  }
  async begin() {
    // What is said while the model is loaded is kept.
    const model = call<{ id: number }>(
      "voice.open",
      { roots: this.into.roots, expects: this.into.expects },
      60_000,
    );
    model.catch(() => undefined);
    if (!navigator.mediaDevices?.getUserMedia)
      throw new Error("This window cannot use a microphone.");
    const which = voiceSet().microphone;
    this.mic = await navigator.mediaDevices
      .getUserMedia({
        audio: {
          channelCount: 1,
          echoCancellation: true,
          noiseSuppression: true,
          autoGainControl: true,
          ...(which ? { deviceId: { ideal: which } } : {}),
        },
      })
      .catch((e: DOMException) => {
        throw new Error(
          e.name === "NotAllowedError"
            ? "The microphone is not allowed. Allow it for this app in the system settings, under Privacy, Microphone."
            : e.name === "NotFoundError"
              ? "There is no microphone."
              : `The microphone does not start: ${e.message}`,
        );
      });
    if (this.gone) return this.close();
    const sound = new AudioContext();
    this.sound = sound;
    this.slow = new Slower(sound.sampleRate);
    await sound.audioWorklet.addModule(ear);
    const from = sound.createMediaStreamSource(this.mic);
    const node = new AudioWorkletNode(sound, "ear", { numberOfOutputs: 0 });
    node.port.onmessage = (e: MessageEvent<Float32Array>) => {
      if (this.over || !this.slow) return;
      setLevel(loud(e.data));
      this.waits.push(this.slow.more(e.data));
      this.pump();
    };
    from.connect(node);
    // Not waited for: where a page may not begin sound by itself, it never answers.
    void sound.resume().catch(() => undefined);
    // Now, not at the click: from here on nothing that is said is lost.
    setSince(Date.now());
    chime("listen");
    this.id = (await model).id;
    this.pump();
  }
  /** What is said from now on goes somewhere else. */
  turnTo(into: Into) {
    this.into = into;
    this.files.clear();
    this.last = undefined;
    this.base();
    this.fresh = true;
  }
  private pump() {
    if (this.turn || this.id === undefined || this.gone) return;
    const n = this.waits.reduce((a, w) => a + w.length, 0);
    if (n < RATE / 5) return;
    this.turn = this.hear(false)
      .catch((e) => {
        say(e);
        void cancel();
      })
      .finally(() => {
        this.turn = undefined;
        this.pump();
      });
  }
  private async hear(end: boolean) {
    const n = this.waits.reduce((a, w) => a + w.length, 0);
    const all = new Int16Array(n);
    let at = 0;
    for (const w of this.waits) {
      all.set(w, at);
      at += w.length;
    }
    this.waits = [];
    // Changed by hand: that is the person's now, and what is said goes on after it.
    if (this.into.read().text !== this.wrote) {
      this.base();
      this.fresh = true;
    }
    const fresh = this.fresh;
    this.fresh = false;
    const h = await call<Heard>(
      "voice.hear",
      { id: this.id, pcm: base64(new Uint8Array(all.buffer)), end, fresh },
      30_000,
    );
    if (this.gone) return;
    for (const f of h.files) this.files.set(f.path, f);
    this.last = h;
    if (this.into.read().text !== this.wrote) return;
    const now = join(this.before, h.text, this.after);
    if (now.text !== this.wrote) {
      this.wrote = now.text;
      this.into.write(now.text, now.at);
    }
    if (this.into.heard) {
      const did = this.into.heard(h, end);
      if (!did) return;
      const left = join(this.before, did.keep, this.after);
      this.into.write(left.text, left.at);
      this.base();
      this.fresh = true;
      await did.after();
      return;
    }
    const rest = voiceSet().send_after;
    if (!end && rest > 0 && h.text && h.quiet_ms >= rest * 1000)
      void finish().then(() => this.into.send());
  }
  private close() {
    for (const t of this.mic?.getTracks() ?? []) t.stop();
    void this.sound?.close().catch(() => undefined);
    this.mic = undefined;
    this.sound = undefined;
  }
  /** Hears what is left, and names the files. */
  async finish() {
    this.over = true;
    this.close();
    while (this.turn) await this.turn;
    if (this.id !== undefined && !this.gone) {
      await this.hear(true);
      this.into.found([...this.files.values()], this.last?.lines ?? null);
    }
  }
  cancel() {
    this.gone = true;
    this.over = true;
    this.close();
    if (this.id !== undefined) void call("voice.shut", { id: this.id }).catch(() => undefined);
  }
}

let now: Talk | undefined;
let ending: Promise<void> | undefined;

/** While one steers, the button in a box says where one writes now. */
let steers: ((into: Into) => void) | undefined;
export const setSteers = (f: typeof steers) => {
  steers = f;
};
/** The microphone stays open and what is said goes elsewhere; false when it is closed. */
export function turnTo(into: Into): boolean {
  if (!now) return false;
  now.turnTo(into);
  setTalking(into.id);
  return true;
}

export async function begin(into: Into) {
  if (now && steers) return steers(into);
  if (now || beginning()) return;
  setBeginning(true);
  readyToSound();
  try {
    if (!(await ready("listen", into.id))) return;
    void import("./aloud").then((a) => a.hush());
    const t = new Talk(into);
    now = t;
    setTalking(into.id);
    await t.begin();
  } catch (e) {
    if (now) {
      cancel();
      say(e);
    }
  } finally {
    setBeginning(false);
  }
}
function closed() {
  setLevel(0);
  if (since() !== undefined) chime("done");
  setSince(undefined);
}
/** Ends it; the words stay. Resolves when the last of them is there. */
export function finish(): Promise<void> {
  const t = now;
  if (!t) return ending ?? Promise.resolve();
  now = undefined;
  closed();
  const last = t
    .finish()
    .catch(say)
    .finally(() => {
      ending = undefined;
      if (!now) setTalking(undefined);
    });
  ending = last;
  return last;
}
/** Stops at once; what stands in the box stays. */
export function cancel() {
  now?.cancel();
  now = undefined;
  closed();
  setTalking(undefined);
}

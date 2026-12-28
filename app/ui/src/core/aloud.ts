/** Reads an answer aloud (ADR-0128): sentence by sentence, the next one made ready meanwhile. */
import { createSignal } from "solid-js";
import { voiceSet } from "./agentPrefs";
import { chime, readyToSound } from "./chime";
import { notify } from "./notify";
import { call } from "./rpc";
import { cancel, ready, talking } from "./voice";

/** What is read now, by the name the button gave it. */
const [reading, setReading] = createSignal<string>();

export { reading };

let player: HTMLAudioElement | undefined;
let turn = 0;

export function hush() {
  turn++;
  player?.pause();
  setReading(undefined);
}

async function made(text: string): Promise<string> {
  const r = await call<{ wav: string }>("voice.say", { text }, 60_000);
  const b = Uint8Array.from(atob(r.wav), (c) => c.charCodeAt(0));
  return URL.createObjectURL(new Blob([b], { type: "audio/wav" }));
}
const played = (a: HTMLAudioElement, mine: number) =>
  new Promise<void>((done, fail) => {
    a.onended = () => done();
    a.onpause = () => mine !== turn && done();
    a.onerror = () => fail(new Error("The sound cannot be played."));
    a.play().catch(fail);
  });

/** `chat` is where it is offered to fetch the voice, if it is not there. */
export async function readAloud(key: string, text: string, chat: string) {
  if (reading() === key) {
    hush();
    return chime("stop");
  }
  hush();
  readyToSound();
  const mine = turn;
  setReading(key);
  let next: Promise<string> | undefined;
  try {
    if (!(await ready("read", chat)) || mine !== turn) return;
    if (talking() !== undefined) cancel();
    chime("read");
    const { pieces } = await call<{ pieces: string[] }>("voice.pieces", { text });
    player ??= new Audio();
    for (let i = 0; i < pieces.length && mine === turn; i++) {
      const url = await (next ?? made(pieces[i] ?? ""));
      const more = pieces[i + 1];
      next = more ? made(more) : undefined;
      next?.catch(() => undefined);
      try {
        if (mine !== turn) break;
        player.src = url;
        player.preservesPitch = true;
        player.playbackRate = voiceSet().speed;
        await played(player, mine);
      } finally {
        URL.revokeObjectURL(url);
      }
    }
  } catch (e) {
    if (mine === turn) notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
  } finally {
    void next?.then(URL.revokeObjectURL, () => undefined);
    if (mine === turn) setReading(undefined);
  }
}

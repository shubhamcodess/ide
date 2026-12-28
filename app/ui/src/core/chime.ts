/**
 * Short sounds of the app's own, made as they are played: that the microphone
 * is open or closed, that reading aloud begins or stops (ADR-0132), that a long
 * turn is done (ADR-0133).
 */
import { voiceSet } from "./agentPrefs";

export type Chime = "listen" | "done" | "read" | "stop" | "over";
/** Tones after one another, in Hz: up is open, down is closed; reading is lower and softer. */
export const TONES: Record<Chime, readonly number[]> = {
  listen: [587, 880],
  done: [880, 587],
  read: [392, 523],
  stop: [523, 392],
  /** An agent that was at work for long is done. */
  over: [523, 659, 784],
};
const EACH = 0.075;
const LOUD = 0.09;

let sound: AudioContext | undefined;
let rest: ReturnType<typeof setTimeout> | undefined;

/**
 * With the click or key itself: later a window may not begin a sound. `asked`
 * is for a sound the person chose on its own, whatever they set for talking.
 */
export function readyToSound(asked = false) {
  if (!asked && !voiceSet().sounds) return;
  try {
    sound ??= new AudioContext();
    void sound.resume().catch(() => undefined);
    clearTimeout(rest);
    rest = setTimeout(() => void sound?.suspend().catch(() => undefined), 1500);
  } catch {
    // Without a sound device all else goes on.
  }
}

export function chime(which: Chime, asked = false) {
  if (!asked && !voiceSet().sounds) return;
  readyToSound(asked);
  const s = sound;
  if (!s) return;
  const begins = s.currentTime + 0.01;
  TONES[which].forEach((hz, i) => {
    const at = begins + i * EACH;
    const tone = s.createOscillator();
    const loud = s.createGain();
    tone.type = "sine";
    tone.frequency.value = hz;
    // Swells and fades: a plain cut would click.
    loud.gain.setValueAtTime(0, at);
    loud.gain.linearRampToValueAtTime(LOUD, at + 0.012);
    loud.gain.exponentialRampToValueAtTime(0.0001, at + EACH * 2);
    tone.connect(loud).connect(s.destination);
    tone.start(at);
    tone.stop(at + EACH * 2);
  });
}

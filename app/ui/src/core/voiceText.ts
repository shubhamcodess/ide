/** What talking needs and can be tried without a microphone (ADR-0128). */

/** The recogniser hears 16 000 numbers a second. */
export const RATE = 16_000;

/** Words that begin a sentence and are small in the middle of one. */
const SMALL =
  /^(The|A|An|And|But|Or|So|In|On|At|Of|To|For|From|With|By|Then|Also|It|Its|This|That|These|Those|There|If|When|While|Where|Why|What|How|Which|Is|Are|Was|Do|Does|Can|Could|Should|Would|Please|Add|Use|Make|Rename|Open|Look|Run|Write|Fix|Change|Remove|Create|Check|Explain|Find|Refactor|Not|No|Yes|Only|All|My|Our|Your|We|You)\b/;

/** Puts what is said between what was there; `at` is where the words end. */
export function join(before: string, said: string, after: string) {
  const inside = /[^\s.!?:;][ \t]*$/.test(before);
  const words = inside
    ? said.replace(SMALL, (w) => w.toLowerCase())
    : said.replace(/^[a-z]/, (c) => (/^[a-z]+(\s|$)/.test(said) ? c.toUpperCase() : c));
  const left = words && before && !/\s$/.test(before) ? " " : "";
  const right = words && after && !/^[\s.,;:!?)]/.test(after) ? " " : "";
  const upTo = before + left + words;
  return { text: upTo + right + after, at: upTo.length };
}

/** From the rate of the microphone to {@link RATE}, without the hiss of a plain cut. */
export class Slower {
  private rest = new Float32Array(0);
  /** Where the next number is read, in the rest. */
  private at = 0;
  private readonly step: number;
  private readonly wide: number;
  constructor(from: number) {
    this.step = from / RATE;
    this.wide = Math.ceil(Math.max(1, this.step) * 8);
    this.at = this.wide;
    this.rest = new Float32Array(this.wide);
  }
  more(sound: Float32Array): Int16Array<ArrayBuffer> {
    const all = new Float32Array(this.rest.length + sound.length);
    all.set(this.rest);
    all.set(sound, this.rest.length);
    const n = Math.max(0, Math.floor((all.length - this.wide - 1 - this.at) / this.step) + 1);
    const out = new Int16Array(n);
    const cut = Math.min(1, 1 / this.step);
    for (let i = 0; i < n; i++) {
      const mid = this.at + i * this.step;
      const from = Math.ceil(mid - this.wide);
      let sum = 0;
      let weight = 0;
      for (let j = from; j <= mid + this.wide; j++) {
        const x = j - mid;
        const y = Math.PI * x * cut;
        const w =
          (x === 0 ? 1 : Math.sin(y) / y) * (0.5 + 0.5 * Math.cos((Math.PI * x) / this.wide));
        sum += w * (all[j] ?? 0);
        weight += w;
      }
      out[i] = Math.round(Math.max(-1, Math.min(1, sum / weight)) * 32767);
    }
    const next = this.at + n * this.step;
    const drop = Math.max(0, Math.floor(next) - this.wide);
    this.rest = all.slice(drop);
    this.at = next - drop;
    return out;
  }
}

/** Bytes as base64, in parts: a call with too many arguments fails. */
export function base64(b: Uint8Array): string {
  let s = "";
  for (let i = 0; i < b.length; i += 8192) s += String.fromCharCode(...b.subarray(i, i + 8192));
  return btoa(s);
}

/** How loud it is, from 0 to 1, as one sees it best. */
export function loud(sound: Float32Array): number {
  let sum = 0;
  for (const x of sound) sum += x * x;
  const db = 20 * Math.log10(Math.sqrt(sum / Math.max(1, sound.length)) + 1e-6);
  return Math.max(0, Math.min(1, (db + 55) / 40));
}

export const size = (bytes: number) =>
  bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`;

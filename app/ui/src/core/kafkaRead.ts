/**
 * Reading a topic: what is asked, what came, going on from there and following
 * what is new. A read outlives a look at another part of the window; at most a
 * few are kept, and one that nobody looks at does not go on by itself.
 */
import { type Accessor, createRoot, createSignal, type Setter } from "solid-js";
import { createStore, type SetStoreFunction } from "solid-js/store";
import { ask, type Cluster, message, timeOf } from "./kafka";
import { uid } from "./layout";
import { call } from "./rpc";

export interface Msg {
  partition: number;
  offset: number;
  timestamp: number | null;
  key: string | null;
  key_format: string;
  value: string | null;
  value_format: string;
  headers: { key: string; value: string }[];
  size: number;
  schema_id?: number;
  key_schema_id?: number;
  note?: string;
}
export type Start = "latest" | "beginning" | "end" | "offset" | "timestamp";
export interface Question {
  from: Start;
  /** The offset or the time, as typed. */
  at: string;
  /** Empty for all. */
  partition: string;
  limit: number;
  key_format: string;
  value_format: string;
  text: string;
  key: string;
  value: string;
  header: string;
  path: string;
  equals: string;
  regex: boolean;
  same_case: boolean;
}
interface Answer {
  messages: Msg[];
  matched: number;
  scanned: number;
  reached_end: boolean;
  timed_out: boolean;
  stopped: boolean;
  full: boolean;
  partitions: { partition: number; next: number; high: number }[];
  export: string | null;
}
export interface Told {
  scanned: number;
  /** Why it is over; null while more can be read. */
  end: boolean;
  stopped: boolean;
  timedOut: boolean;
  full: boolean;
  dropped: number;
}

export const FORMATS = [
  { value: "auto", label: "Automatic" },
  { value: "json", label: "JSON" },
  { value: "string", label: "Text" },
  { value: "avro", label: "Avro" },
  { value: "json-schema", label: "JSON Schema" },
  { value: "bytes", label: "Bytes (base64)" },
];
/** As many rows as are kept while following; the oldest go first. */
export const KEPT = 5000;
const WAIT_MS = 15_000;
const FOLLOW_MS = 20_000;
/** After a stop the answer has this long to bring what was read already. */
const GRACE_MS = 1500;

export const idOf = (m: Pick<Msg, "partition" | "offset">) => `${m.partition}:${m.offset}`;
export const blank = (): Question => ({
  from: "latest",
  at: "",
  partition: "",
  limit: 100,
  key_format: "auto",
  value_format: "auto",
  text: "",
  key: "",
  value: "",
  header: "",
  path: "",
  equals: "",
  regex: false,
  same_case: false,
});
export const filtered = (q: Question) =>
  !!(q.text || q.key || q.value || q.header || q.path.trim());
/** Those behind the button, which stays lit while one is set. */
export const morefilters = (q: Question) =>
  !!(
    q.key ||
    q.value ||
    q.header ||
    q.path ||
    q.key_format !== "auto" ||
    q.value_format !== "auto"
  );

/** What the daemon is asked; a text says what is wrong with the question. */
export function paramsOf(q: Question, now = Date.now()): Record<string, unknown> | string {
  const p: Record<string, unknown> = {
    from: q.from,
    limit: q.limit,
    text: true,
    key_format: q.key_format,
    value_format: q.value_format,
  };
  if (q.partition) p.partitions = [Number(q.partition)];
  if (q.from === "offset") {
    if (!/^\d+$/.test(q.at.trim())) return "Type the offset to begin at, a number.";
    p.offset = Number(q.at);
  }
  if (q.from === "timestamp") {
    const at = timeOf(q.at, now);
    if (at === null) return "Type a time like 15m, 2h, 09:30 or 2026-01-31 09:30.";
    p.timestamp = at;
  }
  const filter: Record<string, unknown> = {};
  for (const k of ["text", "key", "value", "header"] as const) if (q[k]) filter[k] = q[k];
  if (q.path.trim()) {
    filter.path = q.path.trim();
    if (q.equals) filter.equals = q.equals;
  }
  if (Object.keys(filter).length)
    p.filter = { ...filter, regex: q.regex, ignore_case: !q.same_case };
  return p;
}

export class Reader {
  readonly q: Question;
  readonly setQ: SetStoreFunction<Question>;
  readonly rows: Accessor<Msg[]>;
  readonly reading: Accessor<"" | "read" | "follow">;
  readonly error: Accessor<string>;
  readonly told: Accessor<Told | null>;
  readonly chosen: Accessor<string>;
  readonly choose: Setter<string>;
  private readonly setRows: Setter<Msg[]>;
  private readonly setReading: Setter<"" | "read" | "follow">;
  private readonly setError: Setter<string>;
  private readonly setTold: Setter<Told | null>;
  private turn = 0;
  private id = "";
  private next: Record<string, number> = {};
  /** Whether someone looks: following waits while nobody does. */
  seen = () => true;

  constructor(
    readonly cluster: Cluster,
    readonly topic: string,
  ) {
    [this.q, this.setQ] = createStore(blank());
    [this.rows, this.setRows] = createSignal<Msg[]>([]);
    [this.reading, this.setReading] = createSignal<"" | "read" | "follow">("");
    [this.error, this.setError] = createSignal("");
    [this.told, this.setTold] = createSignal<Told | null>(null);
    [this.chosen, this.choose] = createSignal("");
  }

  private consume(params: object, wait: number) {
    this.id = uid() + uid();
    return ask<Answer>(
      this.cluster,
      "kafka.consume",
      { topic: this.topic, read: this.id, wait_ms: wait, ...params },
      wait + 60_000,
    );
  }
  private take(a: Answer, more: boolean) {
    const all = more ? [...this.rows(), ...a.messages] : a.messages;
    const dropped = Math.max(0, all.length - KEPT);
    this.next = Object.fromEntries(a.partitions.map((p) => [p.partition, p.next]));
    const was = more ? this.told() : null;
    this.setRows(dropped ? all.slice(dropped) : all);
    this.setTold({
      scanned: (was?.scanned ?? 0) + a.scanned,
      end: a.reached_end,
      stopped: a.stopped,
      timedOut: a.timed_out,
      full: a.full,
      dropped: (was?.dropped ?? 0) + dropped,
    });
  }

  /** Reads as asked; `more` goes on after what is shown. */
  async read(more = false) {
    if (this.reading()) return;
    const p = paramsOf(this.q);
    if (typeof p === "string") return this.setError(p);
    if (this.q.from === "end" && !more) {
      this.setRows([]);
      this.setTold(null);
      this.next = {};
      return this.follow();
    }
    const mine = ++this.turn;
    this.setError("");
    this.setReading("read");
    if (!more) this.choose("");
    try {
      const a = await this.consume(more ? { ...p, from: "next", next: this.next } : p, WAIT_MS);
      if (mine === this.turn) this.take(a, more);
    } catch (e) {
      if (mine === this.turn) {
        if (!more) this.setRows([]);
        this.setError(message(e));
      }
    } finally {
      if (mine === this.turn) this.setReading("");
    }
  }

  /** Shows what is new as it comes, after what is there already. */
  async follow() {
    if (this.reading()) return;
    const p = paramsOf({ ...this.q, from: "end" });
    if (typeof p === "string") return;
    const mine = ++this.turn;
    this.setError("");
    this.setReading("follow");
    try {
      while (mine === this.turn) {
        if (!this.seen()) {
          await new Promise((r) => setTimeout(r, 1000));
          continue;
        }
        const on = Object.keys(this.next).length > 0;
        const a = await this.consume(
          { ...p, limit: 500, follow: true, ...(on ? { from: "next", next: this.next } : {}) },
          FOLLOW_MS,
        );
        if (mine !== this.turn) return;
        this.take(a, true);
        if (a.stopped) break;
      }
    } catch (e) {
      if (mine === this.turn) this.setError(message(e));
    } finally {
      if (mine === this.turn) this.setReading("");
    }
  }

  /** Over at once; what was read until now is shown when it comes in time. */
  stop() {
    if (!this.reading()) return;
    const mine = this.turn;
    void call("kafka.consume.stop", { read: this.id }).catch(() => undefined);
    setTimeout(() => {
      if (mine !== this.turn || !this.reading()) return;
      this.turn++;
      this.setReading("");
    }, GRACE_MS);
  }

  /** The same question again, written to a file with every byte. */
  async export(): Promise<{ file: string; messages: number } | string> {
    const p = paramsOf(this.q);
    if (typeof p === "string") return p;
    const a = await ask<Answer>(
      this.cluster,
      "kafka.consume",
      { topic: this.topic, wait_ms: 60_000, ...p, limit: KEPT, export: true },
      150_000,
    );
    return { file: a.export ?? "", messages: a.messages.length };
  }
}

const OPEN = 6;
const readers = new Map<string, { reader: Reader; end: () => void }>();
/** The read of a topic, as it was left. */
export function readerOf(c: Cluster, topic: string): Reader {
  const key = `${c.ws}\n${c.name}\n${c.bootstrap.join()}\n${topic}`;
  let one = readers.get(key);
  readers.delete(key);
  one ??= createRoot((end) => ({ reader: new Reader(c, topic), end }));
  readers.set(key, one);
  for (const [k, old] of readers) {
    if (readers.size <= OPEN) break;
    old.reader.stop();
    old.end();
    readers.delete(k);
  }
  return one.reader;
}

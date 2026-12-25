/** Messages as they are written: one draft for each topic, saved ones, and one taken from what was read. */
import { createSignal } from "solid-js";
import { createStore } from "solid-js/store";
import { type Pair, pair } from "./httpText";
import { type Cluster, place } from "./kafka";
import type { Msg } from "./kafkaRead";
import { call } from "./rpc";

export interface Draft {
  /** The saved one it comes from. */
  saved: string;
  key: string;
  key_format: string;
  value: string;
  value_format: string;
  headers: Pair[];
  partition: string;
  count: string;
}
/** A message that is kept: the name, where it goes, and the draft. */
export interface Saved {
  name: string;
  topic: string;
  cluster?: string;
  key?: string | null;
  value?: unknown;
  headers?: { key: string; value: string | null }[] | Record<string, string>;
  partition?: number;
  key_format?: string;
  value_format?: string;
}
export const NOTHING = "null";
const blank = (): Draft => ({
  saved: "",
  key: "",
  key_format: "string",
  value: "{\n  \n}",
  value_format: "json",
  headers: [],
  partition: "",
  count: "1",
});
const [drafts, setDrafts] = createStore<Record<string, Draft>>({});
const keyOf = (c: Pick<Cluster, "name">, topic: string) => `${place()}\n${c.name}\n${topic}`;
export function draftOf(c: Pick<Cluster, "name">, topic: string): Draft {
  const key = keyOf(c, topic);
  if (!drafts[key]) setDrafts(key, blank());
  return drafts[key] as Draft;
}
export const change = (c: Pick<Cluster, "name">, topic: string, d: Partial<Draft>) =>
  setDrafts(keyOf(c, topic), d);
export const fresh = (c: Pick<Cluster, "name">, topic: string) => change(c, topic, blank());

const FROM_READ: Record<string, string> = {
  json: "json",
  string: "string",
  avro: "avro",
  "json-schema": "json-schema",
};
/** What was read, as a draft: nothing in it is a placeholder, so nothing changes unseen. */
export function again(c: Pick<Cluster, "name">, topic: string, m: Msg) {
  const as = (v: string | null, format: string) =>
    v === null ? NOTHING : (FROM_READ[format] ?? "bytes");
  draftOf(c, topic);
  change(c, topic, {
    ...blank(),
    key: m.key ?? "",
    key_format: as(m.key, m.key_format),
    value: m.value ?? "",
    value_format: as(m.value, m.value_format),
    headers: m.headers.map((h) => pair(h.key, h.value)),
    partition: "",
  });
}
export function fromSaved(s: Saved): Draft {
  const text = (v: unknown) =>
    v == null ? "" : typeof v === "string" ? v : JSON.stringify(v, null, 2);
  const rows = Array.isArray(s.headers)
    ? s.headers.map((h) => pair(h.key, h.value ?? ""))
    : Object.entries(s.headers ?? {}).map(([k, v]) => pair(k, String(v)));
  return {
    ...blank(),
    saved: s.name,
    key: text(s.key),
    key_format: s.key == null ? NOTHING : (s.key_format ?? "string"),
    value: text(s.value),
    value_format:
      s.value == null
        ? NOTHING
        : !s.value_format || s.value_format === "auto"
          ? typeof s.value === "string"
            ? "string"
            : "json"
          : s.value_format,
    headers: rows,
    partition: s.partition == null ? "" : String(s.partition),
  };
}

/** What the daemon is sent; a text says what is wrong. An empty key is no key. */
export function messageOf(d: Draft): Omit<Saved, "name" | "topic"> | string {
  const none = (v: string, f: string) => f === NOTHING || v === "";
  if (d.partition && !/^\d+$/.test(d.partition)) return "Partition is a number.";
  if (d.value_format !== NOTHING && d.value.trim() === "" && d.value_format !== "string")
    return "Type a value, or choose “No value”.";
  return {
    key: none(d.key, d.key_format) ? null : d.key,
    key_format: d.key_format === NOTHING ? "string" : d.key_format,
    value: d.value_format === NOTHING ? null : d.value,
    value_format: d.value_format === NOTHING ? "string" : d.value_format,
    headers: d.headers
      .filter((h) => h.on && h.name.trim())
      .map((h) => ({ key: h.name.trim(), value: h.value })),
    ...(d.partition ? { partition: Number(d.partition) } : {}),
  };
}
/** Draft and saved one say the same. */
export const same = (d: Draft, s: Saved | undefined) =>
  !!s && JSON.stringify(messageOf(d)) === JSON.stringify(messageOf(fromSaved(s)));

const [saved, setSaved] = createSignal<Saved[]>([]);

export { saved };
export async function refreshSaved() {
  const at = place();
  const r = await call<{ collections: Saved[] }>("kafka.collection.list", { ws: at });
  if (at === place()) setSaved(r.collections);
}
export async function keep(name: string, topic: string, cluster: string, d: Draft) {
  const m = messageOf(d);
  if (typeof m === "string") throw new Error(m);
  await call("kafka.collection.save", {
    ws: place(),
    collection: { name, topic, cluster, ...m },
  });
  await refreshSaved();
}
export async function drop(name: string) {
  await call("kafka.collection.remove", { ws: place(), name });
  await refreshSaved();
}

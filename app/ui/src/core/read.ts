/**
 * Reads from the daemon that refresh in silence. Solid's own resources take the
 * whole panel out of the page while they read again; here what was read stays on
 * screen until the new answer is there, and only what differs in it changes.
 */
import { type Accessor, batch, createComputed, createSignal, on, onCleanup } from "solid-js";

export interface Read<T> {
  (): T | undefined;
  /** The same value, for code that says it wants the last one. */
  readonly latest: T | undefined;
  readonly loading: boolean;
  // biome-ignore lint/suspicious/noExplicitAny: what a call throws has no type
  readonly error: any;
  readonly state: "unresolved" | "pending" | "ready" | "refreshing" | "errored";
}
export interface ReadActions<T> {
  refetch(): Promise<void>;
  /** Puts a value in at once, when it is known before the next read. */
  mutate(change: (now: T | undefined) => T | undefined): void;
}

type Plain = Record<string, unknown>;
const isPlain = (v: unknown): v is Plain =>
  !!v && typeof v === "object" && Object.getPrototypeOf(v) === Object.prototype;
/** What names an item in a list, so it is known again when it moved. */
const nameOf = (v: unknown): unknown =>
  isPlain(v) ? (v.sha ?? v.root ?? v.path ?? v.id ?? v.name) : undefined;

/**
 * `next`, with every part that says the same as in `last` being that very part:
 * a list that did not change is the same list, and its rows are left alone.
 */
export function settle<T>(last: unknown, next: T): T {
  if (Object.is(last, next)) return next;
  if (Array.isArray(last) && Array.isArray(next)) {
    let same = last.length === next.length;
    let named: Map<unknown, unknown> | undefined;
    for (let i = 0; i < next.length; i++) {
      const name = nameOf(next[i]);
      let was: unknown = last[i];
      if (name !== undefined && nameOf(was) !== name) {
        named ??= new Map(last.map((x) => [nameOf(x), x]));
        was = named.get(name);
      }
      next[i] = settle(was, next[i]);
      if (next[i] !== last[i]) same = false;
    }
    return same ? (last as T) : next;
  }
  if (last instanceof Set && next instanceof Set)
    return last.size === next.size && [...next].every((x) => last.has(x)) ? (last as T) : next;
  if (isPlain(last) && isPlain(next)) {
    const keys = Object.keys(next);
    let same = keys.length === Object.keys(last).length;
    for (const k of keys) {
      (next as Plain)[k] = settle(last[k], next[k]);
      if (next[k] !== last[k] || !(k in last)) same = false;
    }
    return same ? (last as T) : next;
  }
  return next;
}

export function createRead<T>(fetcher: () => T | Promise<T>): [Read<T>, ReadActions<T>];
export function createRead<S, T>(
  source: Accessor<S | null | undefined | false>,
  fetcher: (s: S) => T | Promise<T>,
): [Read<T>, ReadActions<T>];
export function createRead<S, T>(
  a: Accessor<S | null | undefined | false> | (() => T | Promise<T>),
  b?: (s: S) => T | Promise<T>,
): [Read<T>, ReadActions<T>] {
  const source = (b ? a : () => true) as Accessor<S | null | undefined | false>;
  const fetcher = (b ?? a) as (s: S) => T | Promise<T>;
  const [value, setValue] = createSignal<T>();
  const [error, setError] = createSignal<unknown>();
  const [loading, setLoading] = createSignal(false);
  let had = false;
  let turn = 0;
  let asked: S | null | undefined | false;

  const read = async () => {
    const mine = ++turn;
    if (asked === null || asked === undefined || asked === false) {
      setLoading(false);
      return;
    }
    setLoading(true);
    try {
      const got = await fetcher(asked);
      // A later question has its own answer.
      if (mine !== turn) return;
      batch(() => {
        had = true;
        setValue((last) => settle(last, got));
        setError(undefined);
        setLoading(false);
      });
    } catch (e) {
      if (mine !== turn) return;
      batch(() => {
        setError(e ?? new Error("It could not be read."));
        setLoading(false);
      });
    }
  };
  createComputed(
    on(source, (s) => {
      asked = s;
      void read();
    }),
  );
  onCleanup(() => {
    turn++;
  });

  const get = (() => value()) as Read<T>;
  Object.defineProperties(get, {
    latest: { get: value },
    loading: { get: loading },
    error: { get: error },
    state: {
      get: () => {
        if (loading()) return had ? "refreshing" : "pending";
        if (error()) return "errored";
        return had ? "ready" : "unresolved";
      },
    },
  });
  return [
    get,
    {
      refetch: read,
      mutate: (change) => {
        had = true;
        setValue((last) => settle(last, change(last)) as Exclude<T, () => unknown>);
      },
    },
  ];
}

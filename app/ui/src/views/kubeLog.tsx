/** The log of one pod, or of all pods of a workload in one. */
import { createEffect, createMemo, createSignal, on, onCleanup, untrack } from "solid-js";
import { ask, type Connection } from "../core/kube";
import { type Pod, plainly, runsNow } from "../core/kubeText";
import { call } from "../core/rpc";
import { levelIn, plain } from "../editor/logPaint";
import { createOutput, type OutLine } from "../kit/Output";

const KEPT = 20_000;
const PAST = 5000;
/** What a pod said just before it was noticed is asked for once more, and shown once. */
const BEFORE_MS = 60_000;
/** Colours that tell several apart, none of which means good or bad. */
const TONES = ["ansi-cyan", "ansi-magenta", "ansi-blue", "ansi-yellow"];

interface Said {
  pod: string;
  container: string;
  stamp: string;
  line: string;
}
interface Part {
  lines: Said[];
  at: number;
  ended?: boolean;
  why?: string;
  gone?: boolean;
}
export interface LogOf {
  c: Connection;
  namespace: string;
  /** A name for the file it is saved in. */
  name: string;
  /** All pods that fit, or the first of `pods`. */
  selector?: string;
  container?: string;
  /** What was said before the last start. */
  previous?: boolean;
}

/** `shop-api-7c9d-x2x4` is `x2x4` beside others of its workload. */
const short = (pod: string) => pod.split("-").pop() ?? pod;

export function createKubeLog(
  of: () => LogOf,
  pods: () => Pod[],
  root: () => string,
  seen: () => boolean,
) {
  const [lines, setLines] = createSignal<OutLine[]>([]);
  const [why, setWhy] = createSignal("");
  const [asked, setAsked] = createSignal(false);
  const out = createOutput(lines, root, {
    clear: () => setLines([]),
    name: () => of().name,
  });
  let n = 0;
  let last = new Map<string, string>();
  const level = new Map<string, string | undefined>();
  const tones = new Map<string, string>();
  const toneOf = (who: string) => {
    let t = tones.get(who);
    if (!t) {
      t = TONES[tones.size % TONES.length] as string;
      tones.set(who, t);
    }
    return t;
  };

  const what = createMemo(() => JSON.stringify([of().c.name, { ...of(), c: 0 }]));
  // A pod that came or started anew is followed from there on.
  const running = createMemo(() =>
    pods()
      .filter(runsNow)
      .map((p) => `${p.name}:${p.containers.map((c) => c.since ?? "").join()}`)
      .sort()
      .join(" "),
  );
  createEffect(
    on(what, () => {
      setLines([]);
      setWhy("");
      setAsked(false);
      out.setFollow(true);
      last = new Map();
      level.clear();
      tones.clear();
    }),
  );
  createEffect(
    on([what, running], () => {
      const { c, namespace, selector, container, previous } = untrack(of);
      const all = untrack(pods);
      if (!all.length) return;
      let id = 0;
      let at = 0;
      let wait = 0;
      let quiet = 0;
      let gone = false;
      const open = async () => {
        const newest = [...last.values()].sort().pop();
        const r = await ask<{ id: number }>(c, "kube.log.open", {
          namespace,
          ...(selector ? { selector } : { pod: all[0]?.name }),
          container,
          previous,
          tail: Math.ceil(PAST / all.length),
          since: newest ? new Date(Date.parse(newest) - BEFORE_MS).toISOString() : undefined,
        });
        id = r.id;
        at = 0;
        if (gone) void call("kube.log.close", { id }).catch(() => undefined);
      };
      const add = (more: Said[]) => {
        const next: OutLine[] = [];
        // Several are read one after the other; one wants them in the order of their time.
        const sorted =
          new Set(more.map((l) => `${l.pod}/${l.container}`)).size > 1
            ? [...more].sort((a, b) => (a.stamp < b.stamp ? -1 : a.stamp > b.stamp ? 1 : 0))
            : more;
        for (const l of sorted) {
          const from = `${l.pod}/${l.container}`;
          const was = last.get(from);
          if (l.stamp && was && l.stamp <= was) continue;
          if (l.stamp) last.set(from, l.stamp);
          const own = levelIn(plain(l.line), level.get(from));
          level.set(from, own);
          const boxes = all.find((p) => p.name === l.pod)?.containers.length ?? 1;
          const many = selector ? all.length > 1 : false;
          const who = [many ? short(l.pod) : "", boxes > 1 && !container ? l.container : ""]
            .filter(Boolean)
            .join(" ");
          const cls = who ? toneOf(from) : undefined;
          next.push({
            n: ++n,
            text: l.line,
            level: own,
            at_ms: Date.parse(l.stamp) || undefined,
            ...(who ? { from: { text: who, cls } } : {}),
          });
        }
        // While one reads further up, nothing is taken away under the eyes.
        if (next.length)
          setLines((was) => [...was, ...next].slice(out.follow() ? -KEPT : -2 * KEPT));
      };
      const read = async () => {
        let pause = 500;
        if (seen()) {
          try {
            if (!id) {
              await open();
              // Each says its past; a moment later all of it is there to be sorted.
              if (all.length > 1 || (all[0]?.containers.length ?? 0) > 1)
                await new Promise((r) => window.setTimeout(r, 600));
            }
            const r = await call<Part>("kube.log.read", { id, after: at });
            if (gone) return;
            if (r.gone) {
              id = 0;
              pause = 0;
            } else {
              at = r.at;
              add(r.lines);
              // It takes a moment until the first lines are there.
              if (r.lines.length || r.ended || ++quiet > 3) setAsked(true);
              setWhy(r.ended && r.why && !lines().length ? plainly(r.why).text : "");
              // One that ended says no more; when it starts anew, this begins anew.
              if (r.ended && (previous || !untrack(running) || (r.why && !lines().length))) return;
              if (r.ended) {
                id = 0;
                pause = 3000;
              } else pause = r.lines.length ? 400 : 1000;
            }
          } catch (e) {
            if (gone) return;
            id = 0;
            pause = 5000;
            setAsked(true);
            if (!lines().length) setWhy(plainly(e).text);
          }
        }
        if (!gone) wait = window.setTimeout(read, pause);
      };
      void read();
      onCleanup(() => {
        gone = true;
        clearTimeout(wait);
        if (id) void call("kube.log.close", { id }).catch(() => undefined);
      });
    }),
  );
  return {
    ...out,
    empty: () =>
      why() ||
      (lines().length
        ? ""
        : !pods().length
          ? "It has no pod now."
          : asked()
            ? "It has printed nothing."
            : "Looking…"),
  };
}

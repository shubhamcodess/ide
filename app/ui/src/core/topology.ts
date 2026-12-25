/** The shape of a Streams application as a drawing: columns from left to right, topics at the ends. */

export interface Topology {
  subtopologies: string[];
  nodes: {
    id: string;
    kind: "source" | "processor" | "sink";
    sub: string;
    topics?: string[];
    pattern?: string;
    stores?: string[];
  }[];
  edges: [string, string][];
  sources: string[];
  sinks: string[];
  stores: string[];
}
export interface Box {
  id: string;
  kind: "topic" | "step";
  label: string;
  /** The stores it keeps, below its name. */
  stores: string[];
  /** The part of the application it belongs to; a topic can stand between two. */
  sub: string;
  /** Topics by a pattern cannot be opened. */
  pattern?: boolean;
  x: number;
  y: number;
  w: number;
  h: number;
}
export interface Line {
  from: string;
  to: string;
  /** For an SVG path. */
  d: string;
  /** It goes back to an earlier column. */
  back: boolean;
}
export interface Drawing {
  boxes: Box[];
  lines: Line[];
  width: number;
  height: number;
}

const LETTER = 6.7;
const PAD = 10;
const LINE = 24;
const MOST = 34;
const ACROSS = 44;
const DOWN = 14;
const EDGE = 12;

/** `KSTREAM-FILTER-0000000001` is a filter; a name somebody gave stays. */
export function nameOf(id: string): string {
  const m = /^K(?:STREAM|TABLE)-(.+?)-\d{6,}$/.exec(id);
  if (!m) return id;
  const w = (m[1] ?? "").toLowerCase().replace("tostream", "to stream").replace(/-/g, " ");
  return w.charAt(0).toUpperCase() + w.slice(1);
}
export const cut = (s: string, most = MOST) =>
  s.length > most ? `${s.slice(0, most / 2 - 1)}…${s.slice(-(most / 2))}` : s;

interface Place {
  id: string;
  col: number;
  h: number;
  y: number;
  before: Place[];
  after: Place[];
}

export function draw(t: Topology): Drawing {
  const boxes = new Map<string, Box>();
  const add = (b: Pick<Box, "id" | "kind" | "label" | "stores" | "sub" | "pattern">) => {
    if (boxes.has(b.id)) return;
    const longest = Math.max(cut(b.label).length, ...b.stores.map((s) => cut(s).length));
    boxes.set(b.id, {
      ...b,
      x: 0,
      y: 0,
      w: Math.round(longest * LETTER + PAD * 2),
      h: LINE + b.stores.length * 15 + (b.stores.length ? 4 : 0),
    });
  };
  // A source or a sink is only a way to a topic: the topic stands there itself.
  const ends = new Map<string, string[]>();
  for (const n of t.nodes) {
    if (n.kind === "processor") {
      add({ id: n.id, kind: "step", label: nameOf(n.id), stores: n.stores ?? [], sub: n.sub });
      ends.set(n.id, [n.id]);
      continue;
    }
    const names = n.topics?.length ? n.topics : [n.pattern ?? n.id];
    const pattern = !n.topics?.length;
    for (const name of names)
      add({ id: `topic ${name}`, kind: "topic", label: name, stores: [], sub: n.sub, pattern });
    ends.set(
      n.id,
      names.map((x) => `topic ${x}`),
    );
  }
  const pairs = new Map<string, [string, string]>();
  for (const [a, b] of t.edges)
    for (const from of ends.get(a) ?? [])
      for (const to of ends.get(b) ?? []) if (from !== to) pairs.set(`${from}\n${to}`, [from, to]);

  // What leads back to where one came from is turned around to find the columns.
  const next = new Map<string, string[]>();
  for (const [a, b] of pairs.values()) next.set(a, [...(next.get(a) ?? []), b]);
  const state = new Map<string, 1 | 2>();
  const turned = new Set<string>();
  const enters = new Set([...pairs.values()].map(([, b]) => b));
  const start = [...boxes.keys()].sort((a, b) => Number(enters.has(a)) - Number(enters.has(b)));
  const order: string[] = [];
  for (const first of start) {
    if (state.has(first)) continue;
    const way = [{ id: first, i: 0 }];
    state.set(first, 1);
    while (way.length) {
      const top = way[way.length - 1] as { id: string; i: number };
      const to = next.get(top.id)?.[top.i++];
      if (to === undefined) {
        state.set(top.id, 2);
        order.push(top.id);
        way.pop();
      } else if (state.get(to) === 1) turned.add(`${top.id}\n${to}`);
      else if (!state.has(to)) {
        state.set(to, 1);
        way.push({ id: to, i: 0 });
      }
    }
  }
  const links = [...pairs].map(([key, [from, to]]) => {
    const back = turned.has(key);
    return { from, to, back, a: back ? to : from, b: back ? from : to };
  });
  const col = new Map<string, number>();
  for (const id of order.reverse()) if (!col.has(id)) col.set(id, 0);
  const out = new Map<string, string[]>();
  for (const l of links) out.set(l.a, [...(out.get(l.a) ?? []), l.b]);
  for (const id of order)
    for (const to of out.get(id) ?? [])
      col.set(to, Math.max(col.get(to) ?? 0, (col.get(id) ?? 0) + 1));

  // A long line has a place in every column it passes, so nothing is drawn over a box.
  const places = new Map<string, Place>();
  for (const [id, b] of boxes)
    places.set(id, { id, col: col.get(id) ?? 0, h: b.h, y: 0, before: [], after: [] });
  const passes = new Map<(typeof links)[number], Place[]>();
  for (const l of links) {
    const [a, b] = [places.get(l.a) as Place, places.get(l.b) as Place];
    let last = a;
    const through: Place[] = [];
    for (let c = a.col + 1; c < b.col; c++) {
      const p: Place = {
        id: `${l.a}\n${l.b}\n${c}`,
        col: c,
        h: 2,
        y: 0,
        before: [last],
        after: [],
      };
      last.after.push(p);
      places.set(p.id, p);
      through.push(p);
      last = p;
    }
    last.after.push(b);
    b.before.push(last);
    passes.set(l, through);
  }
  const columns: Place[][] = [];
  for (const p of places.values()) {
    const c = columns[p.col];
    if (c) c.push(p);
    else columns[p.col] = [p];
  }
  const mid = (list: Place[], of: (p: Place) => number, otherwise: number) =>
    list.length ? list.reduce((n, p) => n + of(p), 0) / list.length : otherwise;
  // In the order that crosses the fewest lines, near enough.
  const rank = new Map<Place, number>();
  const number = (c: Place[]) => {
    for (const [i, p] of c.entries()) rank.set(p, i / Math.max(1, c.length));
  };
  for (const c of columns) number(c);
  for (let turn = 0; turn < 8; turn++) {
    const forth = turn % 2 === 0;
    for (const c of forth ? columns : [...columns].reverse()) {
      const want = new Map(
        c.map((p) => [
          p,
          mid(forth ? p.before : p.after, (x) => rank.get(x) ?? 0, rank.get(p) ?? 0),
        ]),
      );
      c.sort((p, q) => (want.get(p) ?? 0) - (want.get(q) ?? 0));
      number(c);
    }
  }
  // Each beside what it comes from. Two placings that keep the gaps keep them in the middle too.
  const centre = (p: Place) => p.y + p.h / 2;
  for (const c of columns) {
    let y = 0;
    for (const p of c) {
      p.y = y;
      y += p.h + DOWN;
    }
  }
  for (let turn = 0; turn < 6; turn++) {
    const forth = turn % 2 === 0;
    for (const c of forth ? columns : [...columns].reverse()) {
      const want = c.map((p) => mid(forth ? p.before : p.after, centre, centre(p)) - p.h / 2);
      const down: number[] = [];
      for (const [i, p] of c.entries()) {
        const above = c[i - 1];
        down[i] = above
          ? Math.max(want[i] as number, (down[i - 1] as number) + above.h + DOWN)
          : (want[i] as number);
        void p;
      }
      const up: number[] = [];
      for (let i = c.length - 1; i >= 0; i--)
        up[i] =
          i === c.length - 1
            ? (want[i] as number)
            : Math.min(want[i] as number, (up[i + 1] as number) - (c[i] as Place).h - DOWN);
      for (const [i, p] of c.entries()) p.y = ((down[i] as number) + (up[i] as number)) / 2;
    }
  }
  const highest = Math.min(0, ...[...places.values()].map((p) => p.y));
  let x = EDGE;
  const lefts: number[] = [];
  const widths: number[] = [];
  for (const [i, c] of columns.entries()) {
    lefts[i] = x;
    widths[i] = Math.max(20, ...c.map((p) => boxes.get(p.id)?.w ?? 0));
    x += (widths[i] as number) + ACROSS;
  }
  let height = 0;
  for (const p of places.values()) {
    p.y = Math.round(p.y - highest + EDGE);
    height = Math.max(height, p.y + p.h + EDGE);
    const b = boxes.get(p.id);
    if (b) {
      b.x = lefts[p.col] as number;
      b.y = p.y;
    }
  }
  const lines = links.map((l): Line => {
    const [a, b] = [boxes.get(l.a) as Box, boxes.get(l.b) as Box];
    const points: [number, number][] = [[a.x + a.w, a.y + a.h / 2]];
    for (const p of passes.get(l) ?? []) {
      const left = lefts[p.col] as number;
      points.push([left, p.y + 1], [left + (widths[p.col] as number), p.y + 1]);
    }
    points.push([b.x, b.y + b.h / 2]);
    // Turned back into the way it goes, so that its arrow points right.
    if (l.back) points.reverse();
    let d = `M${points[0]?.join(" ")}`;
    for (let i = 1; i < points.length; i++) {
      const [x0, y0] = points[i - 1] as [number, number];
      const [x1, y1] = points[i] as [number, number];
      const half = (x0 + x1) / 2;
      d += y0 === y1 ? `H${x1}` : `C${half} ${y0} ${half} ${y1} ${x1} ${y1}`;
    }
    return { from: l.from, to: l.to, d, back: l.back };
  });
  return {
    boxes: [...boxes.values()],
    lines,
    width: Math.max(EDGE * 2, x - ACROSS + EDGE),
    height: Math.max(EDGE * 2, height),
  };
}

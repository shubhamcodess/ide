/**
 * What differs between two lists of lines. Lines that occur once on both
 * sides anchor the rest (patience), and what lies between is compared exactly
 * (Myers), so a file of many thousand lines stays quick and its changes small.
 */
export interface LineEdit {
  /** Lines from..to (0-based, end not included) on either side. */
  a: [number, number];
  b: [number, number];
}

/** Beyond this many differences in one stretch without an anchor it counts as replaced. */
const MOST = 1500;

export function diffLines(left: string[], right: string[]): LineEdit[] {
  const ids = new Map<string, number>();
  const number = (l: string) => {
    let n = ids.get(l);
    if (n === undefined) {
      n = ids.size;
      ids.set(l, n);
    }
    return n;
  };
  const a = left.map(number);
  const b = right.map(number);
  const out: LineEdit[] = [];
  const push = (a0: number, a1: number, b0: number, b1: number) => {
    if (a0 === a1 && b0 === b1) return;
    const last = out.at(-1);
    if (last && last.a[1] === a0 && last.b[1] === b0) {
      last.a[1] = a1;
      last.b[1] = b1;
    } else out.push({ a: [a0, a1], b: [b0, b1] });
  };
  const walk = (a0: number, a1: number, b0: number, b1: number): void => {
    while (a0 < a1 && b0 < b1 && a[a0] === b[b0]) {
      a0++;
      b0++;
    }
    while (a0 < a1 && b0 < b1 && a[a1 - 1] === b[b1 - 1]) {
      a1--;
      b1--;
    }
    if (a0 === a1 || b0 === b1) {
      push(a0, a1, b0, b1);
      return;
    }
    const anchors = unique(a, b, a0, a1, b0, b1);
    if (!anchors.length) {
      exact(a, b, a0, a1, b0, b1, push);
      return;
    }
    for (const [i, j] of anchors) {
      walk(a0, i, b0, j);
      a0 = i + 1;
      b0 = j + 1;
    }
    walk(a0, a1, b0, b1);
  };
  walk(0, a.length, 0, b.length);
  return out;
}

/** Lines that occur once in both stretches, in an order both share (the longest such list). */
function unique(a: number[], b: number[], a0: number, a1: number, b0: number, b1: number) {
  const seen = new Map<number, { i: number; j: number; n: number; m: number }>();
  for (let i = a0; i < a1; i++) {
    const e = seen.get(a[i] as number);
    if (e) e.n++;
    else seen.set(a[i] as number, { i, j: -1, n: 1, m: 0 });
  }
  for (let j = b0; j < b1; j++) {
    const e = seen.get(b[j] as number);
    if (!e) continue;
    e.m++;
    e.j = j;
  }
  // In the order of the left side; what is wanted is the longest run that rises on the right.
  const pairs = [...seen.values()].filter((e) => e.n === 1 && e.m === 1);
  const before: number[] = [];
  const ends: number[] = [];
  pairs.forEach((p, k) => {
    let lo = 0;
    let hi = ends.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if ((pairs[ends[mid] as number]?.j ?? 0) < p.j) lo = mid + 1;
      else hi = mid;
    }
    before[k] = lo ? (ends[lo - 1] as number) : -1;
    ends[lo] = k;
  });
  const found: [number, number][] = [];
  for (let k = ends.at(-1) ?? -1; k >= 0; k = before[k] as number) {
    const p = pairs[k];
    if (p) found.push([p.i, p.j]);
  }
  return found.reverse();
}

/** The fewest lines taken out and put in (Myers). */
function exact(
  a: number[],
  b: number[],
  a0: number,
  a1: number,
  b0: number,
  b1: number,
  push: (a0: number, a1: number, b0: number, b1: number) => void,
) {
  const n = a1 - a0;
  const m = b1 - b0;
  const most = Math.min(n + m, MOST);
  const off = most + 1;
  let reach = new Int32Array(2 * most + 3);
  const steps: Int32Array[] = [];
  let found = -1;
  for (let d = 0; d <= most && found < 0; d++) {
    steps.push(reach.slice(off - d - 1, off + d + 2));
    const next = reach.slice();
    for (let k = -d; k <= d; k += 2) {
      const down = k === -d || (k !== d && at(reach, off + k - 1) < at(reach, off + k + 1));
      let x = down ? at(reach, off + k + 1) : at(reach, off + k - 1) + 1;
      while (x < n && x - k < m && a[a0 + x] === b[b0 + x - k]) x++;
      next[off + k] = x;
      if (x >= n && x - k >= m) {
        found = d;
        break;
      }
    }
    reach = next;
  }
  if (found < 0) {
    push(a0, a1, b0, b1);
    return;
  }
  // Back along the way taken; each step is one line out or in.
  const edits: [number, number, number, number][] = [];
  let x = n;
  let y = m;
  for (let d = found; d > 0; d--) {
    const v = steps[d] as Int32Array;
    const k = x - y;
    const down = k === -d || (k !== d && at(v, d + k) < at(v, d + k + 2));
    const px = down ? at(v, d + k + 2) : at(v, d + k);
    const py = px - (down ? k + 1 : k - 1);
    edits.push(down ? [px, px, py, py + 1] : [px, px + 1, py, py]);
    x = px;
    y = py;
  }
  for (const [x0, x1, y0, y1] of edits.reverse()) push(a0 + x0, a0 + x1, b0 + y0, b0 + y1);
}
const at = (v: Int32Array, i: number) => v[i] ?? 0;

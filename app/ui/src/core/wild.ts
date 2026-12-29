/** Wildcards in what one looks for: `*` for any letters or none, `?` for one. */

export const isWild = (q: string) => /[*?]/.test(q);

/** Where `part` stands in `text` from `from` on; each `?` in it is any letter. */
function find(text: string, part: string, from: number): number {
  if (!part.includes("?")) return text.indexOf(part, from);
  for (let i = from; i + part.length <= text.length; i++) {
    let j = 0;
    while (j < part.length && (part[j] === "?" || part[j] === text[i + j])) j++;
    if (j === part.length) return i;
  }
  return -1;
}
/** The places of the parts between the stars, one after another. */
function places(text: string, q: string): [number, number][] | null {
  const out: [number, number][] = [];
  let from = 0;
  for (const part of q.split("*")) {
    if (!part) continue;
    const at = find(text, part, from);
    if (at < 0) return null;
    from = at + part.length;
    out.push([at, from]);
  }
  return out;
}

/** Whether `text` has `word` in it, whatever stands in place of its wildcards. */
export const has = (text: string | null | undefined, word: string): boolean =>
  !!text && (isWild(word) ? !!places(text, word) : text.includes(word));

/** As the search of the daemon ranks it; `hits` are the letters that were typed. */
export function wildMatch(q: string, text: string): { score: number; hits: number[] } | null {
  const low = text.toLowerCase();
  const want = q.toLowerCase();
  const all = places(low, want);
  if (!all) return null;
  const tail = want.slice(want.lastIndexOf("*") + 1);
  const ends = !tail || find(low, tail, Math.max(0, low.length - tail.length)) >= 0;
  return {
    score:
      100 +
      (want.startsWith("*") || all[0]?.[0] === 0 ? 50 : 0) +
      (ends ? 50 : 0) -
      Math.min(text.length, 100) / 4,
    hits: all.flatMap(([a, b]) => Array.from({ length: b - a }, (_, i) => a + i)),
  };
}

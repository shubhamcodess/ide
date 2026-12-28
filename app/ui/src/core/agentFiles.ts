/** Files that an agent speaks of or made, wherever they are on this computer. */
import { call } from "./rpc";

const PICTURE = /\.(png|jpe?g|gif|webp|avif|bmp|ico|svg)$/i;
/** Something to look at rather than code. */
const MADE =
  /\.(png|jpe?g|gif|webp|avif|bmp|ico|svg|pdf|html?|csv|tsv|xlsx?|docx?|pptx?|mp4|mov|webm|mp3|wav|zip)$/i;
export const isPicture = (path: string) => PICTURE.test(path);

/** The names of such files in a text: in code, links, quotes, or as they stand. */
export function filesNamed(text: string): string[] {
  const out = new Set<string>();
  const take = (raw: string) => {
    const t = raw.trim();
    if (!MADE.test(t) || /^[a-z][\w+.-]+:\/\//i.test(t)) return false;
    if (/\s/.test(t) && !/^(?:[\\/~]|[A-Za-z]:)/.test(t)) return false;
    out.add(t);
    return true;
  };
  const words = (t: string) => {
    for (const m of t.matchAll(/(?:\\ |[\p{L}\p{N}_.@+~:/\\-])+/gu))
      take(m[0].replace(/\\ /g, " ").replace(/[.:]+$/, ""));
  };
  const rest = text
    .replace(/^\s*```.*$/gm, "")
    .replace(/\[[^\]\n]*\]\(<?([^)>\n]+)>?\)/g, (_, url: string) => {
      let to = url;
      try {
        to = decodeURI(url);
      } catch {
        // As it stands.
      }
      take(to.replace(/^file:\/\//, ""));
      return " ";
    })
    .replace(/https?:\/\/\S+/g, " ")
    .replace(/`([^`\n]+)`|"([^"\n]+)"|'([^'\n]+)'/g, (all, a, b, c) =>
      take(a ?? b ?? c ?? "") ? " " : all.slice(1, -1),
    );
  words(rest);
  return [...out];
}

/** The whole path: below the session's folder, or of the person's home. */
export function wholePath(root: string, path: string): string {
  const p = path.replace(/^file:\/\//, "");
  if (/^~[\\/]/.test(p)) {
    const home = /^(?:\/(?:Users|home)\/[^/]+|[A-Za-z]:[\\/]Users[\\/][^\\/]+)/.exec(root)?.[0];
    return home ? home + p.slice(1) : p;
  }
  if (/^(?:[\\/]|[A-Za-z]:)/.test(p)) return p;
  return `${root.replace(/[\\/]+$/, "")}/${p.replace(/^\.[\\/]/, "")}`;
}
/** A folder and what is in it, as commands about files want it. */
export function splitPath(full: string): { root: string; path: string } {
  const i = Math.max(full.lastIndexOf("/"), full.lastIndexOf("\\"));
  return { root: full.slice(0, i) || full.slice(0, i + 1), path: full.slice(i + 1) };
}

export interface Here {
  size: number;
  dir: boolean;
  modified: number | null;
}
export const whatIsAt = (paths: string[]) => call<(Here | null)[]>("file.here", { paths }, 10_000);
const bare = (p: string) =>
  p
    .replace(/\\/g, "/")
    .replace(/^(?:\.{1,3}|…)(?=\/)/, "")
    .replace(/^\/+/, "");
/**
 * The files that a name in an answer can mean. Agents shorten paths: what is
 * not there as it is written is looked for by its end, then by its name.
 */
export async function meantBy(roots: readonly string[], path: string): Promise<string[]> {
  const whole = roots.map((r) => wholePath(r, path));
  const there = await whatIsAt(whole);
  const at = whole.find((_, i) => there[i]);
  if (at) return [at];
  const end = bare(path);
  const name = end.split("/").pop() ?? "";
  const { files } = await call<{ files: { root: string; path: string }[] }>("search.files", {
    query: name,
    roots,
    limit: 200,
  });
  const named = files.filter((f) => f.path === name || f.path.endsWith(`/${name}`));
  const ends = named.filter((f) => f.path === end || f.path.endsWith(`/${end}`));
  return (ends.length ? ends : named).map((f) => wholePath(f.root, f.path));
}
export interface Made extends Here {
  path: string;
}
/** What a turn left to look at: named or written by it and new, or a picture it speaks of. */
export async function madeIn(
  root: string,
  turn: { since: number; words: string; did: readonly string[] },
): Promise<Made[]> {
  const spoken = new Set(filesNamed(turn.words).map((p) => wholePath(root, p)));
  const all = [
    ...new Set([
      ...spoken,
      ...turn.did.flatMap((t) => filesNamed(t)).map((p) => wholePath(root, p)),
    ]),
  ].slice(0, 100);
  if (!all.length) return [];
  const at = await whatIsAt(all);
  return all.flatMap((path, i) => {
    const h = at[i];
    if (!h || h.dir) return [];
    const fresh = (h.modified ?? 0) >= turn.since - 2000;
    return fresh || (spoken.has(path) && isPicture(path)) ? [{ path, ...h }] : [];
  });
}

const kept = new Map<string, Promise<string | null>>();
/** A picture as data, read once for each state of the file. */
export function pictureAt(path: string, modified: number | null): Promise<string | null> {
  const key = `${path}|${modified}`;
  let p = kept.get(key);
  if (!p) {
    p = call<{ data: string | null }>("file.picture", splitPath(path), 30_000).then(
      (r) => r.data,
      () => null,
    );
    if (kept.size > 30) kept.delete([...kept.keys()][0] ?? "");
    kept.set(key, p);
  }
  return p;
}

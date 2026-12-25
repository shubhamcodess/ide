/** The code behind a name, over the code one is in: declarations first, then what implements them. */
import { createSignal } from "solid-js";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import type { Location } from "./lsp";
import { relative } from "./navigate";
import { activeSurface, withWork } from "./state";

export interface Shown {
  root: string;
  path: string;
  /** 1-based. */
  line: number;
  from: number;
  to: number;
  library?: boolean;
}
export interface Quick {
  name: string;
  x: number;
  y: number;
  list: Shown[];
}
export const [quick, setQuick] = createSignal<Quick | null>(null);

async function place(l: Location, near: string): Promise<Shown | null> {
  const at = {
    line: l.range.start.line + 1,
    from: l.range.start.character,
    to: l.range.end.line === l.range.start.line ? l.range.end.character : l.range.start.character,
  };
  const own = relative(l.path);
  if (own) return { ...own, ...at };
  if (l.path || !/^(jdt|jar|jrt):/.test(l.uri)) return null;
  const made = await call<{ root: string; path: string }>(
    "lsp.library",
    { path: near, uri: l.uri },
    30_000,
  ).catch(() => null);
  return made && { ...made, ...at, library: true };
}

const same = (a: Shown, b: Shown) => a.root === b.root && a.path === b.path && a.line === b.line;

export async function quickDefinition() {
  const s = activeSurface();
  const lsp = s?.lsp();
  const name = s?.wordAt() ?? "";
  const point = s?.cursorPoint();
  if (!s || !name || !point) return;
  if (!lsp?.ready) {
    notify({ kind: "info", text: "This needs the language server; it is not ready yet." });
    return;
  }
  const { line, col } = s.at();
  await lsp.flush();
  const look = async () => {
    const declared = await lsp.locate("definition", line, col);
    // What implements a class of a library is not what is meant.
    if (!declared.some((l) => relative(l.path))) return declared;
    return [...declared, ...(await lsp.locate("implementation", line, col))];
  };
  const found = await withWork(`Looking up ${name}`, look());
  const list: Shown[] = [];
  for (const l of (found ?? []).slice(0, 30)) {
    const at = await place(l, lsp.path);
    if (at && !list.some((x) => same(x, at))) list.push(at);
  }
  if (list.length) setQuick({ name, ...point, list });
  else notify({ kind: "info", text: `No declaration of ${name} found.` });
}

/** First line to show: the comment and annotations above a declaration belong to it. */
export function leadOf(lines: string[], line: number): number {
  let at = Math.min(line, lines.length);
  while (at > 1 && /^\s*(\/\/|\/?\*|@\w)/.test(lines[at - 2] ?? "")) at--;
  return at;
}

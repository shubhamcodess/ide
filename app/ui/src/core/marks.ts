/**
 * Folders the person marked as sources, tests or excluded (setting
 * `folders.marks`). The Java server compiles marked folders, searches leave
 * excluded ones out, the tree shows and *New* uses them.
 */
import { createSignal } from "solid-js";
import { savePref } from "./prefs";
import { call } from "./rpc";

export type MarkAs = "sources" | "tests" | "excluded";
export interface Mark {
  /** Full path. */
  path: string;
  as: MarkAs;
}

const [marks, setMarks] = createSignal<Mark[]>([]);

export { marks };

const isMark = (m: unknown): m is Mark => {
  const x = m as Partial<Mark> | null;
  return typeof x?.path === "string" && /^(sources|tests|excluded)$/.test(x.as ?? "");
};

export async function loadMarks() {
  try {
    const r = await call<{ value: unknown }>("settings.get", { key: "folders.marks" });
    setMarks(Array.isArray(r.value) ? r.value.filter(isMark) : []);
  } catch {
    // None are shown; asked again at the next start.
  }
}

/** The list with one folder marked anew, or no longer. */
export const withMark = (list: Mark[], path: string, as: MarkAs | null): Mark[] => [
  ...list.filter((m) => m.path !== path),
  ...(as ? [{ path, as }] : []),
];

/** The list after a folder moved. */
export const afterMove = (list: Mark[], from: string, to: string): Mark[] =>
  list.map((m) =>
    m.path === from || m.path.startsWith(`${from}/`)
      ? { ...m, path: to + m.path.slice(from.length) }
      : m,
  );

async function save(next: Mark[]): Promise<boolean> {
  if (!(await savePref("folders.marks", next))) return false;
  setMarks(next);
  await call("lsp.folders_changed", {}).catch(() => {});
  return true;
}

export const markFolder = (path: string, as: MarkAs | null) => save(withMark(marks(), path, as));

export function marksFollow(from: string, to: string) {
  const next = afterMove(marks(), from, to);
  if (next.some((m, i) => m.path !== marks()[i]?.path)) void save(next);
}

export const markOf = (path: string): MarkAs | undefined =>
  marks().find((m) => m.path === path)?.as;

/** The marked source or test folder a path lies in: the nearest. */
export function markedRoot(path: string): string | null {
  const [best] = marks()
    .filter((m) => m.as !== "excluded" && (path === m.path || path.startsWith(`${m.path}/`)))
    .sort((a, b) => b.path.length - a.path.length);
  return best?.path ?? null;
}

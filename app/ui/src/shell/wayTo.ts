/** The way to the file in front, as pieces one can click (docs/ui.md §10). */
export interface Crumb {
  name: string;
  /** Inside the root; empty for the root itself. */
  path: string;
  kind: "root" | "folder" | "file";
}

export function crumbsOf(root: string, path: string): Crumb[] {
  const top = root.replace(/[\\/]+$/, "");
  const parts = path.split("/").filter(Boolean);
  return [
    { name: top.split(/[\\/]/).pop() || top, path: "", kind: "root" },
    ...parts.map((name, i) => ({
      name,
      path: parts.slice(0, i + 1).join("/"),
      kind: i === parts.length - 1 ? ("file" as const) : ("folder" as const),
    })),
  ];
}

/** A class with the name of its file is not said twice. */
export const beyondFile = <T extends { name: string }>(file: string, chain: T[]): T[] =>
  chain[0] && file.replace(/\.[^.]+$/, "") === chain[0].name ? chain.slice(1) : chain;

/** How many folders, from the root on, have to go so that the rest fits. */
export function hideFor(folders: number[], over: number, dots: number): number {
  if (over <= 0) return 0;
  let left = over + dots;
  let n = 0;
  while (n < folders.length && left > 0) left -= folders[n++] ?? 0;
  return n;
}

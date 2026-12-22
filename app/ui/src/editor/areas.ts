/** Whether an open file is a test, build output or in an excluded folder, for its tab. */
import { createStore } from "solid-js/store";
import { marks } from "../core/marks";
import { call } from "../core/rpc";
import { type Area, areaOf } from "../views/fileKinds";

type Listing = { name: string; dir: boolean }[];
const [lists, setLists] = createStore<Record<string, Listing>>({});
const asked = new Set<string>();

/** The names in a folder, once they were asked for; they matter only where a name alone does not tell. */
function names(root: string, dir: string): Listing {
  const key = `${root}|${dir}`;
  if (!asked.has(key)) {
    asked.add(key);
    void call<{ entries: Listing }>("file.list", { root, path: dir }).then(
      (r) => setLists(key, r.entries),
      () => asked.delete(key),
    );
  }
  return lists[key] ?? [];
}

const MAYBE = /^(target|build|out|dist|tests?|it|e2e)$/i;

export function areaOfFile(root: string, path: string): Area | undefined {
  const parts = path.split("/");
  const base = root.replace(/[\\/]+$/, "");
  let area: Area | undefined;
  for (let i = 0; i < parts.length; i++) {
    const dir = parts.slice(0, i).join("/");
    const name = parts[i] ?? "";
    const isDir = i < parts.length - 1;
    const full = `${base}/${parts.slice(0, i + 1).join("/")}`;
    const mark = marks().find((m) => m.path === full)?.as;
    if (mark) area = mark === "sources" ? undefined : mark === "tests" ? "test" : "excluded";
    else area = areaOf(area, dir, name, isDir, isDir && MAYBE.test(name) ? names(root, dir) : []);
  }
  return area;
}

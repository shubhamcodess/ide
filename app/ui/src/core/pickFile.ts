/** Files of the open folder, chosen by a word in their name. */
import { ws } from "./layout";
import { notify } from "./notify";
import { openPicker } from "./palette";
import { call } from "./rpc";

export interface PickedFile {
  root: string;
  path: string;
}
/** One that is found alone is used at once. */
export async function pickFile(names: string[], none: string, use: (f: PickedFile) => void) {
  const root = ws()?.root;
  const found = await Promise.all(
    names.map((n) =>
      call<{ files: PickedFile[] }>("search.files", {
        query: n,
        limit: 60,
        roots: root ? [root] : undefined,
      }).then((r) => r.files.filter((f) => f.path.split("/").pop()?.toLowerCase().includes(n))),
    ),
  ).catch(() => []);
  const files = [...new Map(found.flat().map((f) => [`${f.root}/${f.path}`, f])).values()];
  const only = files[0];
  if (!only) return notify({ kind: "info", text: none });
  if (files.length === 1) return use(only);
  openPicker({
    title: "Which file",
    placeholder: "File",
    items: () =>
      files.map((f) => ({ id: `${f.root}/${f.path}`, label: f.path, run: () => use(f) })),
  });
}

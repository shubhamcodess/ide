/**
 * The file tree's right-click menu: create, rename, duplicate, delete (to the
 * trash, with Restore) and copy paths. Names are typed in the palette, as
 * renaming a symbol is.
 */
import { openView, splitView, ws } from "../core/layout";
import type { MenuEntry } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { closeDeleted, followMove } from "../editor/apply";
import { compareBase, compareFiles, compareWithHead, setCompareBase } from "../editor/compare";
import { openHistory, openTimelineOf } from "../editor/history";

export interface TreeTarget {
  root: string;
  /** Path inside the root; "" for the root itself. */
  path: string;
  dir: boolean;
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
const parent = (p: string) => p.split("/").slice(0, -1).join("/");
const join = (dir: string, name: string) => (dir ? `${dir}/${name}` : name);
const abs = (root: string, p: string) => `${root.replace(/[\\/]+$/, "")}/${p}`;
/** A file or folder name, or a relative path below the folder; no `..`. */
const valid = (n: string) =>
  n.length > 0 && !n.split("/").some((s) => !s || s === "." || s === "..");

function askName(
  title: string,
  initial: string,
  verb: string,
  run: (name: string) => Promise<void>,
) {
  openPicker({
    title,
    placeholder: "Name",
    initial,
    items: (q) => {
      const name = q.trim();
      if (!valid(name))
        return [
          { id: "hint", label: "Type a name (folders with /)", disabled: true, run: () => {} },
        ];
      return [{ id: name, label: `${verb} ${name}`, run: () => void run(name) }];
    },
  });
}

async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text);
    notify({ kind: "success", text: `Copied ${text}` });
  } catch {
    notify({ kind: "error", text: "Copying is not allowed here." });
  }
}

/** Java source roots a folder can sit in (Maven and Gradle layouts). */
const SOURCE_ROOT = /(^|\/)src\/(main|test|[\w-]+)\/java(\/|$)/;

/** The package of a folder inside a Java source root, or null outside one. */
export function packageOf(dir: string): string | null {
  const m = SOURCE_ROOT.exec(dir);
  if (!m) return null;
  const rest = dir.slice((m.index ?? 0) + m[0].length);
  return rest.split("/").filter(Boolean).join(".");
}

const JAVA_KINDS = [
  { label: "Java class", kind: "class" },
  { label: "Interface", kind: "interface" },
  { label: "Enum", kind: "enum" },
  { label: "Record", kind: "record" },
  { label: "Annotation", kind: "@interface" },
] as const;

/** The text of a new Java type. */
export function javaSource(pkg: string, kind: string, name: string): string {
  const head = pkg ? `package ${pkg};\n\n` : "";
  const body =
    kind === "record" ? `public record ${name}() {\n}\n` : `public ${kind} ${name} {\n}\n`;
  return head + body;
}

/** `reload(dir)` re-reads a folder of the tree after a change. */
export function treeMenu(t: TreeTarget, reload: (dir: string) => void): MenuEntry[] {
  const here = t.dir ? t.path : parent(t.path);
  const name = t.path.split("/").pop() ?? t.path;
  const create = (dir: boolean) => () =>
    askName(dir ? "New folder" : "New file", "", "Create", async (n) => {
      const p = join(here, n);
      try {
        await call("file.create", { root: t.root, path: p, dir });
        reload(here);
        if (!dir) openView("editor", { props: { root: t.root, path: p } });
      } catch (e) {
        notify({ kind: "error", text: `Could not create ${n}: ${message(e)}` });
      }
    });
  const pkg = packageOf(here);
  const newJava = (kind: string, label: string) => () =>
    askName(`New ${label.toLowerCase()}`, "", "Create", async (n) => {
      if (!/^[A-Za-z_$][\w$]*$/.test(n)) {
        notify({ kind: "error", text: `${n} is not a Java name.` });
        return;
      }
      const p = join(here, `${n}.java`);
      try {
        await call("file.create", { root: t.root, path: p, text: javaSource(pkg ?? "", kind, n) });
        reload(here);
        openView("editor", { props: { root: t.root, path: p } });
      } catch (e) {
        notify({ kind: "error", text: `Could not create ${n}: ${message(e)}` });
      }
    });
  const newPackage = () =>
    askName("New package", pkg ? `${pkg}.` : "", "Create", async (n) => {
      const rel = n
        .replace(/^\.+|\.+$/g, "")
        .split(".")
        .join("/");
      // A name typed from the current package starts with it: keep only the new part.
      const tail =
        pkg && n.startsWith(`${pkg}.`)
          ? n
              .slice(pkg.length + 1)
              .split(".")
              .join("/")
          : rel;
      try {
        await call("file.create", { root: t.root, path: join(here, tail), dir: true });
        reload(here);
      } catch (e) {
        notify({ kind: "error", text: `Could not create ${n}: ${message(e)}` });
      }
    });
  const items: MenuEntry[] = [];
  if (!t.dir)
    items.push(
      { label: "Open", run: () => openView("editor", { props: { root: t.root, path: t.path } }) },
      {
        label: "Open to the side",
        run: () => {
          openView("editor", { props: { root: t.root, path: t.path } });
          const w = ws();
          const v =
            w &&
            Object.values(w.views).find((x) => x.props?.path === t.path && x.type === "editor");
          if (v) splitView(v.id, "row");
        },
      },
      "-",
    );
  items.push({
    label: "New",
    items: [
      ...(pkg !== null
        ? [
            ...JAVA_KINDS.map((k) => ({ label: k.label, run: newJava(k.kind, k.label) })),
            { label: "Package", run: newPackage },
            "-" as const,
          ]
        : []),
      { label: "File", run: create(false) },
      { label: "Folder", run: create(true) },
    ],
  });
  if (t.path) {
    items.push(
      "-",
      {
        label: "Rename…",
        run: () =>
          askName(`Rename ${name}`, name, "Rename to", async (n) => {
            const to = join(parent(t.path), n);
            try {
              await call("file.rename", { root: t.root, from: t.path, to });
              reload(parent(t.path));
              followMove(abs(t.root, t.path), abs(t.root, to));
            } catch (e) {
              notify({ kind: "error", text: `Could not rename ${name}: ${message(e)}` });
            }
          }),
      },
      ...(t.dir
        ? []
        : [
            {
              label: "Duplicate",
              run: () =>
                void call<{ path: string }>("file.duplicate", { root: t.root, path: t.path })
                  .then(() => reload(parent(t.path)))
                  .catch((e) =>
                    notify({ kind: "error", text: `Could not duplicate ${name}: ${message(e)}` }),
                  ),
            },
          ]),
      {
        label: "Delete",
        danger: true,
        run: () =>
          void call<{ trash_id: string }>("file.delete", { root: t.root, path: t.path })
            .then((d) => {
              reload(parent(t.path));
              closeDeleted(abs(t.root, t.path));
              notify({
                kind: "info",
                text: `${name} moved to the trash.`,
                actions: [
                  {
                    label: "Restore",
                    run: () =>
                      void call("file.restore", { id: d.trash_id })
                        .then(() => reload(parent(t.path)))
                        .catch((e) =>
                          notify({
                            kind: "error",
                            text: `Could not restore ${name}: ${message(e)}`,
                          }),
                        ),
                  },
                ],
              });
            })
            .catch((e) =>
              notify({ kind: "error", text: `Could not delete ${name}: ${message(e)}` }),
            ),
      },
    );
  }
  if (t.path && !t.dir) {
    const base = compareBase();
    items.push(
      "-",
      { label: "Compare with HEAD", run: () => compareWithHead(t.root, t.path) },
      { label: "Select for compare", run: () => setCompareBase({ root: t.root, path: t.path }) },
      ...(base && base.root === t.root && base.path !== t.path
        ? [
            {
              label: `Compare with ${base.path.split("/").pop()}`,
              run: () => compareFiles(t.root, base.path, t.path),
            },
          ]
        : []),
    );
  }
  const at = abs(t.root, t.path).replace(/\/$/, "");
  items.push("-", {
    label: "Git",
    items: [
      ...(t.dir ? [] : [{ label: "History of the file", run: () => void openHistory(at) }]),
      {
        label: t.dir ? "Timeline of the folder" : "Timeline of the file",
        run: () => void openTimelineOf(at, t.dir),
      },
    ],
  });
  items.push(
    "-",
    { label: "Copy path", run: () => void copy(abs(t.root, t.path).replace(/\/$/, "")) },
    ...(t.path ? [{ label: "Copy relative path", run: () => void copy(t.path) }] : []),
  );
  return items;
}

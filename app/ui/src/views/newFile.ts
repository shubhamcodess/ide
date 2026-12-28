/**
 * Everything *New* can make in a folder: Java and Kotlin types with their
 * package, packages, common files. The right-click menu, the button above the
 * tree and the command use the same list.
 */

import { markedRoot } from "../core/marks";
import type { MenuEntry } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { JVM_BUILD } from "./fileKinds";

export type Lang = "java" | "kotlin";
/** Where a type made from a folder goes. */
export interface Place {
  /** The folder names are counted from, and its package. */
  dir: string;
  pkg: string;
  /** What the name starts with: the project's own package, when made from outside it. */
  start: string;
}
export type Places = Partial<Record<Lang, Place>> & { main?: Lang };

export interface NewChoice {
  group: "Java" | "Kotlin" | "Package" | "Plain" | "Other";
  label: string;
  run: () => void;
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
export const join = (dir: string, name: string) => (dir ? `${dir}/${name}` : name);
/** A file or folder name, or a relative path below the folder; no `..`. */
const valid = (n: string) =>
  n.length > 0 && !n.split("/").some((s) => !s || s === "." || s === "..");

export function askName(
  title: string,
  initial: string,
  verb: string,
  run: (name: string) => Promise<void>,
  check: (name: string) => string | null = (n) =>
    valid(n) ? null : "Type a name (folders with /)",
  shown: (name: string) => string = (n) => n,
) {
  openPicker({
    title,
    placeholder: "Name",
    initial,
    asTyped: true,
    items: (q) => {
      const name = q.trim();
      const wrong = check(name);
      if (wrong) return [{ id: "hint", label: wrong, disabled: true, run: () => {} }];
      return [{ id: name, label: `${verb} ${shown(name)}`, run: () => void run(name) }];
    },
  });
}

/** A folder in a source set: `[root of the sources, language, package]`. */
export function sourceRoot(dir: string): { dir: string; lang: Lang; pkg: string } | null {
  const m = /^((?:.*\/)?src\/[\w-]+\/(java|kotlin))(?:\/(.*))?$/.exec(dir);
  if (!m?.[1]) return null;
  return { dir: m[1], lang: m[2] as Lang, pkg: (m[3] ?? "").split("/").filter(Boolean).join(".") };
}

/** The package a folder stands for: in a source folder by its place, or a marked one; else null. */
export function packageAt(root: string, dir: string): string | null {
  const by = sourceRoot(dir);
  if (by) return by.pkg;
  const full = `${root.replace(/[\\/]+$/, "")}/${dir}`.replace(/\/$/, "");
  const marked = markedRoot(full);
  return marked === null
    ? null
    : full
        .slice(marked.length + 1)
        .split("/")
        .filter(Boolean)
        .join(".");
}

/** Words that cannot be a name, by language: a Java package may be called `in` or `val`. */
const RESERVED: Record<Lang, RegExp> = {
  java: /^(abstract|assert|boolean|break|byte|case|catch|char|class|const|continue|default|do|double|else|enum|extends|false|final|finally|float|for|goto|if|implements|import|instanceof|int|interface|long|native|new|null|package|private|protected|public|return|short|static|strictfp|super|switch|synchronized|this|throw|throws|transient|true|try|void|volatile|while|_)$/,
  kotlin:
    /^(as|break|class|continue|do|else|false|for|fun|if|in|interface|is|null|object|package|return|super|this|throw|true|try|typealias|typeof|val|var|when|while)$/,
};

/** A type's name, with packages before it when wanted (`orders.OrderService`). */
export function parseName(typed: string, lang: Lang): { pkg: string[]; name: string } | null {
  const parts = typed.split(".");
  const ok = (p: string) => /^[\p{L}_$][\p{L}\p{N}_$]*$/u.test(p) && !RESERVED[lang].test(p);
  if (!parts.every(ok)) return null;
  const name = parts.pop() ?? "";
  return { pkg: parts, name };
}

type Template = (name: string) => string;
const JAVA: [string, Template][] = [
  ["Class", (n) => `public class ${n} {\n}\n`],
  ["Interface", (n) => `public interface ${n} {\n}\n`],
  ["Record", (n) => `public record ${n}() {\n}\n`],
  ["Enum", (n) => `public enum ${n} {\n}\n`],
  ["Annotation", (n) => `public @interface ${n} {\n}\n`],
  [
    "Exception",
    (n) =>
      `public class ${n} extends RuntimeException {\n\n    public ${n}(String message) {\n        super(message);\n    }\n\n    public ${n}(String message, Throwable cause) {\n        super(message, cause);\n    }\n}\n`,
  ],
];
const JAVA_TEST: [string, Template] = [
  "Test class",
  (n) =>
    `import org.junit.jupiter.api.Test;\n\nclass ${n} {\n\n    @Test\n    void works() {\n    }\n}\n`,
];
const KOTLIN: [string, Template][] = [
  ["Class", (n) => `class ${n} {\n}\n`],
  ["File", () => ""],
  ["Interface", (n) => `interface ${n} {\n}\n`],
  // A data class needs a property to compile.
  ["Data class", (n) => `data class ${n}(\n    val id: Long,\n)\n`],
  ["Enum class", (n) => `enum class ${n} {\n}\n`],
  ["Object", (n) => `object ${n} {\n}\n`],
  ["Annotation", (n) => `annotation class ${n}\n`],
];

/** The text of a new type in its package. */
export function sourceText(lang: Lang, pkg: string, body: string): string {
  const head = pkg ? `package ${pkg}${lang === "java" ? ";" : ""}\n` : "";
  return head && body ? `${head}\n${body}` : head + body;
}

const OTHER: { label: string; name?: string; ext?: string; text?: string }[] = [
  { label: "Properties", ext: ".properties" },
  { label: "YAML", ext: ".yml" },
  { label: "JSON", ext: ".json", text: "{\n}\n" },
  { label: "XML", ext: ".xml", text: '<?xml version="1.0" encoding="UTF-8"?>\n' },
  { label: "SQL", ext: ".sql" },
  { label: "HTTP requests", ext: ".http", text: "### \nGET http://localhost:8080/\n" },
  { label: "Markdown", ext: ".md" },
  { label: "Shell script", ext: ".sh", text: "#!/usr/bin/env bash\nset -euo pipefail\n" },
  { label: "Dockerfile", name: "Dockerfile", text: "FROM \n" },
  { label: ".gitignore", name: ".gitignore" },
];

/** Loaded when asked for: it needs this file too. */
const fromJson = async (root: string, place: Place, lang: Lang) =>
  (await import("../editor/fileActions")).newFromJson(root, place, lang);

const names = async (root: string, path: string) =>
  (await call<{ entries: { name: string; dir: boolean }[] }>("file.list", { root, path })).entries;

/** The package a project keeps everything in: down while there is one folder and nothing else. */
async function ownPackage(root: string, sources: string): Promise<string> {
  let at = sources;
  for (let i = 0; i < 8; i++) {
    const list = (await names(root, at)).filter((e) => e.name !== ".DS_Store");
    const only = list[0];
    if (list.length !== 1 || !only?.dir) break;
    at = join(at, only.name);
  }
  const pkg = sourceRoot(at)?.pkg;
  return pkg ? `${pkg}.` : "";
}

/**
 * Where Java and Kotlin types made from a folder go: into it, inside a source
 * folder; into the module's sources, from the module or its `src`. Elsewhere
 * none are offered, as they would not compile there.
 */
export async function placesFor(root: string, here: string): Promise<Places> {
  const inside = sourceRoot(here);
  if (inside) {
    const place = { dir: here, pkg: inside.pkg, start: "" };
    // Both compilers read `src/*/java`; only Kotlin's reads `src/*/kotlin`.
    return inside.lang === "java"
      ? { java: place, kotlin: place, main: "java" }
      : { kotlin: place, main: "kotlin" };
  }
  const marked = packageAt(root, here);
  if (marked !== null) {
    const place = { dir: here, pkg: marked, start: "" };
    return { java: place, kotlin: place, main: "java" };
  }
  const m = /^(.*?)(?:(?:^|\/)src(?:\/([\w-]+))?)?$/.exec(here);
  const module = m?.[1] ?? here;
  if (!(await names(root, module)).some((e) => !e.dir && JVM_BUILD.test(e.name))) return {};
  const set = join(module, `src/${m?.[2] ?? "main"}`);
  const has = await names(root, set).catch(() => []);
  const out: Places = {};
  for (const lang of ["java", "kotlin"] as const) {
    if (!has.some((e) => e.dir && e.name === lang)) continue;
    const dir = join(set, lang);
    out[lang] = { dir, pkg: "", start: await ownPackage(root, dir) };
    out.main ??= lang;
  }
  out.kotlin ??= out.java;
  return out;
}

/** Everything that can be made in `here`; `made` shows the new path (and opens a file). */
export function newChoices(
  root: string,
  here: string,
  places: Places,
  made: (path: string, dir: boolean) => void,
): NewChoice[] {
  const create = async (path: string, more: { text?: string; dir?: boolean }) => {
    try {
      await call("file.create", { root, path, ...more });
      made(path, !!more.dir);
    } catch (e) {
      notify({ kind: "error", text: `Could not create ${path.split("/").pop()}: ${message(e)}` });
    }
  };
  const nameCheck = (lang: Lang) => (n: string) =>
    parseName(n, lang) ? null : "Type a name (packages before it with a dot)";
  const full = (p: Place, n: string) => (p.pkg ? `${p.pkg}.${n}` : n);
  const type = (lang: Lang, p: Place, label: string, body: Template) => () =>
    askName(
      `New ${lang === "java" ? "Java" : "Kotlin"} ${label.toLowerCase()}`,
      p.start,
      "Create",
      async (typed) => {
        const n = parseName(typed, lang);
        if (!n) return;
        const pkg = [p.pkg, ...n.pkg].filter(Boolean).join(".");
        const file = [p.dir, ...n.pkg, `${n.name}.${lang === "java" ? "java" : "kt"}`].join("/");
        await create(file, { text: sourceText(lang, pkg, body(n.name)) });
      },
      nameCheck(lang),
      (n) => full(p, n),
    );
  const out: NewChoice[] = [];
  const add = (group: NewChoice["group"], label: string, run: () => void) =>
    out.push({ group, label, run });
  const { java, kotlin } = places;
  if (java) {
    const inTests = /(^|\/)src\/\w*test\w*\//i.test(`${java.dir}/`);
    for (const [label, body] of inTests ? [JAVA_TEST, ...JAVA] : JAVA)
      add("Java", label, type("java", java, label, body));
  }
  if (java) add("Java", "Type from JSON", () => void fromJson(root, java, "java"));
  if (kotlin)
    for (const [label, body] of KOTLIN) add("Kotlin", label, type("kotlin", kotlin, label, body));
  if (kotlin) add("Kotlin", "Type from JSON", () => void fromJson(root, kotlin, "kotlin"));
  const at = places.main && places[places.main];
  if (at) {
    add("Package", "Package", () =>
      askName(
        "New package",
        at.start,
        "Create",
        (n) => create([at.dir, ...n.split(".")].join("/"), { dir: true }),
        nameCheck(places.main ?? "java"),
        (n) => full(at, n),
      ),
    );
    if (java?.pkg)
      add(
        "Package",
        "package-info.java",
        () => void create(join(java.dir, "package-info.java"), { text: `package ${java.pkg};\n` }),
      );
    if (java && sourceRoot(java.dir)?.pkg === "")
      add("Package", "module-info.java", () =>
        askName(
          "New module-info.java: the module's name",
          java.start.replace(/\.$/, ""),
          "Create module",
          (n) => create(join(java.dir, "module-info.java"), { text: `module ${n} {\n}\n` }),
          nameCheck("java"),
        ),
      );
  }
  const plain = (dir: boolean) => () =>
    askName(dir ? "New folder" : "New file", "", "Create", (n) =>
      create(join(here, n), dir ? { dir } : {}),
    );
  add("Plain", "File", plain(false));
  add("Plain", "Folder", plain(true));
  for (const o of OTHER)
    add("Other", o.label, () => {
      const text = o.text;
      if (o.name) return void create(join(here, o.name), { text });
      const named = (n: string) => (n.toLowerCase().endsWith(o.ext ?? "") ? n : `${n}${o.ext}`);
      askName(
        `New ${o.label} file`,
        "",
        "Create",
        (n) => create(join(here, named(n)), { text }),
        undefined,
        named,
      );
    });
  return out;
}

/** The *New* submenu: the project's main language at once, the other one step away. */
export function newMenu(choices: NewChoice[], main: Lang = "java"): MenuEntry[] {
  const of = (g: NewChoice["group"], before = "") =>
    choices
      .filter((c) => c.group === g)
      .map((c) => ({
        label: before ? `${before} ${c.label.toLowerCase().replace("json", "JSON")}` : c.label,
        run: c.run,
      }));
  const [first, second] =
    main === "java" ? (["Java", "Kotlin"] as const) : (["Kotlin", "Java"] as const);
  const rest = of(second);
  return [
    ...of(first, first),
    ...(rest.length ? [{ label: second, items: rest }] : []),
    "-",
    ...of("Package"),
    "-",
    ...of("Plain"),
    { label: "Other", items: of("Other") },
  ];
}

/** The tree on screen: the folder its selection is in, and how it shows something new. */
export interface TreeHere {
  root: string;
  here: () => string;
  made: (path: string, dir: boolean) => void;
  /** A renamed folder stays open. */
  moved: (from: string, to: string) => void;
  /** What is chosen, from the top down. */
  chosen: () => { path: string; dir: boolean }[];
  /** Shows files and folders and chooses them. */
  select: (paths: string[]) => Promise<void>;
  /** Opens every folder below one ("" for all), or closes them. */
  expand: (dir: string) => Promise<void>;
  collapse: (dir: string) => void;
  /** Opens or closes this folder alone, and chooses it. */
  fold: (dir: string, open: boolean) => Promise<void>;
  /** Every row, from the top down. */
  rows: () => { path: string; dir: boolean; open: boolean }[];
}
let shown: TreeHere | null = null;
export const setTreeHere = (t: TreeHere | null) => {
  shown = t;
};
export const treeHere = () => shown;
export const treeMoved = (root: string, from: string, to: string) => {
  if (shown?.root === root) shown.moved(from, to);
};
export const clearTreeHere = (t: TreeHere) => {
  if (shown === t) shown = null;
};

/** *New…* for the selected folder: one list to search, as IntelliJ's + button. */
export async function openNew() {
  const t = shown;
  if (!t) {
    notify({
      kind: "info",
      text: "Open Files first: something new goes into the folder selected there.",
    });
    return;
  }
  const here = t.here();
  const places = await placesFor(t.root, here).catch(() => ({}) as Places);
  const list = newChoices(t.root, here, places, t.made);
  // The project's own language first.
  if (places.main === "kotlin")
    list.sort((a, b) => Number(b.group === "Kotlin") - Number(a.group === "Kotlin"));
  openPicker({
    title: `New in ${here.split("/").pop() || t.root.split(/[\\/]/).pop()}`,
    placeholder: "Search what to make",
    items: () =>
      list.map((c) => ({
        id: `${c.group}.${c.label}`,
        label:
          c.group === "Java" || c.group === "Kotlin"
            ? `${c.group} ${c.label.toLowerCase().replace("json", "JSON")}`
            : c.label,
        run: c.run,
      })),
  });
}

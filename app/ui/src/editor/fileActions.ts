/**
 * What can be done with a file by its type (FA2): Java and Kotlin as JSON and
 * back, their tests, formats of configuration, and builds in a terminal. The
 * tree's and the editor's menus and the commands use these alike.
 */

import { openView } from "../core/layout";
import { notify } from "../core/notify";
import { copyToClipboard, readClipboard } from "../core/os";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { askName, join, type Place, parseName, placesFor, sourceRoot } from "../views/newFile";
import { applyEditSet, type Change, type EditSet } from "./apply";
import { projectOf, runLens } from "./codeTools";
import { currentText } from "./compare";
import { type DataFormat, dataFormat, formatJson, keyPath, layoutOf, sortProperties } from "./data";
import type { Encoding, Pos } from "./doc";
import { openFind, setFind } from "./find";
import { goTo } from "./goto";
import { offerEditSet } from "./preview";
import { activeFile, activeSurface, openEditors, unsavedText, withWork } from "./state";

export interface FileAt {
  root: string;
  path: string;
}
const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
export const abs = (f: FileAt) => `${f.root.replace(/[\\/]+$/, "")}/${f.path}`.replace(/\/$/, "");
const dirOf = (p: string) => p.split("/").slice(0, -1).join("/");
const nameOf = (p: string) => p.split("/").pop() ?? p;
const failed = (what: string) => (e: unknown) =>
  notify({ kind: "error", text: `${what}: ${message(e)}` });

export async function copyText(text: string, said: string) {
  try {
    await copyToClipboard(text);
    notify({ kind: "success", text: said });
  } catch {
    notify({ kind: "error", text: "Copying is not allowed here." });
  }
}

/** The file's text as it is on screen: unsaved text of a hidden tab too. */
export const textNow = async (f: FileAt) =>
  unsavedText.get(abs(f))?.text ?? currentText(f.root, f.path);

/** Puts new text in a file: in its editor, or on disk with an undo. */
export async function rewrite(f: FileAt, before: string, after: string, label: string) {
  if (before === after) {
    notify({ kind: "info", text: `${label}: nothing to change.` });
    return;
  }
  const ed = openEditors.get(abs(f));
  if (ed) {
    ed.setText(after);
    return;
  }
  const lines = before.split("\n");
  const end = { line: lines.length - 1, col: lines.at(-1)?.length ?? 0 };
  const edits = [{ range: { start: { line: 0, col: 0 }, end }, text: after }];
  await applyEditSet({ changes: [{ kind: "text", path: abs(f), edits }] }, label);
}

// ---- Java and Kotlin ----------------------------------------------------

const JVM = /\.(java|kt)$/;
export const isJvm = (path: string) => JVM.test(path) && !/(package|module)-info\.java$/.test(path);

/** A sample of the class as JSON on the clipboard; from the editor, of the one under the cursor. */
export async function copyAsJson(f: FileAt, atCursor = false) {
  const s = activeSurface();
  const at = atCursor && s?.file === abs(f) ? s.at() : null;
  try {
    const r = await withWork(
      "Reading the fields…",
      textNow(f).then((text) =>
        call<{ name: string; json: string; missing: string[]; cut: boolean }>(
          "code.sample",
          { ...f, text, ...(at ? { line: at.line, col: at.col } : {}) },
          60_000,
        ),
      ),
    );
    if (!r) return;
    const notes = [
      r.missing.length
        ? `Not found, so written as null: ${r.missing.slice(0, 4).join(", ")}${r.missing.length > 4 ? "…" : ""}.`
        : "",
      r.cut ? "It was cut short: the types go very deep." : "",
    ].filter(Boolean);
    await copyText(r.json, [`Copied ${r.name} as JSON.`, ...notes].join(" "));
  } catch (e) {
    failed("No JSON was made")(e);
  }
}

const isJson = (t: string) => {
  try {
    const v = JSON.parse(t);
    return typeof v === "object" && v !== null;
  } catch {
    return false;
  }
};

const STYLES = {
  java: [
    ["record", "record"],
    ["lombok", "class with Lombok"],
    ["class", "class with getters and setters"],
  ],
  kotlin: [["data", "data class"]],
} as const;

/** Asks for a name and style, and makes the type that reads `json`. */
function makeType(root: string, place: Place, lang: "java" | "kotlin", json: string, name = "") {
  openPicker({
    title: `${lang === "java" ? "Java" : "Kotlin"} type from JSON`,
    placeholder: "Name",
    initial: place.start + name,
    asTyped: true,
    items: (q) => {
      const n = parseName(q.trim(), lang);
      if (!n)
        return [
          {
            id: "hint",
            label: "Type a name (packages before it with a dot)",
            disabled: true,
            run: () => {},
          },
        ];
      const pkg = [place.pkg, ...n.pkg].filter(Boolean).join(".");
      return STYLES[lang].map(([style, label]) => ({
        id: style,
        label: `Create ${label} ${pkg ? `${pkg}.` : ""}${n.name}`,
        run: () =>
          void (async () => {
            const path = [place.dir, ...n.pkg, `${n.name}.${lang === "java" ? "java" : "kt"}`].join(
              "/",
            );
            const { text } = await call<{ text: string }>("code.from_json", {
              json,
              name: n.name,
              style,
              package: pkg,
            });
            await call("file.create", { root, path, text });
            openView("editor", { props: { root, path } });
          })().catch(failed(`Could not create ${n.name}`)),
      }));
    },
  });
}

/** *New › From JSON*: takes the clipboard when it holds JSON, else asks for it. */
export async function newFromJson(root: string, place: Place, lang: "java" | "kotlin") {
  const clip = await readClipboard().catch(() => "");
  if (isJson(clip)) return makeType(root, place, lang, clip);
  openPicker({
    title: "Type from JSON",
    placeholder: "Paste the JSON here",
    asTyped: true,
    items: (q) => [
      isJson(q)
        ? { id: "go", label: "Next: its name", run: () => makeType(root, place, lang, q) }
        : {
            id: "hint",
            label: q.trim() ? "This is not a JSON object or list yet" : "Paste a JSON object",
            disabled: true,
            run: () => {},
          },
    ],
  });
}

/** Where types for a data file go: the module's own sources, from the nearest module up. */
async function placeNear(f: FileAt) {
  let at = dirOf(f.path).replace(/((?:^|\/)src\/[\w-]+)\/.*$/, "$1");
  for (;;) {
    const p = await placesFor(f.root, at).catch(() => null);
    if (p?.main) return p;
    if (!at) return null;
    at = dirOf(at);
  }
}

const typeName = (file: string) =>
  nameOf(file)
    .replace(/\.\w+$/, "")
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean)
    .map((w) => (w[0]?.toUpperCase() ?? "") + w.slice(1))
    .join("")
    .replace(/^\d+/, "");

/** A class that reads this JSON file, in the module's sources. */
export async function typeFromFile(f: FileAt) {
  try {
    const json = await textNow(f);
    const places = await placeNear(f);
    const lang = places?.main;
    const place = lang && places[lang];
    if (!place) {
      notify({ kind: "info", text: "There is no module with Java or Kotlin sources around it." });
      return;
    }
    makeType(f.root, place, lang, json, typeName(f.path));
  } catch (e) {
    failed("No class was made")(e);
  }
}

/** `a.b.Order` for a file of Java or Kotlin, `a.b` for a folder in its sources. */
export async function copyTypeReference(f: FileAt) {
  try {
    const pkg = /^\s*package\s+([\w.`]+)/m.exec(await textNow(f))?.[1]?.replace(/`/g, "");
    const ref = [pkg, nameOf(f.path).replace(JVM, "")].filter(Boolean).join(".");
    await copyText(ref, `Copied ${ref}`);
  } catch (e) {
    failed("Not copied")(e);
  }
}

/** Opens a file at the type it is named after and runs `then` once the server knows it. */
export async function onType(f: FileAt, then: () => void) {
  const name = nameOf(f.path).replace(JVM, "");
  const lines = (await textNow(f).catch(() => "")).split("\n");
  const decl = new RegExp(`\\b(?:class|interface|enum|record|object)\\s+(${name})\\b`);
  const line = lines.findIndex((l) => decl.test(l) && !/^\s*(\*|\/\/)/.test(l));
  const col = (lines[line]?.search(decl) ?? 0) + (decl.exec(lines[line] ?? "")?.[0].length ?? 0);
  goTo(f.root, f.path, Math.max(0, line) + 1, line < 0 ? 1 : col - name.length + 1);
  const ready = () => activeSurface()?.file === abs(f) && activeSurface()?.lsp()?.ready;
  let waiting = true;
  const ok = await withWork(
    "Waiting for the Java server…",
    (async () => {
      for (let i = 0; waiting && i < 600; i++) {
        if (ready()) return true;
        await new Promise((r) => setTimeout(r, 200));
      }
      return false;
    })(),
  );
  waiting = false;
  if (ok) then();
  else if (ok === false)
    notify({ kind: "info", text: "The Java server is not ready yet; see the status line." });
}

// ---- tests --------------------------------------------------------------

const TEST_NAME = /^(?:Test(?=[A-Z]))?(.+?)(?:IntegrationTests?|Tests?|IT|Spec)$/;
const inTests = (path: string) => /(^|\/)src\/[\w-]*test[\w-]*\//i.test(path);
export const isTest = (path: string) => isJvm(path) && inTests(path);

/** Names a test of `name` may have, or the class that a test is of. */
export function counterparts(path: string): string[] {
  const name = nameOf(path).replace(JVM, "");
  if (inTests(path)) {
    const of = TEST_NAME.exec(name)?.[1] ?? /^Test([A-Z].*)$/.exec(name)?.[1];
    return of ? [of] : [];
  }
  return ["Test", "Tests", "IT", "IntegrationTest", "IntegrationTests", "Spec"]
    .map((s) => name + s)
    .concat(`Test${name}`);
}

/** How much of the way to `b` is shared with `a`, by folders and package. */
const near = (a: string, b: string) => {
  const [x, y] = [dirOf(a).split("/"), dirOf(b).split("/")];
  let n = 0;
  while (n < x.length && x[n] === y[n]) n++;
  return n * 2 + (sourceRoot(dirOf(a))?.pkg === sourceRoot(dirOf(b))?.pkg ? 1 : 0);
};

/** From a class to its test and back; a test that is not there can be made. */
export async function goToTest(f: FileAt) {
  const names = counterparts(f.path);
  const test = inTests(f.path);
  try {
    const found = await withWork(
      "Looking for it…",
      Promise.all(
        names.map((query) =>
          call<{ files: FileAt[] }>("search.files", { query, roots: [f.root], limit: 200 }),
        ),
      ),
    );
    if (!found) return;
    const seen = new Map<string, FileAt>();
    for (const { files } of found)
      for (const x of files)
        if (
          isJvm(x.path) &&
          inTests(x.path) !== test &&
          names.includes(nameOf(x.path).replace(JVM, ""))
        )
          seen.set(abs(x), x);
    const list = [...seen.values()].sort((a, b) => near(f.path, b.path) - near(f.path, a.path));
    const open = (x: FileAt) => goTo(x.root, x.path, 1);
    const best = list[0];
    // The one in the same package is the one; others only when there is none.
    const same = list.filter(
      (x) => sourceRoot(dirOf(x.path))?.pkg === sourceRoot(dirOf(f.path))?.pkg,
    );
    if (best && (list.length === 1 || same.length === 1)) return open(same[0] ?? best);
    if (best) {
      openPicker({
        title: test ? "Go to the tested class" : "Go to test",
        placeholder: "Filter",
        items: () =>
          list.map((x) => ({
            id: abs(x),
            label: nameOf(x.path),
            description: dirOf(x.path),
            run: () => open(x),
          })),
      });
      return;
    }
    if (test) notify({ kind: "info", text: "The class it tests was not found by its name." });
    else createTest(f);
  } catch (e) {
    failed("Tests could not be looked for")(e);
  }
}

/** The test of a class: same package, in the module's test sources. */
export function testFor(path: string, name: string): { path: string; text: string } | null {
  const src = sourceRoot(dirOf(path));
  if (!src || inTests(path)) return null;
  const dir = dirOf(path).replace(/(^|\/)src\/[\w-]+\//, "$1src/test/");
  const kotlin = path.endsWith(".kt");
  const head = src.pkg ? `package ${src.pkg}${kotlin ? "" : ";"}\n\n` : "";
  const body = kotlin
    ? `import org.junit.jupiter.api.Test\n\nclass ${name} {\n\n    @Test\n    fun works() {\n    }\n}\n`
    : `import org.junit.jupiter.api.Test;\n\nclass ${name} {\n\n    @Test\n    void works() {\n    }\n}\n`;
  return { path: `${dir}/${name}.${kotlin ? "kt" : "java"}`, text: head + body };
}

function createTest(f: FileAt) {
  const name = `${nameOf(f.path).replace(JVM, "")}Test`;
  if (!testFor(f.path, name)) {
    notify({ kind: "info", text: "It has no test, and it is not in a module's sources." });
    return;
  }
  askName(
    "There is no test yet",
    name,
    "Create",
    async (n) => {
      const t = testFor(f.path, n);
      if (!t) return;
      try {
        await call("file.create", { root: f.root, ...t });
        openView("editor", { props: { root: f.root, path: t.path } });
      } catch (e) {
        failed(`Could not create ${n}`)(e);
      }
    },
    (n) => (parseName(n, "java")?.pkg.length === 0 ? null : "Type a class name"),
    (n) => testFor(f.path, n)?.path ?? n,
  );
}

interface Discovery {
  root: string;
  modules: {
    module: string;
    dir: string;
    classes: { id: string; file: string; nested_in?: string }[];
  }[];
}

/** What to run for a file or folder: whole modules in it, else its classes. */
export function testsUnder(d: Discovery, path: string) {
  const under = (x: string) => !path || x === path || x.startsWith(`${path}/`);
  return d.modules.flatMap((m) => {
    if (!m.classes.length) return [];
    if (under(m.dir) || (!m.dir && !path)) return [{ module: m.module }];
    return m.classes
      .filter((c) => !c.nested_in && under(c.file))
      .map((c) => ({ module: m.module, class: c.id }));
  });
}

/** Runs the tests of a file, or of everything under a folder. */
export async function runTestsIn(f: FileAt) {
  try {
    const at = abs(f);
    // A folder is asked for by a file in it.
    const root = await projectOf(isJvm(f.path) ? at : `${at}/pom.xml`);
    if (!root) {
      notify({ kind: "info", text: "There is no Maven or Gradle build around it." });
      return;
    }
    const d = await withWork(
      "Looking for tests…",
      call<Discovery>("test.discover", { path: root }, 120_000),
    );
    if (!d) return;
    const tests = testsUnder(d, at.startsWith(`${root}/`) ? at.slice(root.length + 1) : "");
    if (!tests.length) {
      notify({ kind: "info", text: `There are no tests in ${nameOf(f.path) || "this folder"}.` });
      return;
    }
    await runLens({
      line: 0,
      kind: "folder",
      title: `Run tests in ${nameOf(f.path) || nameOf(f.root)}`,
      run: { command: "test.run", params: { path: root, tests } },
    });
  } catch (e) {
    failed("The tests could not run")(e);
  }
}

// ---- folders ------------------------------------------------------------

/** Find in files, only in this folder. */
export function findIn(f: FileAt) {
  setFind("include", f.path ? `${f.path}/**` : "");
  openFind();
}

const MANY = 500;
/** The Java files under a folder; more than `MANY` stops at one above. */
async function javaFiles(root: string, dir: string): Promise<string[]> {
  const out: string[] = [];
  const todo = [dir];
  for (let d = todo.pop(); d !== undefined && out.length <= MANY; d = todo.pop()) {
    const r = await call<{ entries: { name: string; dir: boolean }[] }>("file.list", {
      root,
      path: d,
    });
    for (const e of r.entries)
      if (e.dir) {
        if (!/^(\..*|target|build|out|node_modules)$/.test(e.name)) todo.push(join(d, e.name));
      } else if (e.name.endsWith(".java")) out.push(join(d, e.name));
  }
  return out;
}

/** Formats, or organises the imports of, every Java file here, shown before it is done. */
export async function tidy(f: FileAt, dir: boolean, what: "format" | "organize_imports") {
  const label = what === "format" ? "Format" : "Organise imports";
  let going = true;
  const work = async () => {
    const files = dir ? await javaFiles(f.root, f.path) : [f.path];
    if (!files.length) throw new Error("there are no Java files in it");
    if (files.length > MANY)
      throw new Error(`it has more than ${MANY} Java files; take a smaller folder`);
    const changes: Change[] = [];
    const wrong: string[] = [];
    for (const path of files) {
      if (!going) break;
      const at = abs({ root: f.root, path });
      try {
        const r = await call<EditSet & { edit?: EditSet }>(`lsp.${what}`, { path: at }, 120_000);
        changes.push(...((r.edit ?? r).changes ?? []).filter((c) => c.edits?.length));
      } catch (e) {
        wrong.push(`${nameOf(path)} (${message(e)})`);
        // The server itself is not there: the others would say the same.
        if (wrong.length === 1 && !changes.length && path === files[0]) throw e;
      } finally {
        // Opened for this alone.
        if (!openEditors.has(at)) void call("lsp.close", { path: at }).catch(() => {});
      }
    }
    return { changes, wrong };
  };
  try {
    const r = await withWork(`${label}: ${nameOf(f.path) || "all files"}…`, work());
    going = false;
    if (!r) return;
    if (r.wrong.length)
      notify({
        kind: "error",
        text: `${label}: left out ${r.wrong.slice(0, 3).join(", ")}${r.wrong.length > 3 ? ` and ${r.wrong.length - 3} more` : ""}.`,
      });
    if (r.changes.length || !r.wrong.length) await offerEditSet({ changes: r.changes }, label);
  } catch (e) {
    going = false;
    failed(`${label} failed`)(e);
  }
}

// ---- JSON, YAML, properties ---------------------------------------------

/** The indentation a JSON file has. */
const unitOf = (text: string) => /^([ \t]+)\S/m.exec(text)?.[1] ?? "  ";

/** The place in `after` with as much text before it as `at` has in `before`. */
export function sameInk(before: string, after: string, at: Pos): Pos {
  const lines = before.split("\n");
  const head = [...lines.slice(0, at.line), (lines[at.line] ?? "").slice(0, at.col)].join("");
  let left = head.replace(/\s/g, "").length;
  let i = 0;
  while (i < after.length && left > 0) if (!/\s/.test(after[i++] ?? " ")) left--;
  const done = after.slice(0, i).split("\n");
  return { line: done.length - 1, col: done.at(-1)?.length ?? 0 };
}

export async function formatData(f: FileAt, sort = false) {
  const label = sort ? "Sort keys" : "Format";
  try {
    const text = await textNow(f);
    const kind = layoutOf(f.path);
    const next =
      kind === "json"
        ? formatJson(text, unitOf(text), sort)
        : sort
          ? sortProperties(text)
          : kind
            ? (await call<{ text: string }>("data.format", { text, format: kind })).text
            : text;
    const ed = openEditors.get(abs(f));
    const at = ed?.at();
    await rewrite(f, text, next, label);
    if (ed && at && !sort) {
      // Only white space moved: the cursor stays at its character.
      const place = sameInk(text, next, at);
      ed.gotoLine(place.line + 1, place.col + 1);
    }
  } catch (e) {
    failed(`${label} failed`)(e);
  }
}

export async function copyKeyPath() {
  const s = activeSurface();
  const f = activeFile();
  const kind = f && dataFormat(f.path);
  if (!s || !f || !kind || s.file !== abs(f)) return;
  const text = s.text();
  const at = s.at();
  const pos = text.split("\n").slice(0, at.line).join("\n").length + (at.line ? 1 : 0) + at.col;
  const path = keyPath(kind, text, pos);
  if (path) await copyText(path, `Copied ${path}`);
  else notify({ kind: "info", text: "There is no key here." });
}

const EXT: Record<DataFormat, string> = { json: "json", yaml: "yml", properties: "properties" };

/** The same data in another format, in a new file beside this one. */
export async function convertTo(f: FileAt, to: DataFormat) {
  const from = dataFormat(f.path);
  if (!from) return;
  try {
    const text = await textNow(f);
    const r = await call<{ text: string }>("data.convert", { text, from, to });
    const path = f.path.replace(/\.[^./]+$/, `.${EXT[to]}`);
    await call("file.create", { root: f.root, path, text: r.text });
    openView("editor", { props: { root: f.root, path } });
    const comments = from !== "json" && /^\s*#(?!---)/m.test(text);
    notify({
      kind: "success",
      text: `Made ${nameOf(path)}; ${nameOf(f.path)} is still there.${comments ? " Comments were not carried over." : ""}`,
    });
  } catch (e) {
    failed("Not converted")(e);
  }
}

// ---- builds and containers, in a terminal -------------------------------

const windows = () => /Win/.test(navigator.platform);
/** A name as one word for the shell. */
export const quoted = (s: string) =>
  /^[\w@%+=:,./-]+$/.test(s) ? s : `'${s.replace(/'/g, windows() ? "''" : "'\\''")}'`;

export function inTerminal(f: FileAt, dir: string, title: string, run: string) {
  openView("terminal", {
    props: {
      title,
      cwd: abs({ root: f.root, path: dir }),
      run,
      key: `${Date.now()}`,
    },
    where: "bottom",
  });
}

/** The build's own wrapper, from the module up; else the tool that is installed. */
export async function buildTool(f: FileAt, tool: "maven" | "gradle"): Promise<string> {
  const plain = tool === "maven" ? "mvn" : "gradle";
  const wrapper =
    (tool === "maven" ? "mvnw" : "gradlew") +
    (windows() ? (tool === "maven" ? ".cmd" : ".bat") : "");
  let up = "./";
  for (let at = dirOf(f.path); ; at = dirOf(at)) {
    const list = await call<{ entries: { name: string; dir: boolean }[] }>("file.list", {
      root: f.root,
      path: at,
    }).catch(() => null);
    const names = list?.entries.map((e) => e.name) ?? [];
    if (names.includes(wrapper)) {
      const cmd = up + wrapper;
      if (windows()) return cmd.replace(/\//g, "\\");
      const info = await call<{ executable: boolean | null }>("file.info", {
        root: f.root,
        path: join(at, wrapper),
      }).catch(() => null);
      return info?.executable === false ? `sh ${cmd}` : cmd;
    }
    // Another repository above has its own.
    if (!at || names.includes(".git")) return plain;
    up = up === "./" ? "../" : `${up}../`;
  }
}

export async function runBuild(f: FileAt, tool: "maven" | "gradle", goals: string) {
  const cmd = await buildTool(f, tool);
  const dir = dirOf(f.path);
  inTerminal(f, dir, `${nameOf(dir) || nameOf(f.root)}: ${goals}`, `${cmd} ${goals}`);
}

export function askBuild(f: FileAt, tool: "maven" | "gradle") {
  askName(
    tool === "maven" ? "Run Maven goals" : "Run Gradle tasks",
    "",
    "Run",
    (goals) => runBuild(f, tool, goals),
    (n) =>
      n
        ? null
        : tool === "maven"
          ? "Type goals and options, such as clean install -DskipTests"
          : "Type tasks and options, such as clean build -x test",
    (n) => `${tool === "maven" ? "mvn" : "gradle"} ${n}`,
  );
}

/** An image name out of a folder's: lower case, and only what an image name may have. */
export const imageName = (dir: string) =>
  dir
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "") || "app";

export function dockerBuild(f: FileAt) {
  const dir = dirOf(f.path);
  const tag = imageName(nameOf(dir) || nameOf(f.root));
  inTerminal(f, dir, `Build ${tag}`, `docker build -t ${tag} -f ${quoted(nameOf(f.path))} .`);
}

export function compose(f: FileAt, what: string) {
  const name = nameOf(f.path);
  inTerminal(f, dirOf(f.path), `${name}: ${what}`, `docker compose -f ${quoted(name)} ${what}`);
}

// ---- every file ---------------------------------------------------------

export interface FileInfo {
  eol: "lf" | "crlf" | null;
  encoding: Encoding | null;
  executable: boolean | null;
  /** Bytes that its encoding has no character for. */
  broken?: boolean;
}
const UNKNOWN: FileInfo = { eol: null, encoding: null, executable: null };
/** For a menu that is about to open: a slow disk leaves its items out, not the menu. */
export const fileInfo = (f: FileAt): Promise<FileInfo> =>
  Promise.race([
    call<FileInfo>("file.info", { ...f }).catch(() => UNKNOWN),
    new Promise<FileInfo>((r) => setTimeout(() => r(UNKNOWN), 300)),
  ]);

/** Saves what is unsaved first, as the file on disk is what changes. */
export async function setFile(f: FileAt, change: { eol?: "lf" | "crlf"; executable?: boolean }) {
  const name = nameOf(f.path);
  try {
    const ed = openEditors.get(abs(f));
    if (ed && ed.text() !== ed.savedText()) await ed.save();
    await call("file.set", { ...f, ...change });
    await ed?.reload();
    notify({
      kind: "success",
      text: change.eol
        ? `${name} now has ${change.eol === "crlf" ? "Windows (CRLF)" : "Unix (LF)"} line ends.`
        : change.executable
          ? `${name} may be run now.`
          : `${name} may not be run any more.`,
    });
  } catch (e) {
    failed(`${name} was not changed`)(e);
  }
}

/** Reads the file again; unsaved text is replaced only with an undo at hand. */
export async function reloadFile(f: FileAt) {
  try {
    await openEditors.get(abs(f))?.reload();
  } catch (e) {
    failed("Could not read it again")(e);
  }
}

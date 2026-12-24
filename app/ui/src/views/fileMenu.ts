/**
 * The part of the right-click menus that depends on what a file is (FA2).
 * The tree puts it first; the editor's own menu takes what it lacks.
 */

import type { MenuEntry, MenuItem } from "../core/menu";
import { notify } from "../core/notify";
import { inShell, openFile, opensOutside } from "../core/os";
import { addLibrary } from "../editor/addLibrary";
import { absolute, loadBuild } from "../editor/build";
import { type DataFormat, dataFormat, layoutOf } from "../editor/data";
import { encodingLabel, pickEncoding } from "../editor/encoding";
import {
  abs,
  askBuild,
  compose,
  convertTo,
  copyAsJson,
  copyText,
  copyTypeReference,
  dockerBuild,
  type FileAt,
  type FileInfo,
  findIn,
  formatData,
  goToTest,
  inTerminal,
  isJvm,
  isTest,
  onType,
  quoted,
  reloadFile,
  runBuild,
  runTestsIn,
  setFile,
  tidy,
  typeFromFile,
} from "../editor/fileActions";
import { showHierarchy } from "../editor/hierarchy";
import { findUsages } from "../editor/navigate";
import { openEditors } from "../editor/state";
import { toKotlin } from "../editor/toKotlin";
import { sourceRoot } from "./newFile";

const nameOf = (p: string) => p.split("/").pop() ?? p;
const dirOf = (p: string) => p.split("/").slice(0, -1).join("/");
const FORMATS: Record<DataFormat, string> = {
  json: "JSON",
  yaml: "YAML",
  properties: "properties",
};

/** Files that somebody may want to run: scripts and names without an ending. */
const RUNS = /\.(sh|bash|zsh|command|py|rb|pl|js|mjs)$|^[^.]+$/i;

/** Maven, Gradle, containers and scripts: what a build file can start in a terminal. */
export function buildItems(f: FileAt): MenuEntry[] {
  const name = nameOf(f.path);
  const maven = name === "pom.xml";
  if (maven || /^build\.gradle(\.kts)?$/.test(name)) {
    const tool = maven ? "maven" : "gradle";
    const goals = maven
      ? ["clean", "compile", "test", "package", "verify", "install"]
      : ["clean", "classes", "test", "assemble", "build"];
    const say = maven ? "Maven" : "Gradle";
    return [
      { label: "Add a dependency…", run: () => void addLibrary(f) },
      { label: `Load ${say} changes`, run: () => void loadBuild(absolute(f.root, f.path)) },
      {
        label: `Run ${say}`,
        items: [
          ...goals.map((g) => ({ label: g, run: () => void runBuild(f, tool, g) })),
          "-",
          {
            label: "Show dependencies",
            run: () => void runBuild(f, tool, maven ? "dependency:tree" : "dependencies"),
          },
          { label: maven ? "Other goals…" : "Other tasks…", run: () => askBuild(f, tool) },
        ],
      },
    ];
  }
  if (/^(dockerfile|containerfile)(\..+)?$|\.dockerfile$/i.test(name))
    return [{ label: "Build image", run: () => dockerBuild(f) }];
  if (/^(docker-)?compose.*\.ya?ml$/i.test(name))
    return [
      {
        label: "Compose",
        items: [
          { label: "Up", run: () => compose(f, "up -d") },
          { label: "Build and up", run: () => compose(f, "up -d --build") },
          { label: "Follow logs", run: () => compose(f, "logs -f --tail 200") },
          { label: "List services", run: () => compose(f, "ps") },
          "-",
          { label: "Down", run: () => compose(f, "down") },
        ],
      },
    ];
  if (/\.(sh|bash|zsh)$/i.test(name))
    return [
      {
        label: "Run in terminal",
        run: () =>
          inTerminal(
            f,
            dirOf(f.path),
            name,
            `${name.toLowerCase().endsWith("zsh") ? "zsh" : "bash"} ${quoted(`./${name}`)}`,
          ),
      },
    ];
  return [];
}

/** JSON, YAML and properties. `keys` when a cursor says which key is meant. */
export function dataItems(f: FileAt, keys = false): MenuEntry[] {
  const kind = dataFormat(f.path);
  const format: MenuItem[] = layoutOf(f.path)
    ? [
        keys
          ? { label: "Format file", command: "code.format" }
          : { label: "Format file", run: () => void formatData(f) },
      ]
    : [];
  if (!kind) return format;
  const others = (["yaml", "json", "properties"] as const).filter((x) => x !== kind);
  const schema = f.path.endsWith(".avsc");
  return [
    ...format,
    ...(kind !== "yaml" && !schema
      ? [{ label: "Sort keys", run: () => void formatData(f, true) }]
      : []),
    ...(keys ? [{ label: "Copy the key’s path", command: "edit.copyKeyPath" }] : []),
    ...(schema
      ? []
      : [
          {
            label: "Convert to",
            items: others.map((to) => ({ label: FORMATS[to], run: () => void convertTo(f, to) })),
          },
        ]),
    ...(kind === "json" && !schema
      ? [{ label: "Make a class from it…", run: () => void typeFromFile(f) }]
      : []),
  ];
}

/** What every file has: read again, line ends, whether it may be run. */
export function keptItems(f: FileAt, info: FileInfo): MenuEntry[] {
  const eol = (to: "lf" | "crlf", label: string): MenuItem => ({
    label,
    disabled: info.eol === to,
    reason: "It has these now",
    run: () => void setFile(f, { eol: to }),
  });
  return [
    ...(openEditors.has(abs(f))
      ? [{ label: "Reload from disk", run: () => void reloadFile(f) }]
      : []),
    ...(info.eol
      ? [
          {
            label: "Line ends",
            items: [eol("lf", "Unix (LF)"), eol("crlf", "Windows (CRLF)")],
          },
        ]
      : []),
    ...(info.encoding
      ? [
          {
            label: `Encoding: ${encodingLabel(info.encoding)}…`,
            run: () => void pickEncoding(f),
          },
        ]
      : []),
    ...(info.executable === null || !(info.executable || RUNS.test(nameOf(f.path)))
      ? []
      : [
          {
            label: info.executable ? "Make not executable" : "Make executable",
            run: () => void setFile(f, { executable: !info.executable }),
          },
        ]),
  ];
}

const testItems = (f: FileAt): MenuEntry[] => [
  { label: "Run its tests", run: () => void runTestsIn(f) },
  { label: "Run its tests with coverage", run: () => void runTestsIn(f, true) },
];

/** The tree's items for a file or folder of this kind. */
export function kindItems(t: FileAt & { dir: boolean }, module: boolean): MenuEntry[] {
  const f = { root: t.root, path: t.path };
  if (t.dir) {
    const src = sourceRoot(t.path);
    const tests = /(^|\/)src\/[\w-]*test[\w-]*(\/|$)/i.test(t.path);
    return [
      { label: "Find in this folder…", run: () => findIn(f) },
      ...(module || tests ? testItems(f) : []),
      ...(src || module
        ? [
            {
              label: "Code",
              items: [
                { label: "Format Java files", run: () => void tidy(f, true, "format") },
                {
                  label: "Organise imports",
                  run: () => void tidy(f, true, "organize_imports"),
                },
                ...(src?.pkg
                  ? ([
                      "-",
                      {
                        label: "Copy package name",
                        run: () => void copyText(src.pkg, `Copied ${src.pkg}`),
                      },
                    ] as MenuEntry[])
                  : []),
              ],
            },
          ]
        : []),
    ];
  }
  if (isJvm(t.path)) {
    const java = t.path.endsWith(".java");
    const test = isTest(t.path);
    return [
      ...(test ? testItems(f) : []),
      { label: test ? "Go to the tested class" : "Go to test", run: () => void goToTest(f) },
      { label: "Copy as JSON", run: () => void copyAsJson(f) },
      {
        label: "Code",
        items: [
          ...(java
            ? ([
                { label: "Find usages", run: () => void onType(f, () => void findUsages()) },
                {
                  label: "Type hierarchy",
                  run: () => void onType(f, () => showHierarchy("types")),
                },
                "-",
                { label: "Format file", run: () => void tidy(f, false, "format") },
                {
                  label: "Organise imports",
                  run: () => void tidy(f, false, "organize_imports"),
                },
                { label: "Convert to Kotlin", run: () => void toKotlin(f) },
                "-",
              ] as MenuEntry[])
            : []),
          { label: "Copy reference", run: () => void copyTypeReference(f) },
        ],
      },
    ];
  }
  return [...buildItems(f), ...dataItems(f)];
}

/** Opens it in the app the system has for it, for kinds that only show something. */
export function outsideItem(f: FileAt): MenuEntry[] {
  if (!inShell() || !opensOutside(f.path)) return [];
  return [
    {
      label: "Open in its default app",
      run: () =>
        void openFile(abs(f)).catch((e) =>
          notify({ kind: "error", text: e instanceof Error ? e.message : String(e) }),
        ),
    },
  ];
}

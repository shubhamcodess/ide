/**
 * Icons for files and folders: the shape says what it is, the colour which family it
 * belongs to. Colours are `--c-kind-*`, made from the theme's seed (theme.ts), so they
 * follow light, dark and the accent. A shape has a soft fill and an outline.
 */
import {
  box,
  CUBE,
  CUBE_EDGES,
  CYLINDER,
  CYLINDER_TOP,
  FOLDER,
  PAGE,
  PAGE_FOLD,
  ring,
} from "./shapes";
import type { KindHue } from "./theme";

/** One drawing: `fill` is painted softly, `line` as an outline (24-unit grid). */
interface Glyph {
  fill?: string;
  line: string;
  hue: KindHue;
}

const BOX = CUBE;
const FOLDER_OPEN =
  "M3.6 18.8A2 2 0 0 1 3 17.5V7a2 2 0 0 1 2-2h3.6a2 2 0 0 1 1.5.7l1.3 1.5h6.6a2 2 0 0 1 2 2v1.3M5 19.5a1.3 1.3 0 0 1-1.3-1.7l1.9-5.9a2 2 0 0 1 1.9-1.4h13a1.3 1.3 0 0 1 1.3 1.7l-1.9 5.9a2 2 0 0 1-1.9 1.4z";
const OPEN_FILL =
  "M5 19.5a1.3 1.3 0 0 1-1.3-1.7l1.9-5.9a2 2 0 0 1 1.9-1.4h13a1.3 1.3 0 0 1 1.3 1.7l-1.9 5.9a2 2 0 0 1-1.9 1.4z";
const PIPE = `${box(3, 9.25, 5.5, 5.5, 1.5)}${box(15.5, 4.25, 5.5, 5.5, 1.5)}${box(15.5, 14.25, 5.5, 5.5, 1.5)}`;
const CODE = "M8 7l-5 5 5 5M16 7l5 5-5 5";
const code = (hue: KindHue): Glyph => ({ line: `${CODE}M13.8 5l-3.6 14`, hue });

const GLYPHS = {
  // A cup, a K, a flask.
  java: {
    fill: "M4.5 10H16v5a5 5 0 0 1-5 5H9.5a5 5 0 0 1-5-5z",
    line: "M4.5 10H16v5a5 5 0 0 1-5 5H9.5a5 5 0 0 1-5-5zM16 11.5h1.5a2.6 2.6 0 0 1 0 5.2H15.6M8 3c-1.3 1.5 1.3 2.3 0 4M12.3 3c-1.3 1.5 1.3 2.3 0 4",
    hue: "java",
  },
  kotlin: { fill: "M5 4h14l-8 8 8 8H5z", line: "M5 4h14l-8 8 8 8H5z", hue: "kotlin" },
  test: {
    fill: "M7.6 14h8.8l2.6 4.7a1.6 1.6 0 0 1-1.4 2.3H6.4A1.6 1.6 0 0 1 5 18.7z",
    line: "M8.5 3h7M10 3v6.5L5 18.7A1.6 1.6 0 0 0 6.4 21h11.2a1.6 1.6 0 0 0 1.4-2.3L14 9.5V3M7.6 14h8.8",
    hue: "test",
  },
  // A feather, a box.
  maven: {
    fill: "M20 4C11 4 6.5 9 7 16.5 14.5 17 20 12.5 20 4z",
    line: "M20 4C11 4 6.5 9 7 16.5 14.5 17 20 12.5 20 4zM15 9L4 20.5M10 13.5h5.5",
    hue: "maven",
  },
  gradle: { fill: BOX, line: `${BOX}${CUBE_EDGES}`, hue: "gradle" },
  spring: {
    fill: "M20 4C9 4 4.5 9.5 6 17.5 14.5 19 20 14 20 4z",
    line: "M20 4C9 4 4.5 9.5 6 17.5 14.5 19 20 14 20 4zM4 21c2-5.5 5.5-8.5 10-10.5",
    hue: "test",
  },
  json: {
    line: "M9 4H8a2.5 2.5 0 0 0-2.5 2.5V10l-2 2 2 2v3.5A2.5 2.5 0 0 0 8 20h1M15 4h1a2.5 2.5 0 0 1 2.5 2.5V10l2 2-2 2v3.5A2.5 2.5 0 0 1 16 20h-1M12 11v2",
    hue: "json",
  },
  yaml: { line: "M4 5h6M8 10h12M8 14.5h8M4 19.5h10M4 10v4.5", hue: "yaml" },
  settings: {
    fill: "M12 4h4v4h-4zM6 10h4v4H6zM14 16h4v4h-4z",
    line: "M4 6h8M16 6h4M4 12h2M10 12h10M4 18h10M18 18h2M12 4h4v4h-4zM6 10h4v4H6zM14 16h4v4h-4z",
    hue: "settings",
  },
  xml: { line: CODE, hue: "maven" },
  html: code("html"),
  css: { line: "M9 4L7 20M17 4l-2 16M4.5 9h16M3.5 15h16", hue: "css" },
  js: code("json"),
  ts: code("css"),
  script: code("gradle"),
  sql: {
    fill: CYLINDER,
    line: `${CYLINDER}${CYLINDER_TOP}M5 12c0 1.7 2.9 2.9 7 2.9s7-1.2 7-2.9`,
    hue: "sql",
  },
  docker: {
    fill: "M2.5 13H21c-.8 4.5-4 7-9.2 7S3.3 17.5 2.5 13z",
    line: "M2.5 13H21c-.8 4.5-4 7-9.2 7S3.3 17.5 2.5 13zM5 9h4v4H5zM9 9h4v4H9zM13 9h4v4h-4zM9 5h4v4H9z",
    hue: "docker",
  },
  shell: {
    fill: box(3, 4.5, 18, 15, 2.5),
    line: `${box(3, 4.5, 18, 15, 2.5)}M7 9.3L9.7 12 7 14.7M12.5 15H17`,
    hue: "shell",
  },
  git: {
    line: "M6.5 8.5v7M6.5 3.5a2.5 2.5 0 1 0 0 5a2.5 2.5 0 0 0 0-5zM6.5 15.5a2.5 2.5 0 1 0 0 5a2.5 2.5 0 0 0 0-5zM17.5 6a2.5 2.5 0 1 0 0 5a2.5 2.5 0 0 0 0-5zM17.5 11c0 3.5-4 3-9 5",
    hue: "git",
  },
  pipeline: {
    fill: PIPE,
    line: `${PIPE}M8.5 12H12M15.5 7H13a1 1 0 0 0-1 1v8a1 1 0 0 0 1 1h2.5`,
    hue: "git",
  },
  markdown: {
    fill: box(2.5, 5.5, 19, 13, 2.5),
    line: `${box(2.5, 5.5, 19, 13, 2.5)}M6 15V9l3 3.5L12 9v6M17 9v6M14.8 12.8L17 15l2.2-2.2`,
    hue: "markdown",
  },
  text: { fill: PAGE, line: `${PAGE}M9 11h6M9 14h6M9 17h4`, hue: "plain" },
  log: {
    fill: PAGE,
    line: `${PAGE}M9 11h.5M12 11h3M9 14h.5M12 14h3M9 17h.5M12 17h3`,
    hue: "plain",
  },
  table: {
    fill: "M5 4.5h14a2 2 0 0 1 2 2v3H3v-3a2 2 0 0 1 2-2z",
    line: `${box(3, 4.5, 18, 15)}M3 9.5h18M3 14.5h18M9 4.5v15`,
    hue: "test",
  },
  image: {
    fill: "M3 16l4.3-4.3a1.5 1.5 0 0 1 2.1 0L12 14.3l1.7-1.7a1.5 1.5 0 0 1 2.1 0L21 17.5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
    line: `${box(3, 4.5, 18, 15)}M3 16l4.3-4.3a1.5 1.5 0 0 1 2.1 0L12 14.3l1.7-1.7a1.5 1.5 0 0 1 2.1 0L21 17.5M16 8.5h.01`,
    hue: "image",
  },
  archive: {
    fill: box(3, 4.5, 18, 5, 1.5),
    line: `${box(3, 4.5, 18, 5, 1.5)}M4.7 9.5V18a2 2 0 0 0 2 2h10.6a2 2 0 0 0 2-2V9.5M10 13.5h4`,
    hue: "archive",
  },
  binary: { fill: PAGE, line: `${PAGE}M9.5 11v3M14 11h-1.5v3H14zM9 17h1.5M14 17v.5`, hue: "plain" },
  secret: {
    fill: ring(8, 12, 4),
    line: `${ring(8, 12, 4)}M12 12h9M18 12v3.5M15 12v2.5`,
    hue: "secret",
  },
  lock: {
    fill: box(5.5, 10.5, 13, 10),
    line: `${box(5.5, 10.5, 13, 10)}M8.5 10.5V7.5a3.5 3.5 0 0 1 7 0v3`,
    hue: "plain",
  },
  http: {
    fill: "M12 3.5a8.5 8.5 0 1 0 0 17a8.5 8.5 0 0 0 0-17z",
    line: "M12 3.5a8.5 8.5 0 1 0 0 17a8.5 8.5 0 0 0 0-17zM3.5 12h17M12 3.5c-5 5-5 12 0 17M12 3.5c5 5 5 12 0 17",
    hue: "sql",
  },
  schema: {
    fill: `${box(4, 4, 7, 5, 1.5)}${box(13, 15, 7, 5, 1.5)}`,
    line: `${box(4, 4, 7, 5, 1.5)}${box(13, 15, 7, 5, 1.5)}M7.5 9v7a1.5 1.5 0 0 0 1.5 1.5h4`,
    hue: "gradle",
  },
  /** Not known: a plain page. */
  file: { fill: PAGE, line: `${PAGE}${PAGE_FOLD}`, hue: "plain" },
  folder: { fill: FOLDER, line: FOLDER, hue: "folder" },
  /** A folder that is a project: its build file is inside. */
  module: { fill: FOLDER, line: `${FOLDER}M10 11h4v4h-4z`, hue: "source" },
  package: { fill: FOLDER, line: `${FOLDER}M11.5 13h1v1h-1z`, hue: "folder" },
  source: {
    fill: FOLDER,
    line: `${FOLDER}M10 11l-2.5 2.5L10 16M14 11l2.5 2.5L14 16`,
    hue: "source",
  },
  resources: { fill: FOLDER, line: `${FOLDER}M8 12h8M8 15.5h5`, hue: "json" },
  testFolder: { fill: FOLDER, line: FOLDER, hue: "test" },
  output: { fill: FOLDER, line: FOLDER, hue: "output" },
  excluded: { line: `${FOLDER}M9 11l5 5M14 11l-5 5`, hue: "plain" },
  gitFolder: { fill: FOLDER, line: `${FOLDER}M10 11v5M14 11v.5a2 2 0 0 1-2 2h-2`, hue: "git" },
} satisfies Record<string, Glyph>;

export type FileKind = keyof typeof GLYPHS;
const OPENS = new Set<FileKind>([
  "folder",
  "package",
  "module",
  "source",
  "resources",
  "testFolder",
  "output",
  "gitFolder",
]);

export function FileIcon(props: { kind: FileKind; open?: boolean; size?: number; class?: string }) {
  const g = (): Glyph => GLYPHS[props.kind];
  const opened = () => !!props.open && OPENS.has(props.kind);
  return (
    <svg
      class={`fi ${props.class ?? ""}`}
      style={{ color: `var(--c-kind-${g().hue})` }}
      width={props.size ?? 15}
      height={props.size ?? 15}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width="1.6"
      stroke-linecap="round"
      stroke-linejoin="round"
      aria-hidden="true"
      data-kind={props.kind}
    >
      <path
        d={opened() ? OPEN_FILL : (g().fill ?? "")}
        fill="currentColor"
        class="fi-fill"
        stroke="none"
      />
      <path d={opened() ? FOLDER_OPEN : g().line} />
    </svg>
  );
}

/**
 * Icons for files and folders: the shape says what it is, the colour which family it
 * belongs to. Colours are `--c-kind-*`, made from the theme's seed (theme.ts), so they
 * follow light, dark and the accent. A shape has a soft fill and an outline.
 */
import type { KindHue } from "./theme";

/** One drawing: `fill` is painted softly, `line` as an outline (24-unit grid). */
interface Glyph {
  fill?: string;
  line: string;
  hue: KindHue;
}

const PAGE = "M14 3H6v18h12V7z";
const BOX = "M12 3l8 4.5v9L12 21l-8-4.5v-9z";
const FOLDER = "M3 5.5h6l2 2.5h10v11H3z";
const FOLDER_OPEN = "M3 19V5.5h6L11 8h8v3M3 19l3-8h16l-3 8z";
const CYLINDER =
  "M12 3.5c-4.5 0-7 1.2-7 2.8v11.4c0 1.6 2.5 2.8 7 2.8s7-1.2 7-2.8V6.3c0-1.6-2.5-2.8-7-2.8z";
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
  gradle: { fill: BOX, line: `${BOX}M4 7.5l8 4.5 8-4.5M12 12v9`, hue: "gradle" },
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
    line: `${CYLINDER}M5 6.3c0 1.6 2.5 2.8 7 2.8s7-1.2 7-2.8M5 12c0 1.6 2.5 2.8 7 2.8s7-1.2 7-2.8`,
    hue: "sql",
  },
  docker: {
    fill: "M2.5 13H21c-.8 4.5-4 7-9.2 7S3.3 17.5 2.5 13z",
    line: "M2.5 13H21c-.8 4.5-4 7-9.2 7S3.3 17.5 2.5 13zM5 9h4v4H5zM9 9h4v4H9zM13 9h4v4h-4zM9 5h4v4H9z",
    hue: "docker",
  },
  shell: { fill: "M3 5h18v14H3z", line: "M3 5h18v14H3zM7 9l3 3-3 3M12.5 15H17", hue: "shell" },
  git: {
    line: "M6.5 8.5v7M6.5 3.5a2.5 2.5 0 1 0 0 5a2.5 2.5 0 0 0 0-5zM6.5 15.5a2.5 2.5 0 1 0 0 5a2.5 2.5 0 0 0 0-5zM17.5 6a2.5 2.5 0 1 0 0 5a2.5 2.5 0 0 0 0-5zM17.5 11c0 3.5-4 3-9 5",
    hue: "git",
  },
  pipeline: {
    fill: "M3 9h5v6H3zM16 4h5v6h-5zM16 14h5v6h-5z",
    line: "M3 9h5v6H3zM16 4h5v6h-5zM16 14h5v6h-5zM8 12h4M12 7v10M12 7h4M12 17h4",
    hue: "git",
  },
  markdown: {
    fill: "M2.5 5.5h19v13h-19z",
    line: "M2.5 5.5h19v13h-19zM6 15V9l3 3.5L12 9v6M17 9v6M14.8 12.8L17 15l2.2-2.2",
    hue: "markdown",
  },
  text: { fill: PAGE, line: `${PAGE}M9 11h6M9 14h6M9 17h4`, hue: "plain" },
  log: {
    fill: PAGE,
    line: `${PAGE}M9 11h.5M12 11h3M9 14h.5M12 14h3M9 17h.5M12 17h3`,
    hue: "plain",
  },
  table: { fill: "M3 5h18v4.5H3z", line: "M3 5h18v14H3zM3 9.5h18M3 14.2h18M9 5v14", hue: "test" },
  image: {
    fill: "M3 16l5-5 4 4 3-3 6 5v2H3z",
    line: "M3 5h18v14H3zM3 16l5-5 4 4 3-3 6 5M15.5 8.5h.5",
    hue: "image",
  },
  archive: { fill: "M3 5h18v4H3z", line: "M3 5h18v4H3zM4.5 9v11h15V9M10 13h4", hue: "archive" },
  binary: { fill: PAGE, line: `${PAGE}M9.5 11v3M14 11h-1.5v3H14zM9 17h1.5M14 17v.5`, hue: "plain" },
  secret: {
    fill: "M8 8a4 4 0 1 0 0 8a4 4 0 0 0 0-8z",
    line: "M8 8a4 4 0 1 0 0 8a4 4 0 0 0 0-8zM12 12h9M18 12v3.5M15 12v2.5",
    hue: "secret",
  },
  lock: { fill: "M6 11h12v9H6z", line: "M6 11h12v9H6zM9 11V8a3 3 0 0 1 6 0v3", hue: "plain" },
  http: {
    fill: "M12 3.5a8.5 8.5 0 1 0 0 17a8.5 8.5 0 0 0 0-17z",
    line: "M12 3.5a8.5 8.5 0 1 0 0 17a8.5 8.5 0 0 0 0-17zM3.5 12h17M12 3.5c-5 5-5 12 0 17M12 3.5c5 5 5 12 0 17",
    hue: "sql",
  },
  schema: {
    fill: "M4 4h7v5H4zM13 15h7v5h-7z",
    line: "M4 4h7v5H4zM13 15h7v5h-7zM7.5 9v8.5H13",
    hue: "gradle",
  },
  /** Not known: a plain page. */
  file: { fill: PAGE, line: `${PAGE}M14 3v4h4`, hue: "plain" },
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
      stroke-width="1.7"
      stroke-linecap="square"
      stroke-linejoin="round"
      aria-hidden="true"
      data-kind={props.kind}
    >
      <path
        d={opened() ? "M3 19l3-8h16l-3 8z" : (g().fill ?? "")}
        fill="currentColor"
        class="fi-fill"
        stroke="none"
      />
      <path d={opened() ? FOLDER_OPEN : g().line} />
    </svg>
  );
}

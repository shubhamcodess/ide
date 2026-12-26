// One inline icon set: 24-unit grid, stroke 1.6, square caps, miter joins (docs/ui.md §8).
const PATHS = {
  search: "M10.5 4a6.5 6.5 0 1 0 0 13a6.5 6.5 0 0 0 0-13zM15.5 15.5L20 20",
  clock: "M12 4a8 8 0 1 0 0 16a8 8 0 0 0 0-16zM12 8v4l3 2",
  layers: "M12 3l9 5-9 5-9-5zM3 13l9 5 9-5",
  compare: "M3 4h7v16H3zM14 4h7v16h-7zM5.5 9h2M5.5 13h2M16.5 9h2M16.5 13h2",
  class: "M12 3a9 9 0 1 0 0 18a9 9 0 0 0 0-18zM15 9.5a3.8 3.8 0 1 0 0 5",
  markup: "M8 7l-5 5 5 5M16 7l5 5-5 5",
  database:
    "M12 4c-4.5 0-7 1.2-7 2.7v10.6c0 1.5 2.5 2.7 7 2.7s7-1.2 7-2.7V6.7C19 5.2 16.5 4 12 4zM5 6.7c0 1.5 2.5 2.7 7 2.7s7-1.2 7-2.7",
  outside: "M14 4h6v6M20 4l-9 9M18 14v6H4V6h6",
  link: "M9 15l6-6M10 6l2-2a4 4 0 0 1 6 6l-2 2M14 18l-2 2a4 4 0 0 1-6-6l2-2",
  page: "M4 5h6l2 2 2-2h6v13h-6l-2 2-2-2H4zM12 7v13",
  file: "M14 3H6v18h12V7zM14 3v4h4",
  folder: "M3 6h6l2 2h10v11H3z",
  terminal: "M4 5h16v14H4zM7 9l3 3-3 3M12 15h5",
  agent: "M12 4a3.5 3.5 0 1 0 0 7a3.5 3.5 0 0 0 0-7zM5 20v-2a4 4 0 0 1 4-4h6a4 4 0 0 1 4 4v2",
  list: "M4 6h16M4 12h16M4 18h10",
  outline: "M4 6h16M8 12h12M8 18h12",
  alert: "M12 4l9 16H3zM12 10v4M12 17v1",
  copy: "M9 8h11v13H9zM5 16H4V3h11v2",
  toEnd: "M12 3v12M7 10l5 5 5-5M5 20h14",
  play: "M7 4l12 8-12 8z",
  stop: "M6 6h12v12H6z",
  server: "M4 4h16v6H4zM4 14h16v6H4zM8 7h2M8 17h2",
  branch: "M6 3v18M18 3v5a5 5 0 0 1-5 5H6",
  pull: "M6 9v12M6 3a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM18 15V9a3 3 0 0 0-3-3h-4M13 3l-3 3 3 3M18 15a3 3 0 1 0 0 6 3 3 0 0 0 0-6z",
  commit: "M12 8a4 4 0 1 0 0 8a4 4 0 0 0 0-8zM12 2v6M12 16v6",
  edit: "M4 20v-4L16 4l4 4L8 20zM13 7l4 4",
  trash: "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13",
  close: "M7 7l10 10M17 7L7 17",
  minimize: "M5 12h14",
  more: "M5 11h2v2H5zM11 11h2v2h-2zM17 11h2v2h-2z",
  chevron: "M6 9l6 6 6-6",
  palette: "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z",
  lens: "M3 8V3h5M21 8V3h-5M3 16v5h5M21 16v5h-5",
  expand: "M14 4h6v6M10 20H4v-6M20 4l-7 7M4 20l7-7",
  bookmark: "M7 3h10v18l-5-4-5 4z",
  pin: "M9 3h6l-1 7 4 4H6l4-4zM12 14v7",
  panelLeft: "M3 4h18v16H3zM9 4v16",
  panelRight: "M3 4h18v16H3zM15 4v16",
  panelBottom: "M3 4h18v16H3zM3 15h18",
  bell: "M6 16v-5a6 6 0 0 1 12 0v5l2 2H4zM10 21h4",
  check: "M5 12l5 5 9-10",
  memory: "M7 7h10v10H7zM9 3v4M15 3v4M9 17v4M15 17v4M3 9h4M3 15h4M17 9h4M17 15h4",
  plus: "M12 5v14M5 12h14",
  send: "M4 12h15M13 6l6 6-6 6",
  follow: "M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12zM12 9a3 3 0 1 0 0 6a3 3 0 0 0 0-6",
  grid: "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z",
  command: "M5 7h14M5 12h14M5 17h14",
  dock: "M12 4v10M8 10l4 4 4-4M4 20h16",
  keyboard: "M3 6h18v12H3zM7 10h1M11 10h1M15 10h1M7 14h10",
  plug: "M9 3v5M15 3v5M6 8h12v3a6 6 0 0 1-12 0zM12 17v4",
  record: "M12 4a8 8 0 1 0 0 16a8 8 0 0 0 0-16M12 9a3 3 0 1 0 0 6a3 3 0 0 0 0-6",
  target: "M12 3v4M12 17v4M3 12h4M17 12h4M12 9a3 3 0 1 0 0 6a3 3 0 0 0 0-6",
  settings: "M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12M20 18h0M14 4v4M8 10v4M16 16v4",
  lock: "M6 11h12v9H6zM9 11V8a3 3 0 0 1 6 0v3",
  user: "M12 4a3.5 3.5 0 1 0 0 7a3.5 3.5 0 0 0 0-7zM5 20v-2a4 4 0 0 1 4-4h6a4 4 0 0 1 4 4v2",
  reload: "M19 12a7 7 0 1 1-2.2-5.1M17 3v4h-4",
  wrap: "M4 6h16M4 12h13a3 3 0 0 1 0 6h-4M15 16l-2 2 2 2M4 18h5",
  replace: "M4 7h13M13 3l4 4-4 4M20 17H7M11 13l-4 4 4 4",
  filter: "M4 5h16l-6 8v6l-4-2v-4z",
  fold: "M4 12h16M8 4l4 4 4-4M8 20l4-4 4 4",
  unfold: "M4 12h16M8 7l4-4 4 4M8 17l4 4 4-4",
  up: "M6 15l6-6 6 6",
  down: "M6 9l6 6 6-6",
  error: "M12 3a9 9 0 1 0 0 18a9 9 0 0 0 0-18zM9 9l6 6M15 9l-6 6",
  warning: "M12 4l9 16H3zM12 10v4M12 17v1",
  bean: "M6.5 17.5c-3-4 0-11 5-12.5 5-1.5 8 3 6 8-2 5-8 8-11 4.5zM9 15c3-1 5-4 6-7",
  inject: "M4 12h10M10 8l4 4-4 4M14 5h5v14h-5",
  endpoint: "M12 3a9 9 0 1 0 0 18a9 9 0 0 0 0-18zM3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18",
  listener:
    "M12 10a2 2 0 1 0 0 4a2 2 0 0 0 0-4M7.5 7.5a6.4 6.4 0 0 0 0 9M16.5 7.5a6.4 6.4 0 0 1 0 9M5 5a10 10 0 0 0 0 14M19 5a10 10 0 0 1 0 14",
  inheritDown: "M12 3a9 9 0 1 0 0 18a9 9 0 0 0 0-18zM12 7.5v8M8.8 12.8l3.2 3.2 3.2-3.2",
  inheritUp: "M12 3a9 9 0 1 0 0 18a9 9 0 0 0 0-18zM12 16.5v-8M8.8 11.2L12 8l3.2 3.2",
  bug: "M8 9a4 4 0 0 1 8 0M7 9h10v5a5 5 0 0 1-10 0zM12 9v10M7 12H3M21 12h-4M7.5 16L4 19M16.5 16l3.5 3M8 6L6 4M16 6l2-2",
  pause: "M8 5v14M16 5v14",
  resume: "M5 5v14M9 5l11 7-11 7z",
  stepOver: "M4 12a8 7 0 0 1 15-2M19 5v5h-5M12 17a2 2 0 1 0 0 4a2 2 0 0 0 0-4",
  stepInto: "M12 3v11M7.5 9.5L12 14l4.5-4.5M12 17a2 2 0 1 0 0 4a2 2 0 0 0 0-4",
  stepOut: "M12 14V3M7.5 7.5L12 3l4.5 4.5M12 17a2 2 0 1 0 0 4a2 2 0 0 0 0-4",
  runTo: "M4 12h10M10 8l4 4-4 4M18 5v14",
  mute: "M12 5a7 7 0 1 0 0 14a7 7 0 0 0 0-14zM4 4l16 16",
  key: "M8 8a4 4 0 1 0 0 8a4 4 0 0 0 0-8zM12 12h9M18 12v4",
  drop: "M8 5L4 9l4 4M4 9h10a5 5 0 0 1 0 10H9",
  bolt: "M13 3L5 14h6l-1 7 8-11h-6z",
  flask: "M9 3h6M10 3v6l-5 10h14L14 9V3M7.5 14h9",
  inheritBoth: "M8 19V5M4 9l4-4 4 4M16 5v14M12 15l4 4 4-4",
  box: "M12 3l8 4.5v9L12 21l-8-4.5v-9zM4 7.5l8 4.5 8-4.5M12 12v9",
  cluster:
    "M12 3l7.5 4.3v8.6L12 20.2l-7.5-4.3V7.3zM12 9.2a2.8 2.8 0 1 1 0 5.6a2.8 2.8 0 0 1 0-5.6M12 3v6.2M19.5 15.9l-5.1-2.6M4.5 15.9l5.1-2.6",
  topics: "M4 9h6v6H4zM14 4h6v6h-6zM14 14h6v6h-6zM10 12h2M14 7h-2v10h2",
  gauge: "M4 18a9 9 0 1 1 16 0M12 15l4-6M12 15a1 1 0 1 0 0 2a1 1 0 0 0 0-2",
  cover: "M4 5h16M4 10h8M4 15h6M4 20h6M13 16l3 3 5-7",
  evaluate:
    "M6 3h12a1 1 0 0 1 1 1v16a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1M8 7h8M8 12h.01M12 12h.01M16 12h.01M8 16h.01M12 16h.01M16 16h.01",
  todo: "M4 6l1.5 1.5L8 5M4 13l1.5 1.5L8 12M11 6h9M11 13h9M11 19h9M5 19h2",
} as const;

export type IconName = keyof typeof PATHS;

const SVG = "http://www.w3.org/2000/svg";
/** The same icon as an element, for the parts of the editor drawn without components. */
export function iconElement(name: IconName, size: number): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  const path = document.createElementNS(SVG, "path");
  path.setAttribute("d", PATHS[name]);
  for (const [k, v] of Object.entries({
    class: "icon",
    width: size,
    height: size,
    viewBox: "0 0 24 24",
    fill: "none",
    stroke: "currentColor",
    "stroke-width": "1.6",
    "aria-hidden": "true",
  }))
    svg.setAttribute(k, String(v));
  svg.append(path);
  return svg;
}

export function Icon(props: { name: IconName; size?: number; class?: string }) {
  return (
    <svg
      class={`icon ${props.class ?? ""}`}
      width={props.size ?? 16}
      height={props.size ?? 16}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width="1.6"
      stroke-linecap="square"
      stroke-linejoin="miter"
      aria-hidden="true"
    >
      <path d={PATHS[props.name]} />
    </svg>
  );
}

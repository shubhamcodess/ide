/**
 * The app's own icons (docs/ui.md §8): a 24-unit grid, thin lines with round
 * ends and corners, and one soft second tone on the part that says what it is.
 * The parts that come back in many are in shapes.ts.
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
  TRIANGLE,
} from "./shapes";

/** Lines, and the soft tone where there is one. */
type Drawing = string | readonly [line: string, soft: string];

const DISC = ring(12, 12, 8.75);
const PERSON = `${ring(12, 8, 3.75)}M5 20v-.8a5 5 0 0 1 5-5h4a5 5 0 0 1 5 5v.8`;
const PERSON_SOFT = `${ring(12, 8, 3.75)}M5 20.5v-1.3a5 5 0 0 1 5-5h4a5 5 0 0 1 5 5v1.3z`;
const TILES = [
  box(3.75, 3.75, 7, 7),
  box(13.25, 3.75, 7, 7),
  box(3.75, 13.25, 7, 7),
  box(13.25, 13.25, 7, 7),
];
const PLAY =
  "M7.5 5.6a1.6 1.6 0 0 1 2.4-1.4l9.6 6.4a1.6 1.6 0 0 1 0 2.8l-9.6 6.4a1.6 1.6 0 0 1-2.4-1.4z";
const WINDOW = box(3, 4.25, 18, 15.5, 2.5);
/** A pane with a bar at the side it opens. */
const PANE = box(2.75, 4.5, 18.5, 15, 4.25);
const SHIELD =
  "M11.3 3.2a2 2 0 0 1 1.4 0l5.5 2a1.7 1.7 0 0 1 1.1 1.6v4.9c0 4.4-2.9 7.4-6.6 8.9a2 2 0 0 1-1.4 0c-3.7-1.5-6.6-4.5-6.6-8.9V6.8a1.7 1.7 0 0 1 1.1-1.6z";
const BELL =
  "M6.2 10.2a5.8 5.8 0 0 1 11.6 0c0 3 .7 4.6 1.6 5.7a1 1 0 0 1-.8 1.6H5.4a1 1 0 0 1-.8-1.6c.9-1.1 1.6-2.7 1.6-5.7z";
const STEP_DOT = ring(12, 19, 1.9);

/** A cube in a cube, seen from above: a tesseract. */
const INNER = "M12 7.7l3.72 2.15v4.3L12 16.3l-3.72-2.15v-4.3z";
const TESSERACT =
  "M12 2.8l7.97 4.6v9.2L12 21.2l-7.97-4.6V7.4z" +
  `${INNER}M12 12l3.72-2.15M12 12v4.3M12 12L8.28 9.85M12 2.8v4.9M19.97 16.6l-4.25-2.45M4.03 16.6l4.25-2.45`;
const PATHS = {
  search: [`${ring(10.5, 10.5, 6.25)}M15.2 15.2L20 20`, ring(10.5, 10.5, 6.25)],
  clock: [`${DISC}M12 7.5V12l3 2`, DISC],
  layers: [
    "M12 3.5l8.5 4.6L12 12.7 3.5 8.1zM3.5 12.2l8.5 4.6 8.5-4.6M3.5 16.2l8.5 4.6 8.5-4.6",
    "M12 3.5l8.5 4.6L12 12.7 3.5 8.1z",
  ],
  compare: [
    `${box(3, 4, 7.5, 16)}${box(13.5, 4, 7.5, 16)}M5.8 8.5h2M5.8 12h2M16.2 8.5h2M16.2 12h2`,
    box(13.5, 4, 7.5, 16),
  ],
  class: [`${DISC}M14.9 9.4a3.8 3.8 0 1 0 0 5.2`, DISC],
  markup: "M8 7l-5 5 5 5M16 7l5 5-5 5",
  database: [`${CYLINDER}${CYLINDER_TOP}M5 12c0 1.7 2.9 2.9 7 2.9s7-1.2 7-2.9`, CYLINDER],
  outside: [
    "M14 4h6v6M20 4l-8.5 8.5M18.5 14v4a2 2 0 0 1-2 2h-11a2 2 0 0 1-2-2V7.5a2 2 0 0 1 2-2h4.5",
    box(3.5, 5.5, 15, 14.5),
  ],
  link: "M9.5 14.5l5-5M10.5 6.6l1.6-1.6a4.2 4.2 0 0 1 6 6l-1.7 1.6M13.5 17.4l-1.6 1.6a4.2 4.2 0 0 1-6-6l1.7-1.6",
  page: [
    "M12 6.5C10.6 5.4 8.4 5 4.8 5A.8.8 0 0 0 4 5.8V17c0 .5.4.8.8.8 3.3 0 5.6.4 7.2 1.7 1.6-1.3 3.9-1.7 7.2-1.7.4 0 .8-.3.8-.8V5.8a.8.8 0 0 0-.8-.8c-3.6 0-5.8.4-7.2 1.5zM12 6.5v13",
    "M12 6.5C10.6 5.4 8.4 5 4.8 5A.8.8 0 0 0 4 5.8V17c0 .5.4.8.8.8 3.3 0 5.6.4 7.2 1.7z",
  ],
  file: [`${PAGE}${PAGE_FOLD}`, PAGE],
  folder: [FOLDER, FOLDER],
  terminal: [`${WINDOW}M7 9.3l2.8 2.7L7 14.7M12.5 15h4.5`, WINDOW],
  /** All agents together, and one that has no mark of its own. */
  agent: [TESSERACT, INNER],
  split: [`${WINDOW}M12 4.5v15`, box(12, 4.25, 9, 15.5, 2.5)],
  /** A book of ways to do things. */
  skill:
    "M19 17.5V3.5H7A2.5 2.5 0 0 0 4.5 6v12M19 17.5H6.75a2.25 2.25 0 0 0 0 4.5H19M19 17.5v3M9 7.5h6M9 11h4",
  plugin:
    "M10 4.75a2 2 0 0 1 4 0V6.5h3.25a1 1 0 0 1 1 1v3h1a2 2 0 0 1 0 4h-1v4a1 1 0 0 1-1 1H6.5a1 1 0 0 1-1-1v-4h1.25a2 2 0 0 0 0-4H5.5v-3a1 1 0 0 1 1-1H10z",
  cable: "M4.5 10V7.5a3.5 3.5 0 0 1 7 0v9a3.5 3.5 0 0 0 7 0V14M2.5 10h4v5h-4zM16.5 9h4v5h-4z",
  activity: "M3 12.5h4l3-7.5 4.5 14 2.8-6.5H21",
  list: "M4 6.5h16M4 12h16M4 17.5h10",
  outline: [
    `${ring(5, 6.5, 1.5)}${ring(9, 12, 1.5)}${ring(9, 17.5, 1.5)}M9.5 6.5H20M13.5 12H20M13.5 17.5H20`,
    `${ring(5, 6.5, 1.5)}${ring(9, 12, 1.5)}${ring(9, 17.5, 1.5)}`,
  ],
  alert: [`${TRIANGLE}M12 9.5v4M12 16.5h.01`, TRIANGLE],
  copy: [
    `${box(8.5, 8.5, 12, 12, 2.5)}M5.5 15.5a2 2 0 0 1-2-2V5.5a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2`,
    box(8.5, 8.5, 12, 12, 2.5),
  ],
  mic: [`${box(9, 3, 6, 11.5, 3)}M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3`, box(9, 3, 6, 11.5, 3)],
  speaker: [
    "M4 9.5v5h3.5L12 18.5v-13L7.5 9.5zM15.5 9.2a4 4 0 0 1 0 5.6M18 6.7a7.5 7.5 0 0 1 0 10.6",
    "M4 9.5v5h3.5L12 18.5v-13L7.5 9.5z",
  ],
  toEnd: "M12 4v11M7.5 10.5L12 15l4.5-4.5M5 20h14",
  play: [PLAY, PLAY],
  stop: [box(5.5, 5.5, 13, 13, 2.5), box(5.5, 5.5, 13, 13, 2.5)],
  menu: "M4 7h16M4 12h16M4 17h16",
  services: [
    `${box(3.5, 4, 17, 6.5)}${box(3.5, 13.5, 17, 6.5)}M7 7.25h.01M7 16.75h.01M10.5 7.25h3M10.5 16.75h3`,
    `${box(3.5, 4, 17, 6.5)}`,
  ],
  server: [
    `${box(3.5, 4, 17, 6.5)}${box(3.5, 13.5, 17, 6.5)}M7 7.25h2M7 16.75h2`,
    box(3.5, 4, 17, 6.5),
  ],
  branch: [
    `${ring(6.5, 5.5, 2.25)}${ring(6.5, 18.5, 2.25)}${ring(17.5, 8, 2.25)}M6.5 7.8v8.4M17.5 10.3c0 3.7-3.5 4.2-9.2 6.6`,
    `${ring(6.5, 5.5, 2.25)}${ring(6.5, 18.5, 2.25)}${ring(17.5, 8, 2.25)}`,
  ],
  pull: [
    `${ring(6, 6, 2.5)}${ring(18, 18, 2.5)}${ring(6, 18, 2.5)}M6 8.5v7M18 15.5V9a3 3 0 0 0-3-3h-3.5M14 3.5L11.5 6 14 8.5`,
    `${ring(6, 6, 2.5)}${ring(18, 18, 2.5)}${ring(6, 18, 2.5)}`,
  ],
  commit: [`${ring(12, 12, 3.75)}M12 2.5v5.7M12 15.8v5.7`, ring(12, 12, 3.75)],
  edit: [
    "M4 20l.9-4.1a2 2 0 0 1 .5-1L15.6 4.7a2 2 0 0 1 2.8 0l.9.9a2 2 0 0 1 0 2.8L9.1 18.6a2 2 0 0 1-1 .5zM13.5 6.8l3.7 3.7",
    "M4 20l.9-4.1a2 2 0 0 1 .5-1l8.1-8.1 3.7 3.7-8.1 8.1a2 2 0 0 1-1 .5z",
  ],
  trash: [
    "M4 7h16M9 7V5.5a1.5 1.5 0 0 1 1.5-1.5h3A1.5 1.5 0 0 1 15 5.5V7M6 7l.8 11.2a2 2 0 0 0 2 1.8h6.4a2 2 0 0 0 2-1.8L18 7M10 11v5M14 11v5",
    "M6 7l.8 11.2a2 2 0 0 0 2 1.8h6.4a2 2 0 0 0 2-1.8L18 7z",
  ],
  close: "M7 7l10 10M17 7L7 17",
  minimize: "M5.5 12h13",
  more: `${ring(5.5, 12, 0.6)}${ring(12, 12, 0.6)}${ring(18.5, 12, 0.6)}`,
  chevron: "M6.5 9.5L12 15l5.5-5.5",
  palette: [TILES.join(""), `${TILES[0]}${TILES[3]}`],
  lens: [
    "M3.5 8.5v-3a2 2 0 0 1 2-2h3M20.5 8.5v-3a2 2 0 0 0-2-2h-3M3.5 15.5v3a2 2 0 0 0 2 2h3M20.5 15.5v3a2 2 0 0 1-2 2h-3",
    ring(12, 12, 4),
  ],
  shrink: "M20 10h-5.5V4.5M4 14h5.5v5.5M14.5 9.5 20 4M9.5 14.5 4 20",
  expand: "M14.5 4H20v5.5M9.5 20H4v-5.5M20 4l-6.5 6.5M4 20l6.5-6.5",
  bookmark: [
    "M7 5.5a2 2 0 0 1 2-2h6a2 2 0 0 1 2 2V20l-5-3.7L7 20z",
    "M7 5.5a2 2 0 0 1 2-2h6a2 2 0 0 1 2 2V20l-5-3.7L7 20z",
  ],
  pin: [
    "M9 3.5h6l-.8 6.3 3.3 3.2a.6.6 0 0 1-.4 1H6.9a.6.6 0 0 1-.4-1l3.3-3.2zM12 14v6.5",
    "M9 3.5h6l-.8 6.3 3.3 3.2a.6.6 0 0 1-.4 1H6.9a.6.6 0 0 1-.4-1l3.3-3.2z",
  ],
  // The soft tone makes the bar a full pill where the pane is open.
  panelLeft: [`${PANE}M7.25 8.75v6.5`, box(5.4, 7.4, 3.9, 9.2, 1.9)],
  panelRight: [`${PANE}M16.75 8.75v6.5`, box(14.7, 7.4, 3.9, 9.2, 1.9)],
  panelBottom: [`${PANE}M8.75 15.25h6.5`, box(7.4, 13.2, 9.2, 3.9, 1.9)],
  /** What goes on in a session, a few things under each other. */
  overview: `${ring(5, 5.75, 0.6)}${ring(5, 12, 0.6)}${ring(5, 18.25, 0.6)}M10 5.75h10M10 12h10M10 18.25h6`,
  bell: [`${BELL}M10 20.5h4`, BELL],
  check: "M5 12.5l4.5 4.5L19 7.5",
  memory: [
    `${box(6.5, 6.5, 11, 11)}M9.5 3v3.5M14.5 3v3.5M9.5 17.5V21M14.5 17.5V21M3 9.5h3.5M3 14.5h3.5M17.5 9.5H21M17.5 14.5H21`,
    box(6.5, 6.5, 11, 11),
  ],
  plus: "M12 5v14M5 12h14",
  shield: [`${SHIELD}M8.8 12l2.2 2.2 4.2-4.4`, SHIELD],
  send: [
    "M4.5 5.6a1 1 0 0 1 1.4-1.1l14.2 6.6a1 1 0 0 1 0 1.8L5.9 19.5a1 1 0 0 1-1.4-1.1L6.3 12zM6.3 12h6.2",
    "M4.5 5.6a1 1 0 0 1 1.4-1.1l14.2 6.6a1 1 0 0 1 0 1.8L5.9 19.5a1 1 0 0 1-1.4-1.1L6.3 12z",
  ],
  follow: [
    `M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z${ring(12, 12, 2.9)}`,
    ring(12, 12, 2.9),
  ],
  grid: [TILES.join(""), `${TILES[1]}${TILES[2]}`],
  command: "M5 7h14M5 12h14M5 17h9",
  dock: "M12 4v10M8 10.2l4 4 4-4M4.5 20h15",
  keyboard: [
    `${box(2.75, 6, 18.5, 12, 2.5)}M7 10h.01M10.3 10h.01M13.7 10h.01M17 10h.01M8 14h8`,
    box(2.75, 6, 18.5, 12, 2.5),
  ],
  plug: [
    "M9 3v4.5M15 3v4.5M6.5 7.5h11V11a5.5 5.5 0 0 1-11 0zM12 16.5V21",
    "M6.5 7.5h11V11a5.5 5.5 0 0 1-11 0z",
  ],
  record: [`${DISC}${ring(12, 12, 3)}`, ring(12, 12, 3)],
  target: [`${ring(12, 12, 6)}M12 3v5M12 16v5M3 12h5M16 12h5`, ring(12, 12, 6)],
  settings: [
    `${ring(15, 7, 2.25)}${ring(8.5, 17, 2.25)}M4 7h8.7M17.3 7H20M4 17h2.2M10.8 17H20`,
    `${ring(15, 7, 2.25)}${ring(8.5, 17, 2.25)}`,
  ],
  lock: [
    `${box(5.5, 10.5, 13, 10)}M8.5 10.5V7.5a3.5 3.5 0 0 1 7 0v3M12 14.5v2`,
    box(5.5, 10.5, 13, 10),
  ],
  user: [PERSON, PERSON_SOFT],
  team: [
    "M9 11.2a3.2 3.2 0 1 0 0-6.4 3.2 3.2 0 0 0 0 6.4zM3.2 19.2c.4-3.2 2.6-5 5.8-5s5.4 1.8 5.8 5M15.6 5.2a3 3 0 0 1 0 5.8M17.4 14.4c2 .6 3.1 2.2 3.4 4.6",
    "M9 11.2a3.2 3.2 0 1 0 0-6.4 3.2 3.2 0 0 0 0 6.4z",
  ],
  power: "M12 3.5v8M7.4 6.6a7.5 7.5 0 1 0 9.2 0",
  info: [`${DISC}M12 11v5.2M12 7.8h.01`, DISC],
  reload: "M19.2 12a7.2 7.2 0 1 1-2.1-5.1L19 8.8M19.2 4.3v4.5h-4.5",
  back: "M8.5 5L4.5 9l4 4M4.5 9H14a5.2 5.2 0 0 1 0 10.4H8",
  awake: [
    "M5 9.5h11.5v5.3a4.2 4.2 0 0 1-4.2 4.2H9.2A4.2 4.2 0 0 1 5 14.8zM16.5 11h1.2a2.4 2.4 0 0 1 0 4.8h-1.4M8.5 3.8v2.4M12.5 3.8v2.4",
    "M5 9.5h11.5v5.3a4.2 4.2 0 0 1-4.2 4.2H9.2A4.2 4.2 0 0 1 5 14.8z",
  ],
  wrap: "M4 6h16M4 12h13a3 3 0 0 1 0 6h-4M15.2 15.7L13 18l2.2 2.3M4 18h5",
  replace: "M4.5 7.5H18M14.5 4L18 7.5 14.5 11M19.5 16.5H6M9.5 13L6 16.5 9.5 20",
  filter: [
    "M4.7 4.5h14.6a.9.9 0 0 1 .7 1.5L14.5 12.7v5.6a1 1 0 0 1-1.4.9l-3-1.3a1 1 0 0 1-.6-.9v-4.3L4 6a.9.9 0 0 1 .7-1.5z",
    "M4.7 4.5h14.6a.9.9 0 0 1 .7 1.5L14.5 12.7v5.6a1 1 0 0 1-1.4.9l-3-1.3a1 1 0 0 1-.6-.9v-4.3L4 6a.9.9 0 0 1 .7-1.5z",
  ],
  fold: "M4.5 12h15M8.5 4.5L12 8l3.5-3.5M8.5 19.5L12 16l3.5 3.5",
  unfold: "M4.5 12h15M8.5 7.5L12 4l3.5 3.5M8.5 16.5L12 20l3.5-3.5",
  up: "M6.5 14.5L12 9l5.5 5.5",
  shelf: "M4 13.5h4.6l1.4 2.5h4l1.4-2.5H20M4 13.5L6.6 5.5h10.8L20 13.5v5H4z",
  arrowLeft: "M19 12H5.5M11.5 6l-6 6 6 6",
  arrowRight: "M5 12h13.5M12.5 6l6 6-6 6",
  arrowDown: "M12 5v13.5M6 12.5l6 6 6-6",
  sync: "M8 19.5V5M4 9l4-4 4 4M16 4.5V19M12 15l4 4 4-4",
  arrowUp: "M12 19V5.5M6 11.5l6-6 6 6",
  /** Code that comes ahead of the cursor. */
  suggest: "M5 5v14M3 5h4M3 19h4M11 9h9M11 14h3M17 14h3",
  suggestOff: "M5 5v14M3 5h4M3 19h4M11 9h9M11 14h3M17 14h3M20 4L9 20",
  bulb: "M9.5 18h5M10.5 20.5h3M12 3.5a6 6 0 0 0-3.6 10.8c.7.6 1.1 1.3 1.1 2.2h5c0-.9.4-1.6 1.1-2.2A6 6 0 0 0 12 3.5z",
  attach:
    "M19.5 11.2l-7.6 7.6a4.6 4.6 0 0 1-6.5-6.5l7.9-7.9a3.1 3.1 0 0 1 4.4 4.4l-7.8 7.8a1.6 1.6 0 0 1-2.2-2.2l7-7",
  down: "M6.5 9.5L12 15l5.5-5.5",
  error: [`${DISC}M9.2 9.2l5.6 5.6M14.8 9.2l-5.6 5.6`, DISC],
  warning: [`${TRIANGLE}M12 9.5v4M12 16.5h.01`, TRIANGLE],
  bean: [
    "M6.5 17.5c-3-4 0-11 5-12.5 5-1.5 8 3 6 8-2 5-8 8-11 4.5zM9 15c3-1 5-4 6-7",
    "M6.5 17.5c-3-4 0-11 5-12.5 5-1.5 8 3 6 8-2 5-8 8-11 4.5z",
  ],
  inject: [
    "M3.5 12H14M10.5 8.5L14 12l-3.5 3.5M13.5 4.5h4a2 2 0 0 1 2 2v11a2 2 0 0 1-2 2h-4",
    "M13.5 4.5h4a2 2 0 0 1 2 2v11a2 2 0 0 1-2 2h-4z",
  ],
  endpoint: [
    `${DISC}M3.3 12h17.4M12 3.3c3.7 4.5 3.7 12.9 0 17.4M12 3.3c-3.7 4.5-3.7 12.9 0 17.4`,
    DISC,
  ],
  listener: [
    `${ring(12, 12, 2)}M7.5 7.5a6.4 6.4 0 0 0 0 9M16.5 7.5a6.4 6.4 0 0 1 0 9M5 5a10 10 0 0 0 0 14M19 5a10 10 0 0 1 0 14`,
    ring(12, 12, 2),
  ],
  inheritDown: [`${DISC}M12 7.5v8.3M8.8 12.7l3.2 3.2 3.2-3.2`, DISC],
  inheritUp: [`${DISC}M12 16.5V8.2M8.8 11.3L12 8.1l3.2 3.2`, DISC],
  bug: [
    "M8.5 8.5a3.5 3.5 0 0 1 7 0M8.5 8.5h7a1.5 1.5 0 0 1 1.5 1.5v4.5a5 5 0 0 1-10 0V10a1.5 1.5 0 0 1 1.5-1.5zM12 12.5v7M7 12.5H3.5M20.5 12.5H17M7.5 16.7L4.5 19M16.5 16.7l3 2.3M7.5 9L5 6.5M16.5 9L19 6.5",
    "M8.5 8.5h7a1.5 1.5 0 0 1 1.5 1.5v4.5a5 5 0 0 1-10 0V10a1.5 1.5 0 0 1 1.5-1.5z",
  ],
  pause: [
    `${box(6, 5, 4, 14, 1.25)}${box(14, 5, 4, 14, 1.25)}`,
    `${box(6, 5, 4, 14, 1.25)}${box(14, 5, 4, 14, 1.25)}`,
  ],
  resume: [
    "M4.5 5v14M9 6.2a1.2 1.2 0 0 1 1.9-1l8.3 5.8a1.2 1.2 0 0 1 0 2l-8.3 5.8a1.2 1.2 0 0 1-1.9-1z",
    "M9 6.2a1.2 1.2 0 0 1 1.9-1l8.3 5.8a1.2 1.2 0 0 1 0 2l-8.3 5.8a1.2 1.2 0 0 1-1.9-1z",
  ],
  stepOver: [`M4 12.5a8 7.2 0 0 1 15-2.3M19.3 5.2v5.2h-5.2${STEP_DOT}`, STEP_DOT],
  stepInto: [`M12 3v10.8M7.7 9.6L12 13.9l4.3-4.3${STEP_DOT}`, STEP_DOT],
  stepOut: [`M12 14V3.2M7.7 7.5L12 3.2l4.3 4.3${STEP_DOT}`, STEP_DOT],
  runTo: "M4 12h10M10.2 8.2L14 12l-3.8 3.8M18.5 5v14",
  mute: [`${ring(12, 12, 6.75)}M4.5 4.5l15 15`, ring(12, 12, 6.75)],
  key: [`${ring(8, 12, 4.25)}M12.3 12h8.2v3.5M16.8 12v2.5`, ring(8, 12, 4.25)],
  drop: "M8 5L4 9l4 4M4 9h10a5 5 0 0 1 0 10H9",
  bolt: [
    "M12.7 3.3a.6.6 0 0 1 1.1.4L13 10h5.3a.7.7 0 0 1 .5 1.1l-7.5 9.6a.6.6 0 0 1-1.1-.4L11 14H5.7a.7.7 0 0 1-.5-1.1z",
    "M12.7 3.3a.6.6 0 0 1 1.1.4L13 10h5.3a.7.7 0 0 1 .5 1.1l-7.5 9.6a.6.6 0 0 1-1.1-.4L11 14H5.7a.7.7 0 0 1-.5-1.1z",
  ],
  flask: [
    "M8.5 3.5h7M10 3.5V9l-4.8 8.5a2 2 0 0 0 1.7 3h10.2a2 2 0 0 0 1.7-3L14 9V3.5M7.5 14.5h9",
    "M7.5 14.5h9l2.3 3a2 2 0 0 1-1.7 3H6.9a2 2 0 0 1-1.7-3z",
  ],
  inheritBoth: "M8 19V5.2M4.2 9L8 5.2 11.8 9M16 5v13.8M12.2 15l3.8 3.8 3.8-3.8",
  box: [
    `${CUBE}${CUBE_EDGES}`,
    "M12 12l7.7-4.4a2 2 0 0 1 .3.8v7.2a2 2 0 0 1-1 1.7l-6 3.4a2 2 0 0 1-1 .3z",
  ],
  cluster: [
    `${CUBE}${ring(12, 12, 2.75)}M12 3v6.2M19.7 16.3l-5.3-3M4.3 16.3l5.3-3`,
    ring(12, 12, 2.75),
  ],
  topics: [
    `${box(3.5, 9, 6, 6, 1.75)}${box(14.5, 3.5, 6, 6, 1.75)}${box(14.5, 14.5, 6, 6, 1.75)}M9.5 12H12M14.5 6.5H13a1 1 0 0 0-1 1v9a1 1 0 0 0 1 1h1.5`,
    box(3.5, 9, 6, 6, 1.75),
  ],
  gauge: [
    `M4.7 18.5a8.75 8.75 0 1 1 14.6 0M12.7 13.5L16 8.5${ring(12, 14.7, 1.5)}`,
    "M4.7 18.5a8.75 8.75 0 1 1 14.6 0z",
  ],
  cover: ["M4 5.5h16M4 10.5h8M4 15.5h5.5M4 20.5h5M13 17l2.7 2.7 4.8-6.2", ring(16.5, 16.5, 5)],
  evaluate: [
    `${box(5, 3, 14, 18, 2.5)}M8.5 7.5h7M8.5 12h.01M12 12h.01M15.5 12h.01M8.5 16.5h.01M12 16.5h.01M15.5 16.5h.01`,
    box(5, 3, 14, 6.5, 2.5),
  ],
  hammer: [
    "M13.2 9.8L5.4 17.6a1.9 1.9 0 0 0 2.7 2.7l7.8-7.8M9.5 6.2l3-3h4.4l4.1 4.1-1.9 1.9-1.9-.6-3.4 3.4-2.9-2.9 1-1.6z",
    "M9.5 6.2l3-3h4.4l4.1 4.1-1.9 1.9-1.9-.6-3.4 3.4-2.9-2.9 1-1.6z",
  ],
  offline: `${ring(12, 12, 8.25)}M3.9 12h16.2M12 3.75c2.4 2.3 3.6 5 3.6 8.25s-1.2 6-3.6 8.25c-2.4-2.3-3.6-5-3.6-8.25s1.2-6 3.6-8.25M4.5 4.5l15 15`,
  cup: "M5 10h11.5v5.2a4.3 4.3 0 0 1-4.3 4.3H9.3A4.3 4.3 0 0 1 5 15.2zM16.5 11.3h1.2a2.4 2.4 0 0 1 0 4.8h-1.3M8.4 3.8c-1 1.1 1 1.9 0 3.2M12.6 3.8c-1 1.1 1 1.9 0 3.2",
  todo: "M4 6.5L5.5 8 8 5.2M4 13l1.5 1.5L8 11.7M11.5 6.5H20M11.5 13H20M11.5 19H20M4.5 19H7",
} as const satisfies Record<string, Drawing>;

export type IconName = keyof typeof PATHS;

const linesOf = (d: Drawing) => (typeof d === "string" ? d : d[0]);
/** A small sign has no room for a second tone. */
const softOf = (d: Drawing, size: number) => (typeof d === "string" || size < 14 ? "" : d[1]);
/** Lines look equally strong at every size. */
const strokeFor = (size: number) => (size < 14 ? 2 : size < 18 ? 1.7 : 1.5);

const SVG = "http://www.w3.org/2000/svg";
/** The same icon as an element, for the parts of the editor drawn without components. */
export function iconElement(name: IconName, size: number): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  for (const [k, v] of Object.entries({
    class: "icon",
    width: size,
    height: size,
    viewBox: "0 0 24 24",
    fill: "none",
    stroke: "currentColor",
    "stroke-width": strokeFor(size),
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
    "aria-hidden": "true",
  }))
    svg.setAttribute(k, String(v));
  const add = (d: string, soft?: boolean) => {
    const path = document.createElementNS(SVG, "path");
    path.setAttribute("d", d);
    if (soft) path.setAttribute("class", "icon-soft");
    svg.append(path);
  };
  const soft = softOf(PATHS[name], size);
  if (soft) add(soft, true);
  add(linesOf(PATHS[name]));
  return svg;
}

export function Icon(props: { name: IconName; size?: number; class?: string }) {
  const size = () => props.size ?? 16;
  return (
    <svg
      class={`icon ${props.class ?? ""}`}
      width={size()}
      height={size()}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width={strokeFor(size())}
      stroke-linecap="round"
      stroke-linejoin="round"
      aria-hidden="true"
    >
      <path class="icon-soft" d={softOf(PATHS[props.name], size())} />
      <path d={linesOf(PATHS[props.name])} />
    </svg>
  );
}

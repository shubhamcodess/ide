/**
 * One seed colour -> a whole theme, light or dark (docs/ui.md §4).
 *
 * OKLCH so every seed gets the same contrast. The seed's hue tints every
 * neutral surface and line (low chroma, scaled by how colourful the seed is, so
 * a grey seed gives plain greys); the seed itself becomes the accent; syntax and
 * agent hues rotate from it. Lightness steps per mode are in STEPS.
 */

export type Mode = "dark" | "light" | "contrast" | "system";
export type Density = "compact" | "cozy";

export interface Appearance {
  seed: string;
  mode: Mode;
  density: Density;
}

/** Not a colour but whole sets of fixed ones, for people who come from IntelliJ. */
export const INTELLIJ = "intellij";

export const SEEDS: { name: string; hex: string }[] = [
  { name: "IntelliJ", hex: INTELLIJ },
  { name: "Harbor", hex: "#7f9cc0" },
  { name: "Amber", hex: "#f2b544" },
  { name: "Signal orange", hex: "#e8834a" },
  { name: "Moss", hex: "#8fb36a" },
  { name: "Brick", hex: "#d0705f" },
  { name: "Bone", hex: "#c8c0a8" },
];

export const DEFAULT_APPEARANCE: Appearance = { seed: "#7f9cc0", mode: "dark", density: "compact" };

const DENSITY: Record<Density, number> = { compact: 1, cozy: 1.15 };
const KEY = "ui.appearance.v3";

export function loadAppearance(): Appearance {
  try {
    const raw = localStorage.getItem(KEY);
    if (raw) return { ...DEFAULT_APPEARANCE, ...(JSON.parse(raw) as Partial<Appearance>) };
  } catch {
    // Unreadable settings fall back to defaults.
  }
  return { ...DEFAULT_APPEARANCE };
}

export function saveAppearance(a: Appearance): void {
  localStorage.setItem(KEY, JSON.stringify(a));
}

/** sRGB hex -> [L 0..1, C, H degrees]. */
export function hexToOklch(hex: string): [number, number, number] {
  const n = Number.parseInt(hex.replace("#", ""), 16);
  const lin = (v: number) => {
    const x = v / 255;
    return x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4;
  };
  const r = lin((n >> 16) & 255);
  const g = lin((n >> 8) & 255);
  const b = lin(n & 255);
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
  const A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const B = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  const H = (Math.atan2(B, A) * 180) / Math.PI;
  return [L, Math.hypot(A, B), (H + 360) % 360];
}

const ok = (l: number, c: number, h: number, a?: number) =>
  `oklch(${l.toFixed(3)} ${c.toFixed(3)} ${(((h % 360) + 360) % 360).toFixed(1)}${a === undefined ? "" : ` / ${a}`})`;

const CONTRAST = {
  nc: 0,
  canvas: 0.1,
  panel: 0.12,
  raised: 0.16,
  control: 0.2,
  controlHover: 0.28,
  controlActive: 0.34,
  line: 0.72,
  lineStrong: 0.95,
  fg: 0.99,
  fg2: 0.92,
  fg3: 0.82,
  accent: 0.86,
  onAccent: 0.1,
  soft: 0.32,
  shadow: 0,
  shadowA: 0,
};

const STEPS = {
  dark: {
    nc: 0.012,
    canvas: 0.155,
    panel: 0.185,
    raised: 0.215,
    control: 0.235,
    controlHover: 0.27,
    controlActive: 0.31,
    line: 0.265,
    lineStrong: 0.36,
    fg: 0.91,
    fg2: 0.72,
    fg3: 0.56,
    accent: 0.8,
    onAccent: 0.17,
    soft: 0.14,
    shadow: 0.05,
    shadowA: 0.6,
  },
  light: {
    nc: 0.01,
    canvas: 0.975,
    panel: 0.945,
    raised: 0.99,
    control: 0.915,
    controlHover: 0.885,
    controlActive: 0.855,
    line: 0.86,
    lineStrong: 0.74,
    fg: 0.22,
    fg2: 0.42,
    fg3: 0.56,
    accent: 0.55,
    onAccent: 0.985,
    soft: 0.12,
    shadow: 0.3,
    shadowA: 0.2,
  },
};

/**
 * Hues of file icons, by family. Two take the accent; the rest keep a hue people know
 * from other tools, leaning a little to the seed so that they belong to the theme.
 */
const KINDS = {
  java: 48,
  kotlin: 305,
  test: 150,
  maven: 28,
  gradle: 190,
  json: 88,
  yaml: 345,
  settings: 255,
  html: 38,
  css: 245,
  sql: 215,
  docker: 238,
  shell: 135,
  git: 32,
  markdown: 265,
  image: 325,
  archive: 72,
  secret: 20,
  output: 62,
} as const;
export type KindHue = keyof typeof KINDS | "plain" | "folder" | "source";

/** `hue`, a fraction of the way to `to`, the short way round. */
const lean = (hue: number, to: number, by: number) =>
  hue + (((((to - hue) % 360) + 540) % 360) - 180) * by;

const STATUS = { ok: 150, warn: 65, danger: 25, info: 210 };

/** `#rrggbb` with an alpha. */
const thin = (hex: string, a: number) =>
  `${hex}${Math.round(a * 255)
    .toString(16)
    .padStart(2, "0")}`;

/** The colours IntelliJ starts with, by our names; what is not named here is built from its blue. */
const FAMILIAR = {
  dark: {
    canvas: "#1e1f22",
    panel: "#2b2d30",
    raised: "#2b2d30",
    control: "#393b40",
    "control-hover": "#43454a",
    "control-active": "#4e5157",
    line: "#393b40",
    "line-strong": "#5a5d63",
    fg: "#ced0d6",
    "fg-2": "#b4b8bf",
    "fg-3": "#868a91",
    accent: "#548af7",
    "on-accent": "#10151f",
    ok: "#5fad65",
    warn: "#f2c55c",
    danger: "#f75464",
    info: "#548af7",
    "syn-keyword": "#cf8e6d",
    "syn-type": "#bcbec4",
    "syn-string": "#6aab73",
    "syn-number": "#2aacb8",
    "syn-fn": "#56a8f5",
    "syn-annot": "#b3ae60",
    "syn-comment": "#7a7e85",
    "syn-property": "#c77dbb",
    "ansi-black": "#2b2d30",
    "ansi-red": "#f0524f",
    "ansi-green": "#5c962c",
    "ansi-yellow": "#a68a0d",
    "ansi-blue": "#3993d4",
    "ansi-magenta": "#a771bf",
    "ansi-cyan": "#00a3a3",
    "ansi-white": "#b4b8bf",
    "ansi-bright-black": "#868a91",
    "ansi-bright-red": "#ff6b68",
    "ansi-bright-green": "#4fc414",
    "ansi-bright-yellow": "#e5bf00",
    "ansi-bright-blue": "#1fb0ff",
    "ansi-bright-magenta": "#ed7eed",
    "ansi-bright-cyan": "#00e5e5",
    "ansi-bright-white": "#ffffff",
  },
  light: {
    canvas: "#ffffff",
    panel: "#f7f8fa",
    raised: "#ffffff",
    control: "#ebecf0",
    "control-hover": "#dfe1e5",
    "control-active": "#d3d5db",
    line: "#ebecf0",
    "line-strong": "#c9ccd6",
    fg: "#080808",
    "fg-2": "#494b57",
    "fg-3": "#6c707e",
    accent: "#3068e0",
    "on-accent": "#ffffff",
    ok: "#208a3c",
    warn: "#a46704",
    danger: "#db3b4b",
    info: "#3068e0",
    "syn-keyword": "#0033b3",
    "syn-type": "#080808",
    "syn-string": "#067d17",
    "syn-number": "#1750eb",
    "syn-fn": "#00627a",
    "syn-annot": "#9e880d",
    "syn-comment": "#8c8c8c",
    "syn-property": "#871094",
    "ansi-black": "#080808",
    "ansi-red": "#cd0000",
    "ansi-green": "#067d17",
    "ansi-yellow": "#8f7a00",
    "ansi-blue": "#1750eb",
    "ansi-magenta": "#871094",
    "ansi-cyan": "#007e8a",
    "ansi-white": "#a8adbd",
    "ansi-bright-black": "#6c707e",
    "ansi-bright-red": "#e0343f",
    "ansi-bright-green": "#208a3c",
    "ansi-bright-yellow": "#a46704",
    "ansi-bright-blue": "#3574f0",
    "ansi-bright-magenta": "#a646b0",
    "ansi-bright-cyan": "#008fa0",
    "ansi-bright-white": "#c9ccd6",
  },
};

function familiar(mode: "dark" | "light"): Record<string, string> {
  const own = FAMILIAR[mode];
  const soft = mode === "dark" ? 0.26 : 0.16;
  const out: Record<string, string> = { ...palette(own.accent, mode), ...own };
  out["accent-soft"] = thin(own.accent, soft);
  out["accent-line"] = thin(own.accent, 0.5);
  for (const k of ["ok", "warn", "danger", "info"] as const)
    out[`${k}-soft`] = thin(own[k], soft * 0.65);
  return out;
}

export function palette(seed: string, mode: "dark" | "light" | "contrast"): Record<string, string> {
  if (seed === INTELLIJ)
    return mode === "contrast" ? palette(FAMILIAR.dark.accent, mode) : familiar(mode);
  const [, sc, h] = hexToOklch(seed);
  const dark = mode !== "light";
  const s = mode === "contrast" ? CONTRAST : dark ? STEPS.dark : STEPS.light;
  const tint = Math.min(sc * 0.12, s.nc);
  const n = (l: number) => ok(l, tint, h);
  const ac = Math.min(sc, 0.15);
  const agentH = h + 200;
  const out: Record<string, string> = {
    canvas: n(s.canvas),
    panel: n(s.panel),
    raised: n(s.raised),
    control: n(s.control),
    "control-hover": n(s.controlHover),
    "control-active": n(s.controlActive),
    line: n(s.line),
    "line-strong": n(s.lineStrong),
    fg: n(s.fg),
    "fg-2": n(s.fg2),
    "fg-3": n(s.fg3),
    accent: ok(s.accent, ac, h),
    "accent-soft": ok(s.accent, ac, h, s.soft),
    "accent-line": ok(s.accent, ac, h, 0.45),
    "on-accent": ok(s.onAccent, ac * 0.25, h),
    agent: ok(s.accent, 0.1, agentH),
    "agent-soft": ok(s.accent, 0.1, agentH, s.soft),
    "agent-line": ok(s.accent, 0.1, agentH, 0.45),
    scrim: ok(s.shadow, tint, h, dark ? 0.55 : 0.3),
    shadow: ok(s.shadow, tint, h, s.shadowA),
    "syn-keyword": ok(s.accent - 0.04, 0.1, h + 260),
    "syn-type": ok(s.accent, 0.08, h + 140),
    "syn-string": ok(s.accent, 0.09, h + 70),
    "syn-number": ok(s.accent, 0.11, h - 30),
    "syn-fn": ok(s.accent, 0.1, h),
    "syn-annot": ok(s.accent - 0.04, 0.08, h + 200),
    "syn-comment": n(dark ? 0.52 : 0.6),
    "syn-property": n(s.fg),
  };
  // The terminal's 16 colours: one lightness with the accent, hues of the
  // usual ANSI names, blue taken by the accent itself; bright ones lighter in
  // dark themes and darker in light ones.
  const al = s.accent;
  const bright = dark ? 0.08 : -0.08;
  const ANSI: [string, number][] = [
    ["red", 25],
    ["green", 145],
    ["yellow", 85],
    ["magenta", 330],
    ["cyan", 200],
  ];
  for (const [name, hue] of ANSI) {
    out[`ansi-${name}`] = ok(al, 0.13, hue);
    out[`ansi-bright-${name}`] = ok(al + bright, 0.14, hue);
  }
  out["ansi-blue"] = ok(al, Math.max(ac, 0.09), h);
  out["ansi-bright-blue"] = ok(al + bright, Math.max(ac, 0.1), h);
  out["ansi-black"] = dark ? n(s.raised) : n(s.fg);
  out["ansi-bright-black"] = n(dark ? 0.55 : 0.55);
  out["ansi-white"] = dark ? n(s.fg2) : n(s.lineStrong);
  out["ansi-bright-white"] = dark ? n(s.fg) : n(s.panel);
  // Calmer beside a quiet accent, stronger beside a strong one.
  const kc = 0.075 + ac * 0.3;
  for (const [name, hue] of Object.entries(KINDS))
    out[`kind-${name}`] = ok(s.accent - (dark ? 0.03 : 0), kc, lean(hue, h, 0.08));
  out["kind-plain"] = n(dark ? s.fg3 + 0.08 : s.fg3);
  out["kind-folder"] = ok(dark ? s.accent - 0.12 : s.accent + 0.02, ac * 0.55, h);
  out["kind-source"] = ok(s.accent, Math.max(ac, 0.08), h);
  for (const [name, hue] of Object.entries(STATUS)) {
    out[name] = ok(s.accent, 0.13, hue);
    out[`${name}-soft`] = ok(s.accent, 0.13, hue, s.soft);
  }
  return out;
}

/** The concrete scheme a mode resolves to (system follows the OS, including its contrast setting). */
export function resolveMode(mode: Mode): "dark" | "light" | "contrast" {
  if (mode !== "system") return mode;
  if (matchMedia("(prefers-contrast: more)").matches) return "contrast";
  return matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

export function applyTheme(a: Appearance): void {
  const root = document.documentElement;
  const mode = resolveMode(a.mode);
  const dark = mode !== "light";
  for (const [k, v] of Object.entries(palette(a.seed, mode))) root.style.setProperty(`--c-${k}`, v);
  root.style.setProperty("--density", String(DENSITY[a.density]));
  root.style.colorScheme = dark ? "dark" : "light";
  root.dataset.mode = mode;
  // Parts that cannot follow CSS variables (the terminal's canvas) repaint on this.
  window.dispatchEvent(new Event("themechange"));
}

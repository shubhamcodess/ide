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

export const SEEDS: { name: string; hex: string }[] = [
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

export function palette(seed: string, mode: "dark" | "light" | "contrast"): Record<string, string> {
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
    // A field let into the panel: its floor, the shade of its upper edge and
    // the light its lower edge catches.
    well: n(s.panel - (dark ? 0.032 : 0.026)),
    "well-shade": mode === "contrast" ? n(s.line) : ok(0.12, tint, h, dark ? 0.5 : 0.12),
    "well-lip": mode === "contrast" ? n(s.lineStrong) : ok(1, 0, h, dark ? 0.07 : 0.75),
    "syn-keyword": ok(s.accent - 0.04, 0.1, h + 260),
    "syn-type": ok(s.accent, 0.08, h + 140),
    "syn-string": ok(s.accent, 0.09, h + 70),
    "syn-number": ok(s.accent, 0.11, h - 30),
    "syn-fn": ok(s.accent, 0.1, h),
    "syn-annot": ok(s.accent - 0.04, 0.08, h + 200),
    "syn-comment": n(dark ? 0.52 : 0.6),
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

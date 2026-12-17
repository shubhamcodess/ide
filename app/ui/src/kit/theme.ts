/**
 * One seed colour -> a whole theme, light or dark (docs/ui.md §4).
 *
 * OKLCH so every seed gets the same contrast. The seed's hue tints every
 * neutral surface and line (low chroma, scaled by how colourful the seed is, so
 * a grey seed gives plain greys); the seed itself becomes the accent; syntax and
 * agent hues rotate from it. Lightness steps per mode are in STEPS.
 */

export type Mode = "dark" | "light" | "system";
export type Density = "compact" | "cozy";

export interface Appearance {
  seed: string;
  mode: Mode;
  density: Density;
}

export const SEEDS: { name: string; hex: string }[] = [
  { name: "Amber", hex: "#f2b544" },
  { name: "Signal orange", hex: "#e8834a" },
  { name: "Moss", hex: "#8fb36a" },
  { name: "Steel blue", hex: "#6f9fd8" },
  { name: "Brick", hex: "#d0705f" },
  { name: "Bone", hex: "#c8c0a8" },
];

export const DEFAULT_APPEARANCE: Appearance = { seed: "#f2b544", mode: "dark", density: "compact" };

const DENSITY: Record<Density, number> = { compact: 1, cozy: 1.15 };
const KEY = "ui.appearance.v2";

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

const STEPS = {
  dark: {
    nc: 0.022,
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
    nc: 0.018,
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

const STATUS = { ok: 150, warn: 65, danger: 25, info: 210 };

export function palette(seed: string, dark: boolean): Record<string, string> {
  const [, sc, h] = hexToOklch(seed);
  const s = dark ? STEPS.dark : STEPS.light;
  const tint = Math.min(sc * 0.2, s.nc);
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
  };
  for (const [name, hue] of Object.entries(STATUS)) {
    out[name] = ok(s.accent, 0.13, hue);
    out[`${name}-soft`] = ok(s.accent, 0.13, hue, s.soft);
  }
  return out;
}

export function isDark(mode: Mode): boolean {
  if (mode === "system") return matchMedia("(prefers-color-scheme: dark)").matches;
  return mode === "dark";
}

export function applyTheme(a: Appearance): void {
  const root = document.documentElement;
  const dark = isDark(a.mode);
  for (const [k, v] of Object.entries(palette(a.seed, dark))) root.style.setProperty(`--c-${k}`, v);
  root.style.setProperty("--density", String(DENSITY[a.density]));
  root.style.colorScheme = dark ? "dark" : "light";
  root.dataset.mode = dark ? "dark" : "light";
}

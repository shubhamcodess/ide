/** Building blocks of the icons (docs/ui.md §8): the parts that come back in many of them. */
const n = (x: number) => String(Math.round(x * 100) / 100);

/** A box with round corners. */
export function box(x: number, y: number, w: number, h: number, r = 2): string {
  const a = `a${n(r)} ${n(r)} 0 0 1`;
  return (
    `M${n(x + r)} ${n(y)}h${n(w - 2 * r)}${a} ${n(r)} ${n(r)}v${n(h - 2 * r)}${a} ${n(-r)} ${n(r)}` +
    `h${n(2 * r - w)}${a} ${n(-r)} ${n(-r)}v${n(2 * r - h)}${a} ${n(r)} ${n(-r)}z`
  );
}
export const ring = (x: number, y: number, r: number): string =>
  `M${n(x - r)} ${n(y)}a${n(r)} ${n(r)} 0 1 0 ${n(2 * r)} 0a${n(r)} ${n(r)} 0 1 0 ${n(-2 * r)} 0z`;

export const PAGE =
  "M7.5 3h6.2a2 2 0 0 1 1.4.6l3.3 3.3a2 2 0 0 1 .6 1.4V19a2 2 0 0 1-2 2H7.5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z";
export const PAGE_FOLD = "M13.8 3.2V7a1.3 1.3 0 0 0 1.3 1.3h3.7";
export const FOLDER =
  "M3 7a2 2 0 0 1 2-2h3.6a2 2 0 0 1 1.5.7L11.4 7.2H19a2 2 0 0 1 2 2V17.5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z";
export const CUBE =
  "M11 3.3a2 2 0 0 1 2 0l6 3.4a2 2 0 0 1 1 1.7v7.2a2 2 0 0 1-1 1.7l-6 3.4a2 2 0 0 1-2 0l-6-3.4a2 2 0 0 1-1-1.7V8.4a2 2 0 0 1 1-1.7z";
export const CUBE_EDGES = "M4.3 7.6L12 12l7.7-4.4M12 12v8.9";
export const TRIANGLE = "M10.3 4.4a2 2 0 0 1 3.4 0l7 12.1a2 2 0 0 1-1.7 3H5a2 2 0 0 1-1.7-3z";
export const CYLINDER =
  "M12 3.5c-4.1 0-7 1.2-7 2.9v11.2c0 1.7 2.9 2.9 7 2.9s7-1.2 7-2.9V6.4c0-1.7-2.9-2.9-7-2.9z";
export const CYLINDER_TOP = "M5 6.4c0 1.7 2.9 2.9 7 2.9s7-1.2 7-2.9";

/** Sizes and shares as people read them. */
export function bytes(n: number | null | undefined): string {
  if (n == null || n < 0) return "";
  if (n < 1000) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let x = n;
  let u = -1;
  do {
    x /= 1000;
    u++;
  } while (x >= 1000 && u < units.length - 1);
  return `${x < 10 ? x.toFixed(1) : Math.round(x)} ${units[u]}`;
}
export const share = (part: number, all: number) => {
  const p = all ? (part / all) * 100 : 0;
  return `${p >= 10 || p === 0 ? Math.round(p) : p.toFixed(1)}%`;
};

/** Command lines as lists of words, and back. */

/** Splits a command line as a shell does, with both kinds of quotes. */
export function words(line: string): string[] {
  const out: string[] = [];
  let word = "";
  let open = false;
  let quote = "";
  for (let i = 0; i < line.length; i++) {
    const c = line[i] ?? "";
    if (quote) {
      if (c === quote) quote = "";
      else if (c === "\\" && quote === '"' && /["\\]/.test(line[i + 1] ?? "")) word += line[++i];
      else word += c;
    } else if (c === '"' || c === "'") {
      quote = c;
      open = true;
    } else if (/\s/.test(c)) {
      if (open || word) out.push(word);
      word = "";
      open = false;
    } else word += c;
  }
  if (open || word) out.push(word);
  return out;
}
export const line = (list: string[]) =>
  list
    .map((w) =>
      w && !/[\s"'\\]/.test(w)
        ? w
        : /^[^"\\]*$/.test(w)
          ? `"${w}"`
          : `"${w.replace(/["\\]/g, "\\$&")}"`,
    )
    .join(" ");

/** A title in its parts: the first line, its keys in brackets at the end, and the rest. */
export function hintParts(title: string): { name: string; keys: string; more: string } {
  const [first = "", ...rest] = title.trim().split("\n");
  const m = /^(.*\S) \(((?:[⌘⇧⌥⌃]|(?:Ctrl|Alt|Shift|Meta|Win)\b|F\d{1,2}\b)[^()]*|Escape)\)$/.exec(
    first,
  );
  return { name: m?.[1] ?? first, keys: m?.[2] ?? "", more: rest.join("\n").trim() };
}

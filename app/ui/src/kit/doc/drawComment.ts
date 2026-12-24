/** A comment of the code as a small page. */
import type { Doc } from "./comments";
import { drawText, el, type Ways } from "./draw";

export function drawDoc(doc: Doc, ways: Ways): HTMLElement {
  if (doc.raw) return el("div", "doc", el("div", "doc-raw", doc.body));
  const root = drawText(doc.body, ways);
  if (doc.deprecated !== undefined) {
    const said = drawText(doc.deprecated, ways);
    said.className = "doc-old";
    said.prepend(el("strong", "", "Deprecated"));
    root.prepend(said);
  }
  if (!doc.rows.length) return root;
  const grid = el("div", "doc-rows");
  for (const row of doc.rows) {
    const cell = el("div");
    const together = !row.items.some((i) => i.name !== undefined || i.text.includes("\n"));
    if (together)
      cell.append(...drawText(row.items.map((i) => i.text).join(", "), ways).childNodes);
    else
      for (const i of row.items) {
        const line = drawText(i.text, ways);
        line.className = "doc-item";
        if (i.name !== undefined) {
          const name = i.name.startsWith("[")
            ? (drawText(i.name, ways).firstChild ?? "")
            : el("code", "", i.name);
          line.prepend(
            el(
              "span",
              "doc-name",
              ...(name instanceof HTMLElement && name.tagName === "P" ? name.childNodes : [name]),
            ),
          );
        }
        cell.append(line);
      }
    grid.append(el("span", "doc-label", row.label), cell);
  }
  root.append(grid);
  return root;
}

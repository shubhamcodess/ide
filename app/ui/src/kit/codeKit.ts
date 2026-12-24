/** What every box of code has in common: the words of its search, the mark that folds. */
export const SEARCH_PHRASES = {
  Find: "Find",
  Replace: "Replace",
  next: "Next",
  previous: "Previous",
  all: "Select all",
  "match case": "Match case",
  regexp: "Regex",
  "by word": "Whole word",
  replace: "Replace",
  "replace all": "Replace all",
  close: "Close",
};

const SVG = "http://www.w3.org/2000/svg";
/** Gutter chevron drawn as SVG (docs/ui.md §8: no glyph characters as icons). */
export function foldMarker(open: boolean): HTMLElement {
  const el = document.createElement("span");
  el.className = "cm-fold-marker";
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("width", "12");
  svg.setAttribute("height", "12");
  const path = document.createElementNS(SVG, "path");
  path.setAttribute("d", open ? "M6 9l6 6 6-6" : "M9 6l6 6-6 6");
  path.setAttribute("fill", "none");
  path.setAttribute("stroke", "currentColor");
  path.setAttribute("stroke-width", "1.6");
  path.setAttribute("stroke-linecap", "square");
  svg.append(path);
  el.append(svg);
  return el;
}

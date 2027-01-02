/**
 * Draws what read.ts found (ADR-0068). Every element is made here: a text
 * never becomes HTML by itself, tags in it go through a short list, and
 * nothing is asked from the web.
 */
import { copyToClipboard } from "../../core/os";
import { iconElement } from "../icons";
import {
  attr,
  type Block,
  blocksOf,
  cellsOf,
  defsOf,
  type Note,
  nodesOf,
  type Node as Piece,
  type Refs,
  slugOf,
  textOf,
  wordsOf,
} from "./read";

export interface Ways {
  /** A click on a link. */
  open(url: string, e: MouseEvent): void;
  /** A picture beside the text as a `data:` address; null where there is none. */
  picture?(url: string): Promise<string | null>;
  /** Code in the colours of the editor. */
  paint?(code: string, lang: string): Node;
  /** A picture arrived: what is below moved. */
  grown?(): void;
}

export const el = <K extends keyof HTMLElementTagNameMap>(
  tag: K,
  cls = "",
  ...kids: (Node | string)[]
): HTMLElementTagNameMap[K] => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  e.append(...kids);
  return e;
};

/** Only addresses that open a page, a mail or a file; no scripts. */
export const safeUrl = (url: string) =>
  !/^\s*(?!https?:|mailto:|sym:|session:)[a-z][a-z\d+.-]*:/i.test(url);

export function link(url: string, ways: Ways, ...kids: (Node | string)[]): HTMLElement {
  if (!url || !safeUrl(url)) return el("span", "", ...kids);
  const a = el("a", "doc-a", ...kids);
  if (!url.startsWith("sym:")) a.title = url;
  a.setAttribute("role", "link");
  a.addEventListener("click", (e) => {
    e.preventDefault();
    e.stopPropagation();
    ways.open(url, e);
  });
  return a;
}

const isWeb = (url: string) => /^(?:https?:)?\/\//i.test(url);
const MADE = new Map<string, Promise<string | null>>();
/** Forgets the pictures read so far; they may have changed. */
export const forgetPictures = () => MADE.clear();

export function picture(url: string, alt: string, ways: Ways, width?: string): HTMLElement {
  const chip = (why: string) => {
    const c = el(
      "span",
      "doc-chip",
      iconElement("file", 12),
      alt || url.split("/").pop() || "Picture",
    );
    c.title = why;
    return c;
  };
  if (isWeb(url)) return chip(`A picture on the web, not loaded: ${url}`);
  if (/^data:image\//i.test(url)) return image(url, alt, width);
  if (!ways.picture || !safeUrl(url)) return chip(url);
  const box = el("span", "doc-pic", chip(url));
  void ways.picture(url).then((data) => {
    if (!data) return box.replaceChildren(chip(`Not found: ${url}`));
    const img = image(data, alt, width);
    img.addEventListener("load", () => ways.grown?.());
    box.replaceChildren(img);
  });
  return box;
}
function image(data: string, alt: string, width?: string) {
  const img = el("img");
  img.src = data;
  img.alt = alt;
  if (width && /^\d+(?:px|%)?$/.test(width))
    img.style.width = /\d$/.test(width) ? `${width}px` : width;
  return img;
}
/** Keeps what `read` answers, so that a page drawn again does not ask again. */
export function kept(key: string, read: () => Promise<string | null>): Promise<string | null> {
  let p = MADE.get(key);
  if (!p) {
    if (MADE.size > 60) MADE.clear();
    p = read().catch(() => null);
    MADE.set(key, p);
  }
  return p;
}

const TAG_AS: Record<string, keyof HTMLElementTagNameMap> = {
  b: "strong",
  strong: "strong",
  i: "em",
  em: "em",
  var: "em",
  code: "code",
  tt: "code",
  samp: "code",
  kbd: "kbd",
  sub: "sub",
  sup: "sup",
  del: "del",
  s: "del",
  ins: "ins",
  u: "ins",
  mark: "mark",
  small: "small",
  abbr: "abbr",
  q: "q",
};
const SILENT =
  /^\/?(?:a|span|font|center|p|div|picture|source|br|wbr|sub|sup|b|i|em|strong|code|kbd)?$/;

export function drawNodes(src: string, nodes: Piece[], ways: Ways): DocumentFragment {
  const out = document.createDocumentFragment();
  for (const n of nodes) {
    const kids = () => drawNodes(src, n.kids ?? [], ways);
    switch (n.kind) {
      case "code":
        out.append(el("code", "", n.text));
        break;
      case "strong":
      case "em":
        out.append(el(n.kind, "", kids()));
        break;
      case "strike":
        out.append(el("del", "", kids()));
        break;
      case "link":
        out.append(link(n.url ?? "", ways, kids()));
        break;
      case "image":
        out.append(picture(n.url ?? "", n.text, ways));
        break;
      case "break":
        out.append(el("br"));
        break;
      case "tag": {
        const tag = n.tag ?? "";
        if (tag === "br") out.append(el("br"));
        else if (tag === "img")
          out.append(
            picture(
              attr(n.attrs, "src") ?? "",
              attr(n.attrs, "alt") ?? "",
              ways,
              attr(n.attrs, "width"),
            ),
          );
        else if (n.kids) {
          const as = TAG_AS[tag];
          if (tag === "a") out.append(link(attr(n.attrs, "href") ?? "", ways, kids()));
          else out.append(as ? el(as, "", kids()) : kids());
        }
        // `List<T>`: what is no known tag is a word of the text.
        else if (!SILENT.test(tag)) out.append(src.slice(n.from, n.to));
        break;
      }
      default:
        out.append(n.text);
    }
  }
  return out;
}

export const NOTES: Record<Note, [string, "bell" | "bolt" | "alert" | "error" | "check"]> = {
  note: ["Note", "bell"],
  tip: ["Tip", "check"],
  important: ["Important", "bolt"],
  warning: ["Warning", "alert"],
  caution: ["Caution", "error"],
};
export const noteTitle = (n: Note) =>
  el("span", "doc-note-title", iconElement(NOTES[n][1], 14), NOTES[n][0]);

export function copyButton(code: () => string): HTMLElement {
  const b = el("button", "doc-copy", "Copy");
  b.type = "button";
  b.addEventListener("click", (e) => {
    e.stopPropagation();
    void copyToClipboard(code()).then(
      () => {
        b.textContent = "Copied";
        setTimeout(() => {
          b.textContent = "Copy";
        }, 1200);
      },
      () => {
        b.textContent = "Not allowed here";
      },
    );
  });
  return b;
}

/** A whole text, for places that are only read. */
export function drawText(text: string, ways: Ways, refs?: Refs): HTMLElement {
  const root = el("div", "doc");
  const list = blocksOf(text);
  const defs = refs ?? defsOf(text, list);
  const inline = (b: Block) => {
    const t = textOf(text, b).text;
    return drawNodes(t, nodesOf(t, defs), ways);
  };
  let quote: HTMLElement = root;
  let depth = 0;
  let note: Note | undefined;
  // The open lists, and the item each is at.
  let lists: { list: HTMLElement; item: HTMLElement; ordered: boolean }[] = [];
  for (const b of list) {
    if (b.quote !== depth || b.note !== note) {
      depth = b.quote;
      note = b.note;
      lists = [];
      quote = root;
      if (depth) {
        quote = el("blockquote", note ? `doc-note ${note}` : "");
        root.append(quote);
      }
    }
    if (b.title && b.note) {
      quote.append(noteTitle(b.note));
      continue;
    }
    if (b.kind === "item") {
      lists.length = Math.min(lists.length, b.depth);
      const ordered = b.mark?.ordered ?? false;
      let at = lists[b.depth - 1];
      if (!at || at.ordered !== ordered) {
        lists.length = Math.min(lists.length, b.depth - 1);
        const made = el(ordered ? "ol" : "ul");
        const first = Number.parseInt(b.mark?.text ?? "1", 10);
        if (made instanceof HTMLOListElement && first > 1) made.start = first;
        (lists.at(-1)?.item ?? quote).append(made);
        at = { list: made, item: made, ordered };
        lists.push(at);
      }
      at.item = el("li", b.task ? "doc-task" : "");
      if (b.task)
        at.item.append(
          el(
            "span",
            b.task.done ? "doc-box on" : "doc-box",
            b.task.done ? iconElement("check", 11) : "",
          ),
        );
      at.item.append(inline(b));
      at.list.append(at.item);
      continue;
    }
    lists.length = Math.min(lists.length, b.depth);
    const into = lists.at(-1)?.item ?? quote;
    const made = one(text, b, inline, ways, defs);
    if (made) {
      if (b.center) made.classList.add("center");
      into.append(made);
    }
  }
  return root;
}

function one(
  text: string,
  b: Block,
  inline: (b: Block) => Node,
  ways: Ways,
  refs: Refs,
): HTMLElement | null {
  switch (b.kind) {
    case "head": {
      const h = el(`h${Math.min(6, b.level ?? 1) as 1}`, "", inline(b));
      h.dataset.slug = slugOf(h.textContent ?? "");
      return h;
    }
    case "para":
      return el("p", "", inline(b));
    case "rule":
      return el("hr");
    case "code": {
      const code = textOf(text, b).text;
      const pre = el("pre", "", ways.paint ? ways.paint(code, b.lang ?? "") : code);
      if (b.lang) pre.dataset.lang = b.lang;
      return pre;
    }
    case "table":
      return el("div", "doc-table", drawTable(text, b, ways, refs));
    case "html":
      return clean(text.slice(b.from, b.to), ways);
    default:
      return null;
  }
}

function drawTable(text: string, b: Block, ways: Ways, refs: Refs): HTMLElement {
  const table = el("table");
  const all = b.lines.map((l) => cellsOf(text.slice(l.from, l.to)));
  b.lines.forEach((_, i) => {
    const row = el("tr");
    const cells = all[i] ?? [];
    (b.align ?? []).forEach((a, c) => {
      const cell = el(i ? "td" : "th");
      if (a) cell.style.textAlign = a;
      // Room for a few words in each line; what is wider than the page scrolls.
      if (!i) {
        const most = Math.max(...all.map((r) => (r[c]?.text ?? "").trim().length));
        cell.style.minWidth = `${Math.min(most, 26)}ch`;
      }
      const t = (cells[c]?.text ?? "").trim().replace(/\\\|/g, "|");
      cell.append(drawNodes(t, nodesOf(t, refs), ways));
      row.append(cell);
    });
    table.append(row);
  });
  return table;
}

const SAFE =
  /^(?:abbr|article|aside|b|blockquote|br|caption|center|code|col|colgroup|dd|del|details|div|dl|dt|em|figcaption|figure|h[1-6]|hr|i|ins|kbd|li|mark|ol|p|pre|q|s|samp|section|small|span|strong|sub|summary|sup|table|tbody|td|tfoot|th|thead|tr|tt|u|ul|var)$/;
const GONE =
  /^(?:script|style|iframe|object|embed|template|noscript|link|meta|title|head|form|input|button|textarea|select|video|audio|svg|math|canvas)$/;

/** HTML made anew from a short list of tags, without scripts, styles and events. */
export function clean(html: string, ways: Ways): HTMLElement {
  const root = el("div", "doc-html");
  const from = new DOMParser().parseFromString(html, "text/html").body;
  const walk = (list: NodeListOf<ChildNode>, into: HTMLElement, deep: number) => {
    for (const n of list) {
      if (n.nodeType === Node.TEXT_NODE) into.append(n.textContent ?? "");
      if (!(n instanceof HTMLElement) && !(n instanceof Element)) continue;
      const tag = n.tagName.toLowerCase();
      if (GONE.test(tag) || deep > 60) continue;
      if (tag === "img") {
        into.append(
          picture(
            n.getAttribute("src") ?? "",
            n.getAttribute("alt") ?? "",
            ways,
            n.getAttribute("width") ?? undefined,
          ),
        );
        continue;
      }
      if (tag === "a") {
        const box = el("span");
        walk(n.childNodes, box, deep + 1);
        into.append(link(n.getAttribute("href") ?? "", ways, ...box.childNodes));
        continue;
      }
      const made = SAFE.test(tag) ? document.createElement(tag) : into;
      if (made !== into) {
        const align = n.getAttribute("align")?.toLowerCase();
        if (tag === "center" || align === "center") made.classList.add("center");
        else if (align === "right") made.style.textAlign = "right";
        for (const a of ["colspan", "rowspan"]) {
          const v = n.getAttribute(a);
          if (v && /^\d{1,3}$/.test(v)) made.setAttribute(a, v);
        }
        if (tag === "details" && n.hasAttribute("open")) made.setAttribute("open", "");
        into.append(made);
      }
      walk(n.childNodes, made, deep + 1);
    }
  };
  walk(from.childNodes, root, 0);
  return root;
}

/** The words of a Markdown line, without marks. */
export const plainWords = (md: string) => wordsOf(nodesOf(md));
